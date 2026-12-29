#!/usr/bin/env python3
"""Fail-closed, loopback-only stock-reference execution preflight."""
from __future__ import annotations

import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import unittest


def require_safe_namespace(
    outside: str, inside: str, links: object, routes: list[object], status: str
) -> None:
    if not outside or not inside or outside == inside:
        raise RuntimeError("network namespace is not distinct")
    if not isinstance(links, list) or len(links) != 1:
        raise RuntimeError("network namespace does not contain exactly one link")
    link = links[0]
    if (not isinstance(link, dict) or link.get("ifname") != "lo"
            or link.get("link_type") != "loopback"
            or "UP" not in link.get("flags", [])):
        raise RuntimeError("only an active loopback link is permitted")
    for family in routes:
        if not isinstance(family, list):
            raise RuntimeError("route inventory unavailable")
        for route in family:
            if (not isinstance(route, dict) or route.get("dev") != "lo"
                    or route.get("dst") == "default"
                    or any(key in route for key in ("gateway", "via", "multipath", "nhid"))):
                raise RuntimeError("non-loopback or default route refused")
    fields = dict(line.split(":", 1) for line in status.splitlines() if ":" in line)
    for key in ("CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb"):
        if int(fields.get(key, "ffffffff").strip(), 16) != 0:
            raise RuntimeError("unexpected process capability")
    if fields.get("NoNewPrivs", "").strip() != "1":
        raise RuntimeError("no-new-privileges protection absent")


def ip_json(*args: str) -> object:
    return json.loads(subprocess.check_output(["ip", "-j", *args], timeout=5))


def test_loopback() -> None:
    marker = b"contained-loopback"
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as server:
        server.settimeout(2.0)
        server.bind(("127.0.0.1", 0))
        server.listen(1)
        with socket.create_connection(server.getsockname(), timeout=2.0) as client:
            with server.accept()[0] as peer:
                peer.settimeout(2.0)
                client.sendall(marker)
                if peer.recv(len(marker), socket.MSG_WAITALL) != marker:
                    raise RuntimeError("TCP loopback proof failed")
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as receiver:
        receiver.bind(("127.0.0.1", 0))
        receiver.settimeout(2.0)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
            sender.sendto(marker, receiver.getsockname())
            data, peer = receiver.recvfrom(64)
            if data != marker or peer[0] != "127.0.0.1":
                raise RuntimeError("UDP loopback proof failed")


class ContainmentTests(unittest.TestCase):
    def setUp(self) -> None:
        self.links = [{"ifname": "lo", "link_type": "loopback", "flags": ["UP"]}]
        self.routes = [[{"dst": "127.0.0.0/8", "dev": "lo"}],
                       [{"dst": "::1", "dev": "lo"}]]
        self.status = "\n".join(f"{key}:\t0000000000000000"
                                for key in ("CapInh", "CapPrm", "CapEff", "CapBnd", "CapAmb"))
        self.status += "\nNoNewPrivs:\t1"

    def test_complete_evidence(self) -> None:
        require_safe_namespace("net:[1]", "net:[2]", self.links, self.routes, self.status)

    def test_reject_same_namespace_or_other_link(self) -> None:
        with self.assertRaises(RuntimeError):
            require_safe_namespace("net:[1]", "net:[1]", self.links, self.routes, self.status)
        with self.assertRaises(RuntimeError):
            require_safe_namespace("net:[1]", "net:[2]", self.links + [{"ifname": "eth0"}],
                                   self.routes, self.status)

    def test_reject_default_or_external_route(self) -> None:
        for route in ({"dst": "default", "dev": "lo"},
                      {"dst": "192.0.2.0/24", "dev": "eth0"},
                      {"dst": "192.0.2.0/24", "dev": "lo", "gateway": "127.0.0.1"}):
            with self.subTest(route=route), self.assertRaises(RuntimeError):
                require_safe_namespace("net:[1]", "net:[2]", self.links, [[route]], self.status)

    def test_reject_remaining_capability(self) -> None:
        with self.assertRaises(RuntimeError):
            require_safe_namespace("net:[1]", "net:[2]", self.links, self.routes,
                                   self.status.replace("CapEff:\t0", "CapEff:\t1"))
        with self.assertRaises(RuntimeError):
            require_safe_namespace("net:[1]", "net:[2]", self.links, self.routes,
                                   self.status.replace("NoNewPrivs:\t1", "NoNewPrivs:\t0"))


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        result = unittest.TextTestRunner().run(
            unittest.defaultTestLoader.loadTestsFromTestCase(ContainmentTests)
        )
        return int(not result.wasSuccessful())
    if len(sys.argv) < 3 or sys.argv[1] != "--":
        print("usage: controlled-stock-pq-loopback.py -- command [args...]", file=sys.stderr)
        return 64
    try:
        require_safe_namespace(
            os.environ.get("I2PR_OUTSIDE_NETNS", ""),
            os.readlink("/proc/self/ns/net"),
            ip_json("link", "show"),
            [ip_json("-4", "route", "show", "table", "all"),
             ip_json("-6", "route", "show", "table", "all")],
            Path("/proc/self/status").read_text(),
        )
        test_loopback()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as exc:
        print("controlled stock preflight refused: " + str(exc), file=sys.stderr)
        return 2
    print("controlled stock preflight: distinct namespace, loopback TCP/UDP, "
          "no external routes, no capabilities", flush=True)
    os.execvp(sys.argv[2], sys.argv[2:])
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
