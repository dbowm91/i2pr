#!/usr/bin/env python3
"""Doc-path guard: every repository path the documentation names exists."""

# The agent-facing documents and the architecture deep-dives name scripts,
# crate sources, tool directories, and skill bundles in backticks. A rename or
# a deletion leaves such a reference pointing at nothing, and the reader --
# usually an agent that trusts the document -- then runs or edits a path that
# is not there. This guard resolves every reference against the tree and fails
# closed on the ones that do not.
#
# What counts as a reference:
#
# * a backticked span whose first whitespace-separated token starts with
#   scripts/, crates/, tools/ or .opencode/. A span may wrap a whole command
#   ("python3 scripts/check-x.py --self-test"); only the first token is a path;
# * a trailing :LINE, :LINE-LINE, :LINE,LINE or :LINE+ citation suffix is
#   stripped and a trailing slash is ignored, so "src/lib.rs:12" and
#   "crates/x/tests/" are resolved as the paths they name;
# * globs, <placeholder> spans, NNN placeholders, brace expansions and
#   ellipses are skipped: they name a family, not a file.
#
# A line that states the path is **absent** is not a reference. The deep-dives
# legitimately record "there is no crates/x/tests/ directory", and one table
# records a pruned script. Those name a path in order to say it is not there,
# so they are exempt. The exemption is a fixed marker list below rather than a
# judgement call, so widening it is a visible diff a reviewer can refuse.
#
# Scope: reads the tree. It never edits a file, opens a socket, or executes a
# project script, so the guard cannot be satisfied by the thing it audits.
#
# Exit codes: 0 = every reference resolves; 1 = at least one does not;
# 2 = the guard could not run. --self-test builds a fixture tree under a
# temporary directory and proves both arms, including the citation
# normalisation and the absence exemption.

from __future__ import annotations

import argparse
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

DOCS = ("AGENTS.md", "README.md", "CONTRIBUTING.md")
ARCHITECTURE_GLOB = "docs/architecture/*.md"
PREFIXES = ("scripts/", "crates/", "tools/", ".opencode/")

BACKTICK = re.compile(r"`([^`\n]+)`")
SPAN = re.compile(r"`[^`\n]*`")
LINE_SUFFIX = re.compile(r":\d+(?:[-,+]\d*)*$")
TRAILING_PUNCTUATION = re.compile(r"[.,;:]$")

# Spans that name a family or a placeholder rather than one path.
PLACEHOLDERS = ("<", ">", "*", "{", "}", "\u2026", "NNN")

# A line carrying one of these says the path is not on disk. The test runs on
# the line with its backticked spans blanked out, so a path whose own name
# contains a marker word cannot hide itself, and the deep-dive table rows that
# put the verdict after the path still match.
ABSENCE_MARKERS = (
    "there is no",
    "not on disk",
    "pruned",
    "absent",
    "does not exist",
    "removed",
)


def documents(root: Path) -> list[str]:
    """Every document this guard reads, in scan order."""
    found = sorted(
        path.relative_to(root).as_posix()
        for path in root.glob(ARCHITECTURE_GLOB)
        if path.is_file()
    )
    return list(DOCS) + found


def reference(span: str) -> str | None:
    """The repository path a backticked span names, or None if it names none."""
    parts = span.split()
    if not parts:
        return None
    token = parts[0]
    if not token.startswith(PREFIXES):
        return None
    if any(marker in token for marker in PLACEHOLDERS):
        return None
    token = LINE_SUFFIX.sub("", token)
    token = TRAILING_PUNCTUATION.sub("", token)
    token = token.rstrip("/")
    return token or None


def states_absence(line: str) -> bool:
    """True when the line says the path it names is not on disk.

    Emphasis markers are dropped and whitespace collapsed first, so
    "There is **no `path` directory**" reads as "there is no directory".
    """
    outside = SPAN.sub(" ", line).replace("*", " ")
    outside = " ".join(outside.split()).lower()
    return any(marker in outside for marker in ABSENCE_MARKERS)


