"""Redacted categorical NTCP2 diagnostics. Never used as a pass gate."""
from __future__ import annotations

from collections import Counter
import re

_ANSI = re.compile(r"\x1b\[[0-9;]*m")
_DIAL = frozenset((
    "router_info_signature", "network_id", "router_hash", "router_hash_mismatch",
    "clock_unavailable", "no_loopback_ntcp2_address", "no_private_lan_ntcp2_address",
    "no_public_ntcp2_address", "tcp_connect", "ephemeral_key", "initiator_state",
    "noise_handshake", "authenticated_peer_mismatch", "link_promotion",
))
_RESPONDER = frozenset((
    "need_request", "await_replay", "await_hybrid_request_body",
    "await_request_padding", "need_peer_timestamp", "need_created_padding",
    "await_confirmed", "done", "io", "protocol", "invalid_action",
    "padding_out_of_range", "router_info_too_large",
))
_FAILURE = _RESPONDER | frozenset((
    "io_closed", "io_deadline", "io_cancelled", "io_failed", "truncated",
    "invalid_length", "excessive_padding", "malformed_options", "deobfuscation",
    "authentication", "transcript", "key_agreement", "network_id", "stale_timestamp",
    "future_timestamp", "replay", "replay_capacity", "peer_identity", "static_key",
    "router_info_malformed", "router_info_signature", "unsupported_key",
    "state_violation", "cancelled", "deadline", "disconnected", "local_policy",
    "hybrid_disabled", "codec", "crypto",
))
_STAGE = frozenset((
    "initiator_state_initialized", "session_created_read_started",
    "session_created_read_completed", "session_request_write_started",
    "session_request_write_completed", "session_confirmed_write_started",
    "session_confirmed_write_completed", "noise_authenticated",
))
_IO = frozenset(("completed", "eof", "timeout", "cancelled", "failed", "not-applicable"))

_MARKERS = {
    "inbound_handshake_failure": "controlled NTCP2 inbound handshake rejected",
    "outbound_dial_rejection": "controlled NTCP2 outbound dial rejected",
    "inbound_handshake_stage_io": "controlled NTCP2 inbound handshake stage",
    "outbound_handshake_stage_io": "controlled NTCP2 outbound handshake stage",
    "key_agreement": "NTCP2 authenticated key agreement completed",
    "inbound_promoted": "NTCP2 authenticated inbound link promoted",
    "outbound_promoted": "NTCP2 authenticated outbound link promoted",
}
_MARKER_RX = {
    key: re.compile(r"(?<![\w-])" + re.escape(value) + r"(?=$|[ ,])")
    for key, value in _MARKERS.items()
}


def _raw_field(line: str, name: str) -> str | None:
    # Exact field names and token bounds; order relative to marker is irrelevant.
    prefix = rf'(?<![\w-]){re.escape(name)}='
    if len(re.findall(prefix, line)) != 1:
        return None
    pattern = prefix + r"""(?:"([a-z0-9_-]{1,64})"|'([a-z0-9_-]{1,64})'|([a-z0-9_-]{1,64}))(?=$|[ ,])"""
    matched = re.search(pattern, line)
    if matched is None:
        return None
    return next(item for item in matched.groups() if item is not None)


def _field(line: str, name: str, allowed: frozenset[str]) -> str | None:
    value = _raw_field(line, name)
    return value if value in allowed else None


def _generation(line: str) -> int | None:
    raw = _raw_field(line, "link_generation")
    if raw and raw.isdecimal() and 1 <= int(raw) <= (1 << 64) - 1:
        return int(raw)
    return None


def summarize_ntcp2_stages(log: str) -> dict[str, dict[str, int]]:
    """Return counters over only closed local stage and I/O labels."""
    categories = (*_MARKERS, "outbound_handshake_failure",
                  "inbound_key_agreement_completed", "outbound_key_agreement_completed",
                  "key_agreement_generation_mismatch")
    counters = {key: Counter() for key in categories
                if key not in ("key_agreement", "inbound_promoted", "outbound_promoted")}
    directions = frozenset(("inbound", "outbound"))
    modes = frozenset(("x25519", "x25519-mlkem768"))
    completed = {direction: set() for direction in directions}
    promoted = {direction: set() for direction in directions}
    for raw in log.splitlines():
        line = _ANSI.sub("", raw)
        matches = [key for key, rx in _MARKER_RX.items() if rx.search(line)]
        if len(matches) != 1:
            continue
        kind, = matches
        if kind == "key_agreement":
            direction = _field(line, "direction", directions)
            mode = _field(line, "key_agreement", modes)
            generation = _generation(line)
            if direction is None:
                counters["key_agreement_generation_mismatch"]["unknown_direction"] += 1
                continue
            counters[f"{direction}_key_agreement_completed"][mode or "unrecognized"] += 1
            if generation is None:
                counters["key_agreement_generation_mismatch"][f"{direction}_invalid_completed_generation"] += 1
            elif generation in completed[direction]:
                counters["key_agreement_generation_mismatch"][f"{direction}_duplicate_completed_generation"] += 1
            else:
                completed[direction].add(generation)
        elif kind in ("inbound_promoted", "outbound_promoted"):
            direction = kind.removesuffix("_promoted")
            generation = _generation(line)
            if _field(line, "direction", directions) != direction or generation is None:
                counters["key_agreement_generation_mismatch"][f"{direction}_invalid_promoted_generation"] += 1
            elif generation in promoted[direction]:
                counters["key_agreement_generation_mismatch"][f"{direction}_duplicate_promoted_generation"] += 1
            else:
                promoted[direction].add(generation)
        elif kind == "outbound_dial_rejection":
            stage = _field(line, "stage", _DIAL)
            counters[kind][stage or "unrecognized"] += 1
            if stage == "noise_handshake":
                failure = _field(line, "failure_stage", _FAILURE)
                counters["outbound_handshake_failure"][failure or "unrecognized"] += 1
        elif kind == "inbound_handshake_failure":
            failure = _field(line, "failure_stage", _RESPONDER)
            counters[kind][failure or "unrecognized"] += 1
        else:
            stage = _field(line, "stage", _STAGE)
            io_result = _field(line, "io_result", _IO)
            label = f"{stage}:{io_result}" if stage and io_result else "unrecognized"
            counters[kind][label] += 1
    for direction in directions:
        # Compare generations only in memory. The output is counts, not IDs,
        # and completed event counts do not establish promoted agreement.
        for label, values in (
            ("completed_without_promotion", completed[direction] - promoted[direction]),
            ("promotion_without_completion", promoted[direction] - completed[direction]),
        ):
            if values:
                counters["key_agreement_generation_mismatch"][f"{direction}_{label}"] = len(values)
    return {key: dict(sorted(values.items())) for key, values in counters.items()}
