#!/usr/bin/env python3
"""Plan 556 -- planning-registry and advertisement drift guard.

The planning system's authority order is
plans/closure/<subsystem>/*-status.md > executable tests/scripts > ADRs > prose.
It only works if the index agrees with the closure tree and if an advertisement
is a statement of evidence rather than of intent. Two drifts break it silently,
and both have actually occurred in this repository:

1. A plan that has closed, while the registry still says it is open. Plan 549
   is the measured case: its row says "registered" and no
   plans/closure/network-participation/549-status.md exists, while an older
   document cited that record as if it did. The inverse is equally damaging: a
   row that says "closed" while the closure file it names is absent makes the
   authority unreadable -- a reader follows the link and finds nothing, and
   plans/closure/floodfill/284-status.md was named in this tree without
   existing.

2. An advertised surface with no closure behind it. specs/support.toml is the
   machine-readable claim set, and "advertised" is the claim that the
   repository vouches for a surface. ADR 0042 makes the rule explicit: an
   advertised surface must name a closure record that exists.

This guard reads and fails closed. It is deterministic, offline, opens no
socket, spawns nothing, and never shells out to git -- an unstaged closure file
must be visible to it, because that is exactly when the guard needs to speak.
--self-test builds synthetic registries under a temporary directory and proves
each rule rejects the violation it claims to detect; it never writes inside the
repository.

Exit codes: 0 = no violation; 1 = at least one violation (listed on stderr);
2 = the guard could not run (a broken tree is not a pass).

Run with python3. Passing these scripts to bash garbles them and exits 2.
"""

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

REGISTRY = "plans/registry.md"
CLOSURE_DIR = "plans/closure"
SUPPORT = "specs/support.toml"

# A registry row's state cell projects the plan's i2pr token onto a codegg
# state (see the vocabulary table in plans/registry.md). Only the prefixes are
# load-bearing here; the tokens themselves are free-form.
_OPEN_PREFIXES = ("registered", "ready", "pending", "next ")
_ACTIVE_PREFIXES = ("in-progress", "in progress", "active")
_CLOSED_PREFIXES = ("closed", "passed")
_OTHER_PREFIXES = (
    ("blocked", "blocked"),
    ("stopped", "stopped"),
    ("retained", "retained"),
    ("partially", "retained"),
    ("superseded", "superseded"),
    ("archived", "archived"),
    ("skipped", "archived"),
    ("retired", "archived"),
)

# plans/closure/<subsystem>/<NNN>-<name>.md, with or without the plans/ prefix
# and with any suffix the record uses (-status.md, -status-amendment-...md,
# -closure.md, ...).
_CLOSURE_PATH = re.compile(
    r"(?:plans/)?closure/([a-z0-9][a-z0-9-]*)/(\d+)-([A-Za-z0-9._-]+)\.md"
)
_SEPARATOR = re.compile(r"^[\s|:\-]+$")
_ADVERTISED_TRUE = re.compile(r"^\s*advertised\s*=\s*true\s*$", re.M)
_ADVERTISED_FALSE = re.compile(r"^\s*advertised\s*=\s*false\s*$", re.M)


def _strip(cell):
    return cell.replace("*", "").replace(chr(96), "").strip()


def state_class(cell):
    """The codegg state a registry state cell projects, or None."""
    text = _strip(cell).lower()
    if not text:
        return None
    if text.startswith(_OPEN_PREFIXES):
        return "open"
    if text.startswith(_ACTIVE_PREFIXES):
        return "active"
    if text.startswith(_CLOSED_PREFIXES):
        return "closed"
    for prefix, klass in _OTHER_PREFIXES:
        if text.startswith(prefix):
            return klass
    return None


def _plan_number(cell):
    """The plan number a registry cell starts with, as written.

    Kept as a string on purpose: early plans are written 001, plan zero is 0,
    and the closure filename must be built from exactly what the row wrote.
    """
    match = re.match(r"^(\d{1,4})\b", _strip(cell))
    return match.group(1) if match else None


def _cells(line):
    return [cell.strip() for cell in line.strip().strip("|").split("|")]


