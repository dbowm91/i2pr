//! Typed overview reads driven by an independently bounded transport.

use std::{future::Future, pin::Pin};

use zeroize::Zeroizing;

use crate::{
    Client, ClientError, EndpointIntent, Next, ReadIntent, ReadReply, RouterField, WireRequest,
};

const MAX_EXCHANGES: usize = 4;
const MAX_TEXT_BYTES: usize = 128;

/// Closed scalar overview selection. No method names or caller-defined keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverviewField {
    Version,
    Uptime,
    Status,
    NetworkStatus,
    KnownPeers,
    ActivePeers,
}

impl OverviewField {
    pub const ALL: [Self; 6] = [
        Self::Version,
        Self::Uptime,
        Self::Status,
        Self::NetworkStatus,
        Self::KnownPeers,
        Self::ActivePeers,
    ];

    pub const fn selector(self) -> RouterField {
        match self {
            Self::Version => RouterField::Version,
            Self::Uptime => RouterField::Uptime,
            Self::Status => RouterField::Status,
            Self::NetworkStatus => RouterField::NetworkStatus,
            Self::KnownPeers => RouterField::KnownPeers,
            Self::ActivePeers => RouterField::ActivePeers,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OverviewValue {
    Text(String),
    Integer(i64),
}

/// No raw result map or peer error detail crosses this projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OverviewResult {
    Returned(OverviewValue),
    Unknown,
    Unavailable,
    Unsupported,
    Failed,
}

/// Opaque transport failure; do not include peer response text or secrets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OverviewTransportError;

pub type OverviewExchange<'a> =
    Pin<Box<dyn Future<Output = Result<Zeroizing<Vec<u8>>, OverviewTransportError>> + Send + 'a>>;

/// Caller-owned, cancellation-safe exchange for one fixed endpoint.
///
/// The implementer must verify the endpoint's transport intent (including
/// explicit CA/name for HTTPS), enforce bounded framing before parsing and
/// bounded response bodies, and never retry or redirect a request. The caller
/// must apply one absolute deadline to the entire `Client::read_overview`
/// future, not reset it for each exchange. This crate supplies neither I/O nor
/// a clock; merely implementing this trait does not qualify a transport.
pub trait OverviewTransport: Send {
    fn exchange<'a>(
        &'a mut self,
        endpoint: &'a EndpointIntent,
        request: &'a WireRequest,
    ) -> OverviewExchange<'a>;
}

fn classify(error: ClientError) -> OverviewResult {
    match error {
        ClientError::UnsupportedMethod | ClientError::UnsupportedApi => OverviewResult::Unsupported,
        ClientError::Unavailable => OverviewResult::Unavailable,
        _ => OverviewResult::Failed,
    }
}

fn project(field: OverviewField, reply: ReadReply) -> OverviewResult {
    let mut result = reply.into_result();
    let Some(raw) = result.remove(field.selector().key()) else {
        return OverviewResult::Unknown;
    };
    let value = match field {
        OverviewField::Version | OverviewField::Status => raw
            .as_str()
            .filter(|text| {
                !text.is_empty()
                    && text.len() <= MAX_TEXT_BYTES
                    && !text.chars().any(char::is_control)
            })
            .map(|text| OverviewValue::Text(text.to_owned())),
        _ => raw.as_i64().filter(|n| *n >= 0).map(OverviewValue::Integer),
    };
    value.map_or(OverviewResult::Unknown, OverviewResult::Returned)
}

struct PendingRead<'a> {
    client: &'a mut Client,
    finished: bool,
}

impl Drop for PendingRead<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.client.abort();
        }
    }
}

impl Client {
    /// Fetch one typed overview scalar with the caller-owned transport.
    ///
    /// Authentication and at most one explicitly token-rejected read replay
    /// share the owner's absolute deadline. Cancellation or transport failure
    /// clears the pending operation and token, never starts another exchange.
    /// A missing, malformed or unsupported value cannot become a false zero.
    pub async fn read_overview<T: OverviewTransport>(
        &mut self,
        transport: &mut T,
        field: OverviewField,
    ) -> OverviewResult {
        let mut request = match self.begin(ReadIntent::RouterInfo(field.selector())) {
            Ok(request) => request,
            Err(error) => return classify(error),
        };
        let mut pending = PendingRead {
            client: self,
            finished: false,
        };
        for _ in 0..MAX_EXCHANGES {
            let body = match transport
                .exchange(pending.client.endpoint(), &request)
                .await
            {
                Ok(body) => body,
                Err(_) => return OverviewResult::Failed,
            };
            match pending.client.complete(&body) {
                Ok(Next::Send(next)) => request = next,
                Ok(Next::Returned(reply)) => {
                    pending.finished = true;
                    return project(field, reply);
                }
                Err(error) => return classify(error),
            }
        }
        OverviewResult::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Waker};

    struct Held;
    impl OverviewTransport for Held {
        fn exchange<'a>(
            &'a mut self,
            _endpoint: &'a EndpointIntent,
            _request: &'a WireRequest,
        ) -> OverviewExchange<'a> {
            Box::pin(std::future::pending())
        }
    }

    #[test]
    fn dropping_read_clears_pending_state_and_requires_new_authentication() {
        let endpoint = EndpointIntent::http_loopback("127.0.0.1", 7650, "/").unwrap();
        let mut client = Client::new(endpoint, Zeroizing::new("fixture-password".into())).unwrap();
        let auth = client
            .begin(ReadIntent::RouterInfo(RouterField::Version))
            .unwrap();
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":{},"result":{{"API":1,"Token":"fixture-token"}}}}"#,
            auth.id()
        );
        let Ok(Next::Send(wire)) = client.complete(body.as_bytes()) else {
            panic!("authentication should advance to the read");
        };
        let body = format!(
            r#"{{"jsonrpc":"2.0","id":{},"result":{{"i2p.router.version":"1"}}}}"#,
            wire.id()
        );
        assert!(matches!(
            client.complete(body.as_bytes()),
            Ok(Next::Returned(_))
        ));
        let mut held = Held;
        {
            let mut read = Box::pin(client.read_overview(&mut held, OverviewField::Uptime));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(matches!(read.as_mut().poll(&mut cx), Poll::Pending));
        }
        let next = client
            .begin(ReadIntent::RouterInfo(RouterField::Status))
            .unwrap();
        assert_eq!(next.id(), wire.id() + 2);
        let raw: serde_json::Value = serde_json::from_slice(next.bytes()).unwrap();
        assert_eq!(raw["method"], "Authenticate");
    }
}
