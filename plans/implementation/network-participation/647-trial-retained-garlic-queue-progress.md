# Plan 647 — trial retained garlic queue progress

**Status:** active — `in-progress-trial-retained-garlic-queue-progress`.
**Scope:** local correctness of the existing opt-in trial destination; no public measurement, deployment, peer contact, support promotion or advertisement. Preserve GUARDRAILS, existing role/authority controls and specs/CONFORMANCE.md.

## Defect and bounded correction

The existing TrialProbeDelivery::advance takes due lookup work, awaits the destination coordinator while holding the runner mutex, then drains recovered garlic. A producer cannot enqueue while that mutex is held. After release, a queued producer may acquire the mutex before the final drain and find all eight prior slots occupied. A valid reply may therefore be counted as full before canonical destination authentication.

Drain the already-retained batch in the initial runner lock acquisition with due/reply work, dispatch outside that lock on the same active target, drop the batch before subsequent awaits, and keep the existing final drain. Each batch is bounded by MAX_PROBE_GARLIC=8; at most 16 envelopes per advance. Maintain FIFO order and exclusive existing bridge/target ownership, expiry, proof and rejection handling, lookup and shutdown accounting, cancellation, route selection and all configuration defaults. No added tasks, queues, interfaces, dependencies or wire changes. Do not claim a general lossless burst guarantee or upstream runner-lock fairness; no historic timeout causality established.

## Evidence and qualification

Predecessor d72dbeac06974981b958319f0db6d4e3aad9b40d, Rust 1.95.0, actual trial advance/rotate, held destination-coordinator barrier, FIFO runner mutex, real signed local ECIES carriers via the current compose/dispatch stack. The previous eight authentic inbound SYNs are rejected by the client Streaming manager without a listener; one distinct valid target SYN-ACK answers actual canonical CONNECT. Producer is blocked during lock hold; after release the old queue denies the target. Diagnostic four repetitions were identical: recovered=9, full=1, dispatched/authenticated=8, SYN-ACK accepted=0, target OutboundSynSent; exact later resubmission accepts the authentic dropped bytes and establishes the target. Cleanup clear/shutdown each counted one distinct queued envelope once.

The expected-correctness regression (same source and fixture hash) failed on old production source, 0/1, because full=1 rather than 0. With the correction: held recovered=8, dispatched=8 and authenticated=8; final recovered=9, full=0, reports=9, authenticated=9, SYN-ACK accepted=1, target Established. Cleanup recovered=11, dispatch=9, full=0, discarded=2, conserved. Related test gate 136/136, 0 ignored including trial_destination, return_path_boundary, gateway_boundary, stream_probe, canonical SAM router bridge, destination_streaming and inbound_dispatch. Exact source of trial_destination.rs is unchanged between predecessor and reconciled main b4d3538303f2fe6d4bfb54dac68e957abd94c3f1 before this patch. The evidence is local recovered-garlic seam qualification, not end-to-end public network validation.

Re-run the regression and related tests on the branch's exact head after the managed-app prerequisite builds in AGENTS.md, rustfmt, planning, and ordinary workspace CI. Keep active until exact ordinary CI and review; no historical record changes. Owner retains live qualification.
