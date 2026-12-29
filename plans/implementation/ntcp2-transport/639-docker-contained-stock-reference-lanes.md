# Plan 639 — isolated Docker stock NTCP2 reference qualification

## Scope and authority
Separate, explicitly opt-in safety confinement for Plan634/606 WP4 after
Plan636's native user-namespace capability check refused execution on the
available runner. This is not an automatic fallback, retry of the denied
namespace, or an attempt to change host permissions. Use only the documented
ordinary Docker CLI on a GitHub-hosted Linux VM with a working daemon already
available to the runner. If unavailable, stop before any reference invocation;
do not use a privileged container, sudo, host mounts, Docker socket mounts,
host network, or another containment workaround.

GUARDRAILS.md prohibits containers/namespaces for routine acceptance. This
lane is the explicitly separate safety confinement for independently pinned
stock references, solely to prevent unintended public traffic. No change to
routine gates, product source/wire/defaults, stock reference source,
dependencies shipped by I2PR, or public/live qualification. The owner will
qualify the live network separately.

Freeze Plan636 blocked disposition baseline
`a25aa6e518cc3e59bef4319e54877878c7f5f946` (exact Plan634 product source
`ad0eb11a399d894740b4c61b5f2ff9caeb617bd6` plus documentation/tooling only).
No merge or protocol support promotion.

## Reproducibility
The official Debian trixie-slim Docker Hub Linux/amd64 image is pinned by
manifest digest `sha256:110eb7328fd5fe79e6ffe98b9049db1d444f645f6978f5b3575aefdf998d4dea`
(index digest `sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979`).
The amd64 manifest bytes were retrieved from the official registry and
their SHA256 matched the pin. Build packages are resolved from the
authenticated Debian release archive/security snapshot 2026-12-21, with
exact critical OpenSSL 3.5.10-1~deb13u1, Boost 1.83.0-4.2, JDK
21.0.13.1+2-1~deb13u1 and Ant 1.10.15-1 versions. A snapshot or dependency
failure stops the build. No insecure package signature option.

Pinned Rust 1.95.0 compiler, stdlib and Cargo components are downloaded
with their official checksums. Product source is exported as a tracked Git
archive without checkout authentication data or host credentials. Build
the unchanged product using the lockfile. The exact stock i2pd 2.61.0 and
Java I2P 2.13.0 official annotated tag objects and peeled commits are
the same as Plan636. Build fresh, clean, unmodified stock source inside the
image network-enabled construction stage (code/package acquisition and
compilation only). No stock router binary is executed in that stage.
i2pd uses upstream GNU Make and checks the required cryptographic ELF imports
without execution. Java uses upstream Ant updater/preppkg bundled
gettext/getopt flags; manifest version and artifact digests are logged.
The runtime image contains its own built artifacts, source pin and Cargo
cache; nothing needs to be mounted from the host during fixtures.

