# Plan 659 — Private SAM raw-stream lifetime

Status: in-progress-private-sam-raw-lifetime

The private SAM gateway reports END when its supervised protocol task exits. Raw transition used to spawn a separate raw task and return, so the production app manager bridge reset valid STREAM CONNECT/ACCEPT handles before the raw stream could exchange data. This is observable in the external signed IRC qualification; direct duplex-only tests did not run the bridge watcher.

Keep managed-private raw handling inline within its existing supervised connection, retaining both existing admission permits, cancellation and cleanup until raw EOF. Preserve the ordinary host listener path, its driver task, capabilities, resource limits, trust policy and all protocol semantics. No new task or socket is introduced.

Qualification: direct gateway requires pending lifetime until real bidirectional payload and EOF; actual secured signed fixture with SAM-only grant and four bounded handles exchanges fixed PING/PONG through the production appd/manager bridge, then closes all handles. No public peer contact or production deployment. Existing canonical native qualification must remain green. IRC downstream uses a separate isolated dev-pin rehearsal of the exact candidate only after its gates.

Integrated with Plan 657: the same private raw-transition ownership applies to both managed SAM control origins. The secured signed wire fixture now exercises v1.1 SAM-only and v1.2 paired-grant sessions independently; the datagram fixture retains its separate exact drain/revocation assertions.
