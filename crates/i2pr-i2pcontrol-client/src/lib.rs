//! Runtime-neutral standalone I2PControl client intent, API 1 state and typed reads.
//! No transport, sockets, clock, router state, or frontend dependencies.
#![forbid(unsafe_code)]

mod endpoint;
mod overview;
mod read;
mod tunnels;
mod wire;

pub use endpoint::{EndpointIntent, SecurityIntent};
pub use overview::{OverviewField, OverviewRead, OverviewResult, OverviewStep, OverviewValue};
pub use tunnels::{
    TunnelDetail, TunnelDetailRead, TunnelDetailResult, TunnelDetailStep, TunnelInventoryRead,
    TunnelInventoryResult, TunnelInventoryStep, TunnelSide, TunnelSummary,
};
pub use wire::{
    Client, ClientError, Next, ReadIntent, ReadReply, RouterField, TunnelName, WireRequest,
};
