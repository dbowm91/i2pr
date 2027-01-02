use std::{collections::BTreeMap, fmt};

use i2pr_i2pcontrol::{
    ClientService, MAX_HTTP_BODY_BYTES, MAX_LIST_ITEMS, MAX_MAP_ENTRIES, MAX_MAP_KEY_LEN,
    MAX_PASSWORD_LEN, MAX_PRESENTED_TOKEN_LEN, MAX_STRING_LEN, MAX_TUNNEL_NAME_LEN, Method,
};
use serde::{
    Deserialize, Serialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Number, Value};
use zeroize::Zeroizing;

use crate::EndpointIntent;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ClientError {
    #[error("invalid endpoint intent")]
    InvalidEndpoint,
    #[error("invalid password intent")]
    InvalidPasswordIntent,
    #[error("invalid tunnel name")]
    InvalidTunnelName,
    #[error("operation already pending")]
    Busy,
    #[error("no pending operation")]
    Idle,
    #[error("request ID exhausted")]
    IdExhausted,
    #[error("wire body exceeds bound")]
    BodyLimit,
    #[error("malformed response")]
    Malformed,
    #[error("invalid authentication result")]
    Authentication,
    #[error("password rejected")]
    PasswordRejected,
    #[error("token rejected")]
    TokenRejected,
    #[error("unsupported API")]
    UnsupportedApi,
    #[error("unsupported method")]
    UnsupportedMethod,
    #[error("invalid or unsupported parameters")]
    InvalidParams,
    #[error("source unavailable")]
    Unavailable,
    #[error("remote failure")]
    RemoteFailure,
    #[error("secret reflection")]
    SecretReflection,
}

/// Closed read-only canonical RouterInfo selector subset for the frontend.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RouterField {
    Version,
    Uptime,
    Status,
    NetworkStatus,
    KnownPeers,
    ActivePeers,
    KnownPeerHashes,
    ActivePeerHashes,
    ActivePeerStats,
    TunnelInventory,
    PrivateBook,
    LocalBook,
    RouterBook,
    PublishedBook,
}
impl RouterField {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Version => "i2p.router.version",
            Self::Uptime => "i2p.router.uptime",
            Self::Status => "i2p.router.status",
            Self::NetworkStatus => "i2p.router.net.status",
            Self::KnownPeers => "i2p.router.netdb.knownpeers",
            Self::ActivePeers => "i2p.router.netdb.activepeers",
            Self::KnownPeerHashes => "i2p.router.netdb.peers.list",
            Self::ActivePeerHashes => "i2p.router.netdb.activepeers.list",
            Self::ActivePeerStats => "i2p.router.netdb.activepeers.stats",
            Self::TunnelInventory => "i2p.router.net.tunnels.i2ptunnel",
            Self::PrivateBook => "i2p.router.addressbook.private.list",
            Self::LocalBook => "i2p.router.addressbook.local.list",
            Self::RouterBook => "i2p.router.addressbook.router.list",
            Self::PublishedBook => "i2p.router.addressbook.published.list",
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct TunnelName(String);
impl TunnelName {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parse(name: &str) -> Result<Self, ClientError> {
        if name.is_empty()
            || name.len() > MAX_TUNNEL_NAME_LEN
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return Err(ClientError::InvalidTunnelName);
        }
        Ok(Self(name.to_owned()))
    }
}

#[derive(Clone)]
pub enum ReadIntent {
    RouterInfo(RouterField),
    ClientServices(ClientService),
    TunnelGet(TunnelName),
}

impl ReadIntent {
    fn selector(&self) -> Option<&'static str> {
        match self {
            Self::RouterInfo(field) => Some(field.key()),
            Self::ClientServices(service) => Some(service.name()),
            Self::TunnelGet(_) => None,
        }
    }
    fn method(&self) -> Method {
        match self {
            Self::RouterInfo(_) => Method::RouterInfo,
            Self::ClientServices(_) => Method::ClientServicesInfo,
            Self::TunnelGet(_) => Method::TunnelManager,
        }
    }
}

