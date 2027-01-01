#!/usr/bin/env bash
GUARD_NAME="check-runtime-boundaries"
source "$(dirname "${BASH_SOURCE[0]}")/lib/guard-prologue.sh" || {
  echo "check-runtime-boundaries: cannot source scripts/lib/guard-prologue.sh" >&2
  exit 2
}
root="$GUARD_ROOT"

guard_mode=""
case "${1:-}" in
  "") ;;
  --self-test) guard_mode="self-test" ;;
  *)
    echo "check-runtime-boundaries: unknown argument: ${1}" >&2
    exit 2
    ;;
esac

if grep -REn "unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver" \
  "$root/crates/i2pr-runtime/src" "$root/crates/i2pr-testkit/src" >/dev/null; then
  echo "unbounded asynchronous channels are forbidden in runtime/testkit source" >&2
  exit 1
fi

if grep -REn 'std::thread::sleep|thread::sleep|std::mem::forget|mem::forget' \
  "$root/crates/i2pr-runtime" "$root/crates/i2pr-testkit" >/dev/null; then
  echo "wall-clock sleeps and handle-forgetting are forbidden in deterministic lanes" >&2
  exit 1
fi

spawn_matches=$(grep -REn 'tokio::spawn\(' "$root/crates/i2pr-runtime" "$root/crates/i2pr-testkit" || true)
if printf '%s\n' "$spawn_matches" | grep -Ev 'let .* =|push\(|JoinSet' | grep -Eq .; then
  echo "every tokio::spawn call must retain an explicit owner" >&2
  exit 1
fi

if grep -REn 'JoinHandle' "$root/crates/i2pr-runtime" "$root/crates/i2pr-testkit" >/dev/null; then
  echo "raw JoinHandle ownership requires a reviewed owner-specific implementation" >&2
  exit 1
fi

# Both globs must match. An unmatched glob expands to its own literal path,
# so the -f test turns an empty scan into a failure instead of a pass.
# The Tokio rule itself is judged in the Python pass below, which enumerates
# members from `cargo metadata`: that covers `tools/` and a renamed crate,
# neither of which a `crates/*` glob can see.
for manifest in "$root"/crates/*/Cargo.toml "$root"/tools/*/Cargo.toml; do
  if [[ ! -f "$manifest" ]]; then
    echo "workspace manifest glob matched nothing: $manifest" >&2
    exit 1
  fi
done

