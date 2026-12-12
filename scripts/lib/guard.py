#!/usr/bin/env python3
"""Shared helpers for the Python guards. Import them; do not fork them.

Every guard needs the same primitives, and they are written once here so a fix
reaches every caller:

* ``ROOT`` -- the repository root, derived from this file's location, never
  from the caller's working directory.
* ``read_text`` -- fail closed. A file that cannot be read or decoded raises
  ``GuardError``; it is never treated as empty and never skipped.
* ``scan_rust`` -- walk a directory for ``*.rs`` and apply a predicate,
  refusing an empty walk so a scan of nothing cannot report success.
* ``Failures`` -- one collector. ``add`` records a violation and
  ``report`` prints them and returns the process exit code, keeping "found a
  violation" (1) distinct from "could not run" (2).

Run ``python3 scripts/lib/guard.py --self-test`` to prove the fail-closed arms.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path
from typing import Callable, Iterable

ROOT = Path(__file__).resolve().parents[2]

EXIT_CLEAN = 0
EXIT_VIOLATION = 1
EXIT_CANNOT_RUN = 2


class GuardError(Exception):
    """The guard could not run. Never a pass."""


def read_text(path: Path | str) -> str:
    try:
        return Path(path).read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as error:
        raise GuardError(f"cannot read {path}: {error}") from error


def scan_rust(
    directory: Path | str,
    predicate: Callable[[Path, str], Iterable[str]],
) -> list[str]:
    """Apply `predicate` to every Rust file under `directory`.

    An empty walk raises: a rule that examines no file has not been evaluated,
    and reporting it as clean is the vacuous pass this module exists to stop.
    """
    base = Path(directory)
    if not base.is_dir():
        raise GuardError(f"scan target is missing: {base}")
    files = sorted(base.rglob("*.rs"))
    if not files:
        raise GuardError(f"scan target contains no Rust source: {base}")
    findings: list[str] = []
    for path in files:
        findings.extend(predicate(path, read_text(path)))
    return findings


class Failures:
    """One collector for a guard's own violations."""

    def __init__(self, name: str) -> None:
        self.name = name
        self.messages: list[str] = []

    def add(self, message: str) -> None:
        self.messages.append(message)

    def extend(self, messages: Iterable[str]) -> None:
        self.messages.extend(messages)

    def report(self) -> int:
        for message in self.messages:
            print(f"{self.name}: FAIL: {message}", file=sys.stderr)
        if self.messages:
            print(f"{self.name}: {len(self.messages)} violation(s)", file=sys.stderr)
            return EXIT_VIOLATION
        print(f"{self.name}: ok")
        return EXIT_CLEAN


def self_test() -> int:
    """Prove the fail-closed arms, including the empty-walk refusal."""
    import tempfile

    problems: list[str] = []

    def rejected(label: str, action) -> None:
        try:
            action()
        except GuardError:
            return
        problems.append(f"{label} was not rejected")

    rejected("a missing file", lambda: read_text(ROOT / "no-such-file"))
    with tempfile.TemporaryDirectory() as tmp:
        empty = Path(tmp)
        rejected("a directory with no Rust source", lambda: scan_rust(empty, lambda p, t: []))
        good = empty / "good.rs"
        good.write_text("fn main() {}\n", encoding="utf-8")
        if scan_rust(empty, lambda path, text: [path.name]) != ["good.rs"]:
            problems.append("a readable Rust file was not scanned")
        undecodable = empty / "bad.rs"
        undecodable.write_bytes(b"\xff\xfe\x00")
        rejected("an undecodable file", lambda: read_text(undecodable))
        rejected("a scan that meets an undecodable file", lambda: scan_rust(empty, lambda p, t: []))
        rejected("a missing directory", lambda: scan_rust(empty / "gone", lambda p, t: []))

    collector = Failures("guard.py")
    if collector.report() != EXIT_CLEAN:
        problems.append("an empty collector did not report clean")
    collector.add("planted violation")
    if collector.report() != EXIT_VIOLATION:
        problems.append("a collector with a violation did not report a failure")

    for problem in problems:
        print(f"guard.py self-test: {problem}", file=sys.stderr)
    if problems:
        return EXIT_VIOLATION
    print("guard.py self-test: ok")
    return EXIT_CLEAN


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Shared guard helper self-test.")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if not args.self_test:
        parser.print_help()
        return EXIT_CANNOT_RUN
    return self_test()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
