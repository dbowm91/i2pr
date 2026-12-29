"""The diagnostic parser never exports raw lines or arbitrary fields."""
import json
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from ntcp2_stage_diagnostics import summarize_ntcp2_stages
from ntcp2_key_agreement import require_key_agreement


class Ntcp2StageDiagnosticTests(unittest.TestCase):
    def test_ansi_and_either_order(self):
        rows = [
            '\x1b[32mcontrolled NTCP2 outbound dial rejected\x1b[0m \x1b[1mstage\x1b[0m="noise_handshake" failure_stage="io_closed"',
            'failure_stage=authentication stage=noise_handshake controlled NTCP2 outbound dial rejected',
            'failure_stage="await_hybrid_request_body" controlled NTCP2 inbound handshake rejected',
            'controlled NTCP2 inbound handshake rejected failure_stage="await_confirmed"',
            'io_result=timeout stage="session_created_read_completed" controlled NTCP2 inbound handshake stage',
            'controlled NTCP2 outbound handshake stage stage="noise_authenticated" io_result=completed',
        ]
        result = summarize_ntcp2_stages("\n".join(rows))
        self.assertEqual(result["outbound_dial_rejection"], {"noise_handshake": 2})
        self.assertEqual(result["outbound_handshake_failure"], {"authentication": 1, "io_closed": 1})
        self.assertEqual(result["inbound_handshake_failure"], {"await_confirmed": 1, "await_hybrid_request_body": 1})
        self.assertEqual(result["inbound_handshake_stage_io"], {"session_created_read_completed:timeout": 1})
        self.assertEqual(result["outbound_handshake_stage_io"], {"noise_authenticated:completed": 1})

    def test_unknown_duplicate_and_partial_fields_cannot_leak(self):
        raw = "\n".join([
            'controlled NTCP2 outbound dial rejected stage=noise_handshake_private_peer_id',
            'controlled NTCP2 outbound dial rejected failure_stage=tcp_connect',
            'controlled NTCP2 outbound dial rejected fake-stage=tcp_connect',
            'controlled NTCP2 outbound dial rejected stage=tcp_connect stage=secret_peer',
            'controlled NTCP2 inbound handshake rejected failure_stage=unauthorized_hash',
            'controlled NTCP2 inbound handshake stage stage=unknown_peer io_result=completed',
            'controlled NTCP2 outbound handshake stage stage=noise_authenticated io_result=completed_secret',
        ])
        result = summarize_ntcp2_stages(raw)
        self.assertEqual(result["outbound_dial_rejection"], {"unrecognized": 4})
        self.assertEqual(result["inbound_handshake_failure"], {"unrecognized": 1})
        self.assertEqual(result["inbound_handshake_stage_io"], {"unrecognized": 1})
        self.assertEqual(result["outbound_handshake_stage_io"], {"unrecognized": 1})
        self.assertNotIn("secret", json.dumps(result))
        self.assertNotIn("peer", json.dumps(result))

    def test_markers_are_directional_and_exact(self):
        rows = [
            'controlled NTCP2 outbound dial rejected stage=tcp_connect',
            'controlled NTCP2 inbound handshake rejected failure_stage=await_request_padding',
            'not-controlled NTCP2 outbound dial rejected stage=tcp_connect',
            'controlled NTCP2 outbound dial rejected_extra stage=tcp_connect',
            'unrelated event stage=noise_authenticated io_result=completed',
            'controlled NTCP2 inbound handshake rejected controlled NTCP2 outbound dial rejected stage=tcp_connect failure_stage=await_confirmed',
        ]
        result = summarize_ntcp2_stages("\n".join(rows))
        self.assertEqual(result["outbound_dial_rejection"], {"tcp_connect": 1})
        self.assertEqual(result["inbound_handshake_failure"], {"await_request_padding": 1})
        self.assertEqual(result["outbound_handshake_failure"], {})

    def test_independent_phase_calls_do_not_accumulate(self):
        phase1 = summarize_ntcp2_stages('controlled NTCP2 inbound handshake rejected failure_stage=need_request')
        phase2 = summarize_ntcp2_stages('controlled NTCP2 outbound dial rejected stage=tcp_connect')
        self.assertEqual(phase1["inbound_handshake_failure"], {"need_request": 1})
        self.assertEqual(phase1["outbound_dial_rejection"], {})
        self.assertEqual(phase2["inbound_handshake_failure"], {})
        self.assertEqual(phase2["outbound_dial_rejection"], {"tcp_connect": 1})

    def test_key_agreement_counts_never_satisfy_promotion_gate(self):
        rows = [
            'NTCP2 authenticated key agreement completed direction=inbound key_agreement=x25519 link_generation=991',
            'NTCP2 authenticated key agreement completed direction=inbound key_agreement=x25519-mlkem768 link_generation=992',
            'NTCP2 authenticated inbound link promoted direction=inbound link_generation=991',
            'NTCP2 authenticated inbound link promoted direction=inbound link_generation=993',
            'direction=outbound key_agreement=secret_mode link_generation=994 NTCP2 authenticated key agreement completed',
            'NTCP2 authenticated outbound link promoted direction=outbound link_generation=994',
            'NTCP2 authenticated outbound link promoted direction=outbound link_generation=994',
            'NTCP2 authenticated key agreement completed direction=outbound key_agreement=x25519 link_generation=opaque_id',
        ]
        text = "\n".join(rows)
        summary = summarize_ntcp2_stages(text)
        self.assertEqual(summary["inbound_key_agreement_completed"], {"x25519": 1, "x25519-mlkem768": 1})
        self.assertEqual(summary["outbound_key_agreement_completed"], {"unrecognized": 1, "x25519": 1})
        self.assertEqual(summary["key_agreement_generation_mismatch"], {
            "inbound_completed_without_promotion": 1,
            "inbound_promotion_without_completion": 1,
            "outbound_invalid_completed_generation": 1,
            "outbound_duplicate_promoted_generation": 1,
        })
        for identifier in ("991", "992", "993", "994", "opaque_id", "secret_mode"):
            self.assertNotIn(identifier, json.dumps(summary))
        self.assertEqual(require_key_agreement(text, "inbound", "x25519-mlkem768"), 0)
        self.assertEqual(require_key_agreement(text, "outbound", "x25519"), 0)