testkit_dependents=$(grep -En 'i2pr-testkit' "$root/crates"/*/Cargo.toml || true)
if printf '%s\n' "$testkit_dependents" | grep -Ev 'crates/i2pr-testkit/Cargo.toml' | grep -Eq .; then
  echo "production crate depends on i2pr-testkit" >&2
  exit 1
fi

# The transport contract crates (`i2pr-transport`, `i2pr-transport-ntcp2`,
# `i2pr-transport-ssu2`) are policed by the normalised transport section in
# the Python pass below. Their former raw grep keyed on the literal
# `std::net`, so it was fail-open for the grouped forms that hide the module
# path (`use std::{fs, net};`, `use std::{net::ToSocketAddrs};`) and
# over-broad for the legitimate `use std::net::IpAddr;`.

# Plan 286: i2pr-i2pcontrol is a runtime-neutral control-contract crate.
# No Tokio, sockets, filesystem ownership, async runtime, router-state
# imports, or unbounded channels. Only the daemon adapts the contract.
if grep -REn 'tokio::|std::net|std::fs|TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener|OpenOptions|File::|tokio::net|tokio::spawn|tokio::time|tokio::sync' \
  "$root/crates/i2pr-i2pcontrol/src" >/dev/null; then
  echo "i2pr-i2pcontrol must remain runtime-neutral: no Tokio, sockets, listeners, tasks, timers, or filesystem I/O" >&2
  exit 1
fi

if grep -REn 'async[[:space:]]+fn|async_trait' \
  "$root/crates/i2pr-i2pcontrol/src" >/dev/null; then
  echo "i2pr-i2pcontrol contracts must remain synchronous" >&2
  exit 1
fi

if grep -En 'i2pr-daemon|i2pr-runtime|i2pr-testkit|i2pr-netdb|i2pr-client|i2pr-service-tunnels|i2pr-tunnel|i2pr-transport' \
  "$root/crates/i2pr-i2pcontrol/Cargo.toml" >/dev/null; then
  echo "i2pr-i2pcontrol must not depend on daemon/runtime/service implementation owners" >&2
  exit 1
fi

if grep -REn "unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver" \
  "$root/crates/i2pr-i2pcontrol/src" >/dev/null; then
  echo "unbounded asynchronous channels are forbidden in i2pr-i2pcontrol source" >&2
  exit 1
fi

# No UI/frontend dependency may enter the control-contract crate.
if grep -REn 'egui|iced|tauri|dioxus|yew|leptos|slint' \
  "$root/crates/i2pr-i2pcontrol/src" "$root/crates/i2pr-i2pcontrol/Cargo.toml" >/dev/null; then
  echo "no UI/frontend dependency may enter i2pr-i2pcontrol" >&2
  exit 1
fi

# Plan 287: the test-only TLS accept-any verifier (`dangerous()`) is
# confined to integration tests. Production daemon source must never
# bypass certificate verification.
if grep -REn '\.dangerous\(\)|DangerousClientConfig|with_custom_certificate_verifier' \
  "$root/crates/i2pr-daemon/src" >/dev/null; then
  echo "dangerous TLS verifiers are forbidden in production daemon source" >&2
  exit 1
fi

if grep -REn 'async[[:space:]]+fn|async_trait|i2pr-(netdb|tunnel|client)' \
  "$root/crates/i2pr-transport" "$root/crates/i2pr-transport-ntcp2" "$root/crates/i2pr-transport-ssu2" >/dev/null; then
  echo "transport contracts must remain synchronous and independent of routing clients" >&2
  exit 1
fi

if grep -En 'i2pr-daemon|i2pr-runtime|i2pr-testkit' \
  "$root/crates/i2pr-transport/Cargo.toml" "$root/crates/i2pr-transport-ntcp2/Cargo.toml" "$root/crates/i2pr-transport-ssu2/Cargo.toml" >/dev/null; then
  echo "transport crates must not depend on runtime, daemon, or testkit" >&2
  exit 1
fi

if grep -REn 'tokio::|TcpListener|TcpStream|UdpSocket|UnixListener|UnixStream|tokio::net|tokio::spawn|tokio::time|tokio::sync' \
  "$root/crates/i2pr-service-tunnels/src" >/dev/null; then
  echo "i2pr-service-tunnels must remain runtime-neutral: no Tokio, sockets, listeners, tasks, or timers" >&2
  exit 1
fi

# Plan 497 (WP5): `i2pr-netdb` is the runtime-neutral NetDB crate -- RouterInfo,
# LeaseSet2 and ELS2 validation, a bounded in-memory store, the floodfill-indexed
# routing table, and SU3 reseed verification. It owns no Tokio, no socket, no
# filesystem, no clock, and no task. `i2pr-netdb-persist` is a separate crate
# that owns persistence; this crate must not grow into it.
#
# These raw scans cover the spellings that cannot occur in a comment or a string
# in the current tree. The COMPLETE rule set -- including `std::net`,
# `std::time::SystemTime`/`Instant`, and `insert_unchecked`, all of which the
# crate's own documentation names -- is carried by the normalised scan below,
# which masks comments and literals and sees through grouped `use` statements.
if grep -REn 'tokio::|async[[:space:]]+fn|async_trait|async[[:space:]]+move' \
  "$root/crates/i2pr-netdb/src" >/dev/null; then
  echo "i2pr-netdb must remain runtime-neutral: no Tokio and no async functions" >&2
  exit 1
fi

if grep -REn 'TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener' \
  "$root/crates/i2pr-netdb/src" >/dev/null; then
  echo "i2pr-netdb must not own sockets; the daemon and the transports own listeners" >&2
  exit 1
fi

if grep -REn 'std::fs|OpenOptions|File::|std::path|PathBuf|std::process|Command::new|std::thread|thread::sleep' \
  "$root/crates/i2pr-netdb/src" >/dev/null; then
  echo "i2pr-netdb must not touch the filesystem, the process table, or threads" >&2
  exit 1
fi

if grep -REn 'unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver|JoinHandle|spawn\(' \
  "$root/crates/i2pr-netdb/src" >/dev/null; then
  echo "i2pr-netdb must not own channels or tasks; it owns no async runtime" >&2
  exit 1
fi

if grep -En 'tokio' "$root/crates/i2pr-netdb/Cargo.toml" >/dev/null; then
  echo "i2pr-netdb must not depend on Tokio; the crate is runtime-neutral" >&2
  exit 1
fi

if grep -En 'i2pr-netdb-persist|i2pr-client|i2pr-daemon|i2pr-runtime|i2pr-testkit|i2pr-console|i2pr-tunnel|i2pr-service-tunnels|i2pr-i2pcontrol|i2pr-transport' \
  "$root/crates/i2pr-netdb/Cargo.toml" >/dev/null; then
  echo "i2pr-netdb must not depend on persistence, transport, or runtime owners" >&2
  exit 1
fi

# Plan 345: application protocol is a data/policy contract, never an OS or
# runtime owner. std::net address *values* are permitted; socket/DNS APIs are not.
#
# Plan 362 closes two coverage gaps in this script, both verified on 2026-10-06:
#
#   1. `i2pr-api` had NO section at all here, so a "passed" result was not
#      evidence for the crate that owns the SAM 3.1 + I2CP wire/state.
#   2. Every scan above greps for *contiguous* module-path strings, so a
#      grouped `use std::{fs, net};` writes the path with a brace, breaks the
#      string, and evades the scan entirely.
#
# Gap 2 is closed by option (a) of the plan: NORMALISE BEFORE SCANNING. The
# alternative -- adding brace-shaped alternatives such as `std::\{[^}]*\bnet\b`
# to each pattern -- is explicitly rejected: it cannot see `std::{env, process}`
# or a nested group such as `std::{fs::{self, File}, net}`, and it would be a
# one-line diff that looks like a fix while leaving the probe passing.
#
# Everything below only ADDS detection. No existing pattern, path, or assertion
# is relaxed, narrowed, or exempted, and the pre-existing raw scans above are
# left byte-for-byte untouched -- the normalised scan runs *in addition*, so
# nothing the raw scan used to catch can be lost.
python3 - "$root" "${BASH_SOURCE[0]}" "$guard_mode" <<'PY'
import json
from pathlib import Path
import re
import subprocess
import sys

root = Path(sys.argv[1])
script_path = Path(sys.argv[2])
mode = sys.argv[3] if len(sys.argv) > 3 else ""

# --- brace normalisation ----------------------------------------------------
#
# `normalise()` blanks comment bodies and literal contents (preserving line
# counts and therefore line numbers) and then rewrites every `use` statement
# into its flat leaves, so `use std::{fs, net};` yields exactly the tokens
# `use std::fs; use std::net;`.
#
# It FAILS CLOSED: an unbalanced brace group, a `use` with no terminating `;`,
# an unterminated string/char literal, or any other malformed shape raises
# ParseError and aborts the script. A scan this parser cannot read stops the
# build; it is never skipped.

class ParseError(Exception):
    pass


IDENT = re.compile(r"(?:r#)?[A-Za-z_][A-Za-z0-9_]*")
USE_TOKEN = re.compile(r"(?<![A-Za-z0-9_#])use(?![A-Za-z0-9_])")
VISIBILITY = re.compile(r"(?<![A-Za-z0-9_])pub(?:\([^()]*\))?\s*$")
AS_KW = re.compile(r"as(?![A-Za-z0-9_])")
RAW_PREFIX = re.compile(r"(?:b|c)?(?:br|cr|r)$")


def _prefix_before(text, i):
    k = i
    while k > 0 and (text[k - 1].isalnum() or text[k - 1] in "_#"):
        k -= 1
    return text[k:i]


def _mask_string(text, out, i):
    n = len(text)
    prefix = _prefix_before(text, i)
    hashes = len(prefix) - len(prefix.rstrip("#"))
    ident = prefix[: len(prefix) - hashes]
    if "r" in ident and RAW_PREFIX.match(ident):
        closer = '"' + "#" * hashes
        end = text.find(closer, i + 1)
        if end < 0:
            raise ParseError("unterminated raw string literal")
        j = end + len(closer)
    else:
        # rustc keeps raw newlines inside a string literal and treats a trailing
        # backslash as a line continuation, so scan for the closer instead of
        # stopping at the end of the line.
        j, closed = i + 1, False
        while j < n:
            if text[j] == "\\":
                j += 2
                continue
            if text[j] == '"':
                j += 1
                closed = True
                break
            j += 1
        if not closed:
            raise ParseError("unterminated string literal")
    for k in range(i, j):
        if out[k] != "\n":
            out[k] = " "
    return j


def _mask_quote(text, out, i):
    n = len(text)
    if i + 1 >= n:
        raise ParseError("unterminated quote")
    nxt = text[i + 1]
    if nxt == "'":
        out[i] = out[i + 1] = " "
        return i + 2
    if nxt == "\\":
        j = i + 1
        while j < n:
            if text[j] == "\\":
                j += 2
                continue
            if text[j] == "'":
                j += 1
                break
            j += 1
        else:
            raise ParseError("unterminated character literal")
        for k in range(i, j):
            out[k] = " "
        return j
    if i + 2 < n and text[i + 2] == "'":
        out[i] = out[i + 1] = out[i + 2] = " "
        return i + 3
    if not IDENT.match(text, i + 1):
        raise ParseError("unterminated quote")
    out[i] = " "  # a lifetime such as 'static -- keep the identifier
    return i + 1


def mask(text):
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        ch = text[i]
        if ch == "/" and text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            for k in range(i, j):
                out[k] = " "
            i = j
        elif ch == "/" and text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1
                    j += 2
                elif text.startswith("*/", j):
                    depth -= 1
                    j += 2
                else:
                    j += 1
            if depth:
                raise ParseError("unterminated block comment")
            for k in range(i, j):
                if out[k] != "\n":
                    out[k] = " "
            i = j
        elif ch == '"':
            i = _mask_string(text, out, i)
        elif ch == "'":
            i = _mask_quote(text, out, i)
        else:
            i += 1
    return "".join(out)


def _skip_ws(s, i):
    while i < len(s) and s[i] in " \t\r\n":
        i += 1
    return i


def _parse_tree(s, i, prefix, out):
    if s.startswith("::", i):
        i = _skip_ws(s, i + 2)
        prefix = "::"
    while True:
        if i < len(s) and s[i] == "*":
            out.append(f"{prefix}::*" if prefix else "*")
            return _skip_ws(s, i + 1)
        m = IDENT.match(s, i)
        if not m:
            raise ParseError(f"expected a path segment at offset {i}: {s[i:i + 24]!r}")
        prefix = m.group(0) if not prefix else (
            "::" + m.group(0) if prefix == "::" else f"{prefix}::{m.group(0)}"
        )
        i = _skip_ws(s, m.end())
        if AS_KW.match(s, i):
            i = _skip_ws(s, i + 2)
            am = IDENT.match(s, i)
            if not am:
                raise ParseError("expected an alias name after `as`")
            i = _skip_ws(s, am.end())
        if i < len(s) and s[i] == "{":
            return _expand_group(s, i, prefix, out)
        if s.startswith("::", i):
            i = _skip_ws(s, i + 2)
            if i < len(s) and s[i] == "{":
                return _expand_group(s, i, prefix, out)
            continue
        if prefix.endswith("::self"):
            base = prefix[: -len("::self")]
            if base:
                out.append(base)
        else:
            out.append(prefix)
        return i


def _expand_group(s, i, prefix, out):
    i = _skip_ws(s, i + 1)
    while True:
        if i >= len(s):
            raise ParseError("unterminated `use` group")
        if s[i] == "}":
            return i + 1
        i = _skip_ws(s, _parse_tree(s, i, prefix, out))
        if i < len(s) and s[i] == ",":
            i = _skip_ws(s, i + 1)
            continue
        if i < len(s) and s[i] == "}":
            return i + 1
        raise ParseError(f"expected `,` or `}}` in `use` group at offset {i}")


def expand_uses(masked):
    """Rewrite each `use` statement as flat leaves, preserving line numbers."""
    pieces, i, n = [], 0, len(masked)
    while i < n:
        m = USE_TOKEN.search(masked, i)
        if not m:
            pieces.append(masked[i:])
            break
        vis = VISIBILITY.search(masked[:m.start()])
        visibility = vis.group(0) if vis else ""
        span_start = vis.start() if vis else m.start()
        pieces.append(masked[i:span_start])
        j, depth = m.end(), 0
        while j < n:
            c = masked[j]
            if c == "{":
                depth += 1
            elif c == "}":
                depth -= 1
                if depth < 0:
                    raise ParseError("unbalanced `}` outside a group")
            elif c == ";" and depth == 0:
                break
            j += 1
        else:
            raise ParseError(f"`use` starting at offset {m.start()} has no `;`")
        body, leaves = masked[m.end():j], []
        pos = _skip_ws(body, 0)
        while True:
            pos = _skip_ws(body, _parse_tree(body, pos, "", leaves))
            if pos >= len(body):
                break
            if body[pos] == ",":
                pos = _skip_ws(body, pos + 1)
                if pos >= len(body):
                    break
                continue
            raise ParseError(f"unexpected {body[pos]!r} in `use` list")
        pieces.append(" ".join(f"{visibility}use {leaf};" for leaf in leaves))
        pieces.append("\n" * masked[span_start:j].count("\n"))
        i = j + 1
    return "".join(pieces)


def normalise(text):
    return expand_uses(mask(text))


def scan(source, patterns):
    """Return [(relative path, line number, line)] for each forbidden hit."""
    hits, seen = [], 0
    for path in sorted(source.rglob("*.rs")):
        seen += 1
        for number, line in enumerate(normalise(path.read_text(encoding="utf-8")).split("\n"), 1):
            for category, pattern in patterns.items():
                if re.search(pattern, line):
                    hits.append((path.relative_to(root), number, line.strip(), category))
    # A scan that read no source is a scan that cannot detect anything: fail
    # closed rather than reporting a vacuous pass.
    if seen == 0:
        raise SystemExit(f"boundary scan found no Rust source under {source}")
    return hits


# --- rule sets --------------------------------------------------------------
#
# `i2pr-app-proto` (Plan 345), `i2pr-i2pcontrol` (Plan 286) and
# `i2pr-service-tunnels` keep exactly the patterns their shell rules above use.
# `i2pr-api` is new in Plan 362 and mirrors the sibling runtime-neutral crates.
source = root / "crates/i2pr-app-proto/src"
patterns = {
    "tokio": r"tokio::|async\s+fn|async_trait",
    "sockets": r"TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener|TcpSocket",
    "process": r"std::process|Command::new|\.spawn\s*\(",
    "filesystem": r"std::fs|OpenOptions|File::open|File::create",
    "resolver": r"ToSocketAddrs|to_socket_addrs|lookup_host|\b(dns|resolve_hostname)\s*\(",
    "dynamic loader": r"libloading|dlopen\s*\(|LoadLibrary",
    "sandbox backend": r"seccomp|landlock|AppContainer|Seatbelt|NetworkNamespace",
}

# Plan 362: `i2pr-api` is the SAM 3.1 + I2CP wire/state crate. AGARDS place it
# in the same runtime-neutral class as the transport contracts, so it is held
# to the same rule list. `std::net` address *values* stay permitted here, exactly
# as Plan 345 permits them for i2pr-app-proto and as crates/i2pr-api/src/sam/
# forward.rs already relies on; the rule keys on socket types, not the module.
i2pr_api_patterns = {
    "tokio": r"tokio::",
    "async": r"async\s+fn|async_trait",
    "sockets": r"TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener|TcpSocket",
    "filesystem": r"std::fs|OpenOptions|File::",
    "unbounded channels": r"unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver",
    "raw JoinHandle": r"JoinHandle",
    "ownerless spawn": r"spawn\s*\(",
}

# Plan 497 (WP5): `i2pr-netdb` is the runtime-neutral NetDB crate. Two facts
# from its own source shape this rule set:
#
#   1. It keeps address handling on `core::net` -- `crates/i2pr-netdb/src/
#      local.rs` documents "Keep this runtime-neutral crate free of `std::net`"
#      and `crates/i2pr-netdb/src/floodfill_role.rs` parses a peer address with
#      `core::net::IpAddr`. `std::net` is therefore the forbidden spelling and
#      `core::net` is the permitted one; the rule keys on the module, not on
#      the address type.
#   2. Every time input is caller-supplied -- `crates/i2pr-netdb/src/
#      router_info.rs` states "`SystemTime::now()` must not be called inside the
#      validator". The crate therefore reads no clock, and `std::time::Duration`
#      stays legal because it is a value, not a clock read.
#
# The categories are the rule set; each one has its own positive control below.
netdb_patterns = {
    "tokio": r"tokio::",
    "async": r"async\s+fn|async_trait|async\s+move|async\s*\{|\bFuture\s*<",
    "sockets": r"TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener|TcpSocket",
    "std::net module": r"std::net",
    "filesystem": r"std::fs|OpenOptions|File::|std::path|PathBuf",
    "process": r"std::process|Command::new",
    "threading": r"std::thread|thread::sleep",
    "wall clock": r"std::time::Instant|std::time::SystemTime|Instant::now|SystemTime::now",
    "unbounded channels": r"unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver",
    "raw JoinHandle": r"JoinHandle",
    "ownerless spawn": r"spawn\s*\(",
    "unchecked insertion": r"insert_unchecked",
}

# Plan 501 (WP1/WP2): the transport contract crates -- `i2pr-transport`,
# `i2pr-transport-ntcp2`, `i2pr-transport-ssu2` -- are runtime-neutral by
# declaration in AGENTS.md: no Tokio, no sockets, no filesystem I/O, no
# `async fn`.
#
# They used to be policed by ONE raw grep keyed on the literal `std::net`,
# which was fail-open and over-broad at the same time. The crates legitimately
# import `std::net::{IpAddr, SocketAddr}` inside a grouped `use`
# (`crates/i2pr-transport-ntcp2/src/address.rs:9`,
# `crates/i2pr-transport-ssu2/src/address.rs:21`), so the pattern matched
# nothing at all -- a grouped `use std::{fs, net};` or
# `use std::{net::ToSocketAddrs};` sat right beside the legitimate import and
# was MISSED -- while the same pattern rejected the obvious
# `use std::net::IpAddr;`. The rule could not be satisfied by writing the
# import the obvious way.
#
# The rule is therefore socket-keyed, with an explicit address-value
# allow-set, exactly as Plan 366 settled the console. The rule gets STRONGER:
# `async fn` / `async_trait` and the DNS resolver join the rule set, the bare
# module and the glob become named categories, and the grouped-import form is
# now seen through the use-tree parser instead of hiding behind a brace.

# `std::net` is neither blanket-banned nor blanket-allowed. A RouterAddress
# carries a peer endpoint, so the crates need address *values*; exactly four
# types are permitted by name. Everything else reached through `std::net` --
# a socket type, the DNS resolver, the bare module, a glob -- stays forbidden.
# Adding a type here is a change to the rule, not a convenience.
TRANSPORT_ALLOWED_NET_TYPES = ("IpAddr", "SocketAddr", "Ipv4Addr", "Ipv6Addr")

# The allow-set, as a negative lookahead: a `std::net` occurrence is permitted
# only when it is immediately followed by one of the four allowed address
# types. `std::net::IpAddr` passes; `std::net::TcpStream`, a bare
# `use std::net;`, `use std::net::*;` and `use std::net::self;` do not. The
# check runs on the NORMALISED text, so a grouped import cannot hide behind a
# brace -- `use std::{fmt, net::{IpAddr, SocketAddr}};` is expanded into its
# leaves first, and each leaf is judged on its own.
_TRANSPORT_NET_ALLOW_RE = (
    r"\bstd::net\b(?!\s*::\s*(?:"
    + "|".join(TRANSPORT_ALLOWED_NET_TYPES)
    + r")\b)"
)

transport_patterns = {
    "tokio": r"tokio::",
    "async": r"async\s+fn|async_trait",
    "sockets": r"TcpStream|TcpListener|UdpSocket|UnixStream|UnixListener|TcpSocket",
    "resolver": r"ToSocketAddrs|to_socket_addrs",
    "filesystem": r"std::fs|OpenOptions|File::",
    "net module": r"std::net::(self\b|\*)",
    "std::net import": _TRANSPORT_NET_ALLOW_RE,
}

# The allow-set may never name a socket or the resolver: those are the things
# that can own or move a byte off the machine, so no allow-set entry can ever
# be one of them. The check reuses the rule set's own patterns, so it cannot
# drift away from them, and widening the allow-set to a socket type fails the
# script here rather than silently.
for _allowed_name in TRANSPORT_ALLOWED_NET_TYPES:
    if re.search(transport_patterns["sockets"], _allowed_name) or re.search(
        transport_patterns["resolver"], _allowed_name
    ):
        raise SystemExit(
            "transport address-value allow-set names a forbidden type: "
            + _allowed_name
        )

# The grouped-import alternations already spelled out in the shell rules above.
i2pcontrol_patterns = {
    "runtime ownership": (
        r"tokio::|std::net|std::fs|TcpStream|TcpListener|UdpSocket|UnixStream|"
        r"UnixListener|OpenOptions|File::|tokio::net|tokio::spawn|tokio::time|tokio::sync"
    ),
}
service_tunnel_patterns = {
    "runtime ownership": (
        r"tokio::|TcpListener|TcpStream|UdpSocket|UnixListener|UnixStream|"
        r"tokio::net|tokio::spawn|tokio::time|tokio::sync"
    ),
}

# --- positive controls ------------------------------------------------------
#
# Every forbidden category must be detectable, proving these checks stay live
# if the scan is edited later. Plan 362 extends the Plan 345 control with the
# grouped-import forms that used to evade the scan -- including the nested and
# multi-line groups a brace-shaped regex alternative could not survive.
CONTROL = [
    ("app-proto/flat", patterns, "tokio::spawn(async move {}); TcpStream::connect(addr);\n"
     "std::process::Command::new(\"x\").spawn(); std::fs::read(\"x\");\n"
     "name.to_socket_addrs(); libloading::Library::new(\"x\"); seccomp::apply();\n"),
    ("app-proto/grouped tokio", patterns, "use tokio::{net::TcpListener, spawn};\n"),
    ("app-proto/grouped fs", patterns, "use std::{fs, net};\nfn f() { std::fs::read(\"x\"); }\n"),
    ("i2pr-api/grouped tokio", i2pr_api_patterns, "use tokio::{net::TcpListener, spawn};\n"),
    ("i2pr-api/grouped fs+net", i2pr_api_patterns,
     "use std::{fs, net};\nfn f() { fs::read_to_string(\"x\").unwrap_or_default(); }\n"),
    ("i2pr-api/nested group", i2pr_api_patterns,
     "use std::{fs::{self, File}, net};\n"),
    ("i2pr-api/multi-line group", i2pr_api_patterns, "use std::{\n    fs,\n    net,\n};\n"),
    ("i2pr-api/glob group", i2pr_api_patterns, "use std::{io::{self, Write}, fs};\n"),
    ("i2pr-api/async fn", i2pr_api_patterns, "pub async fn f() {}\n"),
    ("i2pr-api/unbounded", i2pr_api_patterns, "fn f() { let _ = unbounded_channel::<u8>(); }\n"),
    ("i2pr-api/JoinHandle", i2pr_api_patterns, "fn f() -> JoinHandle<()> { todo!() }\n"),
    ("i2pr-api/spawn", i2pr_api_patterns, "fn f() { spawn(async {}); }\n"),
    ("i2pcontrol/grouped std::net", i2pcontrol_patterns, "use std::{net};\n"),
    ("service-tunnels/grouped", service_tunnel_patterns,
     "use tokio::{net::{TcpListener, TcpStream}};\n"),
    # Plan 497 (WP5): one positive control per `i2pr-netdb` rule category.
    ("i2pr-netdb/tokio", netdb_patterns, "use tokio::runtime::Runtime;\n"),
    ("i2pr-netdb/async", netdb_patterns,
     "pub async fn f() {}\nasync_trait::async_trait\nfn g() { let _ = async move {}; }\n"),
    ("i2pr-netdb/sockets", netdb_patterns,
     "fn f() { let _ = TcpListener::bind(\"127.0.0.1:0\"); }\n"),
    ("i2pr-netdb/std::net module", netdb_patterns, "use std::net::IpAddr;\n"),
    ("i2pr-netdb/filesystem", netdb_patterns,
     "fn f() { let _ = std::fs::read_to_string(\"x\"); let _ = OpenOptions::new();"
     " let _ = File::open(\"x\"); let _ = std::path::PathBuf::new(); }\n"),
    ("i2pr-netdb/process", netdb_patterns,
     "fn f() { let _ = std::process::Command::new(\"x\"); }\n"),
    ("i2pr-netdb/threading", netdb_patterns,
     "fn f() { std::thread::sleep(std::time::Duration::from_secs(1)); }\n"),
    ("i2pr-netdb/wall clock", netdb_patterns,
     "fn f() { let _ = std::time::Instant::now(); let _ = std::time::SystemTime::now(); }\n"),
    ("i2pr-netdb/unbounded channels", netdb_patterns,
     "fn f() { let _ = unbounded_channel::<u8>(); let _ = unbounded::<u8>(); }\n"),
    ("i2pr-netdb/raw JoinHandle", netdb_patterns, "fn f() -> JoinHandle<()> { todo!() }\n"),
    ("i2pr-netdb/ownerless spawn", netdb_patterns, "fn f() { spawn(async {}); }\n"),
    ("i2pr-netdb/unchecked insertion", netdb_patterns,
     "fn f() { let _ = store.insert_unchecked(router_info); }\n"),
    # A grouped import must not evade the `i2pr-netdb` rule set either.
    ("i2pr-netdb/grouped std::net+fs", netdb_patterns,
     "use std::{fs, net};\nfn f() { let _ = fs::read_to_string(\"x\"); }\n"),
    ("i2pr-netdb/grouped tokio", netdb_patterns,
     "use tokio::{net::TcpListener, spawn};\n"),
    ("i2pr-netdb/nested group", netdb_patterns, "use std::{fs::{self, File}, net};\n"),
    ("i2pr-netdb/multi-line group", netdb_patterns, "use std::{\n    fs,\n    net,\n};\n"),
    # Plan 501 (WP3): one positive control per `transport_patterns` rule
    # category, so a category cannot be added without a proof that it fires.
    ("transport/tokio", transport_patterns, "use tokio::runtime::Runtime;\n"),
    ("transport/async", transport_patterns,
     "pub async fn f() {}\nasync_trait::async_trait\n"),
    ("transport/sockets", transport_patterns,
     "use std::net::TcpStream;\nfn f() { let _ = TcpStream::connect(peer); }\n"),
    ("transport/resolver", transport_patterns, "use std::net::ToSocketAddrs;\n"),
    ("transport/filesystem", transport_patterns,
     "fn f() { let _ = std::fs::read_to_string(\"x\"); let _ = OpenOptions::new(); }\n"),
    ("transport/net module", transport_patterns, "use std::net::*;\n"),
    ("transport/std::net import", transport_patterns, "use std::net::Shutdown;\n"),
    # The two grouped shapes the removed raw grep could not see through: the
    # whole `use` block is one line, so a pattern keyed on the literal
    # `std::net` or `std::fs` never matched them. The normalised section
    # resolves the group into its leaves first, and then judges each leaf.
    ("transport/grouped socket import", transport_patterns, "use std::{net::TcpStream};\n"),
    ("transport/grouped socket import (nested)", transport_patterns,
     "use std::{fmt, net::{IpAddr, TcpStream}};\n"),
]
if len(CONTROL) < 39:
    raise SystemExit(f"boundary checker positive controls were removed: {len(CONTROL)} < 39")
_control_checked = 0
for label, rule_set, probe in CONTROL:
    _control_checked += 1
    if not [c for c, p in rule_set.items() if re.search(p, normalise(probe))]:
        raise SystemExit(f"boundary checker positive control missed: {label}")
if _control_checked != len(CONTROL):
    raise SystemExit("not every boundary checker positive control was exercised")

# Plan 497 (WP5): every `i2pr-netdb` rule category must be exercised by its own
# positive control, so a category cannot be added without a proof that it fires.
for _category in netdb_patterns:
    if not any(
        _label == f"i2pr-netdb/{_category}"
        and re.search(netdb_patterns[_category], normalise(_probe))
        for _label, _, _probe in CONTROL
    ):
        raise SystemExit(
            "boundary checker has no positive control for the i2pr-netdb rule: "
            + _category
        )

# Plan 501 (WP3): the same per-category proof for `transport_patterns`, so a
# transport rule category cannot be added without a control that proves it
# fires.
for _category in transport_patterns:
    if not any(
        _label == f"transport/{_category}"
        and re.search(transport_patterns[_category], normalise(_probe))
        for _label, _, _probe in CONTROL
    ):
        raise SystemExit(
            "boundary checker has no positive control for the transport rule: "
            + _category
        )

# A negative control: the normaliser must key on the *import path*, not on a
# leaf name. A crate-local module called `net` and a plain address value are
# both legitimate and must stay unflagged by the i2pr-api rule set.
benign = "use crate::wire::{fs, net};\nuse std::net::IpAddr;\nfn f() -> IpAddr { IpAddr::V4(Ipv4Addr::LOCALHOST) }\n"
if [c for c, p in i2pr_api_patterns.items() if re.search(p, normalise(benign))]:
    raise SystemExit("boundary checker negative control flagged legitimate source")

# Plan 497 (WP5): the same negative control for `i2pr-netdb`. The crate's own
# legitimate surface is `core::net` address values, `std::time::Duration` as a
# value, and the standard collections/synchronisation types.
netdb_benign = (
    "use core::net::IpAddr;\n"
    "use std::collections::BTreeMap;\n"
    "use std::sync::{Arc, Mutex};\n"
    "use std::time::Duration;\n"
    "fn f() -> IpAddr { IpAddr::V4(Ipv4Addr::LOCALHOST) }\n"
)
if [c for c, p in netdb_patterns.items() if re.search(p, normalise(netdb_benign))]:
    raise SystemExit("boundary checker negative control flagged legitimate i2pr-netdb source")

# Plan 501 (WP3): the negative control for the transport allow-set. The
# crates legitimately import address *values*, and they import them grouped in
# `crates/i2pr-transport-ntcp2/src/address.rs` and
# `crates/i2pr-transport-ssu2/src/address.rs`. BOTH spellings must pass: a
# rule that fires on everything is not a rule, and a rule that cannot be
# satisfied by the obvious import is not a rule either.
transport_benign = (
    "use std::{fmt, net::{IpAddr, SocketAddr}};\n"
    "use std::net::IpAddr;\n"
    "use std::net::SocketAddr;\n"
    "use std::net::Ipv4Addr;\n"
    "use std::net::Ipv6Addr;\n"
    "fn f(peer: SocketAddr) -> IpAddr { peer.ip() }\n"
)
if [c for c, p in transport_patterns.items() if re.search(p, normalise(transport_benign))]:
    raise SystemExit("boundary checker negative control flagged legitimate transport source")

# Plan 501 (WP3): a *mention* is not an import. A forbidden construct named
# only in a comment or in a string literal -- including inside a
# `#[cfg(test)]` region -- is prose, and the normalised scan masks both.
# (An *import* inside a `#[cfg(test)]` region is still reported: the removed
# raw grep covered test code, so suppressing test regions would weaken the
# rule rather than settle it.)
transport_mentions = (
    "// The transport crates must not own sockets: `use std::net::TcpStream;` is banned.\n"
    "//! `tokio::spawn` and `std::fs::read_to_string` are banned here too.\n"
    "#[cfg(test)]\n"
    "mod tests {\n"
    "    // A mention inside a test region is still only a mention.\n"
    "    const NOTE: &str = \"use std::net::TcpStream;\";\n"
    "    const OTHER: &str = \"tokio::spawn\";\n"
    "}\n"
)
if [c for c, p in transport_patterns.items() if re.search(p, normalise(transport_mentions))]:
    raise SystemExit("boundary checker negative control flagged a mere mention")

# The scan must also fail closed rather than skip input it cannot parse.
for broken in ("use std::{fs, net\n", "use std::{fs, net}};\n", 'let s = "unterminated;\n'):
    try:
        normalise(broken)
    except ParseError:
        continue
    raise SystemExit(f"boundary checker failed to fail closed on: {broken!r}")

# --- workspace manifest rules ----------------------------------------------
#
# Both rules below read `cargo metadata --no-deps`, never a `crates/*` glob.
# The metadata enumerates every member -- `tools/i2pr-interop` included -- and it
# reports a dependency under its real package name plus any `rename`, so
# `tokio-app = { workspace = true }` cannot hide a Tokio edge behind an alias.
# Enumeration is also why a renamed crate cannot evade either rule.

BACKEND_CRATE = re.compile(
    r"^(?:tokio(?:-[A-Za-z0-9-]+)?|rustix|libloading|nix|windows(?:-[A-Za-z0-9-]+)?|objc)$"
)

# The Tokio dependency table. Each entry is a manifest that may declare a
# Tokio crate, with the reason it may own a runtime. The set is compared for
# EQUALITY: a new holder fails as an unlisted dependency, and an entry that no
# longer holds one fails as stale, so the table cannot drift away from the
# tree in either direction. It is deliberately explicit rather than derived,
# because the decision it records is a trust-zone decision.
TOKIO_HOLDERS = {
    "i2pr-runtime": "the router's sole production runtime: tasks, timers, sockets, cancellation",
    "i2pr-testkit": "deterministic fixture runtime for local test doubles",
    "i2pr-daemon": "the composition root that owns the router's listeners and their tasks",
    "i2pr-appd": "supervised manager process; its runtime belongs to its own process trust zone",
    "i2pr-apphost": "the only component that execs an application; it owns that process's runtime",
    "i2pr-app-fixture": "evidence tooling driving the real process path; never shipped",
    "i2pr-app-sdk": "optional caller-owned `tokio-adapter` feature; the SDK owns no runtime",
    "i2pr-interop": "non-production test launcher under `tools/`",
}

DEPENDENCY_TABLE = re.compile(
    r"^(?:[^\[\]]*\.)?(?:(?:dev|build)-)?dependencies$"
)


def declares_tokio_in_toml(text):
    """True when a dependency table names a Tokio crate, in any spelling.

    Section-scoped, because a `tokio-adapter` *feature* or a comment naming
    `tokio = ...` is not a dependency. The spellings covered are
    `tokio.workspace = true`, `tokio = "1"`, `tokio = { ... }`, the `tokio-*`
    family, and an alias whose inline table names the package it renames.
    """
    section = ""
    for line in text.splitlines():
        header = re.match(r"^\[([^\[\]]+)\]\s*$", line)
        if header:
            section = header.group(1)
            continue
        if not DEPENDENCY_TABLE.match(section):
            continue
        key = re.match(r"^[ \t]*([A-Za-z0-9_-]+)[ \t]*(?:\.|=)", line)
        if key and (key.group(1) == "tokio" or key.group(1).startswith("tokio-")):
            return True
        if re.search(r'package[ \t]*=[ \t]*"tokio(?:-[A-Za-z0-9-]+)?"', line):
            return True
    return False


def workspace_packages():
    """Every workspace member, from `cargo metadata`.

    Fails closed: a workspace this guard cannot enumerate is not a workspace
    with no Tokio dependency.
    """
    try:
        completed = subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"],
            cwd=str(root),
            capture_output=True,
            text=True,
            check=True,
        )
    except (OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"cannot enumerate the workspace manifests: {error}")
    return json.loads(completed.stdout)["packages"]


