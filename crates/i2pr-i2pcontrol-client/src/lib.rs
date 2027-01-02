//! Runtime-neutral standalone I2PControl client intent, API 1 state and typed reads.
//! No transport, sockets, clock, router state, or frontend dependencies.
#![forbid(unsafe_code)]

mod books;
mod endpoint;
mod overview;
mod peers;
mod read;
mod tunnels;
mod wire;

pub use books::{BookEntry, BookRead, BookResult, BookStep};
pub use endpoint::{EndpointIntent, SecurityIntent};
pub use i2pr_i2pcontrol::BookType;
pub use overview::{OverviewField, OverviewRead, OverviewResult, OverviewStep, OverviewValue};
pub use peers::{
    PeerHash, PeerHashesRead, PeerHashesResult, PeerHashesStep, PeerSet, PeerStats, PeerStatsRead,
    PeerStatsResult, PeerStatsStep,
};
pub use tunnels::{
    TunnelDetail, TunnelDetailRead, TunnelDetailResult, TunnelDetailStep, TunnelInventoryRead,
    TunnelInventoryResult, TunnelInventoryStep, TunnelSide, TunnelSummary,
};
pub use wire::{
    Client, ClientError, Next, ReadIntent, ReadReply, RouterField, TunnelName, WireRequest,
};
