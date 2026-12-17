# Plan 587 — a shipped indexer page, retrieved from inside I2P

**Status:** blocked — `blocked-not-integrating`. Closure: `plans/closure/network-participation/587-status.md`. Plan 589 passed on the trial data directory. Plan 591 passed.
**Subsystem:** network-participation. **Classification:** capability.
**Registered:** 2026-12-09. Reframed the same day: the far end is a subscription Java I2P 2.13.0 ships, not a destination the operator invents for the run. Blocked 2026-12-11 until the router integrates and a stream survives a dropped tunnel. Ready 2026-12-11: Plan 589 passed.
**Depends on:** Plan 586 passed. Plan 589 passed, on the same data directory. Plan 591 passed, so a tunnel drop retries inside the fetch. The address book and Streaming already have local owners. Plan 577 is not a dependency. Plan 435 stays blocked. Plan 590 is not a dependency. Transit stays off.
**Posture:** Public I2P. The indexer is a destination already published on the network. This plan does not run that router and does not host that destination.

## 1. Objective

This router resolves a subscription hostname that Java I2P 2.13.0 ships, looks up that destination's LeaseSet through its own tunnel, and retrieves the subscription page over Streaming. The page is an HTTP 200 whose body contains at least one valid hosts line. The tunnel's first hop is NTCP2.

## 2. Why ready

Plan 586 stored and fetched this router's own LeaseSet through an NTCP2 tunnel. The address book already validates `.i2p` subscription URLs and `hostname=destination` bodies. Java I2P 2.13.0, commit `9134f808337b401e8e53c73734c81fab04280c9d`, names the subscriptions a fresh router writes:

- `apps/susidns/src/java/src/i2p/susi/dns/SubscriptionsBean.java` sets `DEFAULT_SUB` to `http://i2p-projekt.i2p/hosts.txt` and `http://notbob.i2p/hosts.txt`. That is the list a new console stores.
- `apps/addressbook/java/src/net/i2p/addressbook/Daemon.java` sets `DEFAULT_SUB` to `http://i2p-projekt.i2p/hosts.txt` only. `OLD_DEFAULT_SUB` is `http://www.i2p2.i2p/hosts.txt`.
- `stats.i2p/cgi-bin/newhosts.txt` is help-page text, not the default list.
- `installer/resources/subscriptions.txt` is absent at this pin.

`notbob.i2p` and `i2p-projekt.i2p` are also entries in `installer/resources/hosts.txt` at that pin. Those two lines are the seed. The library does not contain them.

## 3. Current implementation evidence

`crates/i2pr-daemon/src/addressbook.rs` owns the book. `crates/i2pr-daemon/src/addressbook_fetch.rs` fetches only through an explicit loopback HTTP proxy. The public trial binds a non-loopback SSU2 address, and the service-tunnel owner refuses that bind, so an HTTP client tunnel is not the path for this run. `crates/i2pr-daemon/src/trial_destination.rs` is the in-process destination that passed Plan 586. That destination opens the stream. Historical Streaming passes used a router the lab started. Those files are not this plan's evidence. A clearnet copy of `hosts.txt` is the seed, not the retrieved page.

## 4. Invariants

