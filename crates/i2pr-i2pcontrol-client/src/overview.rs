//! Typed overview reads driven by an independently bounded transport.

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

/// A single-flight typed read. The caller supplies a bounded response to
/// each request, using one absolute deadline across all exchanges. It must
/// verify the endpoint's transport intent, bound HTTP framing before parsing
/// and never retry or redirect requests. Dropping an unfinished transaction
/// clears its pending operation and token.
pub struct OverviewRead<'a> {
    client: &'a mut Client,
    field: OverviewField,
    request: WireRequest,
    exchanges: usize,
    finished: bool,
}

pub enum OverviewStep<'a> {
    Send(OverviewRead<'a>),
    Returned(OverviewResult),
}

impl OverviewRead<'_> {
    pub fn endpoint(&self) -> &EndpointIntent {
        self.client.endpoint()
    }

    pub fn request(&self) -> &WireRequest {
        &self.request
    }
}

impl<'a> OverviewRead<'a> {
    /// Consume the response for the current request. Only the canonical
    /// explicitly token-rejected read may be replayed.
    pub fn complete(mut self, body: &[u8]) -> OverviewStep<'a> {
        match self.client.complete(body) {
            Ok(Next::Send(next)) if self.exchanges < MAX_EXCHANGES => {
                self.request = next;
                self.exchanges += 1;
                OverviewStep::Send(self)
            }
            Ok(Next::Returned(reply)) => {
                self.finished = true;
                OverviewStep::Returned(project(self.field, reply))
            }
            Err(error) => OverviewStep::Returned(classify(error)),
            Ok(Next::Send(_)) => OverviewStep::Returned(OverviewResult::Failed),
        }
    }
}

impl Drop for OverviewRead<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.client.abort();
        }
    }
}

impl Client {
    /// Start one typed overview transaction without owning any I/O or clock.
    pub fn read_overview(&mut self, field: OverviewField) -> OverviewStep<'_> {
        let request = match self.begin(ReadIntent::RouterInfo(field.selector())) {
            Ok(request) => request,
            Err(error) => return OverviewStep::Returned(classify(error)),
        };
        OverviewStep::Send(OverviewRead {
            client: self,
            field,
            request,
            exchanges: 1,
            finished: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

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
        let OverviewStep::Send(read) = client.read_overview(OverviewField::Uptime) else {
            panic!("read should advance to the transport");
        };
        assert_eq!(read.request().id(), wire.id() + 1);
        drop(read);
        let next = client
            .begin(ReadIntent::RouterInfo(RouterField::Status))
            .unwrap();
        assert_eq!(next.id(), wire.id() + 2);
        let raw: serde_json::Value = serde_json::from_slice(next.bytes()).unwrap();
        assert_eq!(raw["method"], "Authenticate");
    }
}