def registry_rows(root):
    """(plan, state, cells, row_text) for every plan row in the registry.

    The state cell must immediately follow the plan-number cell. That
    adjacency is what separates a plan row from the many prose tables in the
    registry that also begin with a number.
    """
    path = root / REGISTRY
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.lstrip().startswith("|"):
            continue
        if _SEPARATOR.match(line.strip()):
            continue
        cells = _cells(line)
        for index in range(len(cells) - 1):
            plan = _plan_number(cells[index])
            state = state_class(cells[index + 1])
            if plan is not None and state is not None:
                rows.append((plan, state, cells, line))
                break
    return rows


def resolve_subsystem(root, cells, row_text):
    """The subsystem whose closure directory holds this plan's record.

    Preferred: a cell that is exactly a subsystem directory name. Fallback: the
    subsystem in an implementation/ or closure/ link inside the row. Returns an
    empty string when the row does not say -- the caller fails closed rather
    than guessing, because a global plan number can collide across subsystems
    (Plan 349 and Plan 368 each have two records).
    """
    closure_root = root / CLOSURE_DIR
    implementation_root = root / "plans" / "implementation"
    known = {path.name for path in closure_root.iterdir() if path.is_dir()}
    known |= {path.name for path in implementation_root.iterdir() if path.is_dir()}
    for cell in cells:
        candidate = _strip(cell)
        if candidate in known:
            return candidate
    for match in re.finditer(
        r"(?:plans/)?(?:implementation|closure)/([a-z0-9][a-z0-9-]*)/", row_text
    ):
        if match.group(1) in known:
            return match.group(1)
    return ""


def open_rows_with_closures(root):
    """Rule 1 -- an open row must not already have a closure record."""
    violations = []
    for plan, state, cells, text in registry_rows(root):
        if state not in ("open", "active"):
            continue
        subsystem = resolve_subsystem(root, cells, text)
        if not subsystem:
            violations.append(
                f"rule 1: plan {plan}: the registry says {state!r} but no "
                f"subsystem could be resolved from the row; refusing to guess "
                f"(a number can collide across subsystems)"
            )
            continue
        closure = root / CLOSURE_DIR / subsystem / f"{plan}-status.md"
        if closure.is_file():
            violations.append(
                f"rule 1: plan {plan}: the registry row says {state!r} while "
                f"{CLOSURE_DIR}/{subsystem}/{plan}-status.md exists; move the "
                f"row (or the record) so the index and the closure tree agree"
            )
    return violations


def closed_rows_missing_closures(root):
    """Rule 2 -- a closed row's own closure record must exist on disk."""
    violations = []
    for plan, state, _cells_, text in registry_rows(root):
        if state != "closed":
            continue
        for match in _CLOSURE_PATH.finditer(text):
            subsystem, number, name = match.group(1), match.group(2), match.group(3)
            if number != plan:
                # A cross-reference to another plan's record is prose, not this
                # row's evidence; only the row's own record is load-bearing.
                continue
            path = root / CLOSURE_DIR / subsystem / f"{number}-{name}.md"
            if not path.is_file():
                violations.append(
                    f"rule 2: plan {plan}: the registry row says 'closed' and "
                    f"names {CLOSURE_DIR}/{subsystem}/{number}-{name}.md, but "
                    f"that file does not exist"
                )
    return violations


def _surface_blocks(text):
    return re.split(r"^\[\[surface\]\]\s*$", text, flags=re.M)[1:]


def _surface_id(block):
    match = re.search(r'^\s*id\s*=\s*"([^"]*)"', block, re.M)
    return match.group(1) if match else "<unnamed>"


def _surface_evidence(block):
    match = re.search(r"^\s*evidence\s*=\s*\[(.*?)\]", block, re.S | re.M)
    if not match:
        return []
    return re.findall(r'"([^"]+)"', match.group(1))


def advertisement_violations(root):
    """Rule 3 -- an advertised surface must name a closure record that exists."""
    violations = []
    text = (root / SUPPORT).read_text(encoding="utf-8")
    for block in _surface_blocks(text):
        if not _ADVERTISED_TRUE.search(block):
            continue
        ident = _surface_id(block)
        existing = []
        for entry in _surface_evidence(block):
            if not entry.startswith(("plans/closure/", "closure/")):
                continue
            candidate = entry if entry.startswith("plans/") else f"plans/{entry}"
            if (root / candidate).is_file():
                existing.append(candidate)
        if not existing:
            violations.append(
                f"rule 3: support surface {ident!r} is advertised but its "
                f"evidence names no closure record that exists on disk; "
                f"ADR 0042 requires an advertisement to cite its closure"
            )
    return violations


