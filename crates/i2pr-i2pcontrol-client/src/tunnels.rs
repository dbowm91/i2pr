//! Read-only tunnel projections; raw configuration and identities are omitted.
use std::collections::BTreeSet;

use i2pr_i2pcontrol::{MAX_LIST_ITEMS, TunnelStatus, TunnelType};
use serde_json::Value;

use crate::{
    Client, ReadIntent, ReadReply, RouterField, TunnelName,
    read::{ReadResult, ReadStep, TypedRead},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TunnelSide {
    Client,
    Server,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TunnelSummary {
    pub name: String,
    pub side: TunnelSide,
    pub kind: String,
    pub enabled: bool,
    pub running: bool,
}

pub type TunnelInventoryResult = ReadResult<Vec<TunnelSummary>>;
pub type TunnelInventoryRead<'a> = TypedRead<'a, Vec<TunnelSummary>, ()>;
pub type TunnelInventoryStep<'a> = ReadStep<'a, Vec<TunnelSummary>, ()>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TunnelDetail {
    pub name: String,
    pub kind: String,
    /// Status as reported by the peer, not independently observed liveness.
    pub reported_status: TunnelStatus,
}

pub type TunnelDetailResult = ReadResult<TunnelDetail>;
pub type TunnelDetailRead<'a> = TypedRead<'a, TunnelDetail, TunnelName>;
pub type TunnelDetailStep<'a> = ReadStep<'a, TunnelDetail, TunnelName>;

fn kind(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let recognized = TunnelType::parse(text).is_ok()
        || matches!(
            text,
            "generic-client"
                | "generic-server"
                | "http-client"
                | "socks5-client"
                | "irc-client"
                | "irc-server"
                | "connect-client"
                | "socks-irc"
                | "http-server"
                | "http-bidir-server"
                | "streamr-client"
                | "streamr-server"
        );
    recognized.then(|| text.to_owned())
}

fn summary(row: &Value) -> Option<TunnelSummary> {
    let name = row.get("name")?.as_str()?;
    TunnelName::parse(name).ok()?;
    let side = match row.get("side")?.as_str()? {
        "client" => TunnelSide::Client,
        "server" => TunnelSide::Server,
        _ => return None,
    };
    Some(TunnelSummary {
        name: name.to_owned(),
        side,
        kind: kind(row.get("kind")?)?,
        enabled: row.get("enabled")?.as_bool()?,
        running: row.get("running")?.as_bool()?,
    })
}

fn inventory(_: (), reply: ReadReply) -> TunnelInventoryResult {
    let mut map = reply.into_result();
    let Some(Value::Array(rows)) = map.remove(RouterField::TunnelInventory.key()) else {
        return ReadResult::Unknown;
    };
    if rows.len() > MAX_LIST_ITEMS {
        return ReadResult::Unknown;
    }
    let mut output = Vec::with_capacity(rows.len());
    let mut names = BTreeSet::new();
    for row in &rows {
        let Some(item) = summary(row) else {
            return ReadResult::Unknown;
        };
        if !names.insert(item.name.clone()) {
            return ReadResult::Unknown;
        }
        output.push(item);
    }
    output.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    ReadResult::Returned(output)
}

fn detail(name: TunnelName, reply: ReadReply) -> TunnelDetailResult {
    let map = reply.into_result();
    let expected = format!("success - options for {}", name.as_str());
    if map.get("status").and_then(Value::as_str) != Some(expected.as_str()) {
        return ReadResult::Failed;
    }
    let Some(info) = map.get("info").and_then(Value::as_object) else {
        return ReadResult::Unknown;
    };
    let Some(config) = info.get("rawConfig").and_then(Value::as_object) else {
        return ReadResult::Unknown;
    };
    if config.get("name").and_then(Value::as_str) != Some(name.as_str()) {
        return ReadResult::Unknown;
    }
    let Some(kind) = config.get("type").and_then(kind) else {
        return ReadResult::Unknown;
    };
    let status = match info.get("status").and_then(Value::as_str) {
        Some("unsupported") => TunnelStatus::Unsupported,
        Some("stopped") => TunnelStatus::Stopped,
        Some("starting") => TunnelStatus::Starting,
        Some("running") => TunnelStatus::Running,
        Some("stopping") => TunnelStatus::Stopping,
        Some("failed") => TunnelStatus::Failed,
        _ => return ReadResult::Unknown,
    };
    ReadResult::Returned(TunnelDetail {
        name: name.as_str().to_owned(),
        kind,
        reported_status: status,
    })
}

impl Client {
    /// Reads the complete canonical RouterInfo tunnel inventory, never a partial
    /// count. An explicit empty array is a successful empty inventory.
    pub fn read_tunnel_inventory(&mut self) -> TunnelInventoryStep<'_> {
        self.read_typed(
            ReadIntent::RouterInfo(RouterField::TunnelInventory),
            (),
            inventory,
        )
    }

    /// Reads selected non-sensitive detail for exactly one existing tunnel.
    pub fn read_tunnel_detail(&mut self, name: TunnelName) -> TunnelDetailStep<'_> {
        self.read_typed(ReadIntent::TunnelGet(name.clone()), name, detail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EndpointIntent;
    use serde_json::json;
    use zeroize::Zeroizing;

    #[test]
    fn wire_projections_distinguish_empty_and_invalid_inventory_and_bind_detail() {
        let mut client = Client::new(
            EndpointIntent::http_loopback("127.0.0.1", 7650, "/").unwrap(),
            Zeroizing::new("fixture-password".into()),
        )
        .unwrap();
        let TunnelInventoryStep::Send(auth) = client.read_tunnel_inventory() else {
            panic!()
        };
        let complete = |id, result| {
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"result":result})).unwrap()
        };
        let auth_id = auth.request().id();
        let TunnelInventoryStep::Send(read) =
            auth.complete(&complete(auth_id, json!({"API":1,"Token":"fixture-token"})))
        else {
            panic!()
        };
        let id = read.request().id();
        assert!(
            matches!(read.complete(&complete(id, json!({"i2p.router.net.tunnels.i2ptunnel":[]}))), TunnelInventoryStep::Returned(ReadResult::Returned(rows)) if rows.is_empty())
        );
        let row = json!({"name":"test","kind":"generic-client","side":"client","enabled":true,"running":false,"bind":"private-fixture"});
        for (rows, good) in [
            (json!([row.clone()]), true),
            (json!([row.clone(), row]), false),
            (json!([{"name":"test"}]), false),
        ] {
            let TunnelInventoryStep::Send(read) = client.read_tunnel_inventory() else {
                panic!()
            };
            let id = read.request().id();
            let result = read.complete(&complete(
                id,
                json!({"i2p.router.net.tunnels.i2ptunnel":rows}),
            ));
            if good {
                assert!(
                    matches!(result, TunnelInventoryStep::Returned(ReadResult::Returned(rows)) if rows.len()==1 && rows[0].enabled && !rows[0].running)
                );
            } else {
                assert!(matches!(
                    result,
                    TunnelInventoryStep::Returned(ReadResult::Unknown)
                ));
            }
        }
        for (name, good) in [("test", true), ("wrong", false)] {
            let TunnelDetailStep::Send(read) =
                client.read_tunnel_detail(TunnelName::parse("test").unwrap())
            else {
                panic!()
            };
            let id = read.request().id();
            let result = read.complete(&complete(id, json!({
                "status":"success - options for test",
                "info":{"status":"stopped","rawConfig":{"name":name,"type":"client","targetDestination":"omitted-fixture"}}
            })));
            if good {
                assert!(
                    matches!(result, TunnelDetailStep::Returned(ReadResult::Returned(detail)) if detail.name=="test" && detail.reported_status==TunnelStatus::Stopped)
                );
            } else {
                assert!(matches!(
                    result,
                    TunnelDetailStep::Returned(ReadResult::Unknown)
                ));
            }
        }
    }
}