1. **The subscription list is the one Java ships.** The trial overlay names the two `SubscriptionsBean` URLs. Empty means this run fetches nothing. The library hardcodes neither URL nor destination.
2. **The seed is not the page.** The two matching lines from the pinned `hosts.txt` may be placed in an operator file outside git so the router can resolve the names. Vendoring that file, or committing either destination, is a stop. A clearnet GET of the page does not pass.
3. **The page comes through our tunnel.** The request is an origin-form GET on a Streaming connection to the resolved destination. The first hop of that tunnel is NTCP2. A direct clearnet socket, a resolver, or an HTTP proxy to the indexer does not pass.
4. **One retrieved page is enough.** Both shipped indexers are attempted. The pass is one HTTP 200 body with at least one valid hosts line. The evidence names which indexer answered, as `notbob` or `i2p-projekt`.
5. **The book stays bounded.** At most 1000 valid lines from the page are ingested. A full mirror of the public book is not the pass.
6. **The window starts after integration.** Plan 589's facts hold in this process before the first indexer lookup: the loaded identity matches `router.identity`, the cache was reloaded, an exploratory tunnel is installed, and at least 3 floodfills were stored that were not in the post-load snapshot. Exploration stays on. The early stops in Plan 589 apply until that gate holds. A completed walk before the gate is not `page-not-retrieved`.
7. **A search reply is this lookup's only when the key matches.** An exploratory search reply is not queued as the indexer reply. Every recovered `DatabaseStore` logs its store type. A classic LeaseSet whose key is the destination hash completes the lookup. A LeaseSet2 does too. Any other type is logged and does not complete it.
8. **A dropped tunnel retries.** Plan 591's budget applies. One drop inside the deadline is not a failed page. The fourth drop, or the deadline, ends the attempt.
9. **A finished walk is an answer.** After the gate, a lookup that has queried the closest floodfills and received only search replies for that destination hash is `page-not-retrieved`. Staying up longer does not change it. Java I2P 2.13.0 and i2pd 2.61.0 send a store when they have a current LeaseSet and a search reply when they do not. Reply encryption is not required for that tunnel reply.
10. **Nothing is advertised.** No `caps=f`. `router.version` stays `0.9.62`. SAM, I2CP, the console, and service tunnels stay loopback and off. Transit stays off on this process. The NAT bind is not published. The loopback-only rule on the service-tunnel SSU2 owner is not weakened to make an HTTP proxy reach this bind.

## 5. Scope

### 5.1 In scope

- Optional `[addressbook]` subscriptions, a seed file, and an optional loopback proxy. Defaults empty. Subscriptions with the book disabled are a parse error.
- Seeding only the hostnames those subscriptions name, into the router book.
- One in-process GET per configured subscription, stopping after the first page that passes.
- A checker and a sanitized evidence file. The tooling row lands with the script.

### 5.2 Out of scope

- Hosting an indexer.
- SAM STREAM or an HTTP client tunnel as the client.
- The outproxy, a general web client, or fetching `stats.i2p`.
- Transit participation on the same process. Plan 588 is a later window.
- Ingesting a hosts file larger than the book's existing entry cap.

### 5.3 Explicitly refused

- A destination hash in `crates/` or in a fixture the test treats as the live indexer.
- Copying `installer/resources/hosts.txt` into git.
- Treating the seed file, or a clearnet download of it, as the retrieved page.
- Removing the non-loopback refusal in the service-tunnel SSU2 owner.
- Starting i2pd, Java I2P, or a second i2pr so the indexer answers.

## 6. Required production changes

`[addressbook]` gains `subscriptions`, `seed_file`, `proxy_host`, `proxy_port`, and `lookup_timeout_secs`. All default off. When subscriptions are set, the trial destination resolves each host from the router book, looks up the LeaseSet, and sends `GET {path}` with that host. It logs `indexer page retrieved` with the short indexer token, status, body size, valid-line count, an 8-character destination prefix, and the first-hop transport. A hop that is not NTCP2 is logged and is not that line. No new crate and no new dependency.

## 7. Work packages

