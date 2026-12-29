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


def require_outbound_lookup_generation(log: str, expected: str) -> int:
    """The real controlled submit and correlation must use the promoted outbound generation."""
    if not require_key_agreement(log, "outbound", expected):
        return 0
    promotions: set[str] = set()
    submissions: list[str] = []
    correlations: list[str] = []
    for line in log.splitlines():
        line = re.sub(r'\x1b\[[0-9;]*m', '', line)
        target = None
        if "NTCP2 authenticated outbound link promoted" in line:
            target = promotions
        elif "controlled request-driven DatabaseLookup submitted over authenticated NTCP2" in line:
            target = submissions
        elif "controlled NTCP2 initiator DatabaseLookup response correlated" in line:
            target = correlations
        if target is None:
            continue
        found = re.findall(r'(?<![a-z_])link_generation=([0-9]+)(?=[, ]|$)', line)
        if len(found) != 1:
            return 0
        if target is promotions:
            promotions.add(found[0])
        else:
            target.append(found[0])
    return int(len(submissions) == len(correlations) == 1 and
               submissions == correlations and submissions[0] in promotions)