## Native Docker containment
Documented basis:
- [GitHub-hosted runner execution](https://docs.github.com/en/actions/how-tos/manage-runners/github-hosted-runners/use-github-hosted-runners)
- [Workflow syntax](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) —
  job-container `options` does not support `--network`; this lane uses ordinary
  Docker CLI create/start.
- [Docker none network driver](https://docs.docker.com/engine/network/drivers/none) —
  networking stack isolated; loopback-only IPv4, no IPv6 loopback address
  expected.

The workflow only runs on its explicitly named branch or manual dispatch.
Require native Docker CLI/server availability without elevated host access.
Build a reference-specific image; create a new disposable container per
preflight and profile, with `--network none`, user 10001:10001, all
capabilities dropped, no-new-privileges, bounded pids/CPU/memory, no host
binds/volumes/devices/socket or host network/PID/IPC. Inspect those settings
and confirm the child has not started. Then run the retained Plan636
preflight within that exact container; verify distinct namespace, only
active loopback, no external/default routes and all capability sets empty;
prove bounded loopback TCP/UDP before executing any reference command.
A harmless preflight container runs first; each fresh application container
revalidates before any stock router or version probe.

Bound each profile, remove containers on timeout/failure, require actual
successful child exit and inside-preflight marker. If confinement fails,
refuse further stock launches. Never automatically try a different host
mechanism. No raw reference logs/uploads or persistent private state.

## Evidence and stop conditions
Local Plan636 preparation already proved both exact stock builds and
local product gates; its remote userns preflight failed closed without
stock execution. The Docker image manifest metadata and signed snapshot
package versions have been verified, not yet the Docker build/run.
This native Docker lane remains pending until both independently controlled
stock classical and hybrid product roles establish the retained authenticated
I2NP effects and key-agreement checks. A build, missing artifact, preflight
failure, or runtime failure is not independent interop proof. No retry of
an unchanged unavailable execution environment.

### First native Docker run and fixture startup correction

Exact head `27f2b4722dab720d2688cef3412759451a0af5b3`, run
[52620857684](https://github.com/dbowm91/i2pr/actions/runs/52620857684):
both exact stock builds and all same-container preflights passed. Each
classical/hybrid profile failed before any handshake: Plan468's I2PR
controlled floodfill activation timeout (both i2pd profiles) and Plan470's
I2PControl RouterInfo unavailable (both Java profiles). No authenticated
stock interoperation has been established.

The original harnesses start the candidate with an empty persistent NetDB,
then ask it to publish the floodfill RouterInfo *before* generating and
seeding its independent stock peer(s). Current `ParticipationPosture`
refuses an empty validated peer set, and controlled floodfill evaluation
requires `netdb_ready=participation.is_claimable()`. The fixture order
therefore cannot satisfy the existing gate. The corrective candidate
generates the unchanged, independently signed stock RouterInfo records
first, copies a stock peer through the ordinary persisted cache location,
then starts I2PR. Plan470 starts and stops the unseeded stock Java owner to
obtain this initial signed record, validates the exact copied bytes,
reuses the identical stock identity in the actual product phase, and
clears bootstrap-only protocol logs before the product phase. Plan468
moves its existing four independent stock owners' initialization before
the candidate launch and uses the first validated stock RI as the seed.
Both explicitly disable I2PR reseed and require a claimable validated
peer-set receipt. No role, publication, public reachability, stock
source, protocol, key-agreement, product effect or containment gate is
weakened. The seed receipt alone is not a handshake or a product receipt.
The next distinct contained run is pending.

### Corrected stock bootstrap result and frozen product successor

Exact corrected harness head `45240299d1d753d9b3bfe3f8843daede1ef4fb44`,
[run 52625965330](https://github.com/dbowm91/i2pr/actions/runs/52625965330):
all four signed stock-seed admission and same-container preflight receipts
passed. Java/classical had both authenticated classical key-agreement
directions, a successful stock StoreJob, accepted product DatabaseStore,
and correlated reply token; its dedicated initiator lookup did not submit
or correlate. i2pd/classical had four inbound links, four accepted stores,
four responses and four reply-token correlations, but outbound promotion
and dedicated lookup were missing. Both hybrid rows refused the signed
I2PR RouterInfo before handshake because its NTCP2 address omitted pq=4.

Plan641 independently corrected the controlled dual-loopback signer
(`f36ff5cd99d9a0671a10ff7e07c6c536306f6185`, exact tested tree
`7b6bf8699345b52cc3acc72d368b6287627c50b0`). Pinned Rust1.95 focused
signed RI test 1/1, posture/negative guards 28/28, whole workspace fmt,
and fresh actual local daemon I2PControl readout of classical and hybrid
signed floodfill RIs with an offline local signed seed passed. The new
contained candidate retains both original lane ancestry and this verified
product ancestry. The workflow explicitly checks that all product and build
files are byte-identical to the Plan641 source before creating the image.
No lookup owner/behavior, product-effect criterion, stock source pin,
public permission, containment, or role policy is changed. Independent
stock hybrid interoperation remains unqualified pending the distinct run.
