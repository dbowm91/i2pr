# Native loopback UDP option readback

- State: in-progress-native-loopback-udp-option-readback
- Class: infrastructure / qualification only.
- Baseline: 0ce5ddd6ce4bbab1a217bc95c71603dd7d15a6a0 (includes the physical initial Confirmed writer ownership and controlled SSU2 handshake ceiling).
- Invariant authority: [Guardrails](../../../GUARDRAILS.md), [conformance](../../../specs/CONFORMANCE.md), [SSU2 protocol dossier](../../../specs/protocols/09-ssu2.md). No product, config, dependency, wire, support, role, or advertisement change.

## Scope

An independent C fixture compiled with the platform SDK headers establishes whether
an ordinary disposable unprivileged UDP socket can explicitly set and read back
family-specific non-fragmentation controls. It is not a Rust binding, is never
linked or called by the daemon, and has no inputs beyond the compiled source.
No guessed option numbers or product unsafe code. Linux and Windows use
`IP_MTU_DISCOVER` / `IPV6_MTU_DISCOVER` and their native DONT/DO modes; macOS uses
`IP_DONTFRAG` / `IPV6_DONTFRAG`. Reference declarations:
[Linux ip(7)](https://man7.org/linux/man-pages/man7/ip.7.html),
[Apple XNU IPv4](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/netinet/in.h),
[Apple XNU IPv6](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/netinet6/in6.h),
[Windows IPv4](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ip-socket-options),
[Windows IPv6](https://learn.microsoft.com/en-us/windows/win32/winsock/ipproto-ipv6-socket-options).

For each family, separately bind two sockets to exact loopback port zero, force
IPv6-only for IPv6, verify assigned address and port, set then get the disabled
control and set then get the enabled mode on the unconnected sender. Verify an
exact short datagram arrives within a two-second receive timeout. Attempt one
65,536-byte datagram and require native EMSGSIZE / WSAEMSGSIZE, then require another
exact small payload received on the original socket. Finally connect only that
disposable fixture socket to the receiver; read connected local-path MTU for
Linux and Windows both families and macOS IPv6. macOS IPv4 connected-path MTU
is explicitly not covered. No interface or route modification, DNS, namespace,
privilege, external addresses, or public I2P traffic. Close both sockets; any
failure is nonzero. CI has a five-minute per-job ceiling.

## Verification and evidence boundaries

Dedicated `ssu2-native-udp-options.yml`: native Linux, macOS, Windows; no
conditional fallback or pass on unexecuted path. On a POSIX host:
```sh
cc -std=c11 -Wall -Wextra -Werror -pedantic tests/integration/ssu2/native_udp_options.c -o /tmp/ssu2-udp-options
/tmp/ssu2-udp-options
```

Ordinary repository checks remain unchanged. Existing
`ssu2_runtime::tests::confirmed_physical_writer_owns_dial_completion` remains
the separate real loopback writer failure/short/cancel/acceptance evidence.
The new fixture does not inject an illegal oversized SSU2 staged packet or
pretend to connect native EMSGSIZE to that owner.

Draft evidence: local Linux SDK-derived Python socket smoke confirmed both
families read back off/on, rejected one 65,536-byte payload with EMSGSIZE,
delivered the post-error marker and read back loopback IP MTU 65535/65536;
the actual C source passed strict Linux syntax compilation. Local C execution
and all native CI execution are pending. Record actual native results before
closure.

A successful send is kernel acceptance, not peer delivery. The oversized datagram
exceeds the ordinary UDP length bound; it tests native error reporting, **not**
a below-protocol-maximum PMTU error or fragmentation absence. The connected
MTU is a loopback observation; it is not a path measurement for the router's
shared unconnected socket, nor is it proof that a peer receives that size.
RFC 8899 authenticated datagram probes and black-hole behavior, actual
family-specific reduced-link-MTU/DF packet observation in an independently
authorized private lab, safe maintained Rust wrappers, typed native error
correlation to the owning live attempt, and truthful signed-family publication
remain future gates. Keep ordinary ceiling 1280 and controlled loopback
configuration as-is. No live network, release, or support claim.
