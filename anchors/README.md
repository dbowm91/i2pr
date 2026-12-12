# Reseed anchors

This directory is where an operator pins the SU3 signer certificates that the
router's reseed trust set verifies. **The tree ships the layout, the admission
rule and the pre-flight; it does not ship third-party trust material.** This
repository cannot verify a certificate it did not pin, so shipping one would be
a claim dressed as a file. The operator supplies the DER bytes and records the
hash they came from (Plan 551, §6 and §16).

## What is here

| Path | What it is |
| --- | --- |
| `README.md` | This layout, the admission rule and the pinning procedure |
| `reseed-sources.example.toml` | The `[reseed]` block to copy, with `certificate_path` pointing into this directory |
| `<signer-id>.der` | **You supply this.** One DER X.509 certificate per configured `signer_id` |

No `.der` file in this directory is committed. `.gitignore` is not involved:
there is simply nothing here to commit until an operator pins something, and a
pinned anchor belongs to a deployment, not to the repository.

## The admission rule

There is exactly **one** rule, `verify_anchor_certificate` in
`crates/i2pr-daemon/src/bootstrap.rs`. The operator's pre-flight and start-up
trust-set construction both call it, so they can never disagree. In order:

| # | Condition | Refusal label |
| --- | --- | --- |
| 1 | `signer_id` is non-empty and at most 256 bytes | `signer-id-invalid` |
| 2 | `certificate_path` resolves to a regular, non-symlink file of at most 64 KiB | `not-a-bounded-regular-file` |
| 3 | the file opens and reads | `unreadable` |
| 4 | the bytes are non-empty, at most 64 KiB, and parse as DER X.509 | `empty-or-oversize`, `unparseable` |
| 5 | the subject carries exactly one CN, and it equals `signer_id` **byte for byte** | `common-name-mismatch` |
| 6 | the certificate carries an RSA key usable for RSA-SHA512 | `unusable-signing-key` |
| 7 | no two sources name the same `signer_id`, compared case-insensitively | `duplicate-signer-id` |

PEM is not accepted. Convert it yourself (`openssl x509 -outform der`) and
verify the result against the hash you were given.

## The pre-flight

```text
i2pr reseed-anchors verify --config /etc/i2pr/i2pr.toml
```

It loads and normalises the configuration exactly as `i2pr run` does, applies
the rule above to every configured source, makes **no network call**, writes
**nothing**, and prints counts only:

- exit `0`, `reseed anchors verified: N of M configured anchor(s) admitted`;
- exit `12` (`ConfigSemantic`), `reseed anchors refused: V of M configured anchor(s) admitted; reason(s) <label>x<count>,...`.

Neither line contains a path, a key or a certificate byte, and neither does any
log line the audit writes. Run it before every `i2pr run`: it is the difference
between "the router found no peers" and "the router was never given a usable
anchor".

## Pinning procedure

1. Obtain the signer certificate from the operator of the reseed service, out of
   band. Never fetch it over the same channel it is meant to authenticate.
2. Record its SHA-256 in your deployment record. That hash, not this file, is
   what you compare on the next rotation.
3. Convert to DER if needed and copy it to `anchors/<signer-id>.der`. The file
   name is conventional; the `signer_id` in the configuration is what binds.
4. Add the `[[reseed.sources]]` entry (`reseed-sources.example.toml`).
5. Run the pre-flight. A refusal is a failure of **this** step, not of the
   network.

## What an anchor does not do

An anchor admits a *signer*. It does not admit a peer, does not make the peer
set non-empty, and does not make the router publish, relay or claim floodfill.
Those are separate gates, and the participation posture
(`claimable` / `refused(no-peer-set)`) is decided by the validated peer set, not
by the anchor set. See
[`docs/operations/bootstrap-first-peers.md`](../docs/operations/bootstrap-first-peers.md).
