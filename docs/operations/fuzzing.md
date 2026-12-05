# Fuzzing: what runs, and what does not

`fuzz/` holds **26 `cargo fuzz` targets** over the parsers and wire codecs
(`app_contract`, `certificate`, `date`, `date32`, `destination`, `hash`,
`i2np_bodies`, `i2np_short_ssu`, …). They are real targets with real corpora.

**They are not run continuously.** There is no fuzzing service, no nightly
cron, no coverage measurement and no claim that any target has been run for a
meaningful number of executions. This page exists so that absence is a
recorded fact rather than an assumption. Plan 555 §1 lists it as a measured
gap; closing it needs its own plan (a runner, a corpus policy and an
evidence format), not a paragraph here.

## Running a target yourself

```text
cargo +nightly fuzz run certificate -- -max_total_time=60
cargo +nightly fuzz list
```

`cargo fuzz` needs a nightly toolchain; the router itself is built on the
pinned `1.95.0` stable toolchain. Running a target on nightly therefore says
nothing about the stable build's code paths beyond the parser source shared by
both, which is the whole of what a fuzz target covers.

## What a passing target would mean

A target that runs without a crash means: **this decoder did not panic, hang
or allocate without bound on the inputs that were generated in that run**. It
does not mean the decoder is correct, that its outputs are accepted by a
reference implementation, or that the surrounding protocol is safe. Correctness
evidence lives in `specs/CONFORMANCE.md`; fuzzing is a denial-of-service and
memory-safety net, not a conformance argument.

## Where the corpora live

`fuzz/corpus/<target>/` is committed for the targets that have seeds, and
`fuzz/artifacts/` holds nothing by default — a crash artifact is a finding to
be triaged and committed as a regression test, not a file to leave in the
tree.
