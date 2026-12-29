from pathlib import Path
import sys
import tomllib
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from plan470_java_ntcp2 import parse_reference_args, current_phase2_config
from ntcp2_key_agreement import require_outbound_lookup_generation


class CurrentJavaTests(unittest.TestCase):
    def test_pinned_explicit_new_profile_only(self):
        self.assertEqual(parse_reference_args([]), (None, False))
        self.assertEqual(parse_reference_args(["hybrid"]), ("hybrid", False))
        self.assertEqual(parse_reference_args(["classical", "--reference", "2.14.1"]), ("classical", True))
        for args in (["--reference", "2.14.1"], ["hybrid", "--reference", "2.14.0"],
                     ["hybrid", "--reference", "2.14.1", "extra"]):
            with self.assertRaises(ValueError):
                parse_reference_args(args)

    def test_fresh_phase_keeps_loopback_and_reseed_policy(self):
        config = """[router]
data_dir = "/tmp/phase1"
[transport.ntcp2]
enabled = true
qualification_profile = "controlled_loopback"
pq_hybrid_enabled = true
bind_address = "127.0.0.1"
listen_port = 1111
[ssu2]
bind_ipv4 = "127.0.0.1"
port = 2222
[floodfill]
enabled = true
qualification_profile = "controlled_loopback"
send_reply_token_probe = true
send_initiator_lookup_probe = false
[reseed]
enabled = false
[i2pcontrol]
enabled = true
bind_address = "127.0.0.1"
port = 3333
"""
        args = (Path("/tmp/phase1"), Path("/tmp/phase2"), 1111, 1112, 2222, 2223, 3333, 3334)
        changed = tomllib.loads(current_phase2_config(config, *args))
        self.assertEqual(changed["router"]["data_dir"], "/tmp/phase2")
        self.assertEqual(changed["transport"]["ntcp2"]["listen_port"], 1112)
        self.assertEqual(changed["ssu2"]["port"], 2223)
        self.assertEqual(changed["i2pcontrol"]["port"], 3334)
        self.assertEqual(changed["transport"]["ntcp2"]["bind_address"], "127.0.0.1")
        self.assertEqual(changed["transport"]["ntcp2"]["pq_hybrid_enabled"], True)
        self.assertEqual(changed["floodfill"]["send_reply_token_probe"], False)
        self.assertEqual(changed["floodfill"]["send_initiator_lookup_probe"], True)
        self.assertEqual(changed["reseed"]["enabled"], False)
        with self.assertRaises(RuntimeError):
            current_phase2_config(config.replace("send_initiator_lookup_probe = false", ""), *args)

    def test_real_outbound_generation_required_for_controlled_lookup(self):
        mode = "x25519-mlkem768"
        auth = f'NTCP2 authenticated key agreement completed direction="outbound" link_generation=21 key_agreement="{mode}"'
        promote = 'NTCP2 authenticated outbound link promoted direction="outbound" link_generation=21'
        submitted = 'controlled request-driven DatabaseLookup submitted over authenticated NTCP2 link_generation=21'
        correlated = 'controlled NTCP2 initiator DatabaseLookup response correlated link_generation=21'
        joined = "\n".join((auth, promote, submitted, correlated))
        self.assertEqual(require_outbound_lookup_generation(joined, mode), 1)
        self.assertEqual(require_outbound_lookup_generation(joined.replace("link_generation=21", "\x1b[34mlink_generation\x1b[0m=21"), mode), 1)
        for invalid in (
            joined.replace(correlated, correlated.replace("21", "22")),
            joined.replace(submitted, submitted.replace("21", "22")),
            joined.replace(correlated, correlated.replace("controlled NTCP2 initiator", "participant NTCP2")),
            joined.replace('direction="outbound"', 'direction="inbound"'),
            joined + "\n" + correlated,
            joined.replace(correlated, correlated + " link_generation=21"),
            joined.replace(mode, "x25519"),
        ):
            with self.subTest(invalid=invalid):
                self.assertEqual(require_outbound_lookup_generation(invalid, mode), 0)


if __name__ == "__main__":
    unittest.main()
