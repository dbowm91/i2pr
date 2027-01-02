//! Private low-level HTTPS witness for the exact I2PR response envelope.
//! Hyper remains the only client HTTP parser; this adapter only bounds bytes.
use super::{Exchange, Transport, TransportError};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, StatusCode, Version, header};
use hyper_util::rt::TokioIo;
use i2pr_i2pcontrol_client::{EndpointIntent, SecurityIntent, WireRequest};
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName},
};
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_rustls::TlsConnector;
use zeroize::Zeroizing;

const HEAD: usize = 16 * 1024;
const BODY: usize = 1024 * 1024;
const CHUNK: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Intent,
    Connect,
    Tls,
    HeadLimit,
    HeadIncomplete,
    Informational,
    Framing,
    BodyLimit,
    BodyIncomplete,
    Successor,
    Protocol,
    Status,
    Close,
}
#[derive(Clone, Copy)]
enum Decision {
    Await,
    Body(usize),
    Reject(Refusal),
}
struct Signal {
    decision: Decision,
    waiter: Option<Waker>,
}
#[derive(Clone)]
struct GateHandle(Arc<Mutex<Signal>>);
impl GateHandle {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Signal {
            decision: Decision::Await,
            waiter: None,
        })))
    }
    fn reject(&self, reason: Refusal) {
        let waiter = {
            let mut s = self.0.lock().expect("private gate");
            if matches!(s.decision, Decision::Reject(_)) {
                return;
            }
            s.decision = Decision::Reject(reason);
            s.waiter.take()
        };
        if let Some(w) = waiter {
            w.wake()
        }
    }
    fn open_body(&self, len: usize) -> Result<(), Refusal> {
        let waiter = {
            let mut s = self.0.lock().expect("private gate");
            match s.decision {
                Decision::Await => s.decision = Decision::Body(len),
                Decision::Reject(e) => return Err(e),
                _ => return Err(Refusal::Protocol),
            }
            s.waiter.take()
        };
        if let Some(w) = waiter {
            w.wake()
        }
        Ok(())
    }
    fn decision(&self, cx: &Context<'_>) -> Decision {
        let mut s = self.0.lock().expect("private gate");
        if matches!(s.decision, Decision::Await) {
            s.waiter = Some(cx.waker().clone());
        }
        s.decision
    }
    fn error(&self, fallback: Refusal) -> Refusal {
        match self.0.lock().expect("private gate").decision {
            Decision::Reject(e) => e,
            _ => fallback,
        }
    }
}

