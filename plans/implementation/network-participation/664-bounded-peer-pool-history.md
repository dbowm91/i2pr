# Plan 664 — Bound peer-pool identity accounting

Status: active. Operator chose bounded history with an explicit saturation indicator.

The pool tracks the current selected population (15) and outstanding planned dials
(up to 15 across overlapping calls). Entries outside both sets retire at the next
selection. This does not close, cancel, or claim ownership of a transport session.
The normal sequential task still plans at most two dials per period. Per-peer
attempts, deferral and observed lapses describe the tracked tenure; reappearing
peers start a fresh tenure. Actual transport-held sessions remain reusable.

The lifetime admission count retains up to 4096 distinct hashes, equivalent to
128 KiB of raw identity bytes plus bounded collection overhead. Reappearance
cannot increment a previously counted identity. At the first additional distinct
admission the stable peers-admitted metric freezes and
admission-history-saturated becomes 1 (sticky for this owner lifetime). The
count is then a lower bound, not an exact distinct count or admission episodes.
No history identities are exported. Restart resets the owner and its counters.

Acceptance: actual signed loopback-address fixture churn and reappearance,
preserved outstanding dial result and cancellation accounting, overlapping
plan ceiling, exact history and first-over-cap semantics, stable reason labels,
ordinary native checks and existing guards. No real peer traffic, default,
role, selection policy, network, dependency or publication change.
