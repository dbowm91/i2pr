//! Runtime-neutral standalone I2PControl client intent, API 1 state and typed reads.
//! No transport, sockets, clock, router state, or frontend dependencies.
#![forbid(unsafe_code)]

mod endpoint;
mod overview;
mod wire;

pub use endpoint::{EndpointIntent, SecurityIntent};
pub use overview::{
    OverviewExchange, OverviewField, OverviewResult, OverviewTransport, OverviewTransportError,
    OverviewValue,
};
pub use wire::{
    Client, ClientError, Next, ReadIntent, ReadReply, RouterField, TunnelName, WireRequest,
};
