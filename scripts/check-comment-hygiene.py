#!/usr/bin/env python3
"""Comment-hygiene guard: comments carry constraints, not planning history.

A source comment may state an invariant, the measured reason for it, and a
durable authority: an ADR number, a Proposal, an RFC, or a path under specs.
It may not carry planning provenance: a plan number, a work-package id, a
path into the plans tree, or a plan-section mark. That history belongs in the
closure records, where a reader looks for it deliberately.

The guard tokenizes Rust before it reads anything, so a plan number inside a
string literal, a raw string, a character literal, or a non-comment block is
not a violation. It reads only the leading header block of every
scripts/check-* file: a rule literal or an error message below the header is
code, and the guard must not force prose rules onto it.

Exit codes: 0 = clean; 1 = at least one violation; 2 = the guard could not
run, including when it cannot enumerate the tree at all: an empty source list
is not a clean tree. --self-test builds accept and reject fixtures and fails
if either arm is wrong, including the string-literal and allowlist arms.

Scope: reads the tree. It never edits a file, opens a socket, or executes a
project script.
"""

from __future__ import annotations

import argparse
import hashlib
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

PLAN_NUMBER = re.compile(r"\b[Pp]lan[ -]?\d+\b")
WORK_PACKAGE = re.compile(r"\bWP\d+")
PLAN_PATH = re.compile(r"plans/(?:closure|implementation|subsystems)/")
PLAN_SECTION = re.compile(r"\b[Pp]lan\s*\u00a7")
CANDIDATE = re.compile(r"plan|wp\d|\u00a7", re.IGNORECASE)
RAW_PREFIX = re.compile(r'(?:br|cr|r)(#*)["]')

RULES = (
    (PLAN_NUMBER, "plan number"),
    (WORK_PACKAGE, "work-package id"),
    (PLAN_PATH, "plans-tree path"),
    (PLAN_SECTION, "plan section mark"),
)

# path -> {digest12: reason}. A digest is sha256 of the stripped comment text.
ALLOWLIST: dict[str, dict[str, str]] = {}

# Files whose bytes are pinned by a guard, byte for byte.
#
# Each of these is hashed raw by a sibling guard test, which asserts the
# digest of the whole file. Editing a comment in one changes that digest and
# fails the guard, so the sweep cannot touch them: the pinned-bytes invariant
# outranks the comment policy. They are listed explicitly rather than derived,
# so widening the exemption is a visible diff a reviewer can refuse.
PINNED_FILES: frozenset[str] = frozenset(
    {
        "crates/i2pr-daemon/tests/advertisement_evidence_boundary.rs",
        "crates/i2pr-daemon/tests/exploratory_driver_boundary.rs",
        "crates/i2pr-daemon/tests/exploratory_driver_live.rs",
        "crates/i2pr-daemon/tests/floodfill_selection_visibility.rs",
        "crates/i2pr-daemon/tests/floodfill_selection_visibility_boundary.rs",
        "crates/i2pr-daemon/tests/floodfill_statistic_accounting.rs",
        "crates/i2pr-daemon/tests/floodfill_statistic_accounting_boundary.rs",
        "crates/i2pr-daemon/tests/netdb_prune_walk.rs",
        "crates/i2pr-daemon/tests/netdb_prune_walk_boundary.rs",
        "crates/i2pr-daemon/tests/netdb_retention_boundary.rs",
        "crates/i2pr-daemon/tests/netdb_retention_live.rs",
        "crates/i2pr-daemon/tests/netdb_retention_posture.rs",
        "crates/i2pr-daemon/tests/netdb_retention_posture_boundary.rs",
        "crates/i2pr-daemon/tests/participation_release.rs",
        "crates/i2pr-daemon/tests/participation_release_boundary.rs",
        "crates/i2pr-daemon/tests/peer_pool_fallback.rs",
        "crates/i2pr-daemon/tests/peer_pool_fallback_boundary.rs",
        "crates/i2pr-daemon/tests/peer_reconcile_boundary.rs",
        "crates/i2pr-daemon/tests/peer_reconcile_live.rs",
        "crates/i2pr-daemon/tests/publication_bound_address.rs",
        "crates/i2pr-daemon/tests/publication_bound_address_boundary.rs",
        "crates/i2pr-daemon/tests/router_info_export.rs",
        "crates/i2pr-daemon/tests/router_info_export_boundary.rs",
        "crates/i2pr-daemon/tests/router_info_publication.rs",
        "crates/i2pr-daemon/tests/router_info_publication_boundary.rs",
        "crates/i2pr-daemon/tests/routing_table_population_lock.rs",
        "crates/i2pr-daemon/tests/routing_table_population_lock_boundary.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_requester.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_requester_boundary.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_requester_lock.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_requester_lock_boundary.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_target.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_target_boundary.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_target_lock.rs",
        "crates/i2pr-daemon/tests/ssu2_relay_target_lock_boundary.rs",
        "specs/support.toml",
    }
)


