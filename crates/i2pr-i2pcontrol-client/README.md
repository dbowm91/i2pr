# i2pr-i2pcontrol-client

A read-only, caller-driven Rust client for I2PControl API 1 and its supported
Proposal 170 selectors. It provides immutable endpoint intent, correlated
bounded JSON-RPC requests and responses, token handling and six typed overview
fields (version, uptime, status, network status, known and active peers),
service-tunnel inventory and named detail, selected address-book reads, and
selected NetDB peer hash lists with active-statistics coverage.
Unknown, unavailable, unsupported and failed are distinct from returned
values, including integer zero.

Use the synchronous `Client::read_overview` transaction with an independently
qualified transport owner:

```rust
use i2pr_i2pcontrol_client::{Client, OverviewField, OverviewStep};

fn begin_version_read(client: &mut Client) -> OverviewStep<'_> {
    client.read_overview(OverviewField::Version)
}
```

For each `OverviewStep::Send(read)`, the transport sends only the request
returned by `read.request()` to `read.endpoint()`, then consumes its bounded
response through `read.complete(body)`. A single absolute deadline covers
every exchange. Dropping an unfinished read clears pending state and token.
Only explicit token rejection allows the canonical one-time read replay;
transport failures must not automatically retry or redirect. Never log wire
requests or raw result maps.

This crate owns no transport, clock, socket, task or filesystem. The caller
must verify the exact HTTPS identity with an explicit trust anchor, bound
response framing before parsing, cap response bodies and protect credentials.
Explicit loopback HTTP endpoint intent is a separate compatibility mode, not
an HTTPS fallback. Endpoint intent alone does not perform certificate
verification. The client does not implement writes, claim complete Proposal
170 compatibility, qualify a transport, or supply browser-ready raw results.
Use the typed projections for presentation, and treat returned text as
untrusted.

Additional closed read methods use the same consuming transaction:

```rust
use i2pr_i2pcontrol_client::{BookStep, BookType, Client,
    TunnelDetailStep, TunnelInventoryStep, TunnelName};

fn inventory(client: &mut Client) -> TunnelInventoryStep<'_> {
    client.read_tunnel_inventory()
}
fn detail(client: &mut Client, name: TunnelName) -> TunnelDetailStep<'_> {
    client.read_tunnel_detail(name)
}
fn local_book(client: &mut Client) -> BookStep<'_> {
    client.read_book(BookType::Local)
}
```

Tunnel inventory describes reported service tunnels, not participating or
exploratory network tunnels; named detail includes only the selected name,
recognized kind and reported status, not raw configuration, bind addresses,
destination identities or secret keys. Address-book reads select exactly one
of the four books and return bounded hostname and Destination text, without
independent cryptographic validation. Address mappings can be private, so
callers must authorize book access and must not log or persist them casually.
The client does not read subscriptions or configuration through this typed
book API.

Peer views select exactly the known or active hash list; identifiers are
canonical I2P Base64 and are not independently authenticated by the display
client. Local peer-set membership can be sensitive: do not log the full
hashes or expose them by default. Active statistics currently distinguish
an explicit empty list from a nonempty unsupported projection or an
unavailable owner. No serialized RouterInfo is requested by these reads.

An explicit returned empty collection differs from unknown, unavailable,
unsupported or failed. Oversized, malformed or incomplete lists are not
truncated into a successful partial inventory. Replies exceeding the fixed
wire body ceiling fail; this client does not implement pagination. The
caller must independently qualify the owner and transport for each desired
selector.

[API reference](https://www.i2p.net/en/docs/api/i2pcontrol/) ·
[Proposal 170](https://www.i2p.net/en/proposals/170-i2pcontrol-expansion/) ·
[Source repository](https://github.com/dbowm91/i2pr)

MIT. See the [repository license](../../LICENSE).