/// Secret-bearing request; no Debug, Clone or unrestricted serialization.
pub struct WireRequest {
    id: u64,
    bytes: Zeroizing<Vec<u8>>,
}
impl WireRequest {
    pub fn id(&self) -> u64 {
        self.id
    }
    /// The future transport is the only intended reader. Never log this slice.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Raw bounded wire result for a future projection layer, not a UI view.
/// No Debug/Clone: the peer may return private router information.
pub struct ReadReply(Map<String, Value>);
impl ReadReply {
    /// Move the result into the future allowlisted projection.
    pub fn into_result(self) -> Map<String, Value> {
        self.0
    }
}
pub enum Next {
    Send(WireRequest),
    Returned(ReadReply),
}

enum Phase {
    Authenticate,
    Read,
}
struct Pending {
    read: ReadIntent,
    phase: Phase,
    retried: bool,
    id: u64,
}

/// Single-flight state machine tied permanently to one endpoint. The caller
/// owns transport and one absolute deadline. No network action is taken here.
pub struct Client {
    endpoint: EndpointIntent,
    password: Zeroizing<String>,
    token: Option<Zeroizing<String>>,
    next_id: u64,
    pending: Option<Pending>,
}

#[derive(Serialize)]
struct Request<T> {
    jsonrpc: &'static str,
    id: u64,
    method: &'static str,
    params: T,
}
#[derive(Serialize)]
struct Auth<'a> {
    #[serde(rename = "API")]
    api: u8,
    #[serde(rename = "Password")]
    password: &'a str,
}
impl Client {
    pub fn new(endpoint: EndpointIntent, password: Zeroizing<String>) -> Result<Self, ClientError> {
        if password.is_empty() || password.len() > MAX_PASSWORD_LEN {
            return Err(ClientError::InvalidPasswordIntent);
        }
        Ok(Self {
            endpoint,
            password,
            token: None,
            next_id: 0,
            pending: None,
        })
    }
    pub fn endpoint(&self) -> &EndpointIntent {
        &self.endpoint
    }

    pub fn begin(&mut self, read: ReadIntent) -> Result<WireRequest, ClientError> {
        if self.pending.is_some() {
            return Err(ClientError::Busy);
        }
        self.emit(read, false)
    }

    fn emit(&mut self, read: ReadIntent, retried: bool) -> Result<WireRequest, ClientError> {
        let id = self
            .next_id
            .checked_add(1)
            .filter(|n| *n <= i64::MAX as u64)
            .ok_or(ClientError::IdExhausted)?;
        let (phase, bytes) = if let Some(token) = &self.token {
            let mut params: BTreeMap<&str, Option<&str>> = BTreeMap::new();
            params.insert("Token", Some(token.as_str()));
            match &read {
                ReadIntent::TunnelGet(name) => {
                    params.insert("Name", Some(name.0.as_str()));
                    params.insert("Action", Some("get"));
                }
                _ => {
                    params.insert(read.selector().ok_or(ClientError::Malformed)?, None);
                }
            }
            (
                Phase::Read,
                serde_json::to_vec(&Request {
                    jsonrpc: "2.0",
                    id,
                    method: read.method().name(),
                    params,
                }),
            )
        } else {
            (
                Phase::Authenticate,
                serde_json::to_vec(&Request {
                    jsonrpc: "2.0",
                    id,
                    method: Method::Authenticate.name(),
                    params: Auth {
                        api: 1,
                        password: self.password.as_str(),
                    },
                }),
            )
        };
        let bytes = Zeroizing::new(bytes.map_err(|_| ClientError::Malformed)?);
        if bytes.len() > MAX_HTTP_BODY_BYTES {
            return Err(ClientError::BodyLimit);
        }
        self.next_id = id;
        self.pending = Some(Pending {
            read,
            phase,
            retried,
            id,
        });
        Ok(WireRequest { id, bytes })
    }