def is_tokio_crate(name):
    return name == "tokio" or name.startswith("tokio-")


def tokio_holders(packages, read_manifest):
    """Packages declaring a Tokio dependency, with the signal that saw it.

    The two signals are unioned on purpose: the lexical pass proves the dotted
    `tokio.workspace = true` spelling is detected, and the metadata pass is
    authoritative for an alias such as `tokio-app`, which carries no Tokio
    substring in the member manifest that cargo could resolve on its own.
    """
    holders = {}
    for package in packages:
        dependencies = package.get("dependencies", [])
        if any(is_tokio_crate(dependency["name"]) for dependency in dependencies):
            holders[package["name"]] = "metadata dependency"
            continue
        text = read_manifest(package["manifest_path"])
        if text is not None and declares_tokio_in_toml(text):
            holders[package["name"]] = "manifest declaration"
    return holders


def tokio_violations(holders, table):
    """Unlisted holders and stale entries, as messages. Empty means clean."""
    problems = []
    unlisted = sorted(set(holders) - set(table))
    if unlisted:
        problems.append(
            "Tokio dependency declared outside the approved manifest table: "
            + ", ".join(f"{name} ({holders[name]})" for name in unlisted)
        )
    stale = sorted(set(table) - set(holders))
    if stale:
        problems.append(
            "stale Tokio allowlist entry; remove it in the same change: "
            + ", ".join(stale)
        )
    return problems


