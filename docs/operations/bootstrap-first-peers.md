# Bootstrap: finding the first peers

This procedure gets a **fresh data directory** to a non-zero validated peer
set without copying any `RouterInfo` into `netdb/routers/` by hand, and it
tells you how to read the router's own answer when it cannot.

It does not flip any compiled default. `[reseed] enabled` is `false` unless a
configuration sets it (`crates/i2pr-daemon/src/config.rs`) and `reseed.sources`
is empty unless that configuration names sources, so `i2pr run` without this
configuration makes no reseed network call. The operator's public trial on
this workstation is a separate file,
[`public-trial/i2pr.toml`](public-trial/i2pr.toml): reseed, SSU2, and NetDB
are enabled there, floodfill stays off, and the compiled defaults stay off.

## 0. Two gates, not one

The router answers two different questions, and confusing them is the most
common way to misread the logs:

| Question | Read from | What a failure means |
| --- | --- | --- |
| Are my anchors usable? | `anchors_configured` / `anchors_verified` / `anchor_refusals` | You configured nothing, or the trust material is not what the rule requires |
| Do I have peers to participate with? | `record_count` and the `participation` line | The anchors worked but the network answered nothing usable, or the store rejected the records |

A non-zero anchor count does **not** make the router a participant. The
validated peer set does.

## 1. Pin at least one anchor

Follow [`anchors/README.md`](../../anchors/README.md). The short version:
a DER X.509 certificate whose single subject CN equals the configured
`signer_id` byte for byte, carrying an RSA key usable for RSA-SHA512, at most
64 KiB, as a regular non-symlink file.

Start from [`anchors/reseed-sources.example.toml`](../../anchors/reseed-sources.example.toml).

## 2. Pre-flight the anchors (offline)

```text
i2pr reseed-anchors verify --config /etc/i2pr/i2pr.toml
```

This loads and normalises the configuration exactly as `i2pr run` does, applies
the one admission rule, makes no network call and writes nothing.

- Success: `reseed anchors verified: N of M configured anchor(s) admitted`,
  exit `0`.
- Refusal: `reseed anchors refused: V of M configured anchor(s) admitted;
  reason(s) <label>x<count>,...`, exit `12` (`ConfigSemantic`).

The refusal labels and what each one means are in
[`anchors/README.md`](../../anchors/README.md). **Fix the anchor before you
start the router.** A refused anchor is not a network problem, and the
start-up log will report the same refusal with the same label.

## 3. Understand the acquisition path you are about to use

Be precise about what the daemon can reach today:

- **Online reseed** is the reachable operator path. The daemon fetches
  `…/i2pseeds.su3?netid=2` over HTTPS from each configured source, in order,
  under a **60-second total** and **20-second per-source** budget
  (`crates/i2pr-daemon/src/lib.rs`, `fetch_online_reseed`). It runs when the
  validated store is sparse. Every bundle whose signature verifies and which
  yields at least one RouterInfo is kept and ingested. The fetch stops once
  the stored records reach `netdb.min_router_infos`, and a pass that ends
  short of that minimum still keeps what it verified. Each kept bundle is
  verified again through the same trust set before it is written.
- **Online reseed therefore requires at least two distinct HTTPS
  authorities.** A configuration with one authority and one `url` is refused
  at parse time: `online reseed requires at least two independent HTTPS
  authorities` (`crates/i2pr-daemon/src/config.rs`). This is a deliberate
  availability floor, not a bug; do not work around it by duplicating a host.
- **Offline bundles are a library surface.**
  `bootstrap_with_offline_reseed` takes a single SU3 file path and is used by
  the test harness; **`i2pr run` does not supply it**, so an offline-only
  source list (`url` omitted) configures an anchor that is verified and then
  never used for acquisition. If you need an offline first-peer path from the
  command line, that is a new capability, not a flag.

## 4. Run the router

```text
i2pr identity generate --config /etc/i2pr/i2pr.toml   # once, on a fresh data dir
i2pr run --config /etc/i2pr/i2pr.toml
```

## 5. Read the two log lines

Start-up logs the pipeline result and the participation posture **together**,
because either alone is unactionable:

```text
INFO bootstrap pipeline completed state="..." record_count=... floodfill_advertisers=... reseed_attempts=... anchors_configured=2 anchors_verified=2 anchor_bundles_acquired=1 anchor_refusals=""
INFO the validated peer set is non-empty participation="claimable" validated_peers=...
```

or, when there is nothing to participate with:

```text
WARN the router will not claim network participation until it has a peer set participation="refused" reason="no-peer-set" remedy="configure at least one pinned reseed anchor and run the router once" validated_peers=0
```

`anchor_refusals` is `<label>x<count>` per distinct reason, or empty. No line
contains a path, a key, a peer hash or a certificate byte, by construction.

## 6. Diagnose a refusal

Read the two lines in order. The first row that matches is your answer.

| What you see | What it means | What to do |
| --- | --- | --- |
| `anchors_configured=0` | You configured no anchor, so there is nothing to acquire from | §1 |
| `anchors_verified=0` with a non-empty `anchor_refusals` | Every anchor failed the admission rule | §2; start with the label |
| `anchors_verified>0`, `anchor_bundles_acquired=0`, `record_count=0` | The anchors are fine; acquisition ran and nothing passed bounded verification | Check the HTTPS authority, its TLS root, and the log line `all configured HTTPS reseed sources failed bounded verification` |
| `anchor_bundles_acquired=1`, `record_count=0` | A bundle arrived and the store accepted nothing from it | The bundle's records are stale, mis-signed, or below the record ceiling; this is a bundle problem, not an anchor problem |
| `record_count>0` but `participation="refused"` | The store holds records the participation reader does not see | Do not hand-edit `netdb/`; re-run and check for a poisoned state, then report it |

## 7. Restart

A restart reuses the validated cold-start cache (Plan 432's property,
unchanged): the second run reaches the same peer set with
`anchor_bundles_acquired=0`, because the pipeline no longer reports `Empty`.
That is the expected shape, and the lane
`authorized_https_reseed_bootstraps_and_reuses_cold_start_cache` asserts both
halves.

## 8. What this does not claim

- **No public-network admission.** Two configured authorities are two
  authorities you trust; nothing here asserts the public I2P network will
  admit this router.
- **No stock-peer qualification.** Plan 493 owns the two-family participation
  matrix and remains environment-blocked.
- **No advertisement.** `router.version` stays `0.9.62`, the published
  RouterInfo and `caps` are unchanged, and the support inventory's advertised
  count stays zero. A validated peer set is a precondition to participating,
  not a capability claim.
- **No transit or floodfill implication.** A router that finds peers still
  refuses transit participation while its peer set is empty, and the
  floodfill role still needs `Reachable` reachability with three corroboration
  classes inside the observation TTL (Plan 552 names the lapsed class when it
  is withdrawn).

## 9. Publishing on a public dial

On a path where `ssu2.public_dial` is set, a handshake address that is
globally routable while the socket is bound to an address that is not is an
external candidate. It is not a firewalled verdict. A disagreement between
two addresses in the same scope still is. `ssu2.peer_test` confirms that
candidate before the router installs it as a direct SSU2 host. Until the
installed record has such a host, the publisher waits 10 seconds and does
not walk the fifteen-floodfill cycle. Floodfill stays off: the trial config
does not set `[floodfill] enabled`, `publish_bound_address`, or `advertise`.
