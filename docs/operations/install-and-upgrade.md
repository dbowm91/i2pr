# Install, upgrade and uninstall

This procedure installs a **loopback-only** i2pr router from source on a clean
Linux host. It requires no root-owned network capability, no namespace, no
container and no privileged port: the router binds only `127.0.0.1`/`::1`
unless an operator edits the configuration.

**i2pr is experimental.** It makes no anonymity or privacy claim and it is not
production-ready (`README.md`). Install it to run it, not to rely on it.

## 0. What you end up with

| Path | What it is |
| --- | --- |
| `/usr/local/bin/i2pr` | the router binary |
| `/usr/local/share/doc/i2pr/` | these documents |
| `/etc/i2pr/i2pr.toml` | the configuration (`packaging/i2pr.toml.example`) |
| `/etc/i2pr/anchors/` | the pinned reseed signer certificates you supply |
| `/var/lib/i2pr/` | identity and NetDB, `0700`, owned by `i2pr` |
| `/etc/systemd/system/i2pr.service` | the unit (`packaging/i2pr.service`) |

## 1. Build

```text
git clone <this repository> i2pr && cd i2pr
cargo build --locked --release -p i2pr-daemon
sudo install -Dm0755 target/release/i2pr /usr/local/bin/i2pr
sudo install -Dm0644 packaging/i2pr.service /etc/systemd/system/i2pr.service
sudo install -Dm0644 packaging/i2pr.toml.example /etc/i2pr/i2pr.toml
sudo install -Dm0644 docs/operations/install-and-upgrade.md \
     /usr/local/share/doc/i2pr/install-and-upgrade.md
```

The pinned toolchain is `1.95.0` (`rust-toolchain.toml`); the MSRV is `1.89`.
`--locked` is not optional: an unpinned build is not the build this tree
documents.

## 2. Service user and directories

```text
sudo useradd --system --home-dir /var/lib/i2pr --shell /usr/sbin/nologin i2pr
sudo install -d -m0700 -o i2pr -g i2pr /var/lib/i2pr
sudo install -d -m0755 /etc/i2pr/anchors
```

The unit also declares `StateDirectory=i2pr` with mode `0700`, so systemd
maintains `/var/lib/i2pr` for you; the command above only makes the ownership
explicit before the first start.

## 3. Configuration

`/etc/i2pr/i2pr.toml` ships as the **default posture written out**: every
listener disabled, every bind literal loopback. Validate it before you start:

```text
i2pr check-config --config /etc/i2pr/i2pr.toml
# configuration is valid; no network or persistent state was touched
```

Then decide, in this order, how far you want to go. Each step is opt-in and
each one is independently reversible.

1. **Identity.** Nothing else works without it:
   `sudo -u i2pr i2pr identity generate --config /etc/i2pr/i2pr.toml`.
2. **Reseed** (needs two HTTPS authorities and pinned DER anchors — see
   [`anchors/README.md`](../../anchors/README.md) and
   [`bootstrap-first-peers.md`](bootstrap-first-peers.md)). Without it the
   router runs, binds its listeners, and refuses to claim participation with
   the typed reason `no-peer-set`.
3. **SSU2** (`[ssu2] enabled = true`). The UDP transport is loopback-bound by
   default; it stays experimental and non-advertised.

Nothing in step 2 or 3 changes what the router *advertises*. `router.version`
is `0.9.62` and the support inventory's advertised count is zero.

## 4. Start and read the health

```text
sudo systemctl daemon-reload
sudo systemctl enable --now i2pr
sudo i2pr health --config /etc/i2pr/i2pr.toml
```

`health` is **offline**: it opens no listener, makes no network call and reads
only the configuration and the data directory. It reports counts and stable
labels:

```text
identity=present signing_type=... encryption_type=...
netdb_records=0
reseed_anchors configured=0 verified=0 refusals=none
participation=refused reason=no-peer-set remedy="configure at least one pinned reseed anchor and run the router once" validated_peers=0
listener ssu2 enabled=false loopback=true
listener ntcp2 enabled=false loopback=true
listener sam enabled=false loopback=true
listener i2cp enabled=false loopback=true
listener i2pcontrol enabled=false loopback=true
listener console enabled=false loopback=true
listener service-tunnels enabled=false loopback=true
non_loopback_binds=0
```

It exits `0` whenever the router **can run**, which is the only thing the
command treats as a failure condition. A missing identity exits `41`. An empty
peer set does **not** fail: a router that has not reseeded yet is expected to
look exactly like that, and the line above says why.

`non_loopback_binds` is the assertion this procedure exists to make visible:
if it is not `0`, something in the configuration is not loopback and an
operator decided that.

## 5. Upgrade

```text
sudo systemctl stop i2pr
cargo build --locked --release -p i2pr-daemon
sudo install -Dm0755 target/release/i2pr /usr/local/bin/i2pr
sudo i2pr check-config --config /etc/i2pr/i2pr.toml
sudo systemctl start i2pr
```

`check-config` runs **between** the binary swap and the start, so a schema
change is reported to the operator instead of appearing as a restart loop. The
unit's `Restart=on-failure` plus `StartLimitBurst=3` stop a bad configuration
after three attempts.

The data directory format is not migrated in place: if a release changes an
on-disk format it says so in its own closure record, and the upgrade procedure
for that release names the step.

## 6. Uninstall

```text
sudo systemctl disable --now i2pr
sudo rm /etc/systemd/system/i2pr.service
sudo systemctl daemon-reload
sudo rm /usr/local/bin/i2pr
```

**`/var/lib/i2pr` and `/etc/i2pr` are deliberately left in place.** They hold
the router identity, pinned anchors and peer records; deleting them silently
would destroy an identity the operator may still need, and deleting them on an
operator's behalf is not this procedure's job. Remove them yourself, in that
order, once you are sure:

```text
sudo ls -la /var/lib/i2pr /etc/i2pr        # look first
sudo rm -r /var/lib/i2pr /etc/i2pr         # only if you mean it
sudo userdel i2pr
```

## 7. What this procedure does not install

- No non-loopback listener, no TLS termination for a client protocol, no
  reverse proxy, no published port.
- No container image, no distribution package, no `curl | sh` installer.
- No metrics endpoint. `i2pr health` is the operator's surface, and the console
  is read-only, loopback-only and disabled by default.

### Isolated SSU2 hybrid handshake qualification

Only for local interoperability testing, a single loopback address family can
select an explicit handshake IP packet ceiling (1280–1500 bytes):

```toml
[ssu2]
enabled = true
bind_ipv4 = "127.0.0.1"
bind_ipv6 = ""
pq_hybrid_enabled = true
qualification_mtu = 1500
```

For IPv6 use `bind_ipv4 = ""` and `bind_ipv6 = "::1"` instead. Leaving the
ceiling unset retains the existing 1280-byte default. This control is not
a public or LAN MTU setting. It refuses public, relay, advertisement, floodfill
and composed NTCP2 configurations; the ordinary public ceiling stays 1280.
It affects handshake capacity only, not data-phase datagram size. The signed
local SSU2 record names the bound family and configured ceiling, but a
separate peer may offer a smaller ceiling; the handshake selects accordingly.