def tokio_self_test():
    """Executed controls for the manifest rule, in both directions.

    Each arm feeds synthetic packages and manifest text through the same two
    functions the real scan uses, so a control cannot pass by exercising a
    re-implementation of the rule it is supposed to prove.
    """

    def package(name, dependencies=()):
        return {
            "name": name,
            "manifest_path": f"fixture://{name}/Cargo.toml",
            "dependencies": [
                {"name": dependency, "rename": None, "optional": False}
                for dependency in dependencies
            ],
        }

    def reader(texts):
        return lambda manifest: texts.get(manifest)

    def expect(label, packages, texts, must_fail):
        problems = tokio_violations(tokio_holders(packages, reader(texts)), TOKIO_HOLDERS)
        if must_fail and not problems:
            raise SystemExit(f"Tokio rule self-test missed: {label}")
        if not must_fail and problems:
            raise SystemExit(f"Tokio rule self-test over-reached: {label} ({problems[0]})")

    probe = "fixture://i2pr-probe/Cargo.toml"
    expect(
        "dotted declaration in an unlisted crate",
        [package("i2pr-probe")],
        {probe: "[dependencies]\ntokio.workspace = true\n"},
        True,
    )
    expect(
        "plain declaration in an unlisted crate",
        [package("i2pr-probe")],
        {probe: '[dependencies]\ntokio = "1"\n'},
        True,
    )
    expect(
        "inline-table declaration in an unlisted crate",
        [package("i2pr-probe")],
        {probe: "[dependencies]\ntokio = { workspace = true }\n"},
        True,
    )
    expect(
        "dev-dependency in an unlisted crate",
        [package("i2pr-probe")],
        {probe: "[dev-dependencies]\ntokio.workspace = true\n"},
        True,
    )
    expect(
        "aliased dependency resolved from metadata",
        [package("i2pr-probe", ["tokio"])],
        {},
        True,
    )
    expect(
        "feature named after the adapter is not a dependency",
        [package(name, ["tokio"]) for name in TOKIO_HOLDERS] + [package("i2pr-probe")],
        {probe: '[features]\ntokio-adapter = ["dep:tokio-app"]\n'},
        False,
    )
    expect(
        "comment naming the dependency is not a dependency",
        [package(name, ["tokio"]) for name in TOKIO_HOLDERS] + [package("i2pr-probe")],
        {probe: '# tokio.workspace = true is not used here\n[dependencies]\nserde = "1"\n'},
        False,
    )
    approved = [package(name, ["tokio"]) for name in TOKIO_HOLDERS]
    expect("the approved table itself", approved, {}, False)
    expect(
        "an approved entry that no longer holds a dependency",
        [package(name, ["tokio"]) for name in list(TOKIO_HOLDERS)[1:]],
        {},
        True,
    )


