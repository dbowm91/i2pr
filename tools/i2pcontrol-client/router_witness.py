"""Invoked by the isolated native I2PR listener witness, not a user CLI."""
import sys

from i2pcontrol_client import Client, ClientError

FIXTURE_PASSWORD = "standalone-reference-client-fixture"


def main():
    with Client("127.0.0.1", int(sys.argv[1]), "localhost", sys.argv[2],
                FIXTURE_PASSWORD, timeout=5) as client:
        version = client.router_info(["i2p.router.version"])
        assert isinstance(version["i2p.router.version"], str) and version["i2p.router.version"]
        assert client.client_services(["BOB"]) == {"BOB": {"enabled": False}}
        try:
            client.address_book()
        except ClientError as error:
            assert error.category == "read-only-method"
        else:
            raise AssertionError("mutation unexpectedly permitted")
    print("PASS: actual I2PR API 1 authenticated TLS reference client, RouterInfo and BOB")


if __name__ == "__main__":
    main()