def evidence_violations(root):
    """Rule 4 -- every evidence path a surface names must exist on disk.

    A claim whose evidence has moved, or was never written, is not a claim. The
    check is deliberately path-shaped: a bare token or a URL is not a repo path
    and is skipped, and a trailing parenthesised annotation is stripped before
    resolution.
    """
    violations = []
    text = (root / SUPPORT).read_text(encoding="utf-8")
    for block in _surface_blocks(text):
        ident = _surface_id(block)
        for entry in _surface_evidence(block):
            path = re.split(r"\s+\(", entry, 1)[0].strip()
            if path.startswith(("http://", "https://")) or "/" not in path:
                continue
            if not (root / path).exists():
                violations.append(
                    f"rule 4: support surface {ident!r} names evidence {path!r} "
                    f"which does not exist; a claim whose evidence is missing is "
                    f"not a claim"
                )
    return violations


def advertisement_counts(root):
    """(surfaces, advertised_true, advertised_false, unmarked)."""
    text = (root / SUPPORT).read_text(encoding="utf-8")
    blocks = _surface_blocks(text)
    true = sum(1 for block in blocks if _ADVERTISED_TRUE.search(block))
    false = sum(1 for block in blocks if _ADVERTISED_FALSE.search(block))
    return len(blocks), true, false, len(blocks) - true - false


def scan(root):
    return (
        open_rows_with_closures(root)
        + closed_rows_missing_closures(root)
        + advertisement_violations(root)
        + evidence_violations(root)
    )


# ---------------------------------------------------------------------------
# Self-test. Synthetic trees only; nothing under the repository root is written.
# ---------------------------------------------------------------------------

_CLEAN_REGISTRY = """# Registry

| Plan | State | Subsystem | Handoff |
| --- | --- | --- | --- |
| 900 | registered | demo | implementation/demo/900-an-open-plan.md |
| 901 | closed | demo | implementation/demo/901-a-closed-plan.md -- closure plans/closure/demo/901-status.md |
"""

_OPEN_WITH_CLOSURE_REGISTRY = """# Registry

| Plan | State | Subsystem | Handoff |
| --- | --- | --- | --- |
| 900 | registered | demo | implementation/demo/900-an-open-plan.md -- closure plans/closure/demo/900-status.md |
| 901 | closed | demo | implementation/demo/901-a-closed-plan.md -- closure plans/closure/demo/901-status.md |
"""

_MISSING_CLOSURE_REGISTRY = """# Registry

| Plan | State | Subsystem | Handoff |
| --- | --- | --- | --- |
| 900 | registered | demo | implementation/demo/900-an-open-plan.md |
| 902 | closed | demo | implementation/demo/902-a-closed-plan.md -- closure plans/closure/demo/902-status.md |
"""

_UNKNOWN_SUBSYSTEM_REGISTRY = """# Registry

| Plan | State | Handoff |
| --- | --- | --- |
| 903 | registered | no path and no subsystem here |
"""

_CLEAN_SUPPORT = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
evidence = ["crates/demo.rs"]
advertised = false
"""

_ADVERTISED_NO_EVIDENCE_SUPPORT = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
advertised = true
"""

_ADVERTISED_WITH_EVIDENCE_SUPPORT = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
evidence = ["crates/demo.rs", "plans/closure/demo/901-status.md"]
advertised = true
"""

_EVIDENCE_MISSING_SUPPORT = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
evidence = ["crates/demo.rs", "crates/missing.rs"]
advertised = false
"""


def _make_tree(root, registry, closure, support=_CLEAN_SUPPORT):
    tree = root / "tree"
    (tree / "plans" / "closure" / "demo").mkdir(parents=True, exist_ok=True)
    (tree / "plans" / "implementation" / "demo").mkdir(parents=True, exist_ok=True)
    (tree / "specs").mkdir(parents=True, exist_ok=True)
    (tree / "crates").mkdir(parents=True, exist_ok=True)
    (tree / "crates" / "demo.rs").write_text("// demo\n", encoding="utf-8")
    (tree / REGISTRY).write_text(registry, encoding="utf-8")
    (tree / SUPPORT).write_text(support, encoding="utf-8")
    (tree / "plans" / "closure" / "demo" / f"{closure}-status.md").write_text(
        "# closure\n", encoding="utf-8"
    )
    return tree


