//! Runtime-neutral NTCP2 cryptographic foundation.
//!
//! Adds protocol-specific cryptographic composition and deterministic
//! transcript stages, bounded handshake messages, consuming runtime-neutral
//! state machines, authenticated data frames, bounded payload blocks, and
//! deterministic frame-state owners. Sockets, link management, and runtime
//! scheduling are not part of this crate.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod address;
pub mod block;
pub mod constants;
pub mod crypto;
pub mod frame;
pub mod handshake;
pub mod state_machine;

pub use address::{
    ConfiguredListenAddress, Ntcp2AddressError, Ntcp2AddressMaterial, Ntcp2Capabilities,
    Ntcp2Endpoint, Ntcp2ObfuscationIv, Ntcp2PqCapabilities, Ntcp2PqKem, Ntcp2RouterAddress,
    Ntcp2TransportStyle, ResolvedDialTarget,
};
