#!/usr/bin/env python3
"""Skill-claims guard.

A skill is loaded as standing instruction, so a false claim in one is worse
than a false claim in a document: an agent that trusts it follows a path that
is not there. This guard holds three rules that keep a skill honest.

  1. Every backticked repository path in a skill must exist. A skill naming a
     deleted script, test, crate or directory is the defect this guard exists
     to catch. Templates are recognised and skipped: a token containing a
     placeholder angle bracket, a glob, or an obvious marker such as NNN or
     YYYY names a pattern, not a file.
  2. active_plan and next_executable_plan are refused anywhere in a skill.
     Authority lives in the registry and the closure records; a cached token
     goes stale silently and then contradicts them.
  3. Every skill carries name and description frontmatter, and name equals its
     directory, so a bundle cannot be loaded under the wrong name.

Scope: markdown under the skills directory, which the agent-skills symlink
points at. The guard reads the tree and executes no project script, so it
cannot be made to pass by the thing it audits.

Run with python3. Running a .py checker with bash garbles it and exits 2.

Exit codes: 0 = clean; 1 = at least one violation (listed on stderr);
2 = the guard could not run.
"""

from __future__ import annotations

import argparse
import sys
import tempfile
from pathlib import Path

SKILLS = ".opencode/skills"

# The inline-code delimiter, kept out of this source so the guard can scan a
# tree that contains it.
TICK = chr(96)

# Directories a backticked token may name from the repository root. Anything
# else is prose, a command, or a crate-relative path the guard cannot resolve.
ROOT_PREFIXES = (
    ".github/",
    ".opencode/",
    "assets/",
    "crates/",
    "docs/",
    "fuzz/",
    "plans/",
    "scripts/",
    "specs/",
    "tests/",
    "tools/",
)

ROOT_FILES = (
    "AGENTS.md",
    "CONTRIBUTING.md",
    "Cargo.lock",
    "Cargo.toml",
    "GUARDRAILS.md",
    "README.md",
    "rust-toolchain.toml",
    "rustfmt.toml",
)

_PLACEHOLDER_CHARS = "<>*{}[]"

REFUSED_TOKENS = ("active_plan", "next_executable_plan")


def code(value: str) -> str:
    """Wrap a value in inline-code delimiters."""
    return TICK + value + TICK


def skill_files(root: Path) -> list[Path]:
    """Every markdown file under the skills directory, sorted."""
    start = root / SKILLS
    if not start.is_dir():
        return []
    return sorted(
        path
        for path in start.rglob("*.md")
        if path.is_file() and "__pycache__" not in path.parts
    )


def backticked(text: str) -> list[str]:
    """Inline code spans: every odd segment when the text is split on the tick."""
    return text.split(TICK)[1::2]


def frontmatter(text: str) -> str | None:
    """The frontmatter block, or None when the file does not open with one."""
    if not text.startswith("---\n"):
        return None
    end = text.find("\n---", 4)
    if end == -1:
        return None
    return text[4:end]


def frontmatter_keys(block: str) -> dict[str, str]:
    """Top-level key/value pairs, first occurrence winning."""
    out: dict[str, str] = {}
    for line in block.splitlines():
        key, separator, value = line.partition(":")
        if not separator:
            continue
        key = key.strip()
        if not key or " " in key or not key.replace("_", "").isalnum():
            continue
        out.setdefault(key, value.strip())
    return out


def is_path_claim(token: str) -> bool:
    """True when a backticked token claims a repository path."""
    if not token or " " in token:
        return False
    if token.startswith(("http://", "https://")):
        return False
    if any(char in token for char in _PLACEHOLDER_CHARS):
        return False
    if "NNN" in token or "YYYY" in token:
        return False
    return token.startswith(ROOT_PREFIXES) or token in ROOT_FILES or token.startswith("../")


def resolve(root: Path, skill_dir: Path, token: str) -> Path:
    """The filesystem path a claim names."""
    candidate = token.rstrip(".,;:")
    if candidate.startswith("../"):
        return (skill_dir / candidate).resolve()
    return root / candidate


