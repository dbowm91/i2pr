# Public trial on this workstation

This directory is the operator configuration for one trial from node B
(`192.168.182.143`), using the default route that machine already has
(`192.168.182.1` on `eno2`). It is not the compiled default. A build that is
started without this file still has reseed and SSU2 off, and it does not
contact these servers.

The trial is not started by adding this file. UDP `17654` is forwarded to
this host, and TCP `17654` is forwarded as well. This trial uses the UDP
forward. It does not open the TCP port: NTCP2 stays off. The host is not
firewalled. A live I2P router has run from this address before. Hole
punching, which Java I2P and i2pd both do, is a later parity item and is
not required for this trial.

## What is enabled

| Switch | Value | Why |
| --- | --- | --- |
| `[netdb] enabled` | `true` | Already the compiled default. Written here so the trial file states it. |
| `[reseed] enabled` | `true` | Fetch a SU3 bundle when the store is below the existing thresholds. |
| `[ssu2] enabled` | `true` | The production transport for the trial. |
| `public_bind` | `true` | The socket occupies `192.168.182.143`, which is the address with the default route. Loopback cannot send to a public peer. |
| `public_dial` | `true` | Dial a floodfill whose RouterInfo names a globally routable address. |
| `peer_pool` | `true` | Hold the outbound session instead of dialing only for one publication. |
| `[floodfill] enabled` | `false` | No floodfill role and no `caps=f`. |
| `publish_bound_address` | `false` | Do not publish `192.168.182.143` as this router's address. |
| `external_ipv4` | `96.236.59.180` | The IPv4 address public peers see on this NAT path (read from this host 2026-12-08). UDP still binds `192.168.182.143`; SessionConfirmed names this external address on port `17654`, not the LAN bind. |
| `advertise` | `false` | No capability advertisement. |
| `[netdb] exploration_enabled` | unset, so `false` | Exploration stays off. |
| NTCP2 | unset, so off | SSU2 only. The TCP `17654` forward stays unused. |

## Reseed servers

The sixteen sources are the uncommented HTTPS hosts in Java I2P
`router/java/src/net/i2p/router/networkdb/reseed/Reseeder.java` on `master`,
read 2026-12-08. Each URL is that host plus `/i2pseeds.su3?netid=2`. The DER
in `anchors/` is the matching file from
`installer/resources/certificates/reseed/` on the same tree. `signer_id` is
that certificate's single subject CN. `anchors/SHA256SUMS` is the SHA-256 of
each DER.

Two hosts in that Java list share a signer with a host already included, and
this router refuses a repeated signer id, so they are not separate sources:

- `sto01.i2p-reseed.hosted-by.skhron.eu` uses `freedompeer@skhron.eu`, same as `waw01`
- `reseed-fr.i2pd.xyz` uses `r4sas-reseed@mail.i2p`, same as `reseed-pl.i2pd.xyz`

Hosts commented out in `Reseeder.java` are not included. TLS uses the
platform certificate store. The SU3 signer certificate is the anchor; it is
not a TLS root.

`anchors/` at the repository root is unchanged and still ships no third-party
certificate. These pins belong to this trial.

## Before the first run

From the repository root, with no network call and no router process:

```text
cargo run --locked -p i2pr-daemon --bin i2pr -- reseed-anchors verify --config docs/operations/public-trial/i2pr.toml
cargo run --locked -p i2pr-daemon --bin i2pr -- check-config --config docs/operations/public-trial/i2pr.toml
```

Both must succeed before `i2pr run --config docs/operations/public-trial/i2pr.toml`.

Ctrl-C or SIGTERM is a graceful shutdown. The router stops opening new SSU2
sessions and waits for the ones already open to close, up to 10 minutes.
With none open it leaves on the next check. A second signal stops immediately.

Nodes A (`192.168.182.20`) and C (`192.168.182.8`) are not part of this trial.
Do not copy this config onto them, and do not give them a public route.

## Measured on 2026-12-08

One run with `external_ipv4` set handed a RouterInfo lookup to a peer from
the reseeded netdb. That peer returned a DatabaseStore and ACKed the lookup.
The sanitized record is `peer-answer-2026-12-08.txt`. It is one peer on one
run. It is not an advertisement, and it is not an R1 or R2-public measurement.