def digest(text: str) -> str:
    return hashlib.sha256(text.strip().encode("utf-8")).hexdigest()[:12]


def violations_in_comment(text: str) -> list[tuple[str, str]]:
    found: list[tuple[str, str]] = []
    for pattern, label in RULES:
        match = pattern.search(text)
        if match:
            found.append((label, match.group(0)))
    return found


def iter_rust_comments(text: str) -> list[tuple[int, str]]:
    """Every comment region line as (line number, comment text).

    Handles line comments, nested block comments, normal strings, byte and C
    strings, raw strings with any hash count, and char literals versus
    lifetimes. Text inside any literal is never yielded.
    """
    results: list[tuple[int, int, str]] = []
    i, n, line = 0, len(text), 1
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
            continue
        if c == "/" and i + 1 < n and text[i + 1] == "/":
            j = text.find("\n", i)
            if j < 0:
                j = n
            results.append((line, i - (text.rfind("\n", 0, i) + 1) + 2, text[i + 2 : j]))
            i = j
            continue
        if c == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            i += 2
            col = i - (text.rfind("\n", 0, i) + 1)
            buf: list[str] = []
            while i < n:
                if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    buf.append("/*")
                    i += 2
                    continue
                if text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    i += 2
                    if depth == 0:
                        break
                    buf.append("*/")
                    continue
                if text[i] == "\n":
                    results.append((line, col, "".join(buf)))
                    buf = []
                    col = 0
                    line += 1
                    i += 1
                    continue
                buf.append(text[i])
                i += 1
            if buf:
                results.append((line, col, "".join(buf)))
            continue
        if c in "brc":
            match = RAW_PREFIX.match(text, i)
            if match and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
                hashes = match.group(1)
                i = match.end()
                closing = '"' + hashes
                j = text.find(closing, i)
                if j < 0:
                    j = n
                line += text.count("\n", i, j)
                i = j + len(closing) if j < n else n
                continue
        if c == '"':
            i += 1
            while i < n:
                ch = text[i]
                if ch == "\\":
                    if i + 1 < n and text[i + 1] == "\n":
                        line += 1
                    i += 2
                    continue
                if ch == '"':
                    i += 1
                    break
                if ch == "\n":
                    line += 1
                i += 1
            continue
        if c == "'":
            if i + 1 < n and text[i + 1] == "\\":
                j = i + 2
                while j < n and text[j] != "'":
                    if text[j] == "\n":
                        line += 1
                    j += 1
                i = j + 1
                continue
            if i + 2 < n and text[i + 2] == "'":
                i += 3
                continue
            i += 1
            continue
        i += 1
    return results