def scan_skill(root: Path, path: Path) -> list[str]:
    """Violations for one skill file."""
    violations: list[str] = []
    rel = path.relative_to(root)
    text = path.read_text(encoding="utf-8")

    block = frontmatter(text)
    if block is None:
        violations.append(f"{rel}: frontmatter missing")
    else:
        keys = frontmatter_keys(block)
        for required in ("name", "description"):
            if not keys.get(required):
                violations.append(f"{rel}: frontmatter has no {code(required)} key")
        name = keys.get("name", "").strip(chr(34)).strip(chr(39))
        if name and name != path.parent.name:
            violations.append(
                f"{rel}: frontmatter name {name} does not match directory "
                f"{path.parent.name}"
            )

    for number, line in enumerate(text.splitlines(), start=1):
        for token in REFUSED_TOKENS:
            if token in line:
                violations.append(
                    f"{rel}:{number}: refused state mirror {code(token)}; read the "
                    "registry instead of caching its value"
                )

    for token in backticked(text):
        claim = token.strip()
        if not is_path_claim(claim):
            continue
        if not resolve(root, path.parent, claim).exists():
            violations.append(f"{rel}: backticked path does not exist: {code(claim)}")

    return violations


def scan(root: Path) -> list[str]:
    """Violations across every skill; empty means clean."""
    files = skill_files(root)
    if not files:
        raise SystemExit(f"check-skill-claims: no markdown under {SKILLS}")
    violations: list[str] = []
    for path in files:
        violations.extend(scan_skill(root, path))
    return violations


# ---------------------------------------------------------------------------
# Self-test. Fixtures live in a temporary tree, so an arm can never be
# satisfied by the state of the real repository.
# ---------------------------------------------------------------------------


def _fixture(root: Path, name: str, body: str) -> None:
    directory = root / SKILLS / name
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "SKILL.md").write_text(body, encoding="utf-8")


def _baseline(root: Path) -> None:
    scripts = root / "scripts"
    scripts.mkdir(exist_ok=True)
    (scripts / "present.sh").write_text("#!/bin/sh\n", encoding="utf-8")
    _fixture(
        root,
        "good",
        "---\nname: good\ndescription: A well-formed skill.\n---\n\n"
        + "See " + code("scripts/present.sh") + " and " + code("../good/SKILL.md") + ".\n"
        + "Templates are allowed: " + code("docs/architecture/i2pr-<crate>.md") + ".\n",
    )


def self_test() -> int:
    """Run the accept and reject arms; 0 means every arm behaved."""
    failures: list[str] = []

    def expect(label: str, body: str, needle: str | None) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            _baseline(root)
            _fixture(root, "arm", body)
            found = scan(root)
            if needle is None:
                if found:
                    failures.append(f"{label}: expected clean, got {found}")
            elif not any(needle in item for item in found):
                failures.append(f"{label}: expected {needle!r}, got {found}")

    expect(
        "accept",
        "---\nname: arm\ndescription: clean\n---\n\nSee " + code("scripts/present.sh") + ".\n",
        None,
    )
    expect(
        "missing-path",
        "---\nname: arm\ndescription: missing\n---\n\nSee " + code("scripts/absent.sh") + ".\n",
        "does not exist",
    )
    expect(
        "state-mirror",
        "---\nname: arm\ndescription: mirror\n---\n\nactive_plan = plan284\n",
        "refused state mirror",
    )
    expect(
        "next-executable",
        "---\nname: arm\ndescription: mirror\n---\n\nnext_executable_plan = 249\n",
        "refused state mirror",
    )
    expect("no-description", "---\nname: arm\n---\n\nSee " + code("scripts/present.sh") + ".\n", "frontmatter has no")
    expect("no-frontmatter", "# arm\n\nSee " + code("scripts/present.sh") + ".\n", "frontmatter missing")
    expect(
        "name-mismatch",
        "---\nname: other\ndescription: wrong name\n---\n\nSee " + code("scripts/present.sh") + ".\n",
        "does not match directory",
    )
    expect(
        "template-skipped",
        "---\nname: arm\ndescription: template\n---\n\nSee " + code("docs/architecture/<crate>.md") + ".\n",
        None,
    )

    for failure in failures:
        print(f"check-skill-claims --self-test: {failure}", file=sys.stderr)
    if failures:
        return 1
    print("check-skill-claims --self-test: every arm behaved")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Skill claim and frontmatter guard.")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--root", default=".")
    args = parser.parse_args()

    if args.self_test:
        return self_test()

    violations = scan(Path(args.root).resolve())
    if violations:
        for violation in violations:
            print(f"check-skill-claims: {violation}", file=sys.stderr)
        return 1
    print("check-skill-claims: every skill claim resolves")
    return 0


if __name__ == "__main__":
    sys.exit(main())
