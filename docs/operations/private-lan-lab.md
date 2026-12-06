# The private LAN lab

Three operator-authorized nodes on `192.168.182.0/24` that exist so the router can be
measured on real, non-loopback sockets without touching the public network. This is
**lab infrastructure**, not a capability claim: nothing measured here is public
reachability, and nothing here may be advertised.

The measurements themselves are recorded in
[`plans/diagnostics/2026-11-12-two-host-private-lan-ssu2-ntcp2-measurement.md`](../../plans/diagnostics/2026-11-12-two-host-private-lan-ssu2-ntcp2-measurement.md)
and in the closure records of Plans 544-550. This document is the inventory and the
rules for using it.

## 1. The nodes

| Node | Address | Hardware / OS | Login | Role in the lab |
| --- | --- | --- | --- | --- |
| **A** | `192.168.182.20` | aarch64 SBC, Ubuntu 22.04.5, glibc 2.35, 4 cores, 1 GB | `ssh -p 22222 i2p@192.168.182.20` | the only node with `[floodfill] enabled = true`; the measurement subject |
| **B** | `192.168.182.143` | x86_64, this workstation | local shell (no SSH) | the measurement host and a client peer |
| **C** | `192.168.182.8` | aarch64 SBC (Raspberry Pi), Ubuntu 24.04.5, glibc 2.39, 4 cores, 1 GB | `ssh sugarwookie@192.168.182.8` | a low-grade client peer; **also serves this network's DNS (pihole)** |

**SSH is key-based and requires no password.** The operator supplied the two SBC
logins for this work; do not add keys, change `sshd` configuration, or introduce a
password. Do not write any credential into the repository.

## 2. The rules

1. **Never build on the SBCs.** Both have 1 GB of RAM; a Rust workspace build is not
   viable there. The arm64 binaries are CI artifacts (§4). Cross-building is not
   currently possible from this workstation either (§4), so a new aarch64 binary for
   a new tree needs an artifact, not a compiler.
2. **Node C is load-bearing.** It is the network's DNS resolver. Never reboot it,
   never saturate it, and never assume it is idle: as of 2026-12-06 a lab router was
   running there (`i2pr run --config i2pr-lan-c.toml`, UDP `19100`). Check first with
   `pgrep -a i2pr` and `ss -lunp | grep 19100`.
3. **Stop routers by exact PID** (`SIGINT`/`SIGTERM` to the PID, then confirm the
   listener is closed). Never `pkill -f`, never `killall`.
4. **RFC1918 only.** No reseed, no public peer, no public NetDB. The lab has no route
   to the internet and must not acquire one.
5. **Nothing identity-bearing reaches the repository.** No keys, no seeds, no raw
   RouterInfos, no peer logs. Counts and transition names only - the same rule as
   every other lane (`AGENTS.md`, *Raw reference logs are never evidence*).

## 3. The ports and the profiles

Every node uses SSU2 UDP `19100` and NTCP2 TCP `19101` on its own address, with
`[network] network_id = 2` and `qualification_profile = "private_lan_qualification"`
on both transports. Node A additionally sets `[ssu2] publish_bound_address = true`
(Plan 546) and `[floodfill] enabled = true`; all three set `ssu2.peer_pool = true` and
`ssu2.peer_test = true`.

**Plan 557's `public_bind` / `public_dial` are not usable on this profile.** Both keys
are refused outside `controlled_loopback`, and `private_lan_qualification` is not it.
The LAN lab therefore exercises Plan 546's `publish_bound_address`, not Plan 557's
scope keys; measuring those needs a `controlled_loopback` node with `public_bind` set,
which is a different configuration and a different run.

Records are exchanged out of band: each node's `export/<router-hash>` is copied into
the peer's `netdb/routers/<router-hash>` under the **same** name, directories `0700`,
files `0600`. The loader derives its expected key from the file name.

## 4. The aarch64 build path, and why it is the constraint

The SBCs run arm64 binaries built by
`.github/workflows/build-i2pr-arm64.yml` (the logs of Plans 547-550 cite its artifacts).

From this workstation, cross-building is **not** available: the
`aarch64-unknown-linux-gnu` standard library is installed, but there is no
`aarch64-linux-gnu-gcc`, no `ld.lld`, and no aarch64 glibc sysroot, so linking fails
before it starts. Installing a cross toolchain (which needs root) is outside the
repository's routine-acceptance rules and would need its own plan.

Consequence: **a fresh aarch64 binary of a new tree requires the CI workflow**, which
needs the tree committed and pushed. Do not work around this by compiling on a node.

## 5. What the lab has measured, and what it cannot

Measured (see the diagnostics record and the Plan 550 closure): SSU2 and NTCP2 sessions
in both directions on every pair, a converged three-node mesh, and - with
`ssu2.peer_test = true` - the three-party peer test producing
`direct_reachability_confirmed` and the router's own reachability reaching `Reachable`
on an RFC1918 bind.

Measured on 2026-12-06, on the tree Plans 557-560 were closed against
([the three-node address-scope record](../../plans/diagnostics/2026-12-06-three-node-private-lan-address-scope-and-evidence.md)):
9 of 9 three-party peer tests confirmed across the three nodes in a 30-minute
window, and the **negative** results that matter more - the three operator keys
(`public_bind` on both transports, `publish_bound_address`) refused with exit 12
under `private_lan_qualification`, the capability letter withheld on the one node
that requests the floodfill role, and nothing logged on the two that do not.

What it cannot measure:

- **No floodfill.** `is_publicly_routable_host` refuses `is_private()`, so no node can
  advertise `f`, and a private LAN therefore has no publication target.
- **No `DeliveryStatus`, no T4, no ADR 0043 R2-LAN tier.** Those need a floodfill
  target; every lab publication ends `RefusedNoTarget`.
- **No stock-peer admission.** i2pd and Java I2P admission is the Plan 431/493 lane,
  and needs the pinned reference peers, not these nodes.
- **No public reachability claim, ever.** The addresses are RFC1918 and the publication
  path is lab-scoped by design.

## 6. Starting and stopping a node

```text
# on a node, from its home directory
i2pr check-config --config i2pr-lan.toml       # A;  -lan-b.toml on B, -lan-c.toml on C
nohup ./i2pr run --config i2pr-lan.toml > i2pr-run-<tag>.log 2>&1 &
pgrep -a i2pr                                   # note the exact PID
ss -lunp | grep 19100                           # the SSU2 listener

# stop: exact PID only
kill -INT <pid>
```

A staggered start is deliberate: it gives every dial a definite initiator, which is
what makes the `ssu2 peer pool tick` / `dial outcome` lines readable. A simultaneous
start makes "who dialled whom" unattributable.
