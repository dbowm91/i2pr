"""Standalone, read-only I2PControl API 1 reference client (no router imports)."""
from __future__ import annotations

import argparse
import getpass
import ipaddress
import itertools
import json
import math
import re
import socket
import ssl
import sys
import time
import warnings

MAX_BODY = 1_048_576
MAX_HEAD = 16_384
METHODS = ("Authenticate", "RouterInfo", "AddressBook", "TunnelManager", "ClientServicesInfo")
ROUTER_FIELDS = frozenset([
    "i2p.router.version", "i2p.router.uptime", "i2p.router.status",
    "i2p.router.net.status", "i2p.router.netdb.knownpeers", "i2p.router.netdb.activepeers",
    "i2p.router.addressbook.private.list", "i2p.router.addressbook.local.list",
    "i2p.router.addressbook.router.list", "i2p.router.addressbook.published.list",
    "i2p.router.addressbook.subscriptions", "i2p.router.addressbook.config",
])
SERVICES = frozenset(["I2PTunnel", "HTTPProxy", "SOCKS", "SAM", "BOB", "I2CP"])
_NAME = re.compile(r"[A-Za-z0-9_.-]{1,64}\Z")
_HEADER = re.compile(rb"[A-Za-z0-9!#$%&'*+.^_`|~-]+\Z")
_PATH = re.compile(r"/[A-Za-z0-9/_-]{0,127}\Z")


class ClientError(Exception):
    """Stable category only; never contains peer error text or secret values."""

    def __init__(self, category):
        super().__init__(category)
        self.category = category


def _remaining(deadline):
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise ClientError("deadline")
    return remaining


def _json_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ClientError("malformed-response")
        result[key] = value
    return result


def _invalid_constant(_):
    raise ClientError("malformed-response")


def _finite_float(text):
    result = float(text)
    if not math.isfinite(result):
        raise ClientError("malformed-response")
    return result


def _decode_response(body, request_id):
    try:
        envelope = json.loads(
            body.decode("utf-8"), object_pairs_hook=_json_object,
            parse_constant=_invalid_constant, parse_float=_finite_float,
        )
    except (ValueError, RecursionError):
        raise ClientError("malformed-response") from None
    if (
        not isinstance(envelope, dict)
        or envelope.get("jsonrpc") != "2.0"
        or type(envelope.get("id")) is not int
        or envelope["id"] != request_id
    ):
        raise ClientError("malformed-response")
    if set(envelope) == {"jsonrpc", "id", "result"} and isinstance(envelope["result"], dict):
        return envelope["result"]
    if set(envelope) != {"jsonrpc", "id", "error"}:
        raise ClientError("malformed-response")
    error = envelope["error"]
    if (
        not isinstance(error, dict)
        or set(error) - {"code", "message", "data"}
        or type(error.get("code")) is not int
        or not isinstance(error.get("message"), str)
    ):
        raise ClientError("malformed-response")
    if error["code"] == -32603 and (
        error["message"] == "RouterInfo selector source is unavailable"
        or re.fullmatch(r"[a-zA-Z0-9_.-]+ not available \(Plan [0-9]+: [^\r\n]{1,200} unpublished\)", error["message"])
    ):
        raise ClientError("capability-unavailable")
    categories = {
        -32001: "invalid-password", -32002: "missing-token",
        -32003: "invalid-token", -32004: "expired-token",
        -32005: "missing-api", -32006: "unsupported-api",
        -32601: "unsupported-method", -32602: "unsupported-or-invalid-params",
        -32603: "remote-internal-error",
    }
    raise ClientError(categories.get(error["code"], "remote-error"))


class _Reader:
    def __init__(self, stream, deadline):
        self.stream = stream
        self.deadline = deadline
        self.buffer = bytearray()

    def more(self):
        self.stream.settimeout(_remaining(self.deadline))
        chunk = self.stream.recv(8192)
        if not chunk:
            raise ClientError("truncated-response")
        self.buffer.extend(chunk)

    def until(self, delimiter, limit):
        while True:
            end = self.buffer.find(delimiter)
            if end >= 0:
                end += len(delimiter)
                if end > limit:
                    raise ClientError("response-limit")
                value = bytes(self.buffer[:end])
                del self.buffer[:end]
                return value
            if len(self.buffer) >= limit:
                raise ClientError("response-limit")
            self.more()

    def take(self, count):
        while len(self.buffer) < count:
            self.more()
        data = bytes(self.buffer[:count])
        del self.buffer[:count]
        return data


