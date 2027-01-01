//! Typed, bounded read-only projections for console inspection pages.

use serde_json::Value;

use crate::control::{Availability, ControlReply};

pub const MAX_INSPECTION_ROWS: usize = 64;
pub const MAX_TUNNEL_NAME_BYTES: usize = 64;
pub const TUNNEL_INVENTORY_SELECTOR: &str = "i2p.router.net.tunnels.i2ptunnel";
const MAX_HOSTNAME_BYTES: usize = 255;

/// A validated Proposal-170 tunnel name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TunnelName(String);

impl TunnelName {
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty()
            || name.len() > MAX_TUNNEL_NAME_BYTES
            || name
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '/' | '\\'))
        {
            return None;
        }
        Some(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The four canonical RouterInfo book selectors; no mutations or paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressBook {
    Private,
    Local,
    Router,
    Published,
}

impl AddressBook {
    pub const ALL: [Self; 4] = [Self::Private, Self::Local, Self::Router, Self::Published];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Local => "local",
            Self::Router => "router",
            Self::Published => "published",
        }
    }

    pub const fn selector(self) -> &'static str {
        match self {
            Self::Private => "i2p.router.addressbook.private.list",
            Self::Local => "i2p.router.addressbook.local.list",
            Self::Router => "i2p.router.addressbook.router.list",
            Self::Published => "i2p.router.addressbook.published.list",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|book| book.name() == value)
    }
}

/// An explicitly bounded projection. Empty, withheld, malformed and cut-off
/// results are distinct.
#[derive(Debug)]
pub struct InspectionRows<T> {
    pub availability: Availability,
    pub rows: Vec<T>,
    pub limited: bool,
}

impl<T> InspectionRows<T> {
    fn absent(availability: Availability) -> Self {
        Self {
            availability,
            rows: Vec::new(),
            limited: false,
        }
    }

    fn returned() -> Self {
        Self::absent(Availability::Returned)
    }

    fn push(&mut self, value: T) {
        if self.rows.len() == MAX_INSPECTION_ROWS {
            self.limited = true;
        } else {
            self.rows.push(value);
        }
    }
}

/// Published, non-secret tunnel fields only.
#[derive(Debug)]
pub struct TunnelRow {
    pub name: TunnelName,
    pub kind: Option<String>,
    pub side: Option<&'static str>,
    pub status: Option<String>,
    pub enabled: Option<bool>,
    pub running: Option<bool>,
    pub start_on_load: Option<bool>,
}

fn tunnel_kind(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|kind| {
            matches!(
                *kind,
                "client"
                    | "server"
                    | "httpclient"
                    | "socks"
                    | "ircclient"
                    | "ircserver"
                    | "connectclient"
                    | "socksirc"
                    | "httpserver"
                    | "httpbidirserver"
                    | "streamrclient"
                    | "streamrserver"
                    | "http-client"
                    | "socks-client"
                    | "irc-client"
                    | "irc-server"
                    | "http-server"
                    | "connect-client"
                    | "streamr-client"
                    | "streamr-server"
            )
        })
        .map(str::to_owned)
}

fn tunnel_status(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|status| {
            matches!(
                *status,
                "unsupported" | "stopped" | "starting" | "running" | "stopping" | "failed"
            )
        })
        .map(str::to_owned)
}

/// Proposal-170 RouterInfo service-tunnel summary object list. The summary
/// is not a claim that every persisted definition was published.
pub fn tunnel_inventory(reply: &ControlReply) -> InspectionRows<TunnelRow> {
    if !reply.availability.has_value() {
        return InspectionRows::absent(reply.availability);
    }
    let Some(items) = reply
        .value
        .get(TUNNEL_INVENTORY_SELECTOR)
        .and_then(Value::as_array)
    else {
        return InspectionRows::absent(Availability::Failed);
    };
    let mut result = InspectionRows::returned();
    for value in items.iter().take(MAX_INSPECTION_ROWS) {
        let Some(name) = value
            .get("name")
            .and_then(Value::as_str)
            .and_then(TunnelName::parse)
        else {
            return InspectionRows::absent(Availability::Failed);
        };
        if result.rows.iter().any(|row: &TunnelRow| row.name == name) {
            return InspectionRows::absent(Availability::Failed);
        }
        let side = match value.get("side").and_then(Value::as_str) {
            Some("client") => Some("client"),
            Some("server") => Some("server"),
            _ => None,
        };
        result.push(TunnelRow {
            name,
            kind: tunnel_kind(value.get("kind")),
            side,
            status: tunnel_status(value.get("status")),
            enabled: value.get("enabled").and_then(Value::as_bool),
            running: value.get("running").and_then(Value::as_bool),
            start_on_load: None,
        });
    }
    result.limited = items.len() > MAX_INSPECTION_ROWS;
    result
}

/// Named TunnelManager get result. Read only specific, non-secret fields
/// from `info` and `rawConfig`; never render those objects or raw status text.
pub fn tunnel_detail(name: &TunnelName, reply: &ControlReply) -> InspectionRows<TunnelRow> {
    if !reply.availability.has_value() {
        return InspectionRows::absent(reply.availability);
    }
    let succeeded = reply
        .value
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|status| status == "success" || status.starts_with("success - "));
    if !succeeded {
        return InspectionRows::absent(Availability::Failed);
    }
    let Some(info) = reply.value.get("info") else {
        return InspectionRows::absent(Availability::Failed);
    };
    let Some(config) = info.get("rawConfig") else {
        return InspectionRows::absent(Availability::Failed);
    };
    if config.get("name").and_then(Value::as_str) != Some(name.as_str()) {
        return InspectionRows::absent(Availability::Failed);
    }
    let side = match info.get("client").and_then(Value::as_bool) {
        Some(true) => Some("client"),
        Some(false) => Some("server"),
        None => None,
    };
    let mut result = InspectionRows::returned();
    result.push(TunnelRow {
        name: name.clone(),
        kind: tunnel_kind(config.get("type")),
        side,
        status: tunnel_status(info.get("status")),
        enabled: None,
        running: None,
        start_on_load: config.get("startOnLoad").and_then(Value::as_bool),
    });
    result
}

/// Browser-visible address-book row. Destinations and subscription/config
/// material are not projected.
#[derive(Debug)]
pub struct AddressRow {
    pub hostname: String,
    pub destination_present: bool,
}

pub fn address_book(book: AddressBook, reply: &ControlReply) -> InspectionRows<AddressRow> {
    if !reply.availability.has_value() {
        return InspectionRows::absent(reply.availability);
    }
    let Some(items) = reply.value.get(book.selector()).and_then(Value::as_array) else {
        return InspectionRows::absent(Availability::Failed);
    };
    let mut result = InspectionRows::returned();
    for value in items.iter().take(MAX_INSPECTION_ROWS) {
        let Some(hostname) = value.get("hostname").and_then(Value::as_str) else {
            return InspectionRows::absent(Availability::Failed);
        };
        let valid_labels = hostname.strip_suffix(".i2p").is_some_and(|prefix| {
            prefix.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.bytes().all(|byte| {
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
                    })
            })
        });
        if hostname.len() > MAX_HOSTNAME_BYTES || !valid_labels {
            return InspectionRows::absent(Availability::Failed);
        }
        let destination_present = value
            .get("destination")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
        result.push(AddressRow {
            hostname: hostname.to_owned(),
            destination_present,
        });
    }
    result.limited = items.len() > MAX_INSPECTION_ROWS;
    result
}
