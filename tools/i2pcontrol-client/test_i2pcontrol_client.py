"""Real loopback HTTPS fixtures; no router or public network is started."""
import contextlib
import http.server
import json
import pathlib
import ssl
import subprocess
import tempfile
import threading
import time
import unittest

from i2pcontrol_client import Client, ClientError, MAX_BODY

PASSWORD = 'fixture-password-"never-log'
TOKEN = "fixture-token-never-log"
NAME = "router.fixture.invalid"
VERSION = "i2p.router.version"


def openssl(*args):
    subprocess.run(["openssl", *args], check=True, capture_output=True, timeout=10)


def make_ca(root, name):
    key, cert = root / (name + ".key"), root / (name + ".pem")
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-subj", f"/CN={name}", "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign",
            "-keyout", str(key), "-out", str(cert))
    return key, cert


class Server(http.server.HTTPServer):
    def get_request(self):
        raw, address = super().get_request()
        raw.settimeout(2)
        try:
            return self.context.wrap_socket(raw, server_side=True), address
        except (OSError, ssl.SSLError):
            raw.close()
            raise


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_POST(self):
        size = int(self.headers["Content-Length"])
        assert 0 < size <= MAX_BODY
        request = json.loads(self.rfile.read(size))
        assert self.path == "/"
        assert request["jsonrpc"] == "2.0"
        method, current_id, params = request["method"], request["id"], request["params"]
        self.server.events.append((method, current_id))
        response = {"jsonrpc": "2.0", "id": current_id}
        if method == "Authenticate":
            assert params == {"API": 1, "Password": PASSWORD}
            self.server.auth_count += 1
            if self.server.mode == "invalid-password":
                response["error"] = {"code": -32001, "message": PASSWORD}
            elif self.server.mode == "wrong-api":
                response["result"] = {"API": 2, "Token": TOKEN}
            else:
                response["result"] = {"API": 1, "Token": TOKEN + str(self.server.auth_count)}
        elif params.get("Token") != TOKEN + str(self.server.auth_count):
            response["error"] = {"code": -32003, "message": "wrong token"}
        elif self.server.mode == "renew" and self.server.auth_count == 1:
            response["error"] = {"code": -32004, "message": PASSWORD}
        elif self.server.mode == "always-invalid":
            response["error"] = {"code": -32003, "message": params["Token"]}
        elif self.server.mode == "unsupported":
            response["error"] = {"code": -32601, "message": PASSWORD}
        elif self.server.mode == "unavailable":
            response["error"] = {"code": -32603, "message": "RouterInfo selector source is unavailable"}
        elif method == "RouterInfo":
            assert all(value == "" for key, value in params.items() if key != "Token")
            response["result"] = {key: "fixture" for key in params if key != "Token"}
        elif method == "ClientServicesInfo":
            assert params["SAM"] == ""
            response["result"] = {"SAM": {"enabled": True}}
        else:
            assert method == "TunnelManager" and params["Name"] == "fixture"
            assert params["Action"] == "get"
            response["result"] = {"status": "success"}
        if method != "Authenticate":
            if self.server.mode == "wrong-id":
                response["id"] += 1
            elif self.server.mode == "reflect":
                response["result"] = {VERSION: PASSWORD}
            elif self.server.mode == "deadline":
                self.connection.sendall(b"HTTP/1.1 200 OK\r\n")
                time.sleep(0.4)
                return
            elif self.server.mode == "redirect":
                self.send_response(302)
                self.send_header("Location", "https://forbidden.invalid/")
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
            elif self.server.mode == "limit":
                self.send_response(200)
                self.send_header("Content-Length", str(MAX_BODY + 1))
                self.end_headers()
                return
        body = json.dumps(response).encode()
        if self.server.mode == "duplicate" and method != "Authenticate":
            body = body[:-1] + b',"id":' + str(current_id).encode() + b"}"
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        if self.server.mode == "chunked":
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for chunk in (body[:3], body[3:]):
                self.wfile.write(f"{len(chunk):x}\r\n".encode() + chunk + b"\r\n")
            self.wfile.write(b"0\r\n\r\n")
        else:
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        self.close_connection = True


class ClientTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.temp.cleanup)
        root = pathlib.Path(cls.temp.name)
        key, cls.ca = make_ca(root, "local_test_ca")
        _, cls.wrong_ca = make_ca(root, "unrelated_test_ca")
        cls.server_key, cls.server_cert = root / "leaf.key", root / "leaf.pem"
        csr, ext = root / "leaf.csr", root / "leaf.ext"
        ext.write_text(f"subjectAltName=DNS:{NAME}\nextendedKeyUsage=serverAuth\n")
        openssl("req", "-newkey", "rsa:2048", "-nodes", "-subj", f"/CN={NAME}",
                "-keyout", str(cls.server_key), "-out", str(csr))
        openssl("x509", "-req", "-in", str(csr), "-CA", str(cls.ca), "-CAkey", str(key),
                "-CAcreateserial", "-days", "1", "-extfile", str(ext), "-out", str(cls.server_cert))

    @contextlib.contextmanager
    def server(self, mode="normal"):
        with Server(("127.0.0.1", 0), Handler) as server:
            server.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            server.context.load_cert_chain(self.server_cert, self.server_key)
            server.events, server.auth_count, server.mode = [], 0, mode
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
            thread.start()
            try:
                yield server
            finally:
                server.shutdown()
                thread.join(2)
                self.assertFalse(thread.is_alive())

    def client(self, server, **options):
        args = dict(address="127.0.0.1", port=server.server_port, tls_name=NAME,
                    ca_file=self.ca, password=PASSWORD, timeout=2)
        args.update(options)
        return Client(**args)

    def assert_category(self, category, function):
        with self.assertRaises(ClientError) as caught:
            function()
        self.assertEqual(caught.exception.category, category)
        self.assertNotIn(PASSWORD, repr(caught.exception))
        self.assertNotIn(TOKEN, repr(caught.exception))

    def test_verified_tls_read_only_methods_and_single_authentication(self):
        with self.server() as server, self.client(server) as client:
            self.assertEqual(client.router_info([VERSION]), {VERSION: "fixture"})
            self.assertEqual(client.client_services(["SAM"]), {"SAM": {"enabled": True}})
            self.assertEqual(client.tunnel_get("fixture"), {"status": "success"})
            self.assertEqual([m for m, _ in server.events],
                             ["Authenticate", "RouterInfo", "ClientServicesInfo", "TunnelManager"])
            self.assertEqual([i for _, i in server.events], [1, 2, 3, 4])
            self.assertNotIn(PASSWORD, repr(client))
            self.assertNotIn(TOKEN, repr(client))

    def test_authentication_failure_never_sends_protected_request(self):
        for mode, expected in (("invalid-password", "invalid-password"), ("wrong-api", "malformed-authentication")):
            with self.subTest(mode=mode), self.server(mode) as server, self.client(server) as client:
                self.assert_category(expected, lambda: client.router_info([VERSION]))
                self.assertEqual([m for m, _ in server.events], ["Authenticate"])

    def test_expired_token_exactly_one_renewal(self):
        with self.server("renew") as server, self.client(server) as client:
            self.assertEqual(client.router_info([VERSION]), {VERSION: "fixture"})
            self.assertEqual([m for m, _ in server.events],
                             ["Authenticate", "RouterInfo", "Authenticate", "RouterInfo"])
        with self.server("always-invalid") as server, self.client(server) as client:
            self.assert_category("invalid-token", lambda: client.router_info([VERSION]))
            self.assertEqual(len(server.events), 4)

    def test_unsupported_and_read_only_denial(self):
        with self.server() as server, self.client(server) as client:
            self.assert_category("unsupported-selector", lambda: client.router_info(["i2p.router.logs.clear"]))
            self.assert_category("unsupported-selector", lambda: client.tunnel_get("../invalid"))
            self.assert_category("read-only-method", client.address_book)
            self.assertEqual(server.events, [])
        for mode, expected in (("unsupported", "unsupported-method"), ("unavailable", "capability-unavailable")):
            with self.subTest(mode=mode), self.server(mode) as server, self.client(server) as client:
                self.assert_category(expected, lambda: client.router_info([VERSION]))
                self.assertEqual(len(server.events), 2)

    def test_wrong_ca_or_name_never_sends_authentication(self):
        for options in ({"ca_file": self.wrong_ca}, {"tls_name": "wrong.fixture.invalid"}):
            with self.subTest(options=options.keys()), self.server() as server, self.client(server, **options) as client:
                self.assert_category("tls-verification", lambda: client.router_info([VERSION]))
                self.assertEqual(server.events, [])

    def test_framing_correlation_and_secret_reflection(self):
        for mode, expected in (("wrong-id", "malformed-response"), ("duplicate", "malformed-response"),
                               ("reflect", "secret-reflection"), ("limit", "response-limit"),
                               ("redirect", "http-status")):
            with self.subTest(mode=mode), self.server(mode) as server, self.client(server) as client:
                self.assert_category(expected, lambda: client.router_info([VERSION]))
                self.assertEqual(len(server.events), 2)
        with self.server("chunked") as server, self.client(server) as client:
            self.assertEqual(client.router_info([VERSION]), {VERSION: "fixture"})

    def test_absolute_deadline_on_stalled_response(self):
        with self.server("deadline") as server, self.client(server, timeout=0.2) as client:
            start = time.monotonic()
            self.assert_category("deadline", lambda: client.router_info([VERSION]))
            self.assertLess(time.monotonic() - start, 0.7)

    def test_literal_endpoint_and_closed_client(self):
        for address in ("router.fixture.invalid", "127.0.0.1%eth0"):
            self.assert_category("invalid-endpoint", lambda: Client(address, 443, NAME, self.ca, PASSWORD))
        with self.server() as server, self.client(server) as client:
            client.close()
            self.assert_category("closed", lambda: client.router_info([VERSION]))
            self.assertEqual(server.events, [])


if __name__ == "__main__":
    unittest.main()