    /// A caller-observed transport failure/deadline cancels this operation.
    /// No requests are emitted, and no automatic transport replay is possible.
    pub fn abort(&mut self) {
        self.pending = None;
        self.token = None;
    }

    /// Consume exactly one response for the in-flight ID. Only explicit token
    /// rejection may cause one reauthentication and read-only replay.
    pub fn complete(&mut self, body: &[u8]) -> Result<Next, ClientError> {
        let pending = self.pending.take().ok_or(ClientError::Idle)?;
        let result = self.complete_pending(pending, body);
        if result.is_err() {
            self.abort();
        }
        result
    }

    fn complete_pending(&mut self, pending: Pending, body: &[u8]) -> Result<Next, ClientError> {
        let unavailable = match (&pending.phase, &pending.read) {
            (Phase::Read, ReadIntent::RouterInfo(field)) => {
                crate::books::owner_gap(*field).or_else(|| crate::peers::owner_gap(*field))
            }
            _ => None,
        };
        let result = decode(body, pending.id, unavailable);
        match pending.phase {
            Phase::Authenticate => {
                let mut result = result?;
                if result.len() != 2 || result.get("API").and_then(Value::as_u64) != Some(1) {
                    return Err(ClientError::Authentication);
                }
                let Some(Value::String(token)) = result.remove("Token") else {
                    return Err(ClientError::Authentication);
                };
                let token = Zeroizing::new(token);
                if token.is_empty()
                    || token.len() > MAX_PRESENTED_TOKEN_LEN
                    || token.contains(self.password.as_str())
                {
                    return Err(ClientError::Authentication);
                }
                self.token = Some(token);
                Ok(Next::Send(self.emit(pending.read, pending.retried)?))
            }
            Phase::Read => {
                if matches!(result, Err(ClientError::TokenRejected)) && !pending.retried {
                    self.token = None;
                    return Ok(Next::Send(self.emit(pending.read, true)?));
                }
                let result = result?;
                if let Some(key) = pending.read.selector()
                    && result.keys().any(|k| k != key)
                {
                    return Err(ClientError::Malformed);
                }
                let token = self.token.as_ref().ok_or(ClientError::Authentication)?;
                if reflects_map(&result, self.password.as_str())
                    || reflects_map(&result, token.as_str())
                {
                    return Err(ClientError::SecretReflection);
                }
                Ok(Next::Returned(ReadReply(result)))
            }
        }
    }
}

fn reflects_map(map: &Map<String, Value>, secret: &str) -> bool {
    map.iter()
        .any(|(key, value)| key.contains(secret) || reflects(value, secret))
}
fn reflects(value: &Value, secret: &str) -> bool {
    match value {
        Value::String(s) => s.contains(secret),
        Value::Array(a) => a.iter().any(|v| reflects(v, secret)),
        Value::Object(m) => reflects_map(m, secret),
        _ => false,
    }
}

fn decode(
    body: &[u8],
    id: u64,
    unavailable: Option<&str>,
) -> Result<Map<String, Value>, ClientError> {
    if body.len() > MAX_HTTP_BODY_BYTES {
        return Err(ClientError::BodyLimit);
    }
    let mut decoder = serde_json::Deserializer::from_slice(body);
    let Unique(Value::Object(mut envelope)) =
        Unique::deserialize(&mut decoder).map_err(|_| ClientError::Malformed)?
    else {
        return Err(ClientError::Malformed);
    };
    decoder.end().map_err(|_| ClientError::Malformed)?;
    if envelope.len() != 3
        || envelope
            .remove("jsonrpc")
            .and_then(|v| v.as_str().map(str::to_owned))
            .as_deref()
            != Some("2.0")
        || envelope.remove("id").and_then(|v| v.as_u64()) != Some(id)
    {
        return Err(ClientError::Malformed);
    }
    if let Some(Value::Object(result)) = envelope.remove("result") {
        return Ok(result);
    }
    let Some(Value::Object(error)) = envelope.remove("error") else {
        return Err(ClientError::Malformed);
    };
    let Some(code) = error.get("code").and_then(Value::as_i64) else {
        return Err(ClientError::Malformed);
    };
    let Some(message) = error.get("message").and_then(Value::as_str) else {
        return Err(ClientError::Malformed);
    };
    if error
        .keys()
        .any(|k| !matches!(k.as_str(), "code" | "message" | "data"))
    {
        return Err(ClientError::Malformed);
    }
    Err(match code {
        -32001 => ClientError::PasswordRejected,
        -32003 | -32004 => ClientError::TokenRejected,
        -32006 => ClientError::UnsupportedApi,
        -32601 => ClientError::UnsupportedMethod,
        -32602 => ClientError::InvalidParams,
        -32603
            if message == "RouterInfo selector source is unavailable"
                || unavailable == Some(message) =>
        {
            ClientError::Unavailable
        }
        _ => ClientError::RemoteFailure,
    })
}