def script_header(path: Path, text: str) -> list[tuple[int, str]]:
    """The leading header block of a check script, as (line, text).

    Python: shebang, leading hash comments, then the module docstring. Shell:
    shebang then hash comments. The scan stops at the first line of code, so a
    rule literal below the header is never read.
    """
    lines = text.splitlines()
    out: list[tuple[int, str]] = []
    i = 0
    if lines and lines[0].startswith("#!"):
        i = 1
    quote: str | None = None
    while i < len(lines):
        stripped = lines[i].strip()
        if quote is not None:
            if quote in stripped:
                out.append((i + 1, stripped.split(quote)[0]))
                break
            out.append((i + 1, stripped))
            i += 1
            continue
        if stripped == "":
            i += 1
            continue
        if stripped.startswith("#"):
            out.append((i + 1, stripped[1:]))
            i += 1
            continue
        if path.suffix == ".py" and (stripped.startswith('"""') or stripped.startswith("'''")):
            quote = stripped[:3]
            rest = stripped[3:]
            if quote in rest:
                out.append((i + 1, rest.split(quote)[0]))
                break
            out.append((i + 1, rest))
            i += 1
            continue
        break
    return [(line, 0, text) for line, text in out]


def scan_comment_lines(
    rel: str,
    lines: list[tuple[int, int, str]],
    allowlist: dict[str, dict[str, str]],
) -> list[tuple[str, int, str, str, str]]:
    if rel in PINNED_FILES:
        return []
    out: list[tuple[str, int, str, str, str]] = []
    allowed = allowlist.get(rel, {})
    for line, _col, comment in lines:
        if not comment.strip():
            continue
        if digest(comment) in allowed:
            continue
        for label, token in violations_in_comment(comment):
            out.append((rel, line, label, token, comment.strip()[:140]))
    return out


def rust_files() -> list[Path]:
    files: list[Path] = []
    for base in ("crates", "tools", "fuzz"):
        root = ROOT / base
        if root.is_dir():
            files.extend(sorted(root.glob("**/*.rs")))
    return files


def check_script_files() -> list[Path]:
    return [p for p in sorted((ROOT / "scripts").glob("check-*")) if p.suffix in {".py", ".sh"}]


def require_enumerated(rust: list[Path], scripts: list[Path]) -> None:
    """Refuse to scan nothing: an empty list means the tree was not found.

    A guard that reports "clean" because its glob selected no file is the
    failure mode the fail-closed rules exist to prevent, so an unenumerable
    tree is exit 2 ("cannot run"), not a pass.
    """
    if not rust:
        raise RuntimeError(
            "no Rust sources under crates/, tools/ or fuzz/; the scan would pass vacuously"
        )
    if not scripts:
        raise RuntimeError(
            "no scripts/check-* sources; the header scan would pass vacuously"
        )


def scan_tree(allowlist: dict[str, dict[str, str]]) -> list[tuple[str, int, str, str, str]]:
    findings: list[tuple[str, int, str, str, str]] = []
    rust = rust_files()
    scripts = check_script_files()
    require_enumerated(rust, scripts)
    for path in rust:
        rel = path.relative_to(ROOT).as_posix()
        text = path.read_text(encoding="utf-8", errors="replace")
        if not CANDIDATE.search(text):
            continue
        findings.extend(scan_comment_lines(rel, iter_rust_comments(text), allowlist))
    for path in scripts:
        rel = path.relative_to(ROOT).as_posix()
        text = path.read_text(encoding="utf-8", errors="replace")
        if not CANDIDATE.search(text):
            continue
        findings.extend(scan_comment_lines(rel, script_header(path, text), allowlist))
    return findings


def report(findings: list[tuple[str, int, str, str, str]]) -> None:
    for rel, line, label, token, text in findings:
        print(f"{rel}:{line}: {label} {token!r}: {text}", file=sys.stderr)
    print(f"comment-hygiene: {len(findings)} violation(s)", file=sys.stderr)


