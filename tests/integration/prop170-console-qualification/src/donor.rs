//! Source-derived compatibility fixtures, not donor interoperability evidence.

use i2pr_i2pcontrol::ClientService;
use i2pr_i2pcontrol_client::{
    Client, ClientError, Next, ReadIntent, ReadReply, RouterField, WireRequest,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dialect {
    Canonical,
    StockI2pd,
    StockJava,
    JavaPluginPreview,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Allowed,
    Unsupported,
    Unqualified,
}

fn gate(dialect: Dialect, intent: &ReadIntent) -> Gate {
    match dialect {
        Dialect::Canonical => Gate::Allowed,
        Dialect::StockJava | Dialect::JavaPluginPreview => Gate::Unqualified,
        Dialect::StockI2pd => match intent {
            ReadIntent::RouterInfo(
                RouterField::Version
                | RouterField::Uptime
                | RouterField::Status
                | RouterField::NetworkStatus
                | RouterField::KnownPeers
                | RouterField::ActivePeers,
            )
            | ReadIntent::ClientServices(_) => Gate::Allowed,
            _ => Gate::Unsupported,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PolicyError {
    Unsupported,
    Unqualified,
    ReconnectRequired,
    Failure(ClientError),
}

enum Output {
    Send(WireRequest),
    Value(ReadReply),
    Refused(PolicyError),
}
#[derive(Clone, Copy)]
enum Phase {
    Authenticate,
    Read,
}

struct Session {
    dialect: Dialect,
    client: Client,
    authenticated: bool,
    pending: Option<Phase>,
    reconnect_required: bool,
}
impl Session {
    fn new(dialect: Dialect, client: Client) -> Self {
        Self {
            dialect,
            client,
            authenticated: false,
            pending: None,
            reconnect_required: false,
        }
    }
    fn begin(&mut self, intent: ReadIntent) -> Result<WireRequest, PolicyError> {
        match gate(self.dialect, &intent) {
            Gate::Unsupported => return Err(PolicyError::Unsupported),
            Gate::Unqualified => return Err(PolicyError::Unqualified),
            Gate::Allowed => {}
        }
        if self.reconnect_required {
            return Err(PolicyError::ReconnectRequired);
        }
        let request = self.client.begin(intent).map_err(PolicyError::Failure)?;
        self.pending = Some(if self.authenticated {
            Phase::Read
        } else {
            Phase::Authenticate
        });
        Ok(request)
    }
    fn block(&mut self) -> Output {
        self.client.abort();
        self.authenticated = false;
        self.pending = None;
        self.reconnect_required = true;
        Output::Refused(PolicyError::ReconnectRequired)
    }
    fn complete(&mut self, body: &[u8]) -> Output {
        let Some(phase) = self.pending.take() else {
            return Output::Refused(PolicyError::Failure(ClientError::Idle));
        };
        match self.client.complete(body) {
            Ok(Next::Send(wire)) => match phase {
                Phase::Authenticate => {
                    self.authenticated = true;
                    self.pending = Some(Phase::Read);
                    Output::Send(wire)
                }
                Phase::Read if self.dialect == Dialect::StockI2pd => {
                    // Even a correlated alternate token-rejection response is
                    // not established for stock i2pd. Drop the generated
                    // canonical retry before it can reach transport.
                    drop(wire);
                    self.block()
                }
                Phase::Read => {
                    self.authenticated = false;
                    self.pending = Some(Phase::Authenticate);
                    Output::Send(wire)
                }
            },
            Ok(Next::Returned(value)) => Output::Value(value),
            Err(e) => {
                self.authenticated = false;
                if self.dialect == Dialect::StockI2pd && e == ClientError::Malformed {
                    // Null IDs cannot be bound to an in-flight request. No
                    // success/error decoder relaxation; require explicit new owner.
                    self.block()
                } else {
                    Output::Refused(PolicyError::Failure(e))
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Projection {
    Missing,
    Null,
    Empty,
    Number(u64),
    Text(String),
    PresentUnqualified,
    WrongType,
}
fn overview(field: RouterField, reply: ReadReply) -> Projection {
    let mut values = reply.into_result();
    let Some(value) = values.remove(field.key()) else {
        return Projection::Missing;
    };
    if value.is_null() {
        return Projection::Null;
    }
    match field {
        RouterField::Version | RouterField::Status => match value.as_str() {
            Some("") => Projection::Empty,
            Some(s) if s.len() <= 128 && !s.chars().any(char::is_control) => {
                Projection::Text(s.to_owned())
            }
            _ => Projection::WrongType,
        },
        RouterField::Uptime
        | RouterField::NetworkStatus
        | RouterField::KnownPeers
        | RouterField::ActivePeers => value
            .as_u64()
            .map_or(Projection::WrongType, Projection::Number),
        _ => Projection::PresentUnqualified,
    }
}
// Stock donor service entries are not interpreted as canonical full
// tunnel-inventory objects; presence/empty/null only until shape qualifies.
fn service_presence(service: ClientService, reply: ReadReply) -> Projection {
    let mut values = reply.into_result();
    let Some(value) = values.remove(service.name()) else {
        return Projection::Missing;
    };
    match value {
        serde_json::Value::Null => Projection::Null,
        serde_json::Value::Array(list) if list.is_empty() => Projection::Empty,
        serde_json::Value::Object(map) if map.is_empty() => Projection::Empty,
        _ => Projection::PresentUnqualified,
    }
}

mod tests {
    use super::*;
    use i2pr_i2pcontrol_client::{EndpointIntent, TunnelName};
    use serde_json::{Value as Json, json};
    use zeroize::Zeroizing;
    fn session(dialect: Dialect) -> Session {
        Session::new(
            dialect,
            Client::new(
                EndpointIntent::http_loopback("127.0.0.1", 7650, "/").unwrap(),
                Zeroizing::new("fixture-pass".into()),
            )
            .unwrap(),
        )
    }
    fn reply(w: &WireRequest, result: Json) -> Vec<u8> {
        serde_json::to_vec(&json!({"jsonrpc":"2.0","id":w.id(),"result":result})).unwrap()
    }
    fn error(id: Json, code: i64) -> Vec<u8> {
        serde_json::to_vec(
            &json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":"fixture"}}),
        )
        .unwrap()
    }
    fn send(output: Output) -> WireRequest {
        match output {
            Output::Send(w) => w,
            _ => panic!("send expected"),
        }
    }
    fn value(output: Output) -> ReadReply {
        match output {
            Output::Value(v) => v,
            _ => panic!("value expected"),
        }
    }
    fn read(s: &mut Session, intent: ReadIntent) -> WireRequest {
        let auth = s.begin(intent).unwrap();
        let bytes = reply(&auth, json!({"API":1,"Token":"fixture-token"}));
        let read = send(s.complete(&bytes));
        assert!(read.id() > auth.id());
        read
    }
    const OVERVIEW: [RouterField; 6] = [
        RouterField::Version,
        RouterField::Uptime,
        RouterField::Status,
        RouterField::NetworkStatus,
        RouterField::KnownPeers,
        RouterField::ActivePeers,
    ];
    const SERVICES: [ClientService; 6] = [
        ClientService::I2pTunnel,
        ClientService::HttpProxy,
        ClientService::Socks,
        ClientService::Sam,
        ClientService::Bob,
        ClientService::I2cp,
    ];

    #[test]
    fn explicit_dialect_allowlist_no_full_inventory_or_mutation_in_stock_i2pd() {
        for field in OVERVIEW {
            assert_eq!(
                gate(Dialect::StockI2pd, &ReadIntent::RouterInfo(field)),
                Gate::Allowed
            );
        }
        for service in SERVICES {
            assert_eq!(
                gate(Dialect::StockI2pd, &ReadIntent::ClientServices(service)),
                Gate::Allowed
            );
        }
        for field in [
            RouterField::TunnelInventory,
            RouterField::PrivateBook,
            RouterField::LocalBook,
            RouterField::RouterBook,
            RouterField::PublishedBook,
        ] {
            let intent = ReadIntent::RouterInfo(field);
            assert_eq!(gate(Dialect::StockI2pd, &intent), Gate::Unsupported);
            assert_eq!(gate(Dialect::Canonical, &intent), Gate::Allowed);
            let mut s = session(Dialect::StockI2pd);
            assert!(matches!(s.begin(intent), Err(PolicyError::Unsupported)));
        }
        let get = ReadIntent::TunnelGet(TunnelName::parse("fixture").unwrap());
        assert_eq!(gate(Dialect::StockI2pd, &get), Gate::Unsupported);
        for dialect in [Dialect::StockJava, Dialect::JavaPluginPreview] {
            assert_eq!(
                gate(dialect, &ReadIntent::RouterInfo(RouterField::Version)),
                Gate::Unqualified
            );
        }
    }
    #[test]
    fn admitted_stock_overview_and_service_intents_emit_only_exact_read_selectors() {
        for field in OVERVIEW {
            let mut s = session(Dialect::StockI2pd);
            let r = read(&mut s, ReadIntent::RouterInfo(field));
            let decoded: Json = serde_json::from_slice(r.bytes()).unwrap();
            assert_eq!(decoded["method"], "RouterInfo");
            let params = decoded["params"].as_object().unwrap();
            assert_eq!(params.len(), 2);
            assert_eq!(params.get(field.key()), Some(&Json::Null));
            assert!(!params.contains_key("i2p.router.logs.clear"));
            let result = if matches!(field, RouterField::Version | RouterField::Status) {
                json!({field.key():"fixture"})
            } else {
                json!({field.key():0})
            };
            let output = overview(field, value(s.complete(&reply(&r, result))));
            assert!(matches!(
                output,
                Projection::Text(_) | Projection::Number(0)
            ));
        }
        for service in SERVICES {
            let mut s = session(Dialect::StockI2pd);
            let r = read(&mut s, ReadIntent::ClientServices(service));
            let decoded: Json = serde_json::from_slice(r.bytes()).unwrap();
            assert_eq!(decoded["method"], "ClientServicesInfo");
            let params = decoded["params"].as_object().unwrap();
            assert_eq!(params.len(), 2);
            assert_eq!(params.get(service.name()), Some(&Json::Null));
            assert_eq!(
                service_presence(
                    service,
                    value(s.complete(&reply(&r, json!({service.name():{}}))))
                ),
                Projection::Empty
            );
        }
        let mut s = session(Dialect::StockI2pd);
        assert!(matches!(
            s.begin(ReadIntent::TunnelGet(TunnelName::parse("fixture").unwrap())),
            Err(PolicyError::Unsupported)
        ));
        for dialect in [Dialect::StockJava, Dialect::JavaPluginPreview] {
            assert!(matches!(
                session(dialect).begin(ReadIntent::RouterInfo(RouterField::Version)),
                Err(PolicyError::Unqualified)
            ));
        }
    }

    #[test]
    fn matching_success_zero_missing_null_and_empty_not_flattened() {
        let f = RouterField::KnownPeers;
        for (result, expected) in [
            (json!({}), Projection::Missing),
            (json!({f.key():null}), Projection::Null),
            (json!({f.key():0}), Projection::Number(0)),
            (json!({f.key():-1}), Projection::WrongType),
        ] {
            let mut s = session(Dialect::StockI2pd);
            let r = read(&mut s, ReadIntent::RouterInfo(f));
            assert_eq!(overview(f, value(s.complete(&reply(&r, result)))), expected);
        }
        let service = ClientService::I2pTunnel;
        for (result, expected) in [
            (json!({}), Projection::Missing),
            (json!({service.name():null}), Projection::Null),
            (json!({service.name():{}}), Projection::Empty),
            (json!({service.name():[]}), Projection::Empty),
            (
                json!({service.name():{"summary":true}}),
                Projection::PresentUnqualified,
            ),
        ] {
            let mut s = session(Dialect::StockI2pd);
            let r = read(&mut s, ReadIntent::ClientServices(service));
            assert_eq!(
                service_presence(service, value(s.complete(&reply(&r, result)))),
                expected
            );
        }
    }
    #[test]
    fn null_id_stock_errors_do_not_replay_or_infer_capability() {
        for code in [-32602, -32601] {
            let mut s = session(Dialect::StockI2pd);
            let r = read(&mut s, ReadIntent::RouterInfo(RouterField::Version));
            assert!(matches!(
                s.complete(&error(Json::Null, code)),
                Output::Refused(PolicyError::ReconnectRequired)
            ));
            assert!(matches!(
                s.begin(ReadIntent::RouterInfo(RouterField::Uptime)),
                Err(PolicyError::ReconnectRequired)
            ));
            assert!(r.id() > 0);
        }
        let mut s = session(Dialect::StockI2pd);
        let r = read(&mut s, ReadIntent::RouterInfo(RouterField::Version));
        assert!(matches!(
            s.complete(&error(json!(r.id()), -32602)),
            Output::Refused(PolicyError::Failure(ClientError::InvalidParams))
        ));
        // Correlated generic invalid params not token rejection, no Send.
    }
    #[test]
    fn success_correlation_strict_for_all_dialects_and_no_stock_token_replay() {
        for dialect in [Dialect::Canonical, Dialect::StockI2pd] {
            for bad_id in [Json::Null, json!(999)] {
                let mut s = session(dialect);
                let _ = read(&mut s, ReadIntent::RouterInfo(RouterField::Version));
                let body = serde_json::to_vec(
                    &json!({"jsonrpc":"2.0","id":bad_id,"result":{"i2p.router.version":"fixture"}}),
                )
                .unwrap();
                let output = s.complete(&body);
                if dialect == Dialect::Canonical {
                    assert!(matches!(
                        output,
                        Output::Refused(PolicyError::Failure(ClientError::Malformed))
                    ))
                } else {
                    assert!(matches!(
                        output,
                        Output::Refused(PolicyError::ReconnectRequired)
                    ))
                }
            }
        }
        let mut stock = session(Dialect::StockI2pd);
        let r = read(&mut stock, ReadIntent::RouterInfo(RouterField::Version));
        assert!(matches!(
            stock.complete(&error(json!(r.id()), -32003)),
            Output::Refused(PolicyError::ReconnectRequired)
        ));
        let mut canonical = session(Dialect::Canonical);
        let r = read(&mut canonical, ReadIntent::RouterInfo(RouterField::Version));
        let next = send(canonical.complete(&error(json!(r.id()), -32003)));
        let replay =
            send(canonical.complete(&reply(&next, json!({"API":1,"Token":"fixture-token"}))));
        assert!(replay.id() > r.id());
    }
}