def scan(root: Path) -> tuple[list[tuple[str, int, str]], list[str]]:
    """Return the missing (doc, line, path) triples and unreadable documents."""
    missing: list[tuple[str, int, str]] = []
    unreadable: list[str] = []
    for doc in documents(root):
        try:
            text = (root / doc).read_text(encoding="utf-8")
        except OSError as exc:
            unreadable.append(f"{doc}: {exc}")
            continue
        previous = ""
        for number, line in enumerate(text.splitlines(), 1):
            # Prose wraps: "There is no" can end the line before the path it
            # denies, so the preceding line is part of the context.
            if states_absence(previous + " " + line):
                previous = line
                continue
            previous = line
            for span in BACKTICK.findall(line):
                token = reference(span)
                if token is not None and not (root / token).exists():
                    missing.append((doc, number, token))
    return missing, unreadable


def self_test() -> int:
    """Prove the missing-path arm, the normalisation, and the exemptions."""
    problems: list[str] = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "scripts").mkdir()
        (root / "scripts" / "check-present.sh").write_text(
            "#!/usr/bin/env bash\nexit 0\n", encoding="utf-8"
        )
        (root / "crates" / "i2pr-demo" / "src").mkdir(parents=True)
        (root / "crates" / "i2pr-demo" / "src" / "lib.rs").write_text(
            "", encoding="utf-8"
        )
        (root / "docs" / "architecture").mkdir(parents=True)
        (root / "docs" / "architecture" / "overview.md").write_text(
            "Deep dive: `crates/i2pr-demo/src/lib.rs`.\n", encoding="utf-8"
        )
        (root / "AGENTS.md").write_text(
            "\n".join(
                [
                    "Run `scripts/check-present.sh` first.",
                    "Cited at `crates/i2pr-demo/src/lib.rs:12-14`.",
                    "A glob `scripts/check-*.sh` names a family.",
                    "A placeholder `scripts/<name>.sh` names nothing.",
                    "There is no `crates/i2pr-demo/tests/` directory.",
                    "The pruned `scripts/check-gone.sh` row is history.",
                ]
            )
            + "\n",
            encoding="utf-8",
        )
        (root / "README.md").write_text(
            "Missing: `scripts/check-absent.sh`.\n", encoding="utf-8"
        )
        (root / "CONTRIBUTING.md").write_text(
            "Wrapper: `tools/launcher`.\n", encoding="utf-8"
        )

        missing, unreadable = scan(root)
        if unreadable:
            problems.append(f"self-test fixture was unreadable: {unreadable}")
        expected = [
            ("README.md", 1, "scripts/check-absent.sh"),
            ("CONTRIBUTING.md", 1, "tools/launcher"),
        ]
        if missing != expected:
            problems.append(
                f"self-test arms fired wrongly: expected {expected}, got {missing}"
            )

        # The control that matters: the same scan over a tree where the
        # missing paths exist must report nothing. A guard that always fails
        # is as useless as one that never does.
        (root / "tools" / "launcher").mkdir(parents=True)
        (root / "scripts" / "check-absent.sh").write_text(
            "#!/usr/bin/env bash\nexit 0\n", encoding="utf-8"
        )
        clean, _ = scan(root)
        if clean:
            problems.append(f"self-test control reported a false positive: {clean}")

    for problem in problems:
        print(f"check-doc-paths: self-test: {problem}", file=sys.stderr)
    if problems:
        return 1
    print("check-doc-paths: self-test ok")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description="Fail when a documented repository path does not exist."
    )
    parser.add_argument("--self-test", action="store_true", help="run the fixture arms")
    parser.add_argument("--root", default=str(ROOT), help="repository root")
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    root = Path(args.root).resolve()
    try:
        for doc in DOCS:
            if not (root / doc).is_file():
                print(
                    f"check-doc-paths: cannot run: missing document {doc}",
                    file=sys.stderr,
                )
                return 2
        missing, unreadable = scan(root)
    except Exception as exc:  # an unreadable tree is not a pass
        print(f"check-doc-paths: cannot run: {exc}", file=sys.stderr)
        return 2

    if unreadable:
        for failure in unreadable:
            print(f"check-doc-paths: cannot read {failure}", file=sys.stderr)
        return 2

    for doc, number, token in missing:
        print(
            f"{doc}:{number}: names a path that does not exist: {token}",
            file=sys.stderr,
        )
    if missing:
        print(
            f"check-doc-paths: {len(missing)} reference(s) point at nothing; "
            "fix the document, not this guard",
            file=sys.stderr,
        )
        return 1

    print("check-doc-paths: every documented repository path exists")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