# --- scans ------------------------------------------------------------------

def violations(text):
    return [name for name, pattern in patterns.items() if re.search(pattern, text)]


bad = []
contract_sources = []
for path in source.rglob("*.rs"):
    text = path.read_text(encoding="utf-8")
    contract_sources.append(text)
    for category in violations(normalise(text)):
        bad.append(f"{path.relative_to(root)}: forbidden {category} API")
if bad:
    raise SystemExit("i2pr-app-proto runtime/OS boundary violation:\n" + "\n".join(bad))

contract_text = "\n".join(contract_sources)
directional_contract = (
    "pub enum AppToHostMessage",
    "pub enum HostToAppMessage",
    "pub enum AdminToHostMessage",
    "pub enum HostToAdminMessage",
    "pub fn decode_app_to_host_control",
    "pub fn decode_host_to_app_control",
    "pub fn decode_admin_to_host_control",
    "pub fn decode_host_to_admin_control",
    "pub struct RequestId",
    "pub enum RequestErrorCode",
)
missing_contract = [item for item in directional_contract if item not in contract_text]
if missing_contract:
    raise SystemExit(
        "i2pr-app-proto directional contract surface missing: "
        + ", ".join(missing_contract)
    )
if re.search(r"pub enum AppService\s*\{[^}]*BrokeredTcp", contract_text, re.S):
    raise SystemExit("i2pr-app-proto must not expose brokered_tcp as an openable service")

