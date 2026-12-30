//! Bounded typed datagram operations for a dedicated managed-app service stream.
//!
//! The existing `sam` service remains an exact-byte SAM stream. This separate
//! vocabulary carries no host address or host UDP port; all ports are I2P ports.

use crate::ManagerProtocolError;
use i2pr_app_proto::{ContractError, datagram as wire};

pub use wire::{MAX_DATAGRAM_ID_BYTES, MAX_DATAGRAM_OPTIONS_BYTES, MAX_DATAGRAM_PAYLOAD_BYTES};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DatagramRequest {
    Send {
        primary_id: String,
        child_id: String,
        destination_hash: [u8; 32],
        source_port: u16,
        destination_port: u16,
        protocol: u8,
        options: Vec<u8>,
        payload: Vec<u8>,
    },
    Receive {
        primary_id: String,
        child_id: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DatagramEvent {
    pub from_hash: [u8; 32],
    pub sender_authenticated: bool,
    pub source_port: u16,
    pub destination_port: u16,
    pub protocol: u8,
    pub received_at_ms: u64,
    pub options: Vec<u8>,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DatagramReply {
    Sent,
    Event(DatagramEvent),
    Empty,
    Rejected,
}

fn validate_id(value: &str) -> Result<(), ManagerProtocolError> {
    if value.is_empty()
        || value.len() > MAX_DATAGRAM_ID_BYTES
        || !value.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(ManagerProtocolError::InvalidIdentifier);
    }
    Ok(())
}

fn map_error(error: ContractError) -> ManagerProtocolError {
    match error {
        ContractError::InvalidIdentifier => ManagerProtocolError::InvalidIdentifier,
        ContractError::LimitExceeded(limit) => ManagerProtocolError::LimitExceeded(limit),
        _ => ManagerProtocolError::MalformedFrame,
    }
}

impl DatagramRequest {
    pub fn encode(&self) -> Result<Vec<u8>, ManagerProtocolError> {
        let request = match self {
            Self::Send {
                primary_id,
                child_id,
                destination_hash,
                source_port,
                destination_port,
                protocol,
                options,
                payload,
            } => {
                validate_id(primary_id)?;
                validate_id(child_id)?;
                if options.len() > MAX_DATAGRAM_OPTIONS_BYTES
                    || payload.len() > MAX_DATAGRAM_PAYLOAD_BYTES
                {
                    return Err(ManagerProtocolError::LimitExceeded("managed datagram"));
                }
                wire::DatagramRequest::Send {
                    primary_id: primary_id.clone(),
                    child_id: child_id.clone(),
                    destination_hash: *destination_hash,
                    source_port: *source_port,
                    destination_port: *destination_port,
                    protocol: *protocol,
                    options: options.clone(),
                    payload: payload.clone(),
                }
            }
            Self::Receive {
                primary_id,
                child_id,
            } => {
                validate_id(primary_id)?;
                validate_id(child_id)?;
                wire::DatagramRequest::Receive {
                    primary_id: primary_id.clone(),
                    child_id: child_id.clone(),
                }
            }
        };
        request.encode().map_err(map_error)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ManagerProtocolError> {
        Ok(
            match wire::DatagramRequest::decode(bytes).map_err(map_error)? {
                wire::DatagramRequest::Send {
                    primary_id,
                    child_id,
                    destination_hash,
                    source_port,
                    destination_port,
                    protocol,
                    options,
                    payload,
                } => Self::Send {
                    primary_id,
                    child_id,
                    destination_hash,
                    source_port,
                    destination_port,
                    protocol,
                    options,
                    payload,
                },
                wire::DatagramRequest::Receive {
                    primary_id,
                    child_id,
                } => Self::Receive {
                    primary_id,
                    child_id,
                },
            },
        )
    }
}

impl DatagramReply {
    pub fn encode(&self) -> Result<Vec<u8>, ManagerProtocolError> {
        let reply = match self {
            Self::Sent => wire::DatagramReply::Sent,
            Self::Empty => wire::DatagramReply::Empty,
            Self::Rejected => wire::DatagramReply::Rejected,
            Self::Event(event) => {
                if event.options.len() > MAX_DATAGRAM_OPTIONS_BYTES
                    || event.payload.len() > MAX_DATAGRAM_PAYLOAD_BYTES
                {
                    return Err(ManagerProtocolError::LimitExceeded("managed datagram"));
                }
                wire::DatagramReply::Event(wire::DatagramEvent {
                    from_hash: event.from_hash,
                    sender_authenticated: event.sender_authenticated,
                    source_port: event.source_port,
                    destination_port: event.destination_port,
                    protocol: event.protocol,
                    received_at_ms: event.received_at_ms,
                    options: event.options.clone(),
                    payload: event.payload.clone(),
                })
            }
        };
        reply.encode().map_err(map_error)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ManagerProtocolError> {
        Ok(
            match wire::DatagramReply::decode(bytes).map_err(map_error)? {
                wire::DatagramReply::Sent => Self::Sent,
                wire::DatagramReply::Empty => Self::Empty,
                wire::DatagramReply::Rejected => Self::Rejected,
                wire::DatagramReply::Event(event) => Self::Event(DatagramEvent {
                    from_hash: event.from_hash,
                    sender_authenticated: event.sender_authenticated,
                    source_port: event.source_port,
                    destination_port: event.destination_port,
                    protocol: event.protocol,
                    received_at_ms: event.received_at_ms,
                    options: event.options,
                    payload: event.payload,
                }),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_datagram_requests_and_events_round_trip() {
        let request = DatagramRequest::Send {
            primary_id: "primary".to_owned(),
            child_id: "child".to_owned(),
            destination_hash: [7; 32],
            source_port: 10,
            destination_port: 20,
            protocol: 19,
            options: vec![0, 0],
            payload: b"bounded".to_vec(),
        };
        assert_eq!(
            DatagramRequest::decode(&request.encode().unwrap()).unwrap(),
            request
        );

        let reply = DatagramReply::Event(DatagramEvent {
            from_hash: [8; 32],
            sender_authenticated: false,
            source_port: 20,
            destination_port: 10,
            protocol: 20,
            received_at_ms: 99,
            options: vec![],
            payload: b"reply".to_vec(),
        });
        assert_eq!(
            DatagramReply::decode(&reply.encode().unwrap()).unwrap(),
            reply
        );
    }

    #[test]
    fn malformed_and_over_limit_datagram_frames_fail_closed() {
        assert_eq!(
            DatagramRequest::decode(b"IDG1\x02\0\0\0"),
            Err(ManagerProtocolError::InvalidIdentifier)
        );
        let too_large = DatagramRequest::Send {
            primary_id: "p".to_owned(),
            child_id: "c".to_owned(),
            destination_hash: [0; 32],
            source_port: 0,
            destination_port: 0,
            protocol: 19,
            options: vec![],
            payload: vec![0; MAX_DATAGRAM_PAYLOAD_BYTES + 1],
        };
        assert_eq!(
            too_large.encode(),
            Err(ManagerProtocolError::LimitExceeded("managed datagram"))
        );
    }
}
