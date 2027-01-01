# Local clock health

The host operating system remains the authority for UTC. A local stability
assessment does not establish time accuracy, NTP synchronization, or peer agreement.

The runtime-neutral owner `i2pr_core::clock_health::ClockMonitor` accepts a wall sample
bracketed by two monotonic readings. `SystemClock` provides this pair using
`SystemTime::now` and an `Instant` origin; no tasks, timers, networking, clock setters,
or remote observations are involved. Tests can inject exact samples instead.

The default policy allows at most 2 seconds of disagreement, 30 seconds between
observations, and 100 milliseconds for acquiring a single sample. It requires at
least three stable intervals spanning at least five seconds before health becomes
healthy, both on startup and after degradation. A caller should sample regularly
(e.g. every two seconds), and query `status_at` using the same clock origin before
using the assessment. Clock source changes require a new monitor. A backwards
wall step, invalid monotonic ordering, a too-wide acquisition bracket, a large
wall/monotonic disagreement, unavailable read, or a missed observation causes
degradation. A stale query invalidates the previous evidence; a fresh sample alone
cannot restore health. Monitoring also compares cumulative movement within each
stable observation window to catch repeated small changes.

These are conservative local monitoring thresholds, not protocol acceptance
thresholds. If monotonic time advances through suspension, a long observation gap
degrades the result; if it pauses while UTC advances, a sufficiently large
disagreement does so on the next sample. Short suspensions below these thresholds,
a consistently wrong UTC or slow drift, and a platform where neither clock reveals
a change cannot be ruled out. Health starts unknown, and healthy means only recent
locally consistent evidence, not a verified external time source.

The enabled SSU2 daemon's existing group maintenance tick now owns a local
observer. It takes at most one paired sample per two seconds of monotonic time,
without adding a task, timer, listener, or network dependency. The in-process
`InspectionHandles::local_clock_health` accessor reports typed local stability
from the same clock origin, invalidates stale evidence, and reports unavailable
when the owner has stopped. Before the owner starts, or with SSU2 disabled
(including NTCP2-only mode), the result is unknown; this is not yet a
transport-independent daemon clock owner. There is no RPC/Prop 170 projection.

No signing, publication, readiness, or protocol policy consumes this result.
A later reviewed policy must explicitly decide whether degraded or unknown
time should defer freshness-sensitive operations. Existing deadlines remain monotonic;
transport replay/freshness windows and the Prop 170 clock-skew field remain
unchanged. Do not treat a local continuity result as an estimate of clock skew.
Authenticated peer observations, if later needed, require a separate reviewed
bounded diagnostic that is not allowed to mutate the OS clock or protocol policy.
