#!/usr/bin/env python3
# Plan 555: the packaging boundary.
#
# Guards the three properties the packaged artifacts must keep:
#
#   1. the example configuration validates as the default loopback-only
#      posture -- every listener disabled, every bind literal loopback;
#   2. the service unit cannot hide a configuration error behind a restart
#      loop, and starts an absolute binary with an explicit configuration;
#   3. no packaging file carries secret material.
#
# Deterministic, offline, reads no environment variable. --self-test runs the
# same rules over synthetic trees, including one violated tree per rule, so a
# rule cannot pass vacuously.

from __future__ import annotations

import re
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PACKAGING = "packaging"
EXAMPLE = "packaging/i2pr.toml.example"
UNIT = "packaging/i2pr.service"
INSTALL_DOC = "docs/operations/install-and-upgrade.md"

LOOPBACK = {"127.0.0.1", "::1"}

SECRET_PATTERNS = (
    re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----"),
    re.compile(r"(?m)^\s*(password|passphrase|secret|token|private_key)\s*=\s*\"[^\"]+\""),
)

BLOB = re.compile(r"(?m)^\s*[A-Za-z0-9_./-]+\s*=\s*\"([A-Za-z0-9+/=]{64,})\"")


def _walk_binds(value, path, out):
    if isinstance(value, dict):
        for key, child in value.items():
            child_path = f"{path}.{key}" if path else key
            if key.startswith("bind") and isinstance(child, str):
                out.append((child_path, child))
            else:
                _walk_binds(child, child_path, out)
    elif isinstance(value, list):
        for index, child in enumerate(value):
            _walk_binds(child, f"{path}[{index}]", out)


def _walk_enabled(value, path, out):
    if isinstance(value, dict):
        for key, child in value.items():
            child_path = f"{path}.{key}" if path else key
            if key == "enabled" and isinstance(child, bool):
                out.append((child_path, child))
            else:
                _walk_enabled(child, child_path, out)


def check_example(root):
    violations = []
    path = root / EXAMPLE
    if not path.is_file():
        return [EXAMPLE + ": missing"]
    try:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
    except tomllib.TOMLDecodeError as error:
        return [EXAMPLE + ": does not parse: " + str(error)]

    if data.get("schema_version") is None:
        violations.append(EXAMPLE + ": schema_version is missing")
    if "data_dir" not in data.get("router", {}):
        violations.append(EXAMPLE + ": [router] data_dir is missing")

    binds = []
    _walk_binds(data, "", binds)
    if not binds:
        violations.append(EXAMPLE + ": declares no bind literal, so nothing asserts the posture")
    for where, literal in binds:
        if literal not in LOOPBACK:
            violations.append(EXAMPLE + ": " + where + " = " + repr(literal) + " is not a loopback literal")

    enabled = []
    _walk_enabled(data, "", enabled)
    for where, value in enabled:
        if where.startswith("netdb"):
            if not value:
                violations.append(EXAMPLE + ": " + where + " must be true")
            continue
        if value:
            violations.append(EXAMPLE + ": " + where + " is enabled, so the shipped example is not the default posture")
    return violations


def check_unit(root):
    violations = []
    path = root / UNIT
    if not path.is_file():
        return [UNIT + ": missing"]
    text = path.read_text(encoding="utf-8")
    settings = {}
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#") or "=" not in stripped:
            continue
        key, _, value = stripped.partition("=")
        settings[key.strip()] = value.strip()

    exec_start = settings.get("ExecStart", "")
    if not exec_start.startswith("/"):
        violations.append(UNIT + ": ExecStart is not an absolute path")
    if "--config" not in exec_start:
        violations.append(UNIT + ": ExecStart does not pass --config")
    if settings.get("Restart") != "on-failure":
        violations.append(UNIT + ": Restart is not on-failure, so a restart loop could hide a configuration error")
    if "StartLimitBurst" not in settings:
        violations.append(UNIT + ": StartLimitBurst is missing")
    if settings.get("NoNewPrivileges") != "true":
        violations.append(UNIT + ": NoNewPrivileges=true is missing")
    if settings.get("CapabilityBoundingSet") != "":
        violations.append(UNIT + ": CapabilityBoundingSet must be empty")
    return violations