def self_test() -> int:
    fixture = [
        "fn fixture() {",
        "    //! A module that cites ADR 0044 and Proposal 170.",
        "    // A bare section mark \u00a74 points at a spec and stays.",
        '    let plan = "a plan 123 string is not a comment";',
        '    let raw = r#"plan 456 inside a raw string"#;',
        "    let ch = 'p'; // a char literal is not a comment",
        "    // plan 789 is a provenance prefix.",
        "    let x = 1; // trailing plan 321 is still a comment",
        "    // WP7 is a work-package id.",
        "    // see plans/closure/example.md for history.",
        "    // plan \u00a73 names a section of a plan.",
        "    /* plan 55 in a block comment */",
        "}",
    ]
    comments = {line: text for line, _col, text in iter_rust_comments("\n".join(fixture) + "\n")}
    problems: list[str] = []
    for line in (2, 3, 6):
        if line not in comments:
            problems.append(f"accept line {line} was not read as a comment")
        elif violations_in_comment(comments[line]):
            problems.append(f"accept arm flagged: {comments[line].strip()}")
    for line in (4, 5):
        if line in comments:
            problems.append(f"string on line {line} was read as a comment")
    for line in (7, 8, 9, 10, 11, 12):
        if line not in comments:
            problems.append(f"reject line {line} was not read as a comment")
        elif not violations_in_comment(comments[line]):
            problems.append(f"reject arm missed: {comments[line].strip()}")

    header_sh = "# Plan 12 is provenance.\necho \"Plan 13\"\n"
    sh_lines = script_header(Path("x.sh"), header_sh)
    if not any(violations_in_comment(text) for _line, _col, text in sh_lines):
        problems.append("shell header arm missed the provenance line")
    if any("Plan 13" in text for _line, _col, text in sh_lines):
        problems.append("shell header scan read a body line")
    header_ok = "# ADR 0044 and Proposal 170 are durable.\nset -euo pipefail\n"
    if any(violations_in_comment(text) for _line, _col, text in script_header(Path("x.sh"), header_ok)):
        problems.append("shell header arm flagged a durable citation")

    allow = {"a.rs": {digest(" plan 1 is allowlisted."): "test fixture"}}
    if scan_comment_lines("a.rs", [(1, 0, " plan 1 is allowlisted.")], allow):
        problems.append("allowlist arm did not suppress a listed line")
    if not scan_comment_lines("a.rs", [(1, 0, " plan 1 is allowlisted.")], {}):
        problems.append("allowlist arm suppressed an unlisted line")
    pinned = sorted(PINNED_FILES)[0]
    if scan_comment_lines(pinned, [(1, 0, " plan 1 is pinned.")], {}):
        problems.append("pinned-file arm reported a byte-frozen guard")
    if not scan_comment_lines("a.rs", [(1, 0, " plan 1 is pinned.")], {}):
        problems.append("pinned-file arm suppressed an unpinned file")

    for rust, scripts, label in (
        ([], [Path("x.sh")], "an empty Rust list"),
        ([Path("x.rs")], [], "an empty script list"),
    ):
        try:
            require_enumerated(rust, scripts)
        except RuntimeError:
            pass
        else:
            problems.append(f"enumeration arm accepted {label}")
    try:
        require_enumerated([Path("x.rs")], [Path("x.sh")])
    except RuntimeError:
        problems.append("enumeration arm rejected a populated tree")

    for problem in problems:
        print(f"self-test: {problem}", file=sys.stderr)
    if problems:
        return 1
    print("comment-hygiene self-test passed")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Reject planning provenance in source comments.")
    parser.add_argument("--self-test", action="store_true", help="run the fixture arms")
    args = parser.parse_args(argv)
    try:
        if args.self_test:
            return self_test()
        findings = scan_tree(ALLOWLIST)
    except Exception as error:  # noqa: BLE001 - exit 2 is the contract
        print(f"comment-hygiene: cannot run: {error}", file=sys.stderr)
        return 2
    if findings:
        report(findings)
        return 1
    print("comment-hygiene: clean")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
