"""Fail-closed tests for authenticated key-agreement evidence."""
from __future__ import annotations

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ntcp2_key_agreement import require_key_agreement, require_pq4


class KeyAgreementTests(unittest.TestCase):
    @staticmethod
    def agreement(direction: str = "inbound", generation: int = 1,
                  mode: str = "x25519-mlkem768") -> str:
        return (f'INFO NTCP2 authenticated key agreement completed direction="{direction}" '
                f'link_generation={generation} key_agreement="{mode}"')

    @staticmethod
    def promoted(direction: str = "inbound", generation: int = 1) -> str:
        return (f'INFO NTCP2 authenticated {direction} link promoted '
                f'direction="{direction}" link_generation={generation}')

    def test_exact_generation_and_mode_required(self) -> None:
        mode = "x25519-mlkem768"
        event, promotion = self.agreement(), self.promoted()
        self.assertEqual(require_key_agreement(event + "\n" + promotion, "inbound", mode), 1)
        for malformed in ("", event, promotion, event + "\n" + self.promoted(generation=2),
                          self.agreement(mode="x25519") + "\n" + promotion,
                          event + "\n" + event + "\n" + promotion,
                          event + "\n" + promotion + "\n" + self.promoted(generation=2)):
            with self.subTest(malformed=malformed):
                self.assertEqual(require_key_agreement(malformed, "inbound", mode), 0)
        self.assertEqual(require_key_agreement(event + "\n" + promotion, "outbound", mode), 0)
        colored = event.replace("direction=", "\x1b[3mdirection\x1b[0m=")
        self.assertEqual(require_key_agreement(colored + "\n" + promotion, "inbound", mode), 1)

    def test_classical_control_accepts_only_classical(self) -> None:
        log = self.agreement("outbound", mode="x25519") + "\n" + self.promoted("outbound")
        self.assertEqual(require_key_agreement(log, "outbound", "x25519"), 1)
        self.assertEqual(require_key_agreement(log, "outbound", "x25519-mlkem768"), 0)

    def test_signed_address_summary_requires_explicit_boolean(self) -> None:
        addr = {"style": "NTCP2", "ntcp2_mlkem768": True}
        require_pq4({"addresses": [addr]}, True, "peer")
        require_pq4({"addresses": [{**addr, "ntcp2_mlkem768": False}]}, False, "peer")
        for invalid in ({}, {"addresses": []}, {"addresses": [{"style": "SSU2"}]},
                        {"addresses": [{"style": "NTCP2"}]},
                        {"addresses": [{**addr, "ntcp2_mlkem768": 1}]},
                        {"addresses": [addr, {**addr, "ntcp2_mlkem768": False}]}):
            with self.subTest(invalid=invalid):
                with self.assertRaises(RuntimeError):
                    require_pq4(invalid, True, "peer")
