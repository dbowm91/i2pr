# Plan 658 — Initial Confirmed physical writer ownership

Status: in-progress-initial-confirmed-writer-ownership.

## Baseline

Diagnostic-only PR #90 exact `8d8789fc8889d9eb7a79d4532d49c84b075fe2c1` ran twice on frozen main runtime blob `3d9378ebbd355b62f24b1437bc7875232005634f` (runs 52851151577 and 52851130474). The correct-family loopback control authenticated the responder; the wrong-family physical write failed after the public dial had already completed, leaving its exact authenticated manager link. Cleanup assertions passed. The diagnostic is not a desired regression contract and is not merged.

## Correction

Retain the authenticated result and pending manager admission until each initial Confirmed fragment has been accepted in full by the existing UDP writer. Carry exact dial key, unique generation, fragment ordinal and batch count through normal and held writes. Reject incomplete writes or admission refusal, remove the matching pending owner and queued siblings, ignore stale receipts, and retire exact ownership on cancellation or timeout. Report success only after the complete initial batch is accepted; peer reception is separately qualified by the local control. Keep current crypto, bounds, 1280 default, route and public participation unchanged.

## Qualification

Run local-only actual public dial through manual loopback flushes: pre-write pending, successful physical write and responder authentication, failed wrong-family physical write, injected short-result settlement, caller cancellation and stale generation. Verify exact manager and pending/staging accounting, and run full ordinary native CI. No new dependency, live/private-LAN/public remote test, privileged networking or MTU changes. Explicitly distinguish local UDP acceptance from receipt and the injected short-write control from a real OS short write. Resend lifecycle and physical PMTU/DF proof remain separate; do not broaden this plan into them.
