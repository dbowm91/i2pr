# Plan 675 — PeerTest carrier DateTime receive freshness

State: active; corrective native gates pending. Stacks on Plan 673
`814c5c92154d56b5671c80adf5b9b3f39f3ebb26`. No live network qualification.

## Defect and scope

The [SSU2 Replay Prevention specification](https://www.i2p.net/en/docs/specs/ssu2/#replay-prevention)
requires out-of-session PeerTest DateTime and validation of the time skew,
recommending ±120 seconds. The existing parser recognizes the outer block,
but runtime dispatch discarded its timestamp. The existing peer-test table
checks the independent signed body, not this carrier.

Use the existing `check_peer_test_freshness` helper and the existing floor
wall sample at receive admission, after successful datagram parsing and
before either production inbox or controlled table handoff. Out-of-window
carriers follow the existing silent counted cheap-drop return. No new
threshold, clock, replay cache, response, capability, dependency or state;
preserve the signed body, existing role/signature/nonce/replay/expiry gates,
admission, parser, routes and sender unchanged.

## Evidence

Test-only baseline `5a716a2c16089383ef8f1ec6c6469e67319c8e24`,
push run `53112393177`: Linux 164469012948 and macOS 164469012886
both fail at runtime line 14755 (stale production carrier appears in
inbox, left 1 versus right 0). Each ran 167 other passing tests.
The bounded loopback UDP regression sends real sealed messages 5–7 via
both ingress postures with unchanged fresh body, past and future
carrier skew inside/outside the existing window, exact helper ±120/±121
boundaries, observed inbox, counter and no-staging/no-send checks.
Require this actual test to pass together with the existing native
five-gate floor. No public peers, wall-clock correction, release or
merge included. Existing signed-body checks remain independent.