1. **WP1 — the book accepts the shipped URLs and a seed of those hosts only.**
2. **WP2 — the trial destination retrieves one page and logs the sanitized line.**
3. **WP3 — the checker.** Requires `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `entries` at least 1, `first_hop_transport=ntcp2`, an 8-character prefix, and one of the two indexer tokens.
4. **WP4 — the lookup is attributable.** Log the store type of every recovered DatabaseStore. Ingest a search reply only when its key is the destination hash. A matching classic LeaseSet completes the lookup.
5. **WP5 — one run.** Wait until Plan 589 and Plan 591 have passed. The overlay enables the book, the two URLs, the seed file, the trial destination, and exploration. The integration gate holds before the first lookup. Transit stays off. The committed trial file stays unchanged.

## 8. Failure, cancellation, restart and contention semantics

**Failure.** An early integration stop is that stop, not `page-not-retrieved`. The book refusing the seed is `addressbook-inactive`. Subscriptions that match no seed line are `indexer-not-resolved`. After the gate, a finished walk with only matching search replies, or a fetch that ends with no HTTP 200 and a valid hosts line, is `page-not-retrieved`. A page whose first hop is not NTCP2 is `first-hop-not-ntcp2`. Each is a blocked close of that kind. None of them authorizes hosting the indexer or fetching the page on the clearnet.

**Cancellation.** Shutdown aborts the stream. Bytes that arrive after cancel do not count.

**Restart.** One process per attempt. The indexer is not restarted by us.

**Contention.** One destination, one stream at a time. A quiet indexer is skipped. The pool is not resized.

## 9. Compatibility and migration

No Streaming wire change. An empty subscription list preserves today's trial, which opens no indexer stream. The committed trial file does not enable the book. The remote indexer sees an ordinary Streaming GET from a destination it can reach.

## 10. Required tests

- A subscription URL that is not an `http(s)` `.i2p` host is rejected, and subscriptions with the book disabled are rejected.
- A seed file installs only hostnames that match a configured subscription.
- The HTTP view waits for a declared body, and a non-200 status does not keep that body.
- The bounded copy keeps valid hosts lines and stops at the entry cap.
- The request carries the subscription host and path.
- The checker rejects a missing page, a non-NTCP2 hop, a URL, a full hash, and a LAN token.

## 11. Verification commands

```text
cargo test --locked -p i2pr-daemon --lib indexer_page -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib indexer_seed -- --test-threads=1
cargo test --locked -p i2pr-daemon --lib addressbook_subscriptions_require -- --test-threads=1
bash scripts/check-public-join-indexer-page-evidence.sh --self-test
```

The live command is one public-trial process with an uncommitted overlay. The seed file is outside the repository.

## 12. Documentation

The trial README states that the committed file leaves the address book off, and that a run which fetches a subscription names the two shipped hosts in an overlay plus a seed file outside the tree. The tooling inventory gains the checker row. No inventory advertisement.

## 13. Acceptance criteria

`tier=ntcp2-indexer`, `integration_gate=1`, `page_retrieved=1`, `http_status=200`, `entries` at least 1, `body_bytes` at least 1, `first_hop_transport=ntcp2`, `indexer` of `notbob` or `i2p-projekt`, `destination_prefix` of 8 lowercase hex characters, `sam_listener=0`, `i2cp_listener=0`, `floodfill_enabled=0`, `local_caps_f=0`, `published_lan_host=0`, `second_router=0`, `shutdown=1`.

## 14. Stop conditions

- Plan 586, Plan 589, or Plan 591 has not passed.
- The first lookup is sent before the integration gate holds.
- The indexer is a process this plan started.
- A destination hash is committed in a crate or a fixture.
- The pinned hosts file is vendored into git.
- The service-tunnel loopback bind check is removed or bypassed.
- Transit or `caps=f` is enabled on the process that fetches the page.
- The clearnet seed download is written up as the retrieved page.

## 15. Closure evidence required

One sanitized file under `docs/operations/public-trial/`. It names the indexer token and the counts above. It does not contain a URL, a full hash, the hosts body, or the seed. A blocked close names which acceptance fact was missing and does not add a local indexer as the remedy.

## 16. Handoff notes

The fetch owner is `crates/i2pr-daemon/src/destination_streaming.rs` (`run_indexer_page`). The book owner is `crates/i2pr-daemon/src/addressbook.rs`. The trial owner is `crates/i2pr-daemon/src/trial_destination.rs`. Keep SAM and service tunnels out of the path. After a pass, Plan 588 is a separate process with transit on and this fetch off.