def self_test(root):
    """Prove each rule rejects its violation and accepts a clean tree."""
    failures = []

    with tempfile.TemporaryDirectory() as tmp:
        tmp_root = Path(tmp)
        if tmp_root.resolve().is_relative_to(root.resolve()):
            return ["self-test refused: temporary directory nested under the repository"]

        cases = [
            ("clean", _CLEAN_REGISTRY, "901", _CLEAN_SUPPORT, 0, ""),
            ("open-with-closure", _OPEN_WITH_CLOSURE_REGISTRY, "901",
             _CLEAN_SUPPORT, 1, "rule 1:"),
            ("closed-missing-closure", _MISSING_CLOSURE_REGISTRY, "901",
             _CLEAN_SUPPORT, 1, "rule 2:"),
            ("unknown-subsystem", _UNKNOWN_SUBSYSTEM_REGISTRY, "901",
             _CLEAN_SUPPORT, 1, "rule 1:"),
            ("advertised-no-evidence", _CLEAN_REGISTRY, "901",
             _ADVERTISED_NO_EVIDENCE_SUPPORT, 1, "rule 3:"),
            ("advertised-with-evidence", _CLEAN_REGISTRY, "901",
             _ADVERTISED_WITH_EVIDENCE_SUPPORT, 0, ""),
            ("evidence-missing", _CLEAN_REGISTRY, "901",
             _EVIDENCE_MISSING_SUPPORT, 1, "rule 4:"),
        ]
        for index, (label, registry, closure, support, expected, prefix) in enumerate(cases):
            case_root = tmp_root / f"case{index}"
            case_root.mkdir()
            tree = _make_tree(case_root, registry, closure, support)
            # The open-with-closure case needs the record for plan 900 too.
            if label == "open-with-closure":
                (tree / "plans" / "closure" / "demo" / "900-status.md").write_text(
                    "# closure\n", encoding="utf-8"
                )
            try:
                found = scan(tree)
            except Exception as exc:  # a self-test that cannot run is a failure
                failures.append(f"{label}: scan raised {exc!r}")
                continue
            if expected == 0:
                if found:
                    failures.append(f"{label}: expected a clean tree, got {found[0]}")
            elif len(found) != expected:
                failures.append(
                    f"{label}: expected {expected} violation(s), got {len(found)}: {found}"
                )
            elif prefix and not any(item.startswith(prefix) for item in found):
                failures.append(f"{label}: expected {prefix!r}, got {found[0]!r}")
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="prove each rule rejects the violation it claims to detect",
    )
    parser.add_argument(
        "--root",
        default=str(Path(__file__).resolve().parent.parent),
        help="repository root (default: the parent of this script)",
    )
    args = parser.parse_args()
    root = Path(args.root).resolve()

    try:
        if args.self_test:
            failures = self_test(root)
            for failure in failures:
                print(f"check-plan-registry-drift: FAIL: {failure}", file=sys.stderr)
            if failures:
                return 1
            print("check-plan-registry-drift: self-test ok")
            return 0

        violations = scan(root)
        surfaces, advertised, declared, unmarked = advertisement_counts(root)
        rows = registry_rows(root)
    except FileNotFoundError as exc:
        print(f"check-plan-registry-drift: cannot run: {exc}", file=sys.stderr)
        return 2
    except Exception as exc:  # fail closed: an unreadable tree is not a pass
        print(
            "check-plan-registry-drift: cannot run; refusing to report success "
            f"on an unchecked tree: {exc}",
            file=sys.stderr,
        )
        return 2

    for violation in violations:
        print(f"check-plan-registry-drift: FAIL: {violation}", file=sys.stderr)
    if violations:
        print(
            f"check-plan-registry-drift: {len(violations)} violation(s). The "
            f"registry, the closure tree and the advertised set must agree; see "
            f"docs/adr/0042-production-posture.md.",
            file=sys.stderr,
        )
        return 1
    print(
        f"check-plan-registry-drift: ok ({len(rows)} plan rows; support "
        f"surfaces {surfaces}: {advertised} advertised, {declared} not "
        f"advertised, {unmarked} unmarked)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
