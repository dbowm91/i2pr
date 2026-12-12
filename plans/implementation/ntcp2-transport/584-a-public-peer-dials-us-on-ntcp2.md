# Plan 584 — a public peer dials us on NTCP2

**Status:** registered.
**Subsystem:** ntcp2-transport. **Classification:** capability.
**Registered:** 2026-12-09.
**Depends on:** ADR 0049. Plan 581 is closed (the published host is the external address). Plan 583 is not a hard dependency. Plan 577 is not a dependency. Plan 435 stays blocked.
**Posture:** Public I2P. The peer dials us. We do not dial that session, and we do not run the peer.

## 1. Objective

While this process is up, and before shutdown is requested, a router already on the public network completes an inbound NTCP2 session to our published address and sends one participant I2NP message on it.

## 2. Why ready

The publication tick already installs an NTCP2 address naming `ssu2.external_ipv4` and the listen port when that listener is up. The 2026-12-09 publish run stored that record, floodfill prefix `20ba3fe7` acknowledged it, and at 02:25:11Z an inbound NTCP2 handshake reached `noise_authenticated`, the link was promoted, and one I2NP message was forwarded to ingress.

That message does not pass this plan. Shutdown had been requested at 02:18:58Z, the log line does not name the I2NP type or the peer, and a handshake during the drain is not a peer choosing us as a live router.

## 3. Current implementation evidence

`crates/i2pr-daemon` logs `NTCP2 authenticated inbound link promoted` without a peer prefix. The following line, `authenticated NTCP2 I2NP message forwarded to router ingress`, does not name the message type. Outbound promotion is a separate line. The two can be told apart only by the word "inbound" on the handshake log.

## 4. Invariants

1. **The session is inbound.** We did not send SessionRequest on it. An outbound dial we placed, including Plan 582's lookup, is not this oracle.
2. **The data phase happened before shutdown.** The message is logged while the process is still accepting new work. A message during the graceful drain does not count.
3. **The peer is public and already operating.** Globally routable, present in the reseeded netdb or learned from an authenticated store during the run. Starting a second router to open the session is a stop.
4. **The published host is the external host.** The NAT bind is not `host`. `publish_bound_address` stays false.
5. **Nothing is advertised.** No `caps=f`, no `advertised = true`, `router.version` stays `0.9.62`. Plan 435 stays open.
6. **A quiet network is a blocked close, not a prompt to add a peer.** One bounded run with no inbound message closes `blocked-no-inbound-i2np`.

## 5. Scope

### 5.1 In scope

- Log the inbound promotion with `direction=inbound` and an 8-character peer prefix.
- Log the first I2NP message on that link with its type.
- One authorized run of at least 30 minutes before any shutdown signal, then SIGTERM.
- A checker and a sanitized evidence file. The tooling row lands with the script.

### 5.2 Out of scope

- Forcing a peer to dial by running i2pd or Java I2P ourselves.
- Tunnel builds, LeaseSets, Streaming, and transit. An inbound tunnel build may be logged; it does not by itself pass Plan 588.
- Plan 577's peer test.
- Changing who we dial. That is Plan 583.

### 5.3 Explicitly refused

- Counting the 2026-12-09 02:25Z drain handshake as this plan's pass.
- Counting a TCP accept before `noise_authenticated`.
- Publishing the LAN bind so that a lab peer on `192.168.182.0/24` can connect.

## 6. Required production changes

Name the peer and the message. The ingress path already receives the bytes. The log gains `direction=inbound`, the peer prefix, and the I2NP type (`DatabaseLookup`, `DatabaseStore`, `DatabaseSearchReply`, `DeliveryStatus`, or a tunnel-build type). No new listener and no change to the published address.

## 7. Work packages

1. **WP1 — the inbound line.** Promotion and the first forwarded message share a link generation and a peer prefix.
2. **WP2 — the checker.** Accepts one inbound typed message with a public peer prefix. Rejects outbound-only files, handshake-only files, drain-only files, LAN hosts, and `caps=f`.
3. **WP3 — one run.** Stay up at least 30 minutes. SIGTERM only after that, or earlier if the message has already been logged. Ports free afterward.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** No typed inbound message before the operator requests shutdown is `no-inbound-i2np`. A message whose peer is not globally routable is a different failure.

**Cancellation.** SIGTERM before 30 minutes, without the message, does not pass and does not count as the bounded attempt. The operator either lets the window finish or the run is discarded.

**Restart.** A crash is not a measured window. Start once.

**Contention.** Logging does not take the publication lock beyond the existing ingress path.

## 9. Compatibility and migration

No wire change. Peers that never dial NTCP2 are unchanged. The window is one process.

## 10. Required tests

- An inbound fixture logs `direction=inbound`, a prefix, and a type.
- An outbound fixture does not satisfy the inbound predicate.
- A message logged after the shutdown request is ignored by the predicate.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib ntcp2_inbound -- --test-threads=1
bash scripts/check-public-join-ntcp2-inbound-evidence.sh --self-test
```

The checker is created in WP2. The live command is the public trial config, manual.

## 12. Documentation

One paragraph in `docs/operations/public-trial/README.md` stating the window and that a second local router is not the peer. No support-inventory change.

## 13. Acceptance criteria

Before shutdown is requested: `direction=inbound`, `noise_authenticated` already logged for that link, one I2NP type from the set in §6, an 8-character peer prefix, `peer_scope=public`, `published_lan_host=0`, `local_caps_f=0`, `second_router=0`, `shutdown=1`.

## 14. Stop conditions

- The operator starts another router, on this host or another, to open the session.
- The run is shortened by publishing `caps=f` or by pointing the peer at the LAN bind.
- The 02:25Z log is copied into the evidence file.

## 15. Closure evidence required

A sanitized file, or a blocked closure at `blocked-no-inbound-i2np` that quotes the window's start and the shutdown request and does not propose a router we operate. Plan 588 stays unstarted until a pass.

## 16. Handoff notes

This plan may run beside Plan 583. Plan 588 waits on a pass here, because transit requires a peer that can open a session to us.