def _body(stream, deadline):
    reader = _Reader(stream, deadline)
    head = reader.until(b"\r\n\r\n", MAX_HEAD)[:-4].split(b"\r\n")
    if not re.fullmatch(rb"HTTP/1\.[01] 200(?: [ -~]*)?", head[0]):
        raise ClientError("http-status")
    headers = {}
    for line in head[1:]:
        name, sep, value = line.partition(b":")
        name = name.lower()
        if not sep or not _HEADER.fullmatch(name) or name in headers:
            raise ClientError("malformed-response")
        if not all(32 <= byte <= 126 or byte == 9 for byte in value):
            raise ClientError("malformed-response")
        headers[name] = value.strip(b" \t")
    if headers.get(b"content-encoding", b"identity").lower() != b"identity":
        raise ClientError("unsupported-encoding")
    length = headers.get(b"content-length")
    transfer = headers.get(b"transfer-encoding")
    if length is not None:
        if transfer is not None or not re.fullmatch(rb"[0-9]{1,7}", length):
            raise ClientError("malformed-response")
        count = int(length)
        if count > MAX_BODY:
            raise ClientError("response-limit")
        result = reader.take(count)
    elif transfer is not None and transfer.lower() == b"chunked":
        result = bytearray()
        for _ in range(4096):
            size = reader.until(b"\r\n", 16)[:-2]
            if not re.fullmatch(rb"[0-9A-Fa-f]{1,8}", size):
                raise ClientError("malformed-response")
            count = int(size, 16)
            if count == 0:
                if reader.take(2) != b"\r\n":
                    raise ClientError("malformed-response")
                break
            if count > MAX_BODY - len(result):
                raise ClientError("response-limit")
            result.extend(reader.take(count))
            if reader.take(2) != b"\r\n":
                raise ClientError("malformed-response")
        else:
            raise ClientError("response-limit")
        result = bytes(result)
    else:
        raise ClientError("unsupported-framing")
    if reader.buffer:
        raise ClientError("malformed-response")
    _remaining(deadline)
    return result


def _secret_reflection(value, secrets):
    work = [value]
    while work:
        item = work.pop()
        if isinstance(item, str) and any(secret in item for secret in secrets):
            return True
        if isinstance(item, dict):
            work.extend(item.keys())
            work.extend(item.values())
        elif isinstance(item, list):
            work.extend(item)
    return False


def _selectors(selectors, allowed):
    keys = tuple(itertools.islice(selectors, len(allowed) + 1))
    if (
        not keys or len(keys) > len(allowed)
        or not all(isinstance(key, str) and key in allowed for key in keys)
        or len(set(keys)) != len(keys)
    ):
        raise ClientError("unsupported-selector")
    return dict.fromkeys(keys, "")


