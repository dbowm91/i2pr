//! Offline standalone I2PControl client intent and API 1 state machine.
//! No transport, sockets, clock, router state, or frontend dependencies.
#![forbid(unsafe_code)]

mod endpoint;
mod wire;

pub use endpoint::{EndpointIntent, SecurityIntent};
pub use wire::{
    Client, ClientError, Next, ReadIntent, ReadReply, RouterField, TunnelName, WireRequest,
};
