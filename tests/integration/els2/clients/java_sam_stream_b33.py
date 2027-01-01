#!/usr/bin/env python3
"""Plan 412 stock Java SAM STREAM requester for a blinded destination.

The helper receives the address and listener endpoints only through its
environment, writes only categorical stage results and integrity hashes, and
never persists a SAM reply or private destination material.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shlex
import socket
import sys
import time


def required(name: str) -> str:
    value = os.environ.get(name, "")
    if not value:
        raise RuntimeError(f"missing required environment variable: {name}")
    return value


def remaining(deadline: float) -> float:
    budget = deadline - time.monotonic()
    if budget <= 0:
        raise TimeoutError("sam-read-deadline")
    return budget


def read_line(stream: socket.socket, deadline: float) -> str:
    data = bytearray()
    while True:
        stream.settimeout(remaining(deadline))
        chunk = stream.recv(1)
        if not chunk:
            raise RuntimeError("sam-closed")
        if chunk == b"\n":
            return data.decode("ascii", errors="strict").removesuffix("\r")
        if len(data) >= 4096:
            raise RuntimeError("sam-line-over-limit")
        data.extend(chunk)


def ok(reply: str, domain: str, operation: str) -> bool:
    try:
        fields = shlex.split(reply)
    except ValueError:
        return False
    results = [field for field in fields[2:] if field.startswith("RESULT=")]
    return fields[:2] == [domain, operation] and results == ["RESULT=OK"]


def command(port: int, line: str, timeout_s: float) -> tuple[str, socket.socket]:
    sock = socket.create_connection(("127.0.0.1", port), timeout=timeout_s)
    try:
        deadline = time.monotonic() + timeout_s
        sock.settimeout(remaining(deadline))
        sock.sendall(line.encode("ascii") + b"\n")
        return read_line(sock, deadline), sock
    except BaseException:
        sock.close()
        raise


REQUEST = b"plan412-java-requester\n"
MAX_PAYLOAD = 65536


def result(stage: str, outcome: str, payload: bytes = b"") -> None:
    print(json.dumps({
        "schema": "i2pr-java-els2-noauth-requester-v2",
        "stage": stage,
        "outcome": outcome,
        "payload_bytes": len(payload),
        "payload_sha256": hashlib.sha256(payload).hexdigest() if payload else None,
        "request_sha256": hashlib.sha256(REQUEST).hexdigest(),
    }, sort_keys=True))


def main() -> int:
    stage = "configuration"
    session: socket.socket | None = None
    stream: socket.socket | None = None
    try:
        sam_port = int(required("I2PR_JAVA_SAM_PORT"))
        destination = required("I2PR_JAVA_SAM_DESTINATION")
        destination_port = int(required("I2PR_JAVA_SAM_DESTINATION_PORT"))
        session_id = required("I2PR_JAVA_SAM_SESSION_ID")
        expected = required("I2PR_JAVA_SAM_EXPECTED_PAYLOAD").encode("ascii")
        if not (1 <= sam_port <= 65535 and 1 <= destination_port <= 65535):
            raise ValueError("invalid-port")
        if not re.fullmatch(r"[a-z2-7]{56}\.b32\.i2p", destination):
            raise ValueError("invalid-stock-java-b33")
        if not re.fullmatch(r"[A-Za-z0-9_-]{1,64}", session_id):
            raise ValueError("invalid-session-id")
        if not 1 <= len(expected) <= MAX_PAYLOAD:
            raise ValueError("invalid-expected-payload")

        stage = "hello"
        hello, session = command(sam_port, "HELLO VERSION MIN=3.1 MAX=3.1", 30)
        if not ok(hello, "HELLO", "REPLY"):
            result(stage, "sam-error")
            return 2
        stage = "session-create"
        deadline = time.monotonic() + 240
        session.settimeout(remaining(deadline))
        session.sendall(
            f"SESSION CREATE STYLE=STREAM ID={session_id} "
            "DESTINATION=TRANSIENT SIGNATURE_TYPE=7\n".encode("ascii")
        )
        create = read_line(session, deadline)
        if not ok(create, "SESSION", "STATUS"):
            result(stage, "sam-error")
            return 2
        stage = "stream-connect"
        connect_reply, stream = command(
            sam_port,
            "HELLO VERSION MIN=3.1 MAX=3.1",
            30,
        )
        if not ok(connect_reply, "HELLO", "REPLY"):
            result(stage, "sam-error")
            return 2
        deadline = time.monotonic() + 300
        stream.settimeout(remaining(deadline))
        stream.sendall(
            f"STREAM CONNECT ID={session_id} DESTINATION={destination} TO_PORT={destination_port}\n".encode("ascii")
        )
        connect = read_line(stream, deadline)
        if not ok(connect, "STREAM", "STATUS"):
            result(stage, "lookup-or-connect-failed")
            return 2

        stage = "payload"
        deadline = time.monotonic() + 120
        stream.settimeout(remaining(deadline))
        stream.sendall(REQUEST)
        received = bytearray()
        while True:
            stream.settimeout(remaining(deadline))
            block = stream.recv(min(4096, MAX_PAYLOAD + 1 - len(received)))
            if not block:
                break
            received.extend(block)
            if len(received) > MAX_PAYLOAD:
                raise RuntimeError("payload-over-limit")
        if expected != received:
            result(stage, "payload-mismatch", bytes(received))
            return 3
        result(stage, "payload-ok", bytes(received))
        return 0
    except (OSError, TimeoutError, RuntimeError, UnicodeError, ValueError) as exc:
        # Exception text can contain endpoint or peer data; report only a
        # stable class token so raw protocol details never enter evidence.
        result(stage, type(exc).__name__.lower())
        return 4
    finally:
        if stream is not None:
            stream.close()
        if session is not None:
            session.close()


def self_test() -> None:
    import contextlib
    import io
    from unittest.mock import patch

    for reply in (
        'HELLO REPLY RESULT=I2P_ERROR MESSAGE="RESULT=OK"',
        'HELLO REPLY RESULT=OK RESULT=I2P_ERROR',
        'HELLO REPLY MESSAGE=RESULT=OK',
        'SESSION STATUS RESULT=OK',
        'HELLO REPLY RESULT=OKAY',
    ):
        assert not ok(reply, "HELLO", "REPLY")
    assert ok("HELLO REPLY RESULT=OK VERSION=3.1", "HELLO", "REPLY")

    environment = {
        "I2PR_JAVA_SAM_PORT": "17765",
        "I2PR_JAVA_SAM_DESTINATION": "a" * 56 + ".b32.i2p",
        "I2PR_JAVA_SAM_DESTINATION_PORT": "80",
        "I2PR_JAVA_SAM_SESSION_ID": "test-id",
        "I2PR_JAVA_SAM_EXPECTED_PAYLOAD": "fixture-response",
    }
    hello = b"HELLO REPLY RESULT=OK VERSION=3.1\n"
    create = b"SESSION STATUS RESULT=OK DESTINATION=fixture-private\n"

    def run_case(payload: bytes, status: bytes, expected_exit: int, port: int = 80) -> None:
        with contextlib.ExitStack() as stack:
            client, server = socket.socketpair()
            data, peer = socket.socketpair()
            for sock in (client, server, data, peer):
                stack.callback(sock.close)
            server.sendall(hello + create)
            peer.sendall(hello + status + b"\n" + payload)
            peer.shutdown(socket.SHUT_WR)
            opened = []

            def open_connection(address, timeout):
                assert address == ("127.0.0.1", 17765) and timeout == 30
                if not opened:
                    opened.append(client)
                    return client
                assert client.fileno() != -1, "session control closed early"
                opened.append(data)
                return data

            output = io.StringIO()
            with patch.dict(os.environ, {**environment, "I2PR_JAVA_SAM_DESTINATION_PORT": str(port)}, clear=True), \
                    patch.object(socket, "create_connection", open_connection), \
                    contextlib.redirect_stdout(output):
                assert main() == expected_exit
            assert opened == [client, data]
            assert client.fileno() == data.fileno() == -1
            def drain(sock):
                sock.settimeout(1)
                received = bytearray()
                while True:
                    block = sock.recv(4096)
                    if not block:
                        return bytes(received)
                    received.extend(block)
                    assert len(received) < 4096

            control_bytes = drain(server)
            assert b"SESSION CREATE STYLE=STREAM ID=test-id " in control_bytes
            assert b"sam.udp" not in control_bytes
            stream_bytes = drain(peer)
            # Stock Java SAMv3StreamSession.connect uses TO_PORT (not PORT).
            expected_wire = (
                b"HELLO VERSION MIN=3.1 MAX=3.1\n"
                b"STREAM CONNECT ID=test-id DESTINATION=" + b"a" * 56 +
                b".b32.i2p TO_PORT=" + str(port).encode("ascii") + b"\n"
            )
            if ok(status.decode("ascii"), "STREAM", "STATUS"):
                expected_wire += REQUEST
            assert stream_bytes == expected_wire
            receipt = json.loads(output.getvalue())
            assert receipt["schema"] == "i2pr-java-els2-noauth-requester-v2"
            assert receipt["request_sha256"] == hashlib.sha256(REQUEST).hexdigest()
            assert "fixture-private" not in output.getvalue()
            if expected_exit == 0:
                assert stream_bytes.endswith(REQUEST)
                assert receipt["payload_sha256"] == hashlib.sha256(payload).hexdigest()

    success = b"STREAM STATUS RESULT=OK"
    run_case(b"fixture-response", success, 0)
    run_case(b"fixture-response", success, 0, port=54321)
    run_case(b"prefix-fixture-response", success, 3)
    run_case(b"fixture-response-extra", success, 3)
    run_case(b"", b'STREAM STATUS RESULT=I2P_ERROR MESSAGE="RESULT=OK"', 2)

    for name, value in (
        ("I2PR_JAVA_SAM_SESSION_ID", "id=evil"),
        ("I2PR_JAVA_SAM_DESTINATION", "a" * 56 + ".b32.i2p\nQUIT"),
        ("I2PR_JAVA_SAM_PORT", "0"),
        ("I2PR_JAVA_SAM_DESTINATION_PORT", "65536"),
    ):
        with patch.dict(os.environ, {**environment, name: value}, clear=True), \
                patch.object(socket, "create_connection", side_effect=AssertionError("unexpected dial")), \
                contextlib.redirect_stdout(io.StringIO()):
            assert main() == 4

    class SlowLine:
        def __init__(self):
            self.timeouts = []
        def settimeout(self, timeout):
            self.timeouts.append(timeout)
        def recv(self, size):
            assert size == 1
            return b"x"

    line = SlowLine()
    with patch.object(time, "monotonic", side_effect=[10.0, 10.5, 11.0]):
        try:
            read_line(line, 11.0)
        except TimeoutError:
            pass
        else:
            raise AssertionError("absolute deadline not enforced")
    assert line.timeouts == [1.0, 0.5]
    print("Java SAM STREAM helper: synthetic lifecycle/deadline/integrity checks passed")


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"]:
        self_test()
    elif not sys.argv[1:]:
        sys.exit(main())
    else:
        sys.exit("usage: java_sam_stream_b33.py [--self-test]")
