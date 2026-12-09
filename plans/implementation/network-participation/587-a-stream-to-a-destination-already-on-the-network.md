# Plan 587 — a stream to a destination already on the network

**Status:** registered.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-09.
**Depends on:** Plan 586 passed. Streaming already has a local owner. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** Public I2P. The remote destination is one an already-operating router publishes. This plan does not run that router and does not host that destination.

## 1. Objective

This router looks up a destination that is already published on the public network, sends a Streaming SYN through its own outbound tunnel, receives the SYN-ACK, and has one data packet ACKed.

## 2. Why ready

The streaming owner and the LeaseSet lookup path exist. Plan 586 proves we can publish and fetch our own LeaseSet through NTCP2-backed tunnels. This plan uses that path against someone else's destination. It does not start until Plan 586 has passed, because a stream with no working tunnel is not evidence about Streaming.

## 3. Current implementation evidence

`crates/i2pr-daemon/src/destination_streaming.rs` is the local owner. The public trial has no remote destination configured. Historical Streaming passes (the closed destination roadmap, and the controlled mixed-router lanes) used a router the lab started. Those files are not this plan's evidence.

## 4. Invariants

1. **The far destination is not ours.** Its hash is not the local destination from Plan 586. The operator names a hash or a base32 for the run, in the trial file, and the plan does not hardcode one in the library.
2. **The far router is already operating.** Starting i2pd, Java I2P, or a second i2pr to host the destination is a stop.
3. **The SYN goes through our tunnel.** A direct I2NP send to the destination's gateway router, skipping the tunnel, does not pass. The first hop of that tunnel is NTCP2.
4. **The oracle is the stream, not the lookup.** A returned LeaseSet is necessary and is not sufficient. The pass is SYN, SYN-ACK, and one ACKed data packet.
5. **Nothing is advertised.** No `caps=f`. `router.version` stays `0.9.62`. SAM stays loopback and off. The NAT bind is not published.

## 5. Scope

### 5.1 In scope

- A trial-only destination name, default empty. Empty means this run does not open a stream.
- Lookup, SYN, SYN-ACK, one ACKed payload. The payload is a short fixed probe the plan defines, not an application session.
- A checker and a sanitized evidence file. The tooling row lands with the script.

### 5.2 Out of scope

- Hosting a service other people connect to.
- SAM STREAM as the client. The call is in-process.
- A general web client, an HTTP proxy, or the outproxy.
- Retrying against a destination we stood up after a public destination refused the SYN.

### 5.3 Explicitly refused

- Hardcoding a destination hash in `crates/`.
- Treating a LeaseSet lookup as the stream.
- Using Plan 243's or any earlier lab capture as this evidence.

## 6. Required production changes

One optional trial key for the remote destination, empty by default. When it is set, the existing lookup and streaming owners run one connection and log `syn_sent`, `syn_ack`, and `data_acked` with the destination prefix and the first-hop transport. No new streaming message. No new dependency.

## 7. Work packages

1. **WP1 — wait for Plan 586.**
2. **WP2 — the trial key and the three log lines.**
3. **WP3 — one run.** The operator chooses a destination that is already up. The plan does not name one in the library.
4. **WP4 — the checker.** Requires all three stream facts, `transport=ntcp2`, `remote_is_local=0`, `second_router=0`.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** Lookup failure is `destination-not-found`. SYN without SYN-ACK is `stream-not-accepted`. SYN-ACK without an ACKed data packet is `data-not-acked`. Each is a blocked close of that kind. None of them authorizes hosting the destination ourselves.

**Cancellation.** Shutdown aborts the stream. A late ACK does not count.

**Restart.** One process per attempt. The remote destination is not restarted by us, because we do not run it.

**Contention.** One stream. It uses one outbound tunnel and does not resize the pool.

## 9. Compatibility and migration

No streaming wire change. An empty key preserves today's trial, which opens no stream. The remote peer sees an ordinary Streaming connection from a router it can reach.

## 10. Required tests

- An empty key opens no stream.
- A configured key is parsed and is not written into a log in full: the log carries an 8-character prefix.
- The predicate fails when SYN-ACK is missing.
- The predicate fails when the remote hash equals the local destination hash.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib destination_streaming -- --test-threads=1
bash scripts/check-public-join-streaming-evidence.sh --self-test
```

The checker is created in WP4. The live command is the public trial config with the destination key set for that run.

## 12. Documentation

The trial README says the key names someone else's destination, the library does not contain one, and a refused connection is not fixed by hosting that destination locally. No inventory change.

## 13. Acceptance criteria

`lookup_returned=1`, `syn_sent=1`, `syn_ack=1`, `data_acked=1`, `transport=ntcp2`, `destination_prefix` 8 characters, `remote_is_local=0`, `second_router=0`, `sam_public=0`, `local_caps_f=0`, `shutdown=1`.

## 14. Stop conditions

- Plan 586 has not passed.
- The remote destination is a process this plan started.
- The destination hash is committed in a crate or a fixture that the test treats as the live peer.
- The probe is widened into an application protocol to make the ACK easier.

## 15. Closure evidence required

Sanitized file. The full destination hash and the payload bytes stay out of the file. A blocked close names which of the three stream facts was missing and does not add a local destination as the remedy.

## 16. Handoff notes

The owner is `crates/i2pr-daemon/src/destination_streaming.rs`. The lookup owner is the destination coordinator. Keep SAM out of the path.
