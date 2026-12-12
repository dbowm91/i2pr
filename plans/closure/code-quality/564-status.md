# Plan 564 — the agent docs match the tree, and a guard keeps them matching

**Closure record.** The plan of record is
`plans/implementation/code-quality/564-agent-docs-accuracy-and-leanness.md`.

## Status

Plan 564 is **closed**. `AGENTS.md` is **330 lines** — its stated target — with no
constraint traded away, and the claims that were false are corrected rather than
softened. Two guards now make a false claim fail instead of ageing quietly.

## What the plan closed

- **`AGENTS.md` 368 → 330.** The cuts were narrative and duplication: the floor
  rationale went from eleven paragraphs to eight behind a status pointer, the
  bash-3.2 list became a table, and the startup-readiness history became a pointer.
- **The duplicated routine-floor command list in `tooling.md` (37 lines) is now a
  pointer to `AGENTS.md`.** A second copy of that list was already wrong and is a
  permanent drift source; deleting it removes the drift, not the content.
- **`check-doc-paths.py` (new).** Resolves every backticked repository path in 37
  documents — 426 references — with a fixed, visible exemption marker list for the
  sentences that correctly say a path is *absent*, so five deep-dives that record
  "there is no `crates/x/tests/`" do not have to lie. `--self-test` carries a
  no-false-positive arm; a live negative control against a temp tree exits 1 naming
  the document and line.
- **`check-skill-claims.py` (new).** The same path rule over the skill bundles, plus
  a refusal of the `active_plan`/`next_executable_plan` state mirrors and a
  frontmatter contract (`name` must equal the directory).
- **Both are registered** in `tooling.md`, the `AGENTS.md` floor, and every derived
  count, so `check-tooling-inventory.py` re-derives them.

## What the plan did not close

- **Two out-of-scope accuracy defects are recorded, not fixed.**
  `AGENTS.md`'s outproxy bullet and `docs/architecture/i2pr-service-tunnels.md:1045,1148`
  both say no HTTP/SOCKS handler consults the outproxy provider, while
  `outproxy_route.rs` has callers and `check-outproxy-request-path.sh` passes. They
  sit outside this plan's declared scope and need their own owner.
- **The full floor was not re-run** as part of this plan; it is a docs-plus-two-guards
  change, and the guards it adds are now part of the floor for every later run.

## Commits

`0378e57c` — the doc corrections and both guards.

## Evidence

```text
python3 scripts/check-doc-paths.py --self-test   exit=0
python3 scripts/check-doc-paths.py               exit=0  (every documented path exists)
python3 scripts/check-skill-claims.py            exit=0
python3 scripts/check-tooling-inventory.py       exit=0  (every published figure matches)
python3 scripts/check-comment-hygiene.py         exit=0
python3 scripts/check-plan-registry-drift.py     exit=0
cargo fmt --all --check                          exit=0
wc -l AGENTS.md                                  330
```

The doc-path guard's own negative control, run independently: a temp tree naming
`scripts/check-does-not-exist.sh` exits 1 with
`AGENTS.md:1: names a path that does not exist`.

## Limitations

- The exemption marker list (`there is no`, `not on disk`, `pruned`, `absent`,
  `does not exist`, `removed`) would mask a genuinely missing path on a line that
  uses one of those phrases. The list is visible in the script and pinned by the
  self-test.
- `check-doc-paths.py` reads backticked paths only. A path written as prose is not
  checked.

## Roadmap disposition

564 is **closed**. Plans 565–568 remain registered.

## Addendum — 2026-12-08 audit (Plan 569)

Appended after the record was closed; no existing line above was changed.

- **`0378e57c` fixed the `AGENTS.md` bullet.** The "did not close" section says
  `AGENTS.md` and `docs/architecture/i2pr-service-tunnels.md` both still claim no
  HTTP/SOCKS handler consults the provider. The commit replaced the `AGENTS.md` sentence,
  and the replacement is true: `open_client_route` is called at
  `crates/i2pr-daemon/src/service_tunnels_http.rs:488,1015` and
  `crates/i2pr-daemon/src/service_tunnels_socks5.rs:945`.
- **The deep-dive defect was four passages, not two.** `:682-687`, the reachability
  paragraph near `:500`, `:1045` and `:1148` all claimed no request path consulted the
  provider. `:1148` is a different false claim — it said Plan 342 remains registered,
  while `plans/registry.md:357` records 342 as a scoped pass with all four request paths
  wired. Plan 569 corrected all four and left the capability position unchanged: loopback
  evidence only, no advertisement, Plan 327 still blocked on live-failover and restart.
- **The registry row was corrected** to match, and the "recorded, not fixed" sentence no
  longer names `AGENTS.md`.

