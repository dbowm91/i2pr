# Plan 644 status — SSU2 inbound bandwidth timer progress

`in-progress-ssu2-inbound-bandwidth-timer-progress-ordinary-ci-pending`

Exact predecessor: `d72dbeac06974981b958319f0db6d4e3aad9b40d`.
This is local controlled SSU2 scheduling evidence only.

## Evidence

- Predecessor with the new real-UDP fixture (production unmodified):
  `cargo test --locked -p i2pr-runtime --test ssu2_local depleted_inbound_client_budget_does_not_stall_ssu2_handshake_timer -- --exact`
  failed at the internal handshake-deadline assertion (`0` observed, `1` required),
  not setup or compile. Initial token request, malformed inbound reception, no
  reserve debit and bounded cancellation were observed. With the five-second
  handshake backstop and existing three-second token resend cadence the same
  failure recurred, 6.81 s elapsed.
- Corrected candidate, pinned Rust 1.95.0: `cargo test --locked -p i2pr-runtime --test ssu2_local -- --test-threads=2`
  passed all **21** tests (6.56 s). The depleted 1 byte/s Client fixture observes
  a successful byte-identical UDP retransmission from the same bound socket,
  a typed internal failure before caller timeout, one handshake timeout,
  all denied ingress counted, unchanged 3072 charged bytes, no stranded
  reservations and joined shutdown. The recovery fixture first depletes 6144
  bytes, verifies a denied packet and stable idle counters, advances only
  the local Tokio clock to refill, then completes a real authenticated SSU2
  session and exact I2NP delivery charged through the governor.
- `cargo test --locked -p i2pr-runtime --lib -- --test-threads=2`:
  161 passed, including all 10 governor quota/class/FIFO/cancellation tests.
- Planning `python3 -m unittest discover -s tests/planning -p 'test_*.py'`:
  65 passed. Formatting and diff checks clean.
- No source, fixture, or manifest historical hash pins changed.

## Invariants and limits

The socket reads UDP, tries the existing Client reservation once and drops an
unadmitted datagram without creating a persistent waiter. The governor's
original queue/peer/cancellation/byte rules and waiter guard remain unchanged;
the denied packet is counted in the existing admission-drop counter. No new
Control authority, no new queues or tasks, no global governor default change.
A due deadline is explicitly ready before the receive branch, with
cancellation and notification priority retained. The socket waits on normal
async readiness when idle; this is not a hostile-load CPU benchmark.

Outbound staged datagrams still await outbound budget and physical sends in
the existing writer; that is deliberately not addressed here. It needs
separate typed write/lifecycle qualification, not a blanket outbound drop
policy. No public endpoint, physical path MTU, live network, protocol
interoperability or role qualification. Remote ordinary CI and MSRV/platform
checks remain pending.
