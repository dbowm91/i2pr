"""Metadata-only NTCP2 negotiated key-agreement evidence gates."""
from __future__ import annotations

import re


def require_key_agreement(log: str, direction: str, expected: str) -> int:
    """Match authenticated key agreement to promoted links in the fresh phase."""
    def field(line: str, name: str) -> str | None:
        match = re.search(rf'(?<![a-z_]){name}=[\"\']?([a-z0-9-]+)(?=[\"\', ]|$)', line)
        return match.group(1) if match else None

    agreements: dict[str, str] = {}
    promoted: set[str] = set()
    for line in log.splitlines():
        line = re.sub(r'\x1b\[[0-9;]*m', '', line)
        if field(line, "direction") != direction:
            continue
        generation = field(line, "link_generation")
        if "NTCP2 authenticated key agreement completed" in line:
            mode = field(line, "key_agreement")
            if generation is None or mode != expected or generation in agreements:
                return 0
            agreements[generation] = mode
        elif f"NTCP2 authenticated {direction} link promoted" in line:
            if generation is None:
                return 0
            promoted.add(generation)
    return int(bool(promoted) and promoted == agreements.keys())


def require_pq4(summary: dict[str, object], expected: bool, label: str) -> None:
    addresses = summary.get("addresses")
    if not isinstance(addresses, list):
        raise RuntimeError(f"{label}-router-addresses-missing")
    ntcp2 = [address for address in addresses
             if isinstance(address, dict) and address.get("style") == "NTCP2"]
    if not ntcp2 or any(address.get("ntcp2_mlkem768") is not expected for address in ntcp2):
        raise RuntimeError(f"{label}-signed-pq4-profile-mismatch")