# Both rules are read from the workspace enumeration, never from a path
# prefix: a member that moves, or a dependency spelled through an alias, stays
# visible here.
packages = workspace_packages()
relative_manifests = set()
for package in packages:
    manifest = Path(package["manifest_path"]).resolve()
    if not manifest.is_file():
        raise SystemExit(f"workspace manifest disappeared: {manifest}")
    try:
        relative_manifests.add(manifest.relative_to(root.resolve()).as_posix())
    except ValueError:
        # A member declared outside the repository root is still scanned; it
        # simply has no repo-relative path to assert about.
        continue
if "tools/i2pr-interop/Cargo.toml" not in relative_manifests:
    raise SystemExit(
        "the workspace enumeration omits tools/i2pr-interop; the tools/ "
        "manifest rule would be vacuous"
    )

holders = tokio_holders(
    packages,
    lambda manifest: Path(manifest).read_text(encoding="utf-8"),
)
tokio_problems = tokio_violations(holders, TOKIO_HOLDERS)
if tokio_problems:
    raise SystemExit("Tokio manifest rule: " + "; ".join(tokio_problems))
if mode == "self-test":
    tokio_self_test()

for contract_label in ("i2pr-app-proto", "i2pr-app-manager-proto"):
    package = next((p for p in packages if p["name"] == contract_label), None)
    if package is None:
        raise SystemExit(
            f"{contract_label} is absent from the workspace enumeration"
        )
    forbidden = sorted(
        dependency["name"]
        for dependency in package.get("dependencies", [])
        if BACKEND_CRATE.match(dependency["name"])
    )
    if forbidden:
        raise SystemExit(
            f"{contract_label} must not depend on runtime/OS backend crates: "
            + ", ".join(forbidden)
        )

