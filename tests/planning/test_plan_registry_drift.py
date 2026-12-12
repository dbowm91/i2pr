"""Plan 556 -- tests for scripts/check-plan-registry-drift.py.

The guard exists because the registry and the closure tree drifted twice in
this repository and nobody noticed: a registered plan whose closure record did
not exist (549), and a closed row naming a closure file that was never written
(284). A third drift -- an advertised support surface with no closure behind it
-- is the one ADR 0042 makes a hard rule.

Every case below builds a throwaway tree. The repository's own registry,
closure tree and support inventory are only ever read, never mutated.
"""

from __future__ import annotations

import importlib.util
import shutil
import tempfile
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = REPO_ROOT / "scripts" / "check-plan-registry-drift.py"


def _load_guard():
    spec = importlib.util.spec_from_file_location("plan_registry_drift_guard", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


GUARD = _load_guard()

CLEAN_REGISTRY = """# Registry

| Plan | State | Subsystem | Handoff |
| --- | --- | --- | --- |
| 900 | registered | demo | implementation/demo/900-open.md |
| 901 | closed | demo | implementation/demo/901-closed.md -- closure plans/closure/demo/901-status.md |
"""

OPEN_WITH_CLOSURE_REGISTRY = CLEAN_REGISTRY.replace(
    "| 900 | registered | demo | implementation/demo/900-open.md |",
    "| 900 | registered | demo | implementation/demo/900-open.md -- closure plans/closure/demo/900-status.md |",
)

ACTIVE_WITH_CLOSURE_REGISTRY = CLEAN_REGISTRY.replace(
    "| 900 | registered |", "| 900 | active |"
)

MISSING_CLOSURE_REGISTRY = """# Registry

| Plan | State | Subsystem | Handoff |
| --- | --- | --- | --- |
| 900 | registered | demo | implementation/demo/900-open.md |
| 902 | closed | demo | implementation/demo/902-closed.md -- closure plans/closure/demo/902-status.md |
"""

UNKNOWN_SUBSYSTEM_REGISTRY = """# Registry

| Plan | State | Handoff |
| --- | --- | --- |
| 903 | registered | no path and no subsystem here |
"""

SUPPORT_NOT_ADVERTISED = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
evidence = ["crates/demo.rs"]
advertised = false
"""

SUPPORT_ADVERTISED_NO_EVIDENCE = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
advertised = true
"""

SUPPORT_EVIDENCE_MISSING = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
evidence = ["crates/demo.rs", "crates/missing.rs"]
advertised = false
"""

SUPPORT_ADVERTISED_WITH_EVIDENCE = """schema = 1
[[surface]]
id = "demo.surface"
status = "experimental"
evidence = ["crates/demo.rs", "plans/closure/demo/901-status.md"]
advertised = true
"""


class SyntheticTreeTest(unittest.TestCase):
    """Each rule must fire on its own drift and stay silent on a clean tree."""

    def setUp(self) -> None:
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def make_tree(self, registry, closure_records=("901",), support=SUPPORT_NOT_ADVERTISED):
        tree = Path(self.tmp) / "tree"
        (tree / "plans" / "closure" / "demo").mkdir(parents=True, exist_ok=True)
        (tree / "plans" / "implementation" / "demo").mkdir(parents=True, exist_ok=True)
        (tree / "specs").mkdir(parents=True, exist_ok=True)
        (tree / "crates").mkdir(parents=True, exist_ok=True)
        (tree / "crates" / "demo.rs").write_text("// demo\n", encoding="utf-8")
        (tree / "plans" / "registry.md").write_text(registry, encoding="utf-8")
        (tree / "specs" / "support.toml").write_text(support, encoding="utf-8")
        for record in closure_records:
            (tree / "plans" / "closure" / "demo" / f"{record}-status.md").write_text(
                "# closure\n", encoding="utf-8"
            )
        return tree

    def test_clean_tree_passes(self) -> None:
        self.assertEqual(GUARD.scan(self.make_tree(CLEAN_REGISTRY)), [])

    def test_registered_row_with_closure_fails(self) -> None:
        tree = self.make_tree(
            OPEN_WITH_CLOSURE_REGISTRY, closure_records=("900", "901")
        )
        found = GUARD.scan(tree)
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("rule 1:"), found[0])
        self.assertIn("900", found[0])

    def test_active_row_with_closure_fails(self) -> None:
        tree = self.make_tree(
            ACTIVE_WITH_CLOSURE_REGISTRY, closure_records=("900", "901")
        )
        found = GUARD.scan(tree)
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("rule 1:"), found[0])

    def test_closed_row_with_present_closure_passes(self) -> None:
        self.assertEqual(GUARD.closed_rows_missing_closures(self.make_tree(CLEAN_REGISTRY)), [])

    def test_closed_row_with_missing_closure_fails(self) -> None:
        found = GUARD.closed_rows_missing_closures(
            self.make_tree(MISSING_CLOSURE_REGISTRY, closure_records=("901",))
        )
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("rule 2:"), found[0])
        self.assertIn("902", found[0])

    def test_open_row_without_subsystem_fails_closed(self) -> None:
        found = GUARD.scan(self.make_tree(UNKNOWN_SUBSYSTEM_REGISTRY))
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("rule 1:"), found[0])
        self.assertIn("903", found[0])

    def test_advertised_without_closure_fails(self) -> None:
        tree = self.make_tree(CLEAN_REGISTRY, support=SUPPORT_ADVERTISED_NO_EVIDENCE)
        found = GUARD.scan(tree)
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("rule 3:"), found[0])
        self.assertIn("demo.surface", found[0])

    def test_surface_with_missing_evidence_fails(self) -> None:
        found = GUARD.scan(self.make_tree(CLEAN_REGISTRY, support=SUPPORT_EVIDENCE_MISSING))
        self.assertEqual(len(found), 1, found)
        self.assertTrue(found[0].startswith("rule 4:"), found[0])
        self.assertIn("crates/missing.rs", found[0])

    def test_advertised_with_closure_passes(self) -> None:
        tree = self.make_tree(CLEAN_REGISTRY, support=SUPPORT_ADVERTISED_WITH_EVIDENCE)
        self.assertEqual(GUARD.scan(tree), [])
        self.assertEqual(GUARD.advertisement_counts(tree), (1, 1, 0, 0))

    def test_self_test_passes(self) -> None:
        self.assertEqual(GUARD.self_test(REPO_ROOT), [])


class RealTreeTest(unittest.TestCase):
    """Invariants that hold on the repository as it stands.

    The overall scan is deliberately not asserted here: while Plan 556 is being
    closed its own row is still 'registered' and its closure record exists,
    which rule 1 is supposed to catch until the parent moves the row. The
    closure-side and advertisement-side invariants are asserted because they
    must hold regardless of that transition.
    """

    def test_registry_parses(self) -> None:
        rows = GUARD.registry_rows(REPO_ROOT)
        self.assertGreater(len(rows), 100)
        self.assertTrue(all(state for _, state, _, _ in rows))

    def test_every_closed_row_names_an_existing_closure(self) -> None:
        self.assertEqual(GUARD.closed_rows_missing_closures(REPO_ROOT), [])

    def test_every_advertised_surface_cites_an_existing_closure(self) -> None:
        self.assertEqual(GUARD.advertisement_violations(REPO_ROOT), [])


if __name__ == "__main__":
    unittest.main()