def _tls_identity(name):
    if not isinstance(name, str) or not 1 <= len(name) <= 253 or "%" in name:
        raise ClientError("invalid-endpoint")
    try:
        return str(ipaddress.ip_address(name))
    except ValueError:
        if not all(
            re.fullmatch(r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?", label)
            for label in name.split(".")
        ):
            raise ClientError("invalid-endpoint") from None
        return name.lower()


class Client:
    """One sequential, fixed-endpoint, certificate-verified API session."""

    def __init__(self, address, port, tls_name, ca_file, password, *, timeout=10, path="/"):
        try:
            self._address = ipaddress.ip_address(address)
        except ValueError:
            raise ClientError("invalid-endpoint") from None
        if (
            not isinstance(address, str) or "%" in address
            or type(port) is not int or not 1 <= port <= 65535
            or not isinstance(path, str) or not _PATH.fullmatch(path)
            or type(timeout) not in (int, float) or not 0 < timeout <= 60
        ):
            raise ClientError("invalid-endpoint")
        try:
            valid_password = isinstance(password, str) and 1 <= len(password.encode("utf-8")) <= 1024
        except UnicodeError:
            valid_password = False
        if not valid_password:
            raise ClientError("invalid-password")
        self._name = _tls_identity(tls_name)
        self._port, self._path = port, path
        self._timeout = timeout
        try:
            self._context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            self._context.minimum_version = ssl.TLSVersion.TLSv1_2
            self._context.load_verify_locations(cafile=ca_file)
        except (OSError, ValueError, TypeError):
            raise ClientError("invalid-ca") from None
        self._password = password
        self._token = None
        self._next_id = 0

    def __repr__(self):
        return "I2PControlClient([redacted])"

    def close(self):
        self._token = None
        self._password = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def _request(self, method, params, deadline):
        if self._password is None:
            raise ClientError("closed")
        if method == "Authenticate":
            if params != {"API": 1, "Password": self._password}:
                raise ClientError("read-only-method")
        elif method in ("RouterInfo", "ClientServicesInfo", "TunnelManager"):
            if self._token is None or params.get("Token") != self._token:
                raise ClientError("missing-token")
            named = {key: value for key, value in params.items() if key != "Token"}
            if method == "TunnelManager":
                if (
                    set(named) != {"Name", "Action"} or named["Action"] != "get"
                    or not isinstance(named["Name"], str) or not _NAME.fullmatch(named["Name"])
                ):
                    raise ClientError("read-only-method")
            else:
                allowed = ROUTER_FIELDS if method == "RouterInfo" else SERVICES
                if named != _selectors(named, allowed):
                    raise ClientError("read-only-method")
        else:
            raise ClientError("read-only-method")
        if self._next_id >= (1 << 63) - 1:
            raise ClientError("request-id-exhausted")
        self._next_id += 1
        request_id = self._next_id
        payload = json.dumps(
            {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params},
            ensure_ascii=True, separators=(",", ":"), allow_nan=False,
        ).encode("ascii")
        if len(payload) > MAX_BODY:
            raise ClientError("request-limit")
        host = f"[{self._name}]" if ":" in self._name else self._name
        head = (
            f"POST {self._path} HTTP/1.1\r\nHost: {host}:{self._port}\r\n"
            f"Content-Type: application/json\r\nContent-Length: {len(payload)}\r\n"
            "Connection: close\r\n\r\n"
        ).encode("ascii")
        family = socket.AF_INET6 if self._address.version == 6 else socket.AF_INET
        try:
            with socket.socket(family, socket.SOCK_STREAM) as raw:
                raw.settimeout(_remaining(deadline))
                raw.connect((str(self._address), self._port))
                raw.settimeout(_remaining(deadline))
                with self._context.wrap_socket(raw, server_hostname=self._name) as stream:
                    stream.settimeout(_remaining(deadline))
                    stream.sendall(head + payload)
                    response = _body(stream, deadline)
        except ssl.SSLCertVerificationError:
            raise ClientError("tls-verification") from None
        except TimeoutError:
            raise ClientError("deadline") from None
        except (OSError, ssl.SSLError):
            raise ClientError("transport") from None
        decoded = _decode_response(response, request_id)
        _remaining(deadline)
        return decoded

    def _authenticate(self, deadline):
        self._token = None
        result = self._request("Authenticate", {"API": 1, "Password": self._password}, deadline)
        token = result.get("Token")
        try:
            valid_token = isinstance(token, str) and 1 <= len(token.encode("utf-8")) <= 256
        except UnicodeError:
            valid_token = False
        if (
            set(result) != {"API", "Token"} or type(result.get("API")) is not int
            or result["API"] != 1 or not valid_token
        ):
            raise ClientError("malformed-authentication")
        self._token = token

    def _protected(self, method, params):
        deadline = time.monotonic() + self._timeout
        if self._token is None:
            self._authenticate(deadline)
        for attempt in range(2):
            try:
                result = self._request(method, dict(params, Token=self._token), deadline)
                if method in ("RouterInfo", "ClientServicesInfo") and set(result) - set(params):
                    raise ClientError("malformed-response")
                if _secret_reflection(result, (self._password, self._token)):
                    raise ClientError("secret-reflection")
                _remaining(deadline)
                return result
            except ClientError as error:
                if error.category not in ("invalid-token", "expired-token"):
                    raise
                self._token = None
                if attempt:
                    raise
                self._authenticate(deadline)
        raise ClientError("remote-error")

    def router_info(self, selectors):
        return self._protected("RouterInfo", _selectors(selectors, ROUTER_FIELDS))

    def client_services(self, selectors):
        return self._protected("ClientServicesInfo", _selectors(selectors, SERVICES))

    def address_book(self):
        raise ClientError("read-only-method")

    def tunnel_get(self, name):
        if not isinstance(name, str) or not _NAME.fullmatch(name):
            raise ClientError("unsupported-selector")
        return self._protected("TunnelManager", {"Name": name, "Action": "get"})


def main(argv=None):
    parser = argparse.ArgumentParser(description="Read-only I2PControl API 1 client")
    parser.add_argument("--connect-ip", required=True, help="literal address, no DNS")
    parser.add_argument("--port", required=True, type=int)
    parser.add_argument("--tls-name", required=True, help="expected certificate identity")
    parser.add_argument("--ca-file", required=True, help="explicit trusted CA PEM")
    parser.add_argument("--path", default="/")
    parser.add_argument("--timeout", type=float, default=10)
    parser.add_argument("method", choices=["RouterInfo", "ClientServicesInfo", "TunnelManager"])
    parser.add_argument("selectors", nargs="+")
    args = parser.parse_args(argv)
    if not sys.stdin.isatty():
        print("Interactive password input required", file=sys.stderr)
        return 2
    try:
        with warnings.catch_warnings():
            warnings.simplefilter("error", getpass.GetPassWarning)
            password = getpass.getpass("I2PControl password: ")
        with Client(args.connect_ip, args.port, args.tls_name, args.ca_file, password,
                    timeout=args.timeout, path=args.path) as client:
            if args.method == "RouterInfo":
                result = client.router_info(args.selectors)
            elif args.method == "ClientServicesInfo":
                result = client.client_services(args.selectors)
            elif len(args.selectors) == 1:
                result = client.tunnel_get(args.selectors[0])
            else:
                raise ClientError("unsupported-selector")
            print(json.dumps(result, ensure_ascii=True, indent=2))
        return 0
    except ClientError as error:
        print(error.category, file=sys.stderr)
        return 1
    except (EOFError, KeyboardInterrupt, getpass.GetPassWarning):
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
