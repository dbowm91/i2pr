# Plan 634 status

Status: `blocked-exact-stock-pq-capable-executables`.

This is controlled qualification preparation; Plan 606 WP4 remains open.
The pin-source review confirmed the stock configuration and PQ capability above.
No public network was contacted. Exact i2pd binary and Java JAR were unavailable:
both explicit classical and hybrid drivers returned exit 2 at their preflight
in the first local reconstruction. A cloud executor disconnect disposed of that
scratch checkout. Reconstructed candidate source is deliberately staged, not
represented as that exact previously checked build. Its Python source compiled
in-memory and the metadata-only gate unit tests passed (3/3, including ANSI
formatting, wrong generation/direction/mode, missing and duplicate events, and
wrong signed-address profile).

The prior scratch Rust 1.89 build passed the initial transport handshake suite
(5/5) with typed mode assertions, and `cargo check` for runtime and interop.
The final updated Rust tests (opt-out refusal and reverse data) need fresh
execution against the staged tree. Exact candidate CI and the four stock
commands documented in the implementation plan remain required. The independent
oracles must establish actual authenticated I2NP effects and both directions,
not merely a negotiated preference or authenticated TCP handshake. No crypto,
wire, dependency, listener or default changes; no protocol support uplift.
