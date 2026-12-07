# Plan 565 — the skills stop misdirecting, and the historical lanes are one note

**Closure record.** The plan of record is
`plans/implementation/code-quality/565-skill-accuracy-and-leanness.md`.

## Status

Plan 565 is **closed**. The skills total **893 lines** against a 1,200 ceiling, hold
**zero** plan-state mirrors, and every cited repository path resolves under a guard.
The three historical bundles are one 60-line note.

## What the plan closed

- **The collapse.** `i2pr-ntcp2-interop`, `i2pr-rootless-sandbox` and
  `i2pr-multipass-recovery` are deleted. One `i2pr-historical-lanes` skill — exactly
  **60 lines** — says what the three closed lanes were (Plans 038–100, 046, 048–053),
  what each retained, where the evidence lives, and that nothing new goes there. It
  carries an ARCHAEOLOGY-ONLY banner naming the `AGENTS.md` rules those lanes
  violate, so a reader cannot mistake it for current guidance.
- **Every reference repointed.** `AGENTS.md`, `CONTRIBUTING.md`, `README.md`,
  `docs/architecture/{overview,interop-apparatus,tooling}.md` and the three live
  skills name the new bundle. `docs/architecture/tooling.md`'s "six skill bundles"
  became four.
- **Stale claims corrected against the tree** in `i2pr-architecture`,
  `i2pr-local-dev` and `i2pr-planning`. The `i2pr-planning` fix is the one this
  session made first: the skill told agents ADR numbers had no uniqueness checker
  and that two `0030` records existed, when the checker fails closed and the three
  tolerated pairs are ledger-linked.
- **`check-skill-claims.py`** (shared with Plan 564's closure) now refuses a
  backticked path that does not exist and a plan-state mirror, so the drift this
  plan cleaned up cannot silently return.

## What the plan did not close

- **`plans/` and dated audits were left alone on purpose.** Closure records,
  implementation plans and `docs/architecture/audit/*` are binding history; the
  plan's scope puts `plans/` out, and rewriting a dated audit would rewrite history
  for no reader's benefit. The old bundle names therefore still appear in those
  files, and the compatibility alias in the new skill's own description is
  deliberate.

## Commits

`30120f96` — the collapse, the repointing and the claim corrections.

## Evidence

```text
cat .opencode/skills/*/SKILL.md | wc -l          893
ls .opencode/skills/                             four bundles
grep -rn 'active_plan|next_executable_plan' .opencode/skills   0 matches
python3 scripts/check-skill-claims.py            exit=0
python3 scripts/check-doc-paths.py               exit=0
python3 scripts/check-comment-hygiene.py         exit=0
```

Negative control, run independently rather than trusting the self-test: appending
`See \`scripts/this-does-not-exist.sh\`.` to the collapsed skill makes the guard fail
with `.opencode/skills/i2pr-historical-lanes/SKILL.md: backticked path does not
exist: scripts/this-does-not-exist.sh`; restoring the file returns it to green.

## Limitations

- The collapsed note is a summary. Detail lives in the closure records of the lanes
  it describes, which is the point — but it means the note alone is not enough to
  re-run anything, and that is intentional.

## Roadmap disposition

565 is **closed**. Plans 566–568 remain registered.