# Plan 368: the manager contract must stay a two-crate contract and must not name
# an administrator role or the Proposal 170 crate.
manager_manifest = (
    root / "crates/i2pr-app-manager-proto/Cargo.toml"
).read_text(encoding="utf-8")
if "i2pr-i2pcontrol" in manager_manifest:
    raise SystemExit(
        "i2pr-app-manager-proto must not depend on the Proposal 170 crate"
    )

# Plan 368: `i2pr-app-manager-proto` is the private trusted AppManager contract.
# It is runtime-neutral in exactly the Plan 345 class, so it reuses the same rule
# set rather than a narrower one that could be evaded.
#
# Plan 501: the three transport contract crates join this scan. The set of
# scanned targets is recorded, so the transport section cannot be dropped from
# the tuple without the script failing closed -- the raw-scan count alone
# cannot prove that, because the transport grep it replaced is gone.
scanned_targets = []
for label, target, rule_set in (
    ("i2pr-app-manager-proto", root / "crates/i2pr-app-manager-proto/src", patterns),
    ("i2pr-i2pcontrol", root / "crates/i2pr-i2pcontrol/src", i2pcontrol_patterns),
    ("i2pr-i2pcontrol-client", root / "crates/i2pr-i2pcontrol-client/src", netdb_patterns),
    ("i2pr-service-tunnels", root / "crates/i2pr-service-tunnels/src", service_tunnel_patterns),
    ("i2pr-api", root / "crates/i2pr-api/src", i2pr_api_patterns),
    ("i2pr-netdb", root / "crates/i2pr-netdb/src", netdb_patterns),
    ("i2pr-transport", root / "crates/i2pr-transport/src", transport_patterns),
    ("i2pr-transport-ntcp2", root / "crates/i2pr-transport-ntcp2/src", transport_patterns),
    ("i2pr-transport-ssu2", root / "crates/i2pr-transport-ssu2/src", transport_patterns),
):
    scanned_targets.append(label)
    found = scan(target, rule_set)
    if found:
        detail = "\n".join(f"{p}:{n}: forbidden {c} API: {line[:100]}" for p, n, line, c in found)
        raise SystemExit(f"{label} runtime-neutrality violation:\n{detail}")

# Plan 501: the transport section is load-bearing, so its presence is asserted
# STRUCTURALLY -- from the set of targets actually scanned -- rather than from
# a text anchor, which an anchor list can satisfy by naming itself.
for _required_target in (
    "i2pr-i2pcontrol-client",
    "i2pr-transport",
    "i2pr-transport-ntcp2",
    "i2pr-transport-ssu2",
):
    if _required_target not in scanned_targets:
        raise SystemExit(
            "transport runtime-boundary section was removed: "
            + _required_target
        )

