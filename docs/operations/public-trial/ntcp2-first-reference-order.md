# NTCP2-first reference order (Plan 583 WP1)

Recorded before the router delivery selector changed. Pinned trees were not
present on disk under `/home/sugarwookie` at registration time.

## i2pd 2.61.0 (pin `635b013a612ff47278ef02acf8580a28e10e26c5`)

**Tree:** not found locally.

**Connect/send path (names from existing i2pr commentary and qualification gates):**

- `libi2pd/Transports.cpp` — `Transports::SendMessage`
- `libi2pd/Transports.cpp` — `PostMessages`
- `libi2pd/Transports.cpp` — `ConnectToPeer`

## Java I2P 2.13.0 (pin `9134f808337b401e8e53c73734c81fab04280c9d`)

**Tree:** not found locally.

**Transport bid path (names from existing i2pr commentary and interop tooling):**

- `net.i2p.router.transport.CommSystemFacadeImpl` — `processMessage`
- `net.i2p.router.transport.GetBidsJob` — `getBids`
- `net.i2p.router.transport.TransportManager` — `getNextBid`
- `net.i2p.router.transport.ntcp.NTCPTransport` — `send`