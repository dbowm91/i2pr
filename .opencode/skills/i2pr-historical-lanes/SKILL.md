---
name: i2pr-historical-lanes
description: HISTORICAL, ARCHAEOLOGY-ONLY. One note for the three closed i2pr lanes — the Plan 038–100 NTCP2 interoperability harness, the Plan 046 rootless sealed-namespace sandbox, and the Plan 048–053 Multipass recovery environment (formerly the `i2pr-ntcp2-interop`, `i2pr-rootless-sandbox` and `i2pr-multipass-recovery` skills). Use when asked what those lanes were, where their evidence lives, or why the retained NTCP2 result is `protocol-defect-localized` at `noise_authenticated`. Never run, extend, or modernise them: they are closed, they required root/namespaces/VM, and `AGENTS.md` forbids all of that for routine acceptance.
---

# Historical Lanes (closed, read-only)

Three closed lanes from one closed sequence, collapsed into one note because no
routine task needs their detail.

> **ARCHAEOLOGY ONLY.** Do not run, extend, re-open, or modernise these lanes.
> `AGENTS.md` forbids root/sudo, namespaces, containers, VM/Multipass, systemd
> and public-I2P participation for routine acceptance; these lanes require them.
> Nothing here is current guidance.

## What the lanes were

| Lane | Closed plans | Retained result |
| --- | --- | --- |
| NTCP2 host interop harness | 038–100 | `protocol-defect-localized` at `noise_authenticated`; normal-daemon NTCP2 disabled |
| Rootless sealed-namespace sandbox | 046, 047, 054 | host-side fallback; typed blockers such as `blocked_unprivileged_user_namespace` |
| Multipass recovery environment | 048–053 | disposable permissive guest for hosts the sandbox probe blocks |

The retained question is recorded, not answered: the reference listener reported
`ntcp2_authenticated` while the i2pr forward dialer stopped at
`noise_authenticated` and terminated `reference-events-missing`. Never relabel
that as a pass, and never substitute a self-loopback or testkit result for it.

## Where the narrative and evidence live

- `docs/architecture/interop-apparatus.md` — the closed apparatus in full.
- `tests/integration/ntcp2/README.md` and `tests/integration/ntcp2/manifest.toml` — harness entry points.
- `plans/closure/ntcp2-transport/099-status.md` — the retained result and its sanitized summary artifact.
- `plans/closure/ntcp2-transport/046-closure.md` and `plans/closure/ntcp2-transport/050-closure.md` — sandbox and guest disposition.

Frozen pins are **not** current references. The harness locked Java I2P
`2800040deee9bb376567b671ef2e9c34cf3e30b6` and i2pd
`f618e417dbd0b7c5956af8f0d5a6b0ee78caf35e`; current pins are Java I2P 2.13.0 /
i2pd 2.61.0 per `AGENTS.md` (`specs/SOURCES.md`). Never cite the old pair as current.

## Surviving script surface (present, not for use)

Drivers stay on disk under `scripts/interop/`: `run-scenario.sh`,
`run-matrix.sh`, `build-references.sh`, `validate-evidence.py`,
`aggregate-evidence.py`, `rootless-enter.sh`, `probe-rootless-sandbox.sh`,
`multipass/dispatch-gate.sh`, `multipass/run-evidence-lane.sh`. The static
guards are still green and still in the routine floor:
`scripts/check-ntcp2-interoperability.sh`,
`scripts/check-constrained-host-lane-boundary.sh`,
`scripts/check-rootless-interop-boundary.sh`,
`scripts/check-multipass-interop-boundary.sh`. Never weaken one to make a lane
runnable again.

## Prohibition

- No new scenario, driver, matrix row, or lane content without a plan-of-record.
- No root, `sudo`, `ip netns`, `nft`, `setcap`, `--privileged`, container, VM,
  or Multipass guest for acceptance.
- No NTCP2 activation in the production daemon; it stays experimental,
  non-advertised, and disabled.