# Plan 362: i2pr-api is a wire/state crate; the daemon owns its listeners.
manifest = (root / "crates/i2pr-api/Cargo.toml").read_text(encoding="utf-8")
if re.search(
    r"i2pr-(daemon|runtime|testkit|console|service-tunnels)", manifest
):
    raise SystemExit("i2pr-api must not depend on daemon/runtime/service owners")

# Guard against silent weakening: the pre-existing raw scans above must never
# disappear. Plan 362 only appends to them. The anchor literals are checked in
# addition to the count so that lowering the count floor cannot disable this.
#
# Plan 501 removed exactly ONE raw scan -- the transport grep -- and replaced
# it with the normalised transport section above, which is strictly stronger
# (it sees through grouped `use` trees, and it bans `async fn`/`async_trait`
# as well). The count floor therefore drops by one, and the replacement is
# asserted explicitly below rather than assumed, so the rule cannot be lost
# silently.
raw_scans = len(re.findall(
    r"^if grep|^for manifest in", script_path.read_text(encoding="utf-8"), re.M
))
if raw_scans < 22:
    raise SystemExit(f"pre-existing raw boundary scans were removed: {raw_scans} < 22")
script_text = script_path.read_text(encoding="utf-8")


def shell_only(text):
    """The shell body, with any `<<'PY'` heredoc body blanked out.

    The anchors below are checked against this rather than the whole file, so
    that the anchor list cannot satisfy itself.
    """
    kept, inside = [], False
    for line in text.split("\n"):
        if line.rstrip().endswith("<<'PY'"):
            inside = True
            kept.append(line)
            continue
        if inside:
            if line.rstrip() == "PY":
                inside = False
                kept.append(line)
            else:
                kept.append("")
            continue
        kept.append(line)
    return "\n".join(kept)


shell = shell_only(script_text)

# Each rule anchor is EXECUTED against a construct it must reject. A literal
# that survives in the file but no longer matches anything would otherwise
# satisfy a presence check forever -- which is exactly how a rule dies. A
# failure message has no pattern to exercise, so it is checked as the emitted
# text it is.
SHELL_RULE_ANCHORS = (
    (
        "unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver",
        "fn f() { let _ = unbounded_channel::<u8>(); }\n",
    ),
    (
        "std::thread::sleep|thread::sleep|std::mem::forget|mem::forget",
        "fn f() { std::thread::sleep(limit); }\n",
    ),
    ("tokio::spawn\\(", "fn f() { let owner = tokio::spawn(task()); }\n"),
    ("JoinHandle", "fn f() -> JoinHandle<()> { todo!() }\n"),
)
SHELL_MESSAGE_ANCHORS = (
    "production crate depends on i2pr-testkit",
    "raw JoinHandle ownership requires a reviewed owner-specific implementation",
    "i2pr-netdb must remain runtime-neutral",
    "i2pr-netdb must not own sockets",
    "i2pr-netdb must not touch the filesystem",
    "i2pr-netdb must not own channels or tasks",
    "i2pr-netdb must not depend on Tokio",
    "i2pr-netdb must not depend on persistence",
)
for pattern, fixture in SHELL_RULE_ANCHORS:
    if pattern not in shell:
        raise SystemExit(f"pre-existing raw boundary scan was removed: {pattern!r}")
    if not re.search(pattern, fixture):
        raise SystemExit(
            "raw boundary scan no longer matches a forbidden construct: "
            f"{pattern!r}"
        )
for anchor in SHELL_MESSAGE_ANCHORS:
    if anchor not in shell:
        raise SystemExit(f"pre-existing raw boundary scan was removed: {anchor!r}")

# The Tokio rule replaced a dead glob loop, so its allowlist is asserted
# structurally rather than by a text anchor: the table must still name every
# manifest the old two-value allowlist covered, plus the `tools/` member that
# the old glob could not see. The equality check above supplies the rest.
for _required_holder in ("i2pr-runtime", "i2pr-testkit", "i2pr-interop"):
    if _required_holder not in TOKIO_HOLDERS:
        raise SystemExit(
            "the Tokio manifest table dropped a previously approved manifest: "
            + _required_holder
        )

# Plan 501: the transport section replaced a raw grep, so the raw-scan COUNT
# alone can no longer prove the rule is still there. These anchors are checked
# against the whole script -- not the shell body -- and each is SPLIT so that
# the anchor list cannot satisfy itself by naming the literal it looks for.
# (The scan entries themselves are asserted structurally, above.)
for anchor in (
    "transport_patterns" + " = {",
    "TRANSPORT_ALLOWED_NET_TYPES" + " = (",
):
    if anchor not in script_text:
        raise SystemExit(f"transport runtime-boundary section was removed: {anchor!r}")

# Every published count is DERIVED from the rule set it describes, so none of
# them can drift again. The `i2pr-api` line used to claim "8 rules" while the
# rule set carried seven.
print(
    "i2pr-app-proto runtime/OS boundary: ok "
    f"({len(patterns)} rules, positive control passed)\n"
    "i2pr-api runtime-neutrality: ok "
    f"({len(i2pr_api_patterns)} rules, grouped-import positive controls passed)\n"
    "i2pr-netdb runtime-neutrality: ok "
    f"({len(netdb_patterns)} rules, per-rule positive controls passed)\n"
    "transport runtime-neutrality: ok "
    f"({len(transport_patterns)} rules, per-rule positive controls passed)\n"
    "Tokio manifest rule: ok "
    f"({len(holders)} approved holders, table matches the tree)"
)
if mode == "self-test":
    print(
        "runtime-boundary guard self-test: ok "
        f"({len(SHELL_RULE_ANCHORS)} rule anchors executed, "
        f"{len(SHELL_MESSAGE_ANCHORS)} message anchors present, "
        f"{len(TOKIO_HOLDERS)} Tokio holders exercised)"
    )
PY

# std::net::IpAddr/SocketAddr values are allowed as validated data, but
# listener/stream ownership is forbidden in the runtime-neutral crate.
if grep -REn 'TcpListener|TcpStream|UdpSocket|UnixListener|UnixStream' \
  "$root/crates/i2pr-service-tunnels/src" >/dev/null; then
  echo "i2pr-service-tunnels must not own listeners or streams; daemon owns sockets" >&2
  exit 1
fi

if grep -En 'i2pr-transport|i2pr-tunnel|i2pr-runtime|i2pr-daemon|i2pr-testkit' \
  "$root/crates/i2pr-service-tunnels/Cargo.toml" >/dev/null; then
  echo "i2pr-service-tunnels must not depend on transport/tunnel internals, runtime, daemon, or testkit" >&2
  exit 1
fi

if grep -REn "unbounded_channel|unbounded::<|UnboundedSender|UnboundedReceiver" \
  "$root/crates/i2pr-service-tunnels/src" >/dev/null; then
  echo "unbounded asynchronous channels are forbidden in service-tunnels source" >&2
  exit 1
fi

echo "runtime boundary checks passed"
