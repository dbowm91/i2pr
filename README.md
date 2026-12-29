# i2pr

An experimental I2P router written in Rust. **Not production-ready.** It makes no
anonymity, privacy, or censorship-resistance guarantees. Do not use it for
security-sensitive traffic.

Protocol support is incomplete. Local tests and scoped interoperability results
do not establish general router compatibility. Experimental service and control
interfaces are disabled by default. NTCP2 remains experimental and
non-advertised.

## Quickstart

Requires Rust 1.95.0, pinned by `rust-toolchain.toml`.

### 1. Build

```sh
cargo build --locked -p i2pr-daemon --bin i2pr
./target/debug/i2pr --help
```

The executable is `i2pr`; the crate is `i2pr-daemon`.

### 2. Configure local state

Create `config.toml` with the minimum required settings:

```toml
schema_version = 1

[router]
data_dir = "/absolute/path/to/i2pr-state"
```

Replace the example with an absolute path you own. Relative `data_dir` values
resolve from the process working directory, not from the config file. Create the
directory and restrict its permissions before generating an identity:

```sh
mkdir -p /absolute/path/to/i2pr-state
chmod 700 /absolute/path/to/i2pr-state
```

### 3. Validate and create an identity

```sh
./target/debug/i2pr check-config --config config.toml
./target/debug/i2pr identity generate --config config.toml
./target/debug/i2pr identity inspect --config config.toml
```

Identity inspection reports public algorithm information and never prints
private material.

### 4. Dry-run or start

```sh
./target/debug/i2pr run --dry-run --config config.toml
./target/debug/i2pr run --config config.toml
```

The dry run does not touch the network or persistent state. A normal run stays
in the foreground until stopped. Optional listeners such as SAM, I2CP,
I2PControl, service tunnels, and the console are disabled by default.

Exit codes: `0` success, `10` config unreadable, `11` bad TOML/schema, `12` config
semantically invalid (including a refused reseed anchor set), `20` capability not
in this milestone, `30` identity storage, `41` missing or invalid identity (also
`i2pr health`), `46` supervisor terminated. Full set in
`crates/i2pr-daemon/src/error.rs`.

## Test a local SAM connection

On macOS or Linux, the standalone example starts an ephemeral loopback SAM
listener without requiring a router config or identity:

```sh
cargo run --locked -p i2pr-daemon --example sam_loopback_listener -- --port 0
```

It prints the selected port as JSON. In another terminal, replace `61008` with
that port and send a SAM 3.1 test sequence:

```sh
printf 'HELLO VERSION MIN=3.0 MAX=3.1\nSESSION CREATE STYLE=STREAM ID=demo DESTINATION=TRANSIENT\nNAMING LOOKUP NAME=ME\n' | nc 127.0.0.1 61008
```

This harness example tests the local SAM command path. It skips normal router
startup and is not evidence of router-to-router communication. The router also
has an experimental SAM 3.3 PRIMARY/subsession profile. It is loopback-only,
disabled by default, and not advertised for public or remote-router use.

## Install, bootstrap and health

| What you want | Where it is |
| --- | --- |
| Install, upgrade, uninstall a loopback-only router | [`docs/operations/install-and-upgrade.md`](docs/operations/install-and-upgrade.md) |
| Find the first peers without hand-copied records | [`docs/operations/bootstrap-first-peers.md`](docs/operations/bootstrap-first-peers.md) |
| Pin the reseed signer certificates | [`anchors/README.md`](anchors/README.md) |
| Read the router's health offline | `i2pr health --config <cfg>` (no listener, no network call) |
| Pre-flight the anchors offline | `i2pr reseed-anchors verify --config <cfg>` |
| Report a vulnerability | [`SECURITY.md`](SECURITY.md) |
| What fuzzing does and does not run | [`docs/operations/fuzzing.md`](docs/operations/fuzzing.md) |

`packaging/` carries the service unit and the example configuration; both are
checked on every floor run by `scripts/check-packaging-boundary.py` and
`crates/i2pr-daemon/tests/packaging_smoke.rs`. The example is the **default
posture written out**: every listener disabled, every bind literal loopback.

## Other experimental features

- The router console is read-only, loopback-only, disabled by default, and
  non-advertised.
- The managed application runtime is disabled by default. Applications require
  explicit offline trust and policy grants. `UnsafeDirect` has ordinary host
  networking without a sandbox and requires explicit acknowledgement. The
  `Secured` profile is limited to qualified Linux x86_64 and aarch64 hosts
  running static native ELF executables; before the in-place exec it installs
  Landlock ABI v3 filesystem rules, `no_new_privs`, a default-kill seccomp
  policy, and hard address-space/open-file limits. It denies direct networking,
  process inspection, and process creation; unsupported hosts or incomplete
  setup fail before exec, and the profile must not be extended to dynamic
  loaders, threads, subprocesses, or broader host filesystem access without a
  new plan and qualification. A broken manager degrades the app runtime and
  nothing else: the router stays up and reports ready.

See the [protocol support summary](docs/protocol-support.md) for current evidence
and limitations. The [architecture overview](docs/architecture.md),
[per-crate deep dives](docs/architecture/), and
[security model](docs/security-model.md) describe internal boundaries. See
[`SECURITY.md`](SECURITY.md) for vulnerability reporting,
[`docs/operations/`](docs/operations/) for operating the router, and
[`docs/architecture/tooling.md`](docs/architecture/tooling.md) for scripts,
fixtures, evidence lanes, and CI. Architecture decisions are in
[`docs/adr/`](docs/adr/) (ADR 0000–0044).

## Repository layout

30 crates under `crates/` plus the non-production `tools/i2pr-interop` launcher
— 31 workspace members, a figure derived by
`scripts/check-tooling-inventory.py` rather than counted by hand.
`i2pr-testkit` holds deterministic fixtures and no production crate may depend
on it. `i2pr-runtime` is the sole runtime owner for the router's own services;
`i2pr-daemon` is the composition root and names Tokio directly,
`i2pr-appd`/`i2pr-apphost` own a runtime for their own process lifecycle only,
and `i2pr-app-fixture`/`tools/i2pr-interop` are evidence tooling.
`i2pr-api`, `i2pr-i2pcontrol`, `i2pr-addressbook`, `i2pr-console`, and
`i2pr-service-tunnels` are runtime-neutral by construction — `i2pr-console`
also owns no socket at all, so the daemon hosts its loopback listener. Crate
index and enforced dependency allowlist: [`docs/architecture/`](docs/architecture/).

## Development

```sh
cargo fmt --all --check
cargo check --locked --workspace --all-targets
cargo test --locked --workspace --all-targets -- --test-threads=1
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
```

Use `--test-threads=1` for the `i2pr-daemon` and `i2pr-runtime` loopback suites.
The full routine floor and evidence checks are listed in [`AGENTS.md`](AGENTS.md).
See [`CONTRIBUTING.md`](CONTRIBUTING.md) before making changes.

## License

i2pr is licensed under the [MIT License](LICENSE). The project remains
clean-room, and its provenance rules still apply to reused material. See
[`GUARDRAILS.md`](GUARDRAILS.md).
