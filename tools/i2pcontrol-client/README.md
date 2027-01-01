# Standalone I2PControl reference client

A command-line read-only client for the canonical API 1 JSON-RPC 2.0 control
surface. It runs outside the router and accesses only the ordinary authenticated
HTTPS I2PControl endpoint. It is not the router's embedded browser console or
the final Rust console transport. No router internals, AppHost capability,
Python package dependency or background process is required.

Example using a separately provisioned trust anchor and configured listener:

```sh
python3 tools/i2pcontrol-client/i2pcontrol_client.py \
  --connect-ip 127.0.0.1 --port 7650 --tls-name localhost \
  --ca-file /path/to/operator-trusted-ca.pem RouterInfo i2p.router.version
```

The command prompts for the service password with no echo. The certificate
must validate against the specified CA and TLS identity; the connection uses
only the configured literal IP even if the TLS identity is a DNS name. A
managed self-signed identity must be independently authenticated and explicitly
trusted; the client does not retrieve or accept a certificate automatically.
No ordinary DNS, proxy environment, redirects, insecure TLS, plaintext fallback,
or remote configuration change is used. The password and token remain
process-local; Python cannot guarantee wiping immutable strings on close.

`RouterInfo` exposes the six overview selectors and the canonical six address
book read selectors listed in the client. `ClientServicesInfo` accepts the six
canonical service names. `TunnelManager` permits only `Action=get` for a single
explicit name. The `AddressBook` method mutates state and is refused locally;
read address books through the RouterInfo selectors instead. Unknown methods
and invalid selectors are not synthesized or tried elsewhere. Incomplete
responses remain incomplete, rather than fabricated default values. Internal
errors are not treated as successful or unsupported capability results unless
the peer supplies a recognized unavailable indication.

The wire contract: API 1 Authenticate, numeric unique IDs per client, exact
correlation, one in-memory token per endpoint, at most one reauthentication
and retry of a read-only request following explicit invalid/expired token,
no transport retry, shared monotonic deadline across the whole operation.
HTTP/1.1 length-delimited or bounded chunked response bodies, no redirects,
trailers or compression. The response head is capped at 16 KiB and body at
1 MiB; no batch or notification is accepted. Errors are fixed categories
and do not echo peer messages or credential values. This is a reference
for the future Rust console transport rather than a permanent subprocess
dependency.

Verify locally with Python 3.10+ and OpenSSL for disposable test certificates:

```sh
python3 -B -m unittest discover -s tools/i2pcontrol-client -p 'test_*.py' -v
cargo test --locked -p i2pr-daemon --test i2pcontrol_base \
  standalone_reference_client_uses_actual_i2pcontrol_tls_listener -- --exact
```

The test server is a controlled TLS fixture, and the native witness invokes
the same client against a standalone I2PR API listener with an explicit
disposable certificate. No full router, external router, public peer or real
credentials are involved. Stock Java/i2pd endpoint behavior and a standalone
Rust UI remain separate qualification work.
