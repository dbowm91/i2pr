# i2pr-i2pcontrol-client

A read-only, caller-driven Rust client for I2PControl API 1 and its supported
Proposal 170 selectors. It provides immutable endpoint intent, correlated
bounded JSON-RPC requests and responses, token handling and six typed overview
fields (version, uptime, status, network status, known and active peers).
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
Use the typed overview projection for presentation, and treat returned text
as untrusted.

[API reference](https://www.i2p.net/en/docs/api/i2pcontrol/) ·
[Proposal 170](https://www.i2p.net/en/proposals/170-i2pcontrol-expansion/) ·
[Source repository](https://github.com/dbowm91/i2pr)

MIT. See LICENSE.