struct HeadGate<S> {
    io: S,
    handle: GateHandle,
    // Fixed allocation. No reserve, growth or forwarding of oversized heads.
    bytes: Zeroizing<Box<[u8]>>,
    filled: usize,
    delimiter: Option<usize>,
    sent: usize,
    remaining: Option<usize>,
}
impl<S> HeadGate<S> {
    fn new(io: S, handle: GateHandle) -> Self {
        Self {
            io,
            handle,
            bytes: Zeroizing::new(vec![0; HEAD].into_boxed_slice()),
            filled: 0,
            delimiter: None,
            sent: 0,
            remaining: None,
        }
    }
    fn fail(&self, reason: Refusal) -> Poll<io::Result<()>> {
        self.handle.reject(reason);
        Poll::Ready(Err(io::Error::other("bounded control response refused")))
    }
}
impl<S: AsyncRead + Unpin> AsyncRead for HeadGate<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = &mut *self;
        if out.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if me.delimiter.is_none() {
            // This is a byte delimiter scanner, not a status/header parser.
            // At most four underlying read polls per turn.
            for _ in 0..4 {
                if me.filled == HEAD {
                    return me.fail(Refusal::HeadLimit);
                }
                let old = me.filled;
                let end = (old + CHUNK).min(HEAD);
                let mut scratch = ReadBuf::new(&mut me.bytes[old..end]);
                match Pin::new(&mut me.io).poll_read(cx, &mut scratch) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(Err(_)) => return me.fail(Refusal::HeadIncomplete),
                    Poll::Ready(Ok(())) => {}
                }
                let count = scratch.filled().len();
                if count == 0 {
                    return me.fail(Refusal::HeadIncomplete);
                }
                me.filled = old + count;
                let start = old.saturating_sub(3);
                if let Some(offset) = me.bytes[start..me.filled]
                    .windows(4)
                    .position(|w| w == b"\r\n\r\n")
                {
                    me.delimiter = Some(start + offset + 4);
                    break;
                }
                if me.filled == HEAD {
                    return me.fail(Refusal::HeadLimit);
                }
            }
            if me.delimiter.is_none() {
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
        }
        let delim = me.delimiter.expect("bounded delimiter");
        if me.sent < delim {
            let end = (me.sent + out.remaining()).min(delim);
            out.put_slice(&me.bytes[me.sent..end]);
            me.sent = end;
            return Poll::Ready(Ok(()));
        }
        if me.remaining.is_none() {
            match me.handle.decision(cx) {
                Decision::Await => return Poll::Pending,
                Decision::Reject(e) => return me.fail(e),
                Decision::Body(len) => {
                    if me.filled - delim > len {
                        return me.fail(Refusal::Successor);
                    }
                    me.remaining = Some(len);
                }
            }
        }
        let remaining = me.remaining.expect("body gate");
        if remaining == 0 {
            return Poll::Ready(Ok(()));
        }
        if me.sent < me.filled {
            let count = (me.filled - me.sent).min(remaining).min(out.remaining());
            out.put_slice(&me.bytes[me.sent..me.sent + count]);
            me.sent += count;
            me.remaining = Some(remaining - count);
            return Poll::Ready(Ok(()));
        }
        let mut scratch = Zeroizing::new([0u8; CHUNK]);
        let mut read = ReadBuf::new(&mut scratch[..remaining.min(CHUNK).min(out.remaining())]);
        match Pin::new(&mut me.io).poll_read(cx, &mut read) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(_)) => me.fail(Refusal::BodyIncomplete),
            Poll::Ready(Ok(())) => {
                let count = read.filled().len();
                if count == 0 {
                    return me.fail(Refusal::BodyIncomplete);
                }
                out.put_slice(read.filled());
                me.remaining = Some(remaining - count);
                Poll::Ready(Ok(()))
            }
        }
    }
}
impl<S: AsyncWrite + Unpin> AsyncWrite for HeadGate<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
impl<S: AsyncRead + Unpin> HeadGate<S> {
    async fn finish(mut self, expected: usize) -> Result<(), Refusal> {
        // Hyper may finish a zero-length response without polling body. A JSON
        // control result is necessarily nonempty in this strict witness.
        if expected == 0 || self.remaining != Some(0) || self.sent != self.filled {
            return Err(Refusal::BodyIncomplete);
        }
        // No connection reuse, and no hidden successor/trailing response.
        // Require peer TLS close_notify/clean EOF within the outer deadline.
        let mut one = [0u8; 1];
        match self.io.read(&mut one).await {
            Ok(0) => Ok(()),
            Ok(_) => Err(Refusal::Successor),
            Err(_) => Err(Refusal::Close),
        }
    }
}
struct HttpsTransport {
    endpoint: EndpointIntent,
    tls: Arc<ClientConfig>,
}
impl HttpsTransport {
    fn new(endpoint: &EndpointIntent, ca: CertificateDer<'static>) -> Result<Self, Refusal> {
        if endpoint.security() != SecurityIntent::HttpsExplicitCa
            || !endpoint.address().ip().is_loopback()
            || endpoint.tls_name().is_none()
        {
            return Err(Refusal::Intent);
        }
        let mut roots = RootCertStore::empty();
        roots.add(ca).map_err(|_| Refusal::Intent)?;
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|_| Refusal::Intent)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        tls.resumption = rustls::client::Resumption::disabled();
        Ok(Self {
            endpoint: endpoint.clone(),
            tls: Arc::new(tls),
        })
    }
    async fn exchange_once(&self, wire: &WireRequest) -> Result<Zeroizing<Vec<u8>>, Refusal> {
        let tcp = TcpStream::connect(self.endpoint.address())
            .await
            .map_err(|_| Refusal::Connect)?;
        let logical = self.endpoint.tls_name().ok_or(Refusal::Intent)?;
        let name = ServerName::try_from(logical.to_owned()).map_err(|_| Refusal::Intent)?;
        let tls = TlsConnector::from(self.tls.clone())
            .connect(name, tcp)
            .await
            .map_err(|_| Refusal::Tls)?;
        if tls
            .get_ref()
            .1
            .alpn_protocol()
            .is_some_and(|p| p != b"http/1.1")
        {
            return Err(Refusal::Protocol);
        }
        // Credentials are never sent before the explicit trust/name handshake.
        let handle = GateHandle::new();
        let gate = HeadGate::new(tls, handle.clone());
        let mut builder = hyper::client::conn::http1::Builder::new();
        builder.max_headers(64);
        builder.max_buf_size(HEAD);
        let (mut sender, driver) = builder
            .handshake(TokioIo::new(gate))
            .await
            .map_err(|_| Refusal::Protocol)?;
        let host = if logical.contains(':') {
            format!("[{logical}]:{}", self.endpoint.address().port())
        } else {
            format!("{logical}:{}", self.endpoint.address().port())
        };
        let mut request = Request::post(self.endpoint.path())
            .version(Version::HTTP_11)
            .header(header::HOST, host)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONNECTION, "close")
            .body(Full::new(Bytes::from_owner(Zeroizing::new(
                wire.bytes().to_vec(),
            ))))
            .map_err(|_| Refusal::Protocol)?;
        let reject = handle.clone();
        hyper::ext::on_informational(&mut request, move |_| reject.reject(Refusal::Informational));
        let response = async {
            let mut response = sender
                .send_request(request)
                .await
                .map_err(|_| handle.error(Refusal::Protocol))?;
            if response.status() != StatusCode::OK || response.version() != Version::HTTP_11 {
                handle.reject(Refusal::Status);
                return Err(Refusal::Status);
            }
            let headers = response.headers();
            // Canonical I2PR one-response envelope only: no ambiguous/alternate
            // framing, compression, trailers, redirects or streaming encodings.
            if headers.contains_key(header::TRANSFER_ENCODING)
                || headers.contains_key(header::CONTENT_ENCODING)
                || headers.contains_key(header::TRAILER)
                || headers.get_all(header::CONTENT_LENGTH).iter().count() != 1
                || headers.get_all(header::CONNECTION).iter().count() != 1
                || headers
                    .get(header::CONNECTION)
                    .is_none_or(|v| !v.as_bytes().eq_ignore_ascii_case(b"close"))
                || headers.get_all(header::CONTENT_TYPE).iter().count() != 1
                || headers
                    .get(header::CONTENT_TYPE)
                    .is_none_or(|v| !v.as_bytes().eq_ignore_ascii_case(b"application/json"))
            {
                handle.reject(Refusal::Framing);
                return Err(Refusal::Framing);
            }
            let len = headers[header::CONTENT_LENGTH]
                .to_str()
                .ok()
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|len| *len > 0)
                .ok_or(Refusal::Framing)?;
            if len > BODY {
                handle.reject(Refusal::BodyLimit);
                return Err(Refusal::BodyLimit);
            }
            handle.open_body(len)?;
            // Allocate only the already checked exact body length.
            let mut body = Zeroizing::new(Vec::with_capacity(len));
            while let Some(frame) = response.body_mut().frame().await {
                let frame = frame.map_err(|_| handle.error(Refusal::BodyIncomplete))?;
                let data = frame.into_data().map_err(|_| Refusal::Framing)?;
                if data.len() > len - body.len() {
                    return Err(Refusal::BodyLimit);
                }
                body.extend_from_slice(&data);
            }
            if body.len() != len {
                return Err(Refusal::BodyIncomplete);
            }
            Ok((body, len))
        };
        let driver = async {
            driver
                .without_shutdown()
                .await
                .map_err(|_| handle.error(Refusal::Protocol))
        };
        // Both futures owned inline; cancellation drops connection and driver.
        let ((body, len), parts) = tokio::try_join!(response, driver)?;
        if !parts.read_buf.is_empty() {
            return Err(Refusal::Successor);
        }
        parts.io.into_inner().finish(len).await?;
        Ok(body)
    }
}
impl Transport for HttpsTransport {
    fn exchange<'a>(
        &'a mut self,
        endpoint: &'a EndpointIntent,
        request: &'a WireRequest,
    ) -> Exchange<'a> {
        Box::pin(async move {
            if *endpoint != self.endpoint {
                return Err(TransportError);
            }
            self.exchange_once(request)
                .await
                .map_err(|_| TransportError)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cache, Disposition, Field, Owner, Shutdown, Value, View};
    use i2pr_i2pcontrol_client::{Client, Next, ReadIntent, RouterField};
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, date_time_ymd};
    use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
    use serde_json::{Value as Json, json};
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        task::JoinHandle,
        time::{sleep, timeout},
    };
    use tokio_rustls::{TlsAcceptor, server::TlsStream};
    const PASS: &str = "synthetic-password";
    const TOKEN: &str = "synthetic-token";
    const TLS_NAME: &str = "router.test";
    const LIMIT: Duration = Duration::from_secs(3);

    fn ca_server(expired: bool) -> (CertificateDer<'static>, Arc<rustls::ServerConfig>) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::new()).unwrap();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let leaf_key = KeyPair::generate().unwrap();
        let mut leaf_params = CertificateParams::new(vec![TLS_NAME.into()]).unwrap();
        if expired {
            leaf_params.not_before = date_time_ymd(2000, 1, 1);
            leaf_params.not_after = date_time_ymd(2001, 1, 1);
        }
        let leaf = leaf_params.signed_by(&leaf_key, &ca, &ca_key).unwrap();
        let mut server = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
        )
        .unwrap();
        server.alpn_protocols = vec![b"http/1.1".to_vec()];
        (ca.der().clone(), Arc::new(server))
    }
    #[derive(Clone, Copy)]
    enum Reply {
        Valid,
        ExactHead(usize, bool),
        Informational,
        DuplicateLength,
        TransferAndLength,
        NoLength,
        OversizedBody,
        Extra(bool),
        Short,
        Abrupt,
        Redirect,
        WrongId,
        Reflect,
        Hold,
        HoldBody,
        HoldClose,
        Delay(Duration),
        PartialHead,
        MalformedHead,
    }
    #[derive(Default)]
    struct Seen {
        connections: AtomicUsize,
        requests: AtomicUsize,
        active: AtomicUsize,
        closed: AtomicUsize,
        held_bytes: AtomicUsize,
    }
    struct Active(Arc<Seen>);
    impl Drop for Active {
        fn drop(&mut self) {
            self.0.active.fetch_sub(1, Ordering::SeqCst);
        }
    }
    struct Fixture {
        endpoint: EndpointIntent,
        ca: CertificateDer<'static>,
        seen: Arc<Seen>,
        join: JoinHandle<()>,
    }
    impl Fixture {
        async fn start(replies: Vec<Reply>, expired: bool) -> Self {
            let (ca, config) = ca_server(expired);
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let endpoint =
                EndpointIntent::https_explicit_ca("127.0.0.1", port, TLS_NAME, "/rpc").unwrap();
            let seen = Arc::new(Seen::default());
            let stats = seen.clone();
            let join = tokio::spawn(async move {
                let acceptor = TlsAcceptor::from(config);
                for reply in replies {
                    let (tcp, _) = listener.accept().await.unwrap();
                    stats.connections.fetch_add(1, Ordering::SeqCst);
                    let mut tls = match acceptor.accept(tcp).await {
                        Ok(s) => s,
                        Err(_) => continue,
                    };
                    stats.active.fetch_add(1, Ordering::SeqCst);
                    let _active = Active(stats.clone());
                    let request = match request(&mut tls, port).await {
                        Some(r) => r,
                        None => continue,
                    };
                    stats.requests.fetch_add(1, Ordering::SeqCst);
                    if matches!(reply, Reply::Hold | Reply::HoldBody | Reply::HoldClose) {
                        if !matches!(reply, Reply::Hold) {
                            let body = json_body(&request, Reply::Valid);
                            let mut bytes =
                                format!("{}\r\n", ordinary_head(body.len())).into_bytes();
                            if matches!(reply, Reply::HoldBody) {
                                bytes.extend_from_slice(&body[..body.len() / 2]);
                            } else {
                                bytes.extend_from_slice(&body);
                            }
                            tls.write_all(&bytes).await.unwrap();
                            tls.flush().await.unwrap();
                            stats.held_bytes.store(bytes.len(), Ordering::SeqCst);
                        }
                        // Observe actual cancellation of the socket.
                        let mut one = [0u8; 1];
                        match tls.read(&mut one).await {
                            Ok(0) | Err(_) => {
                                stats.closed.fetch_add(1, Ordering::SeqCst);
                            }
                            _ => panic!("unexpected successor request"),
                        }
                        continue;
                    }
                    if let Reply::Delay(duration) = reply {
                        sleep(duration).await;
                    }
                    let _ = emit(&mut tls, &request, reply).await;
                }
            });
            Self {
                endpoint,
                ca,
                seen,
                join,
            }
        }
        fn transport(&self) -> HttpsTransport {
            HttpsTransport::new(&self.endpoint, self.ca.clone()).unwrap()
        }
        fn client(&self) -> Client {
            Client::new(self.endpoint.clone(), Zeroizing::new(PASS.to_owned())).unwrap()
        }
        async fn done(self) -> Arc<Seen> {
            timeout(LIMIT, self.join)
                .await
                .expect("fixture task deadline")
                .expect("fixture task");
            self.seen
        }
    }
    async fn request(tls: &mut TlsStream<TcpStream>, port: u16) -> Option<Json> {
        let mut all = Zeroizing::new(Vec::with_capacity(HEAD));
        let delim = loop {
            let mut chunk = [0u8; 1024];
            let count = tls.read(&mut chunk).await.ok()?;
            if count == 0 || all.len() + count > HEAD {
                return None;
            }
            all.extend_from_slice(&chunk[..count]);
            if let Some(i) = all.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        let len = {
            let mut headers = [httparse::EMPTY_HEADER; 32];
            let mut parsed = httparse::Request::new(&mut headers);
            assert!(
                matches!(parsed.parse(&all[..delim]).unwrap(),httparse::Status::Complete(n) if n==delim)
            );
            assert_eq!(parsed.method, Some("POST"));
            assert_eq!(parsed.path, Some("/rpc"));
            let vals = |key: &str| {
                parsed
                    .headers
                    .iter()
                    .filter(|h| h.name.eq_ignore_ascii_case(key))
                    .map(|h| h.value)
                    .collect::<Vec<_>>()
            };
            assert_eq!(vals("host"), vec![format!("{TLS_NAME}:{port}").as_bytes()]);
            assert_eq!(vals("connection"), vec![b"close".as_slice()]);
            assert_eq!(vals("content-type"), vec![b"application/json".as_slice()]);
            let lengths = vals("content-length");
            assert_eq!(lengths.len(), 1);
            std::str::from_utf8(lengths[0])
                .unwrap()
                .parse::<usize>()
                .unwrap()
        };
        assert!(len <= HEAD && all.len() - delim <= len);
        let received = all.len();
        all.resize(delim + len, 0);
        tls.read_exact(&mut all[received..]).await.ok()?;
        serde_json::from_slice(&all[delim..]).ok()
    }
    fn json_body(request: &Json, reply: Reply) -> Vec<u8> {
        let id = request["id"].as_u64().unwrap();
        let result = match request["method"].as_str().unwrap() {
            "Authenticate" => {
                assert_eq!(request["params"]["API"], 1);
                assert_eq!(request["params"]["Password"], PASS);
                json!({"API":1,"Token":TOKEN})
            }
            "RouterInfo" => {
                assert_eq!(request["params"]["Token"], TOKEN);
                assert_eq!(request["params"].as_object().unwrap().len(), 2);
                assert!(
                    request["params"]
                        .as_object()
                        .unwrap()
                        .contains_key("i2p.router.version")
                );
                json!({"i2p.router.version":if matches!(reply,Reply::Reflect) {TOKEN}else{"2.0-fixture"}})
            }
            _ => panic!("not read-only control fixture"),
        };
        serde_json::to_vec(&json!({"jsonrpc":"2.0","id":if matches!(reply,Reply::WrongId){id+1}else{id},"result":result})).unwrap()
    }
    fn ordinary_head(body: usize) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {body}\r\nConnection: close\r\n"
        )
    }
    async fn emit(tls: &mut TlsStream<TcpStream>, request: &Json, reply: Reply) -> io::Result<()> {
        let body = json_body(request, reply);
        if matches!(reply, Reply::PartialHead) {
            tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n")
                .await?;
            return tls.shutdown().await;
        }
        if matches!(reply, Reply::MalformedHead) {
            tls.write_all(b"HTTP/1.1 200 OK\r\ninvalid header\r\n\r\n")
                .await?;
            return tls.shutdown().await;
        }
        let base = ordinary_head(body.len());
        let mut response=match reply {
            Reply::ExactHead(limit,_)=>{
                let mut prefix=format!("{base}X-Pad: ").into_bytes();
                assert!(limit>=prefix.len()+4);
                prefix.resize(limit-4,b'x');
                prefix.extend_from_slice(b"\r\n\r\n");
                prefix
            }
            Reply::DuplicateLength=>format!("{base}Content-Length: {}\r\n\r\n",body.len()).into_bytes(),
            Reply::TransferAndLength=>format!("{base}Transfer-Encoding: chunked\r\n\r\n").into_bytes(),
            Reply::NoLength=>b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n".to_vec(),
            Reply::OversizedBody=>format!("{}\r\n",ordinary_head(BODY+1)).into_bytes(),
            Reply::Redirect=>b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\nLocation: https://other.invalid/\r\n\r\n".to_vec(),
            _=>format!("{base}\r\n").into_bytes(),
        };
        if matches!(reply, Reply::Redirect | Reply::OversizedBody) {
            tls.write_all(&response).await?;
            return tls.shutdown().await;
        }
        if matches!(reply, Reply::Informational) {
            let mut info = b"HTTP/1.1 100 Continue\r\n\r\n".to_vec();
            info.append(&mut response);
            response = info;
        }
        if matches!(reply, Reply::Short) {
            response.extend_from_slice(&body[..body.len() - 1]);
        } else {
            response.extend_from_slice(&body)
        }
        if matches!(reply, Reply::Extra(false)) {
            response.extend_from_slice(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
        }
        if let Reply::ExactHead(limit, true) = reply {
            for chunk in response[..limit - 2].chunks(997) {
                tls.write_all(chunk).await?;
                tls.flush().await?;
                tokio::task::yield_now().await
            }
            tls.write_all(&response[limit - 2..]).await?;
        } else {
            tls.write_all(&response).await?;
        }
        if matches!(reply, Reply::Extra(true)) {
            tls.flush().await?;
            sleep(Duration::from_millis(10)).await;
            tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                .await?;
        }
        if matches!(reply, Reply::Abrupt) {
            return Ok(());
        } // drop without TLS close_notify
        tls.shutdown().await
    }
    async fn exchange(reply: Reply) -> Result<Zeroizing<Vec<u8>>, Refusal> {
        let fixture = Fixture::start(vec![reply], false).await;
        let mut client = fixture.client();
        let wire = client
            .begin(ReadIntent::RouterInfo(RouterField::Version))
            .unwrap();
        let result = timeout(LIMIT, fixture.transport().exchange_once(&wire))
            .await
            .expect("exchange deadline");
        if let Ok(body) = &result {
            assert!(matches!(client.complete(body), Ok(Next::Send(_))))
        }
        let seen = fixture.done().await;
        assert_eq!(seen.requests.load(Ordering::SeqCst), 1);
        result
    }

    #[tokio::test]
    async fn gate_never_delivers_overcap_bytes_and_keeps_coalesced_body_separate() {
        let handle = GateHandle::new();
        let mut raw = vec![b'x'; HEAD - 3];
        raw.extend_from_slice(b"\r\n\r\n");
        let mut reader = HeadGate::new(std::io::Cursor::new(raw), handle.clone());
        let mut offered = [0u8; 64];
        assert!(reader.read(&mut offered).await.is_err());
        assert_eq!(reader.sent, 0);
        assert_eq!(reader.filled, HEAD);
        assert_eq!(handle.error(Refusal::Protocol), Refusal::HeadLimit);

        let handle = GateHandle::new();
        let head = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n";
        let mut bytes = head.to_vec();
        bytes.extend_from_slice(b"abc");
        let mut gate = HeadGate::new(std::io::Cursor::new(bytes), handle.clone());
        let mut received = vec![0; HEAD];
        let count = gate.read(&mut received).await.unwrap();
        assert_eq!(&received[..count], head);
        assert_eq!(gate.filled, head.len() + 3);
        assert!(
            timeout(Duration::from_millis(1), gate.read(&mut received))
                .await
                .is_err()
        );
        handle.open_body(3).unwrap();
        let n = gate.read(&mut received).await.unwrap();
        assert_eq!(&received[..n], b"abc");
        assert_eq!(gate.read(&mut received).await.unwrap(), 0);
        gate.finish(3).await.unwrap();
    }

    #[tokio::test]
    async fn exact_head_bounds_complete_coalesced_and_split() {
        assert!(exchange(Reply::Valid).await.is_ok());
        for split in [false, true] {
            assert!(exchange(Reply::ExactHead(HEAD - 1, split)).await.is_ok());
            assert!(exchange(Reply::ExactHead(HEAD, split)).await.is_ok());
            assert_eq!(
                exchange(Reply::ExactHead(HEAD + 1, split)).await.err(),
                Some(Refusal::HeadLimit)
            );
        }
    }
    #[tokio::test]
    async fn rejects_interim_ambiguous_framing_redirect_extra_and_truncation() {
        for (reply, reason) in [
            (Reply::Informational, Refusal::Informational),
            (Reply::DuplicateLength, Refusal::Framing),
            (Reply::TransferAndLength, Refusal::Framing),
            (Reply::NoLength, Refusal::Framing),
            (Reply::OversizedBody, Refusal::BodyLimit),
            (Reply::Extra(false), Refusal::Successor),
            (Reply::Extra(true), Refusal::Successor),
            (Reply::Short, Refusal::BodyIncomplete),
            (Reply::Abrupt, Refusal::Close),
            (Reply::Redirect, Refusal::Status),
            (Reply::PartialHead, Refusal::HeadIncomplete),
            (Reply::MalformedHead, Refusal::Protocol),
        ] {
            assert_eq!(exchange(reply).await.err(), Some(reason));
        }
    }
    #[tokio::test]
    async fn untrusted_wrong_name_and_expired_cert_send_no_application_credentials() {
        for failure in 0..3 {
            let fixture = Fixture::start(vec![Reply::Valid], failure == 2).await;
            let endpoint = if failure == 1 {
                EndpointIntent::https_explicit_ca(
                    "127.0.0.1",
                    fixture.endpoint.address().port(),
                    "wrong.test",
                    "/rpc",
                )
                .unwrap()
            } else {
                fixture.endpoint.clone()
            };
            let ca = if failure == 0 {
                ca_server(false).0
            } else {
                fixture.ca.clone()
            };
            let transport = HttpsTransport::new(&endpoint, ca).unwrap();
            let mut client = Client::new(endpoint, Zeroizing::new(PASS.to_owned())).unwrap();
            let request = client
                .begin(ReadIntent::RouterInfo(RouterField::Version))
                .unwrap();
            assert_eq!(
                timeout(LIMIT, transport.exchange_once(&request))
                    .await
                    .unwrap()
                    .err(),
                Some(Refusal::Tls)
            );
            let seen = fixture.done().await;
            assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
            assert_eq!(seen.requests.load(Ordering::SeqCst), 0);
        }
        let ca = ca_server(false).0;
        assert!(matches!(
            HttpsTransport::new(
                &EndpointIntent::http_loopback("127.0.0.1", 7650, "/rpc").unwrap(),
                ca
            ),
            Err(Refusal::Intent)
        ));
    }
    #[tokio::test]
    async fn actual_worker_auth_and_read_over_https_strict_ids_no_reflected_secret() {
        for reply in [Reply::Valid, Reply::WrongId, Reply::Reflect] {
            let fixture = Fixture::start(vec![Reply::Valid, reply], false).await;
            let (cache, owner) = Owner::spawn(fixture.client(), fixture.transport());
            assert_eq!(
                cache.lookup(Field::Version),
                View::Status(Disposition::Pending)
            );
            let wanted = if matches!(reply, Reply::Valid) {
                View::Fresh(Value::Text("2.0-fixture".into()))
            } else {
                View::Status(Disposition::Failed)
            };
            timeout(LIMIT, async {
                loop {
                    if cache.lookup(Field::Version) == wanted {
                        break;
                    }
                    sleep(Duration::from_millis(1)).await
                }
            })
            .await
            .expect("typed result");
            assert_eq!(owner.shutdown().await, Shutdown::Joined);
            let seen = fixture.done().await;
            assert_eq!(seen.requests.load(Ordering::SeqCst), 2);
            assert_eq!(seen.connections.load(Ordering::SeqCst), 2);
        }
    }
    #[tokio::test]
    async fn shared_absolute_deadline_covers_auth_then_partial_read_or_missing_clean_eof() {
        for held in [Reply::HoldBody, Reply::HoldClose] {
            let fixture =
                Fixture::start(vec![Reply::Delay(Duration::from_millis(1250)), held], false).await;
            let (cache, owner) = Owner::spawn(fixture.client(), fixture.transport());
            let start = tokio::time::Instant::now();
            assert_eq!(
                cache.lookup(Field::Version),
                View::Status(Disposition::Pending)
            );
            timeout(LIMIT, async {
                while fixture.seen.held_bytes.load(Ordering::SeqCst) == 0 {
                    sleep(Duration::from_millis(1)).await
                }
            })
            .await
            .unwrap();
            // Neither a partial JSON body nor complete JSON before clean TLS EOF
            // may publish a fresh result.
            assert_eq!(
                cache.lookup(Field::Version),
                View::Status(Disposition::Pending)
            );
            timeout(Duration::from_millis(1250), async {
                while cache.lookup(Field::Version) != View::Status(Disposition::Unavailable) {
                    sleep(Duration::from_millis(1)).await
                }
            })
            .await
            .expect("one deadline across auth and read");
            assert!(start.elapsed() < Duration::from_millis(2600));
            assert_eq!(owner.shutdown().await, Shutdown::Joined);
            let seen = fixture.done().await;
            assert_eq!(seen.requests.load(Ordering::SeqCst), 2);
            assert_eq!(seen.closed.load(Ordering::SeqCst), 1);
            assert_eq!(seen.active.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test]
    async fn actual_owner_cancel_and_deadline_close_the_held_tls_socket() {
        for cancel in [true, false] {
            let fixture = Fixture::start(vec![Reply::Hold], false).await;
            let (cache, owner): (Cache, Owner) =
                Owner::spawn(fixture.client(), fixture.transport());
            cache.lookup(Field::Version);
            timeout(LIMIT, async {
                while fixture.seen.requests.load(Ordering::SeqCst) == 0 {
                    sleep(Duration::from_millis(1)).await
                }
            })
            .await
            .unwrap();
            if !cancel {
                timeout(LIMIT, async {
                    while cache.lookup(Field::Version) != View::Status(Disposition::Unavailable) {
                        sleep(Duration::from_millis(1)).await
                    }
                })
                .await
                .expect("real deadline")
            }
            assert_eq!(owner.shutdown().await, Shutdown::Joined);
            assert_eq!(
                cache.lookup(Field::Version),
                View::Status(Disposition::Unavailable)
            );
            let seen = fixture.done().await;
            assert_eq!(seen.closed.load(Ordering::SeqCst), 1);
            assert_eq!(seen.active.load(Ordering::SeqCst), 0);
            assert_eq!(seen.connections.load(Ordering::SeqCst), 1);
        }
    }
}

#[cfg(test)]
mod actual_listener {
    use super::*;
    use crate::{Cache, Disposition, Field, Owner, Shutdown, Value, View};
    use i2pr_daemon::{
        config::Config,
        i2pcontrol::I2pControlServiceState,
        i2pcontrol_inspection::{FloodfillMode, ROUTER_STATUS_RUNNING, ROUTER_VERSION},
    };
    use i2pr_i2pcontrol_client::Client;
    use i2pr_runtime::{CancellationToken, ChildFailurePolicy, ChildScope};
    use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair};
    use std::{
        net::{IpAddr, Ipv4Addr, SocketAddr},
        time::Duration,
    };
    use tokio::time::{sleep, timeout};

    const PASS: &str = "private-actual-listener-fixture";
    const NAME: &str = "router-test.local";
    const FIELDS: [Field; 6] = [
        Field::Version,
        Field::Uptime,
        Field::Status,
        Field::NetworkStatus,
        Field::KnownPeers,
        Field::ActivePeers,
    ];
    struct Server {
        _directory: tempfile::TempDir,
        state: Arc<I2pControlServiceState>,
        endpoint: EndpointIntent,
        ca: CertificateDer<'static>,
        scope: ChildScope,
        cancellation: CancellationToken,
    }
    impl Server {
        async fn start() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let ca_key = KeyPair::generate().unwrap();
            let mut params = CertificateParams::new(Vec::new()).unwrap();
            params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            let ca = params.self_signed(&ca_key).unwrap();
            let leaf_key = KeyPair::generate().unwrap();
            let leaf = CertificateParams::new(vec![NAME.to_owned()])
                .unwrap()
                .signed_by(&leaf_key, &ca, &ca_key)
                .unwrap();
            let cert = directory.path().join("leaf.pem");
            let key = directory.path().join("leaf-key.pem");
            std::fs::write(&cert, leaf.pem()).unwrap();
            {
                use std::io::Write;
                #[cfg(unix)]
                use std::os::unix::fs::OpenOptionsExt;
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                options.mode(0o600);
                let secret = Zeroizing::new(leaf_key.serialize_pem());
                options
                    .open(&key)
                    .unwrap()
                    .write_all(secret.as_bytes())
                    .unwrap();
            }
            let mut config=Config::parse(&format!(
                "schema_version = 1\n[router]\ndata_dir = \"state\"\n[i2pcontrol]\nenabled = true\nbind_address = \"127.0.0.1\"\nport = 0\npassword = {PASS:?}\n"))
                .unwrap().i2pcontrol;
            config.certificate = Some(cert);
            config.private_key = Some(key);
            let state = Arc::new(I2pControlServiceState::new(config).unwrap());
            let (listener, address) = state
                .bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
                .await
                .unwrap();
            let endpoint =
                EndpointIntent::https_explicit_ca("127.0.0.1", address.port(), NAME, "/").unwrap();
            let cancellation = CancellationToken::new();
            let scope = ChildScope::for_test(&cancellation, ChildFailurePolicy::FailParent);
            let server = state.clone();
            let serve_scope = scope.clone();
            let token = cancellation.clone();
            scope
                .spawn(move |_| async move {
                    server
                        .serve(listener, serve_scope, token)
                        .await
                        .expect("listener serve");
                    Ok(())
                })
                .unwrap();
            Self {
                _directory: directory,
                state,
                endpoint,
                ca: ca.der().clone(),
                scope,
                cancellation,
            }
        }
        fn worker(&self) -> (Cache, Owner) {
            Owner::spawn(
                Client::new(self.endpoint.clone(), Zeroizing::new(PASS.to_owned())).unwrap(),
                HttpsTransport::new(&self.endpoint, self.ca.clone()).unwrap(),
            )
        }
        async fn shutdown(self) {
            let _ = self
                .cancellation
                .cancel(i2pr_core::CancellationReason::ParentScope);
            let report = timeout(Duration::from_secs(5), self.scope.shutdown())
                .await
                .expect("actual listener join");
            assert!(!report.failed());
            assert_eq!(report.remaining(), 0);
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self
                .cancellation
                .cancel(i2pr_core::CancellationReason::ParentScope);
        }
    }
    fn pending(v: &View) -> bool {
        matches!(
            v,
            View::Status(Disposition::Pending)
                | View::Stale {
                    refresh: Disposition::Pending,
                    ..
                }
        )
    }
    async fn sample(cache: &Cache, fields: &[Field]) -> Vec<View> {
        for field in fields {
            cache.lookup(*field);
        }
        timeout(Duration::from_secs(2), async {
            loop {
                let values = fields
                    .iter()
                    .map(|field| cache.lookup(*field))
                    .collect::<Vec<_>>();
                if values.iter().all(|v| !pending(v)) {
                    return values;
                }
                sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("six actual fields complete")
    }
    #[tokio::test]
    async fn actual_daemon_loopback_listener_read_only_overview_and_owner_publication() {
        let server = Server::start().await;
        let initial_available = server.state.inflight_available();
        let (cache, owner) = server.worker();
        let values = sample(&cache, &FIELDS).await;
        println!("actual listener unpublished overview: {values:?}");
        assert_eq!(
            values[0],
            View::Fresh(Value::Text(ROUTER_VERSION.to_owned()))
        );
        assert!(matches!(values[1],View::Fresh(Value::Integer(i)) if i>=0));
        assert_eq!(
            values[2],
            View::Fresh(Value::Text(ROUTER_STATUS_RUNNING.to_owned()))
        );
        assert_eq!(values[3], View::Status(Disposition::Unavailable));
        // These selectors now report the exact unavailable owner state.
        assert_eq!(values[4], View::Status(Disposition::Unavailable));
        assert_eq!(values[5], View::Status(Disposition::Unavailable));
        // Synthetic owner-published view only, not a real live peer observation.
        server
            .state
            .inspection()
            .publish_netdb(
                vec!["fixture-peer-a".into(), "fixture-peer-b".into()],
                vec![],
                FloodfillMode::Disabled,
            )
            .unwrap();
        sleep(Duration::from_millis(1100)).await;
        let published = sample(&cache, &[Field::KnownPeers, Field::ActivePeers]).await;
        assert_eq!(
            published,
            vec![
                View::Fresh(Value::Integer(2)),
                View::Fresh(Value::Integer(0))
            ]
        );
        println!("actual listener published synthetic counts: {published:?}");
        assert_eq!(owner.shutdown().await, Shutdown::Joined);
        let snapshot = server.state.snapshot();
        assert_eq!(snapshot.auth_failures, 0);
        assert_eq!(snapshot.requests_processed, 12);
        assert_eq!(snapshot.connections_accepted, 12);
        println!(
            "actual listener: {} requests, {} connections, {} auth failures, permits restored",
            snapshot.requests_processed, snapshot.connections_accepted, snapshot.auth_failures
        );
        assert_eq!(server.state.inflight_available(), initial_available);
        let requests = snapshot.requests_processed;
        // Wrong explicit CA must not send even synthetic app credentials.
        let other_key = KeyPair::generate().unwrap();
        let mut other = CertificateParams::new(Vec::new()).unwrap();
        other.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let wrong = other.self_signed(&other_key).unwrap();
        let bad = HttpsTransport::new(&server.endpoint, wrong.der().clone()).unwrap();
        let mut denied =
            Client::new(server.endpoint.clone(), Zeroizing::new(PASS.to_owned())).unwrap();
        let request = denied
            .begin(i2pr_i2pcontrol_client::ReadIntent::RouterInfo(
                i2pr_i2pcontrol_client::RouterField::Version,
            ))
            .unwrap();
        assert_eq!(
            timeout(Duration::from_secs(2), bad.exchange_once(&request))
                .await
                .unwrap()
                .err(),
            Some(Refusal::Tls)
        );
        assert_eq!(server.state.snapshot().requests_processed, requests);
        server.shutdown().await;
    }
}