/// Bounded JSON visitor rejects duplicate keys at every depth. Serde's
/// recursion limit remains enabled; the body cap precedes parsing.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(UniqueVisitor)
    }
}
struct UniqueVisitor;
impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Unique;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("bounded JSON without duplicate keys")
    }
    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Unique, E> {
        Ok(Unique(Value::Bool(value)))
    }
    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Unique, E> {
        Ok(Unique(Value::Number(value.into())))
    }
    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Unique, E> {
        Ok(Unique(Value::Number(value.into())))
    }
    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Unique, E> {
        Number::from_f64(value)
            .map(|n| Unique(Value::Number(n)))
            .ok_or_else(|| E::custom("nonfinite JSON number"))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
    fn visit_str<E: de::Error>(self, value: &str) -> Result<Unique, E> {
        if value.len() > MAX_STRING_LEN {
            return Err(E::custom("string bound"));
        }
        Ok(Unique(Value::String(value.to_owned())))
    }
    fn visit_string<E: de::Error>(self, value: String) -> Result<Unique, E> {
        if value.len() > MAX_STRING_LEN {
            return Err(E::custom("string bound"));
        }
        Ok(Unique(Value::String(value)))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Unique, A::Error> {
        let mut out = Vec::new();
        while let Some(Unique(value)) = seq.next_element()? {
            if out.len() == MAX_LIST_ITEMS {
                return Err(de::Error::custom("list bound"));
            }
            out.push(value);
        }
        Ok(Unique(Value::Array(out)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Unique, A::Error> {
        let mut out = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if key.len() > MAX_MAP_KEY_LEN || out.len() == MAX_MAP_ENTRIES || out.contains_key(&key)
            {
                return Err(de::Error::custom("map bound or duplicate"));
            }
            let Unique(value) = map.next_value()?;
            out.insert(key, value);
        }
        Ok(Unique(Value::Object(out)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PASSWORD: &str = "synthetic-password";
    const TOKEN: &str = "synthetic-opaque-token";
    fn client() -> Client {
        Client::new(
            EndpointIntent::https_explicit_ca("127.0.0.1", 7650, "localhost", "/").unwrap(),
            Zeroizing::new(PASSWORD.to_owned()),
        )
        .unwrap()
    }
    fn read() -> ReadIntent {
        ReadIntent::RouterInfo(RouterField::Version)
    }
    fn wire(request: &WireRequest) -> Value {
        serde_json::from_slice(request.bytes()).unwrap()
    }
    fn next(step: Next) -> WireRequest {
        match step {
            Next::Send(request) => request,
            Next::Returned(_) => panic!("expected request"),
        }
    }
    fn reply(id: u64, result: Value) -> Vec<u8> {
        serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"result":result})).unwrap()
    }
    fn error(id: u64, code: i32, message: &str) -> Vec<u8> {
        serde_json::to_vec(
            &json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}),
        )
        .unwrap()
    }
    fn authenticate(client: &mut Client) -> WireRequest {
        let auth = client.begin(read()).unwrap();
        assert_eq!(
            wire(&auth),
            json!({"jsonrpc":"2.0","id":auth.id(),"method":"Authenticate","params":{"API":1,"Password":PASSWORD}})
        );
        let request = next(
            client
                .complete(&reply(auth.id(), json!({"API":1,"Token":TOKEN})))
                .unwrap(),
        );
        assert_eq!(
            wire(&request),
            json!({"jsonrpc":"2.0","id":request.id(),"method":"RouterInfo","params":{"Token":TOKEN,"i2p.router.version":null}})
        );
        request
    }

    #[test]
    fn canonical_read_subset_and_no_mutation() {
        for field in [
            RouterField::Version,
            RouterField::Uptime,
            RouterField::Status,
            RouterField::NetworkStatus,
            RouterField::KnownPeers,
            RouterField::ActivePeers,
            RouterField::KnownPeerHashes,
            RouterField::ActivePeerHashes,
            RouterField::ActivePeerStats,
            RouterField::TunnelInventory,
            RouterField::PrivateBook,
            RouterField::LocalBook,
            RouterField::RouterBook,
            RouterField::PublishedBook,
        ] {
            assert!(
                i2pr_i2pcontrol::router_info_field(field.key()).is_some(),
                "unknown canonical field {}",
                field.key()
            );
        }
        let mut client = client();
        let request = authenticate(&mut client);
        let Next::Returned(value) = client
            .complete(&reply(request.id(), json!({"i2p.router.version":"2.13.0"})))
            .unwrap()
        else {
            panic!("expected returned read");
        };
        assert_eq!(value.into_result()["i2p.router.version"], "2.13.0");
        let tunnel = client
            .begin(ReadIntent::TunnelGet(
                TunnelName::parse("local-name").unwrap(),
            ))
            .unwrap();
        assert_eq!(wire(&tunnel)["method"], "TunnelManager");
        assert_eq!(
            wire(&tunnel)["params"],
            json!({"Name":"local-name","Action":"get","Token":TOKEN})
        );
        client.abort();
        assert!(TunnelName::parse("../hidden").is_err());
        assert!(TunnelName::parse("bad name").is_err());
        let request = client
            .begin(ReadIntent::ClientServices(ClientService::Sam))
            .unwrap();
        let request = next(
            client
                .complete(&reply(request.id(), json!({"API":1,"Token":TOKEN})))
                .unwrap(),
        );
        assert_eq!(wire(&request)["params"], json!({"SAM":null,"Token":TOKEN}));
    }

    #[test]
    fn single_reauth_only_for_explicit_token_error() {
        for code in [-32003, -32004] {
            let mut c = client();
            let r = authenticate(&mut c);
            assert!(matches!(c.begin(read()), Err(ClientError::Busy)));
            let auth = next(
                c.complete(&error(r.id(), code, "ignored synthetic peer message"))
                    .unwrap(),
            );
            assert_eq!(wire(&auth)["method"], "Authenticate");
            let replay = next(
                c.complete(&reply(
                    auth.id(),
                    json!({"API":1,"Token":"new-synthetic-token"}),
                ))
                .unwrap(),
            );
            assert_eq!(wire(&replay)["method"], "RouterInfo");
            assert_eq!(wire(&replay)["params"]["Token"], "new-synthetic-token");
            assert!(r.id() < auth.id() && auth.id() < replay.id());
            assert!(matches!(
                c.complete(&error(replay.id(), code, "bad")),
                Err(ClientError::TokenRejected)
            ));
            assert!(matches!(c.complete(b"{}"), Err(ClientError::Idle)));
        }
        for code in [-32001, -32002, -32006, -32601, -32602, -32603] {
            let mut c = client();
            let r = authenticate(&mut c);
            assert!(c.complete(&error(r.id(), code, "bad")).is_err());
            assert!(matches!(c.complete(b"{}"), Err(ClientError::Idle)));
        }
    }

    #[test]
    fn rejects_wrong_ids_duplicates_and_secret_echo() {
        let malformed = [
            r#"{"jsonrpc":"2.0","id":2.0,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":"2","result":{}}"#,
            r#"{"jsonrpc":"2.0","id":3,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"id":2,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{"i2p.router.version":{"x":1,"x":1}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{},"error":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{}} {}"#,
            r#"[{"jsonrpc":"2.0","id":2,"result":{}}]"#,
        ];
        for body in malformed {
            let mut c = client();
            authenticate(&mut c);
            assert!(matches!(
                c.complete(body.as_bytes()),
                Err(ClientError::Malformed)
            ));
        }
        let mut c = client();
        let r = authenticate(&mut c);
        assert!(matches!(
            c.complete(&reply(
                r.id(),
                json!({"i2p.router.version":format!("echo {PASSWORD}")})
            )),
            Err(ClientError::SecretReflection)
        ));
        let r = authenticate(&mut c);
        assert!(matches!(
            c.complete(&reply(r.id(), json!({"unrequested":"value"}))),
            Err(ClientError::Malformed)
        ));
    }

    #[test]
    fn abort_is_not_a_replay_and_rejects_old_id() {
        let mut c = client();
        let old = authenticate(&mut c);
        c.abort();
        assert!(matches!(c.complete(b"{}"), Err(ClientError::Idle)));
        let new = c.begin(read()).unwrap();
        assert!(new.id() > old.id());
        assert_eq!(wire(&new)["method"], "Authenticate");
        assert!(matches!(
            c.complete(&reply(old.id(), json!({"API":1,"Token":TOKEN}))),
            Err(ClientError::Malformed)
        ));
        assert!(matches!(c.complete(b"{}"), Err(ClientError::Idle)));
    }

    #[test]
    fn bounded_decode_and_auth_shape() {
        let mut c = client();
        let r = c.begin(read()).unwrap();
        assert!(matches!(
            c.complete(&reply(r.id(), json!({"API":1.0,"Token":TOKEN}))),
            Err(ClientError::Authentication)
        ));
        let r = c.begin(read()).unwrap();
        assert!(matches!(
            c.complete(&reply(
                r.id(),
                json!({"API":1,"Token":"x".repeat(MAX_PRESENTED_TOKEN_LEN+1)})
            )),
            Err(ClientError::Authentication)
        ));
        let r = authenticate(&mut c);
        assert!(matches!(
            c.complete(&reply(
                r.id(),
                json!({"i2p.router.version":"x".repeat(MAX_STRING_LEN+1)})
            )),
            Err(ClientError::Malformed)
        ));
        authenticate(&mut c);
        assert!(matches!(
            c.complete(&vec![0; MAX_HTTP_BODY_BYTES + 1]),
            Err(ClientError::BodyLimit)
        ));
    }

    #[test]
    fn unavailable_is_not_inferred_from_unrecognized_peer_message() {
        let mut c = client();
        let r = authenticate(&mut c);
        assert!(matches!(
            c.complete(&error(
                r.id(),
                -32603,
                "RouterInfo selector source is unavailable"
            )),
            Err(ClientError::Unavailable)
        ));
        let r = authenticate(&mut c);
        assert!(matches!(
            c.complete(&error(r.id(), -32603, "something unavailable")),
            Err(ClientError::RemoteFailure)
        ));
        let exact = crate::books::owner_gap(RouterField::LocalBook).unwrap();
        let body = error(1, -32603, exact);
        assert!(matches!(
            decode(&body, 1, Some(exact)),
            Err(ClientError::Unavailable)
        ));
        assert!(matches!(
            decode(&body, 1, crate::books::owner_gap(RouterField::PrivateBook)),
            Err(ClientError::RemoteFailure)
        ));
        assert!(matches!(
            decode(&body, 1, None),
            Err(ClientError::RemoteFailure)
        ));
    }
}