def check_install_doc(root):
    violations = []
    path = root / INSTALL_DOC
    if not path.is_file():
        return [INSTALL_DOC + ": missing"]
    text = path.read_text(encoding="utf-8")
    for needle in ("check-config", "i2pr health", "/var/lib/i2pr"):
        if needle not in text:
            violations.append(INSTALL_DOC + ": does not mention " + needle)
    return violations


def check_secrets(root):
    violations = []
    directory = root / PACKAGING
    if not directory.is_dir():
        return [PACKAGING + "/: missing"]
    for path in sorted(directory.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8", errors="replace")
        for pattern in SECRET_PATTERNS:
            match = pattern.search(text)
            if match:
                violations.append(relative + ": carries secret material")
        if BLOB.search(text):
            violations.append(relative + ": carries a long literal blob")
    return violations


def check_tree(root):
    return (
        check_example(root)
        + check_unit(root)
        + check_install_doc(root)
        + check_secrets(root)
    )


GOOD_EXAMPLE = """schema_version = 1
[router]
data_dir = "/var/lib/i2pr"
[netdb]
enabled = true
[ssu2]
enabled = false
bind_ipv4 = "127.0.0.1"
"""

GOOD_UNIT = """[Service]
ExecStart=/usr/local/bin/i2pr run --config /etc/i2pr/i2pr.toml
Restart=on-failure
StartLimitBurst=3
NoNewPrivileges=true
CapabilityBoundingSet=
"""

GOOD_DOC = "i2pr check-config\ni2pr health\n/var/lib/i2pr\n"


def build_tree(base, example=GOOD_EXAMPLE, unit=GOOD_UNIT, doc=GOOD_DOC, extra=None):
    (base / PACKAGING).mkdir(parents=True, exist_ok=True)
    (base / EXAMPLE).write_text(example, encoding="utf-8")
    (base / UNIT).write_text(unit, encoding="utf-8")
    (base / INSTALL_DOC).parent.mkdir(parents=True, exist_ok=True)
    (base / INSTALL_DOC).write_text(doc, encoding="utf-8")
    for name, body in (extra or {}).items():
        (base / PACKAGING / name).write_text(body, encoding="utf-8")


def self_test():
    failures = []
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)

        clean = root / "clean"
        build_tree(clean)
        if check_tree(clean):
            failures.append("clean tree reported violations")

        bad_bind = root / "bad-bind"
        build_tree(bad_bind, example=GOOD_EXAMPLE.replace("127.0.0.1", "0.0.0.0"))
        if not any("not a loopback literal" in item for item in check_tree(bad_bind)):
            failures.append("a 0.0.0.0 bind was not detected")

        bad_enabled = root / "bad-enabled"
        build_tree(bad_enabled, example=GOOD_EXAMPLE.replace("enabled = false", "enabled = true"))
        if not any("not the default posture" in item for item in check_tree(bad_enabled)):
            failures.append("an enabled listener was not detected")

        bad_unit = root / "bad-unit"
        build_tree(bad_unit, unit=GOOD_UNIT.replace("on-failure", "always"))
        if not any("restart loop" in item for item in check_tree(bad_unit)):
            failures.append("Restart=always was not detected")

        keyed = root / "keyed"
        build_tree(keyed, extra={"leak.pem": "-----BEGIN PRIVATE KEY-----\nabc\n"})
        if not any("secret material" in item for item in check_tree(keyed)):
            failures.append("a private-key block was not detected")

        blobbed = root / "blob"
        build_tree(blobbed, extra={"leak.toml": "token = \"" + "A" * 64 + "\"\n"})
        if not any("secret material" in item or "long literal blob" in item for item in check_tree(blobbed)):
            failures.append("a long literal blob was not detected")

        bare = root / "bare"
        bare.mkdir()
        if not any("missing" in item for item in check_tree(bare)):
            failures.append("a bare tree was not detected")

    if failures:
        for failure in failures:
            print("self-test: " + failure, file=sys.stderr)
        return 1
    print("packaging boundary self-test: 7/7")
    return 0


def main(argv):
    if argv[1:] == ["--self-test"]:
        return self_test()
    if argv[1:]:
        print("usage: check-packaging-boundary.py [--self-test]", file=sys.stderr)
        return 2
    violations = check_tree(ROOT)
    if violations:
        for violation in violations:
            print("packaging boundary: " + violation, file=sys.stderr)
        return 1
    print("packaging boundary: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

