# i2pr-i2pcontrol

A runtime-neutral Rust contract for I2PControl API 1 and the open Proposal 170
extension. It defines JSON-RPC envelopes, bounded identifiers and named
parameters, canonical selector and tunnel-option inventories and wire/domain
validation. It does not connect to a router, authenticate a session, own
tokens, access storage or implement a transport.

The same contract is used by I2PR's control service and the independent
read-only client. Consumers should use the contract and client from the same local checkout. An inventory entry describes the wire/domain contract, not a claim
that every router or implementation supports the capability.

```rust
use i2pr_i2pcontrol::ContractInventory;

let inventory = ContractInventory::current();
let json = inventory.to_canonical_json();
assert!(json.is_object());
```

Apply the documented HTTP body and framing bounds at the transport boundary
before decoding untrusted input. The caller is responsible for authentication,
authorization, deadlines, transport security and input admission.

[API reference](https://www.i2p.net/en/docs/api/i2pcontrol/) ·
[Proposal 170](https://www.i2p.net/en/proposals/170-i2pcontrol-expansion/) ·
[Source repository](https://github.com/dbowm91/i2pr)

MIT. See the [repository license](../../LICENSE).
