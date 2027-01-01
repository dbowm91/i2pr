# Plan 670 — independent authenticated I2PControl reference client

## Objective and readiness
Provide a real, read-only, standalone wire client reusable as an acceptance
reference for an interchangeable future router console. Baseline
`483d598126bab163eb6aa4833e2ac2e3ff4270fd`: the exact five-method contract,
API 1 vocabulary and canonical selectors are defined by `i2pr-i2pcontrol`;
Plans 356–358 qualify the embedded UI principal. The embedded console is
not permitted to own an external connection under AGENTS.md, so this
independent tool does not change it.

## Invariants and scope
No router state imports, workspace member/dependency, production listener,
public I2P/interop experiment, external credential, TLS bypass, implicit
plaintext, redirect or fallback. Existing console trust boundaries and
protocol/support claims remain unchanged. Only explicit endpoint with literal
address, CA and hostname; named read-only requests, explicit unsupported
mutation. Password and token in process memory only. HTTP and JSON limits,
unique IDs, bounded total deadline, token renewal at most once on explicit
invalid/expired token. No renewal for arbitrary errors. Do not log peer error
text or credentials.

## Work and verification
Implement a standalone stdlib reference client outside the Rust workspace,
test it across a real certificate-verified private loopback HTTPS fixture
with positive and negative certificate, token, request, framing, correlation,
timeout and redaction checks. Invoke the exact same client against an isolated
real I2PR TLS listener with disposable operator-trusted certificate and
synthetic password in the existing native I2PControl test binary. Document
operator usage, explicit compatibility limits and future Rust integration.
No production change or protocol claim.

```sh
python3 -B -m unittest discover -s tools/i2pcontrol-client -p 'test_*.py' -v
cargo fmt --all -- --check
cargo test --locked -p i2pr-daemon --test i2pcontrol_base standalone_reference_client_uses_actual_i2pcontrol_tls_listener -- --exact
```

Acceptance: actual loopback fixture positive/authentication refusal/verified
TLS/renewal/timeout/framing/correlation/no secret reflection, actual I2PR
listener version and BOB reads through the standalone client, ordinary CI,
no workspace/runtime or advertised support change. Closure must record
executed exact head and test results; never infer stock-router interoperability
from synthetic or I2PR-only evidence. Stop on an unqualified external endpoint
or missing TLS trust; preserve the active plan until its specified gates pass.
Stock Java/i2pd external qualification and final Rust transport/UI remain
successor scopes.
