# Plan 644 — SSU2 inbound bandwidth admission preserves timer progress

Status: in progress; controlled local qualification.

## Outcome

A depleted inbound Client budget must not block the sole socket-family
owner from driving the existing SSU2 handshake, retransmission and
maintenance deadlines. Unadmitted UDP input is lossy rather than waiting
indefinitely for a reservation. A due timer must precede constantly ready
ingress; a zero remaining deadline is immediately ready.

## Scope and invariants

Use the existing bounded governor's checked Client acquisition, poll once,
and discard its pending future. Its waiter guard owns release, queue and
per-peer accounting; no untrusted datagram gains Control access and admitted
bytes are charged exactly once. Count denied packets in the existing cheap
admission-drop counter. Keep shutdown first, unchanged byte and queue limits,
default governor-disabled behavior, fault policies, peer classifications,
transport ownership and socket families. No new crate, manifest, resource
authority, public role, MTU or protocol claim.

Outbound staged datagram send admission still awaits the governor. Decoupling
that writer requires separately qualified physical send and receipt lifecycle
ownership. This plan does not move or reclassify any outbound action.

## Evidence and stop condition

On the predecessor, deplete the inbound Client bucket while leaving the
reserve and outbound bucket available; receive a real token request at a
local sink, sustain malformed local datagrams, and observe whether the
internal five-second handshake backstop can progress past the three-second
token retransmission deadline. The corrected test must observe a real resend,
typed internal failure before the caller timeout, clean cancellation,
unchanged charged inbound bytes, all denied input counted and no queued
governor waiters. An independent local fixture must observe denied traffic,
idle counters, budget refill and a real authenticated session plus I2NP
delivery afterwards. Run the full local SSU2 suite and governor unit tests,
planning and ordinary CI using the pinned toolchain.

No public router, external interoperability test or wider path MTU is
authorized. A passing local result is not public-network availability.
