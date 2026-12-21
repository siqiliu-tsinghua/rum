# Stage E revocation — 2026-12-21

**Status: RULED by the user, 2026-12-21.** Stage E (durable suspension,
Layer C: persisting a live evaluation across processes) is revoked as a
product goal. The 2026-12-01 requirement that Layer C is a required product
feature is withdrawn for Layer C; on-demand pause/step remains delivered by
the route-B VM. D is the stopping point. No E1–E6 work and no public wire or
format allocation is authorized.

## Ruling

The original 2026-09-02 question (pause a long computation under an
identifier, power off, and resume days later; see
[durable-suspension-design.md](./durable-suspension-design.md)) stated a
much weaker need than the target that entered the staged plan on
2026-12-01. The E0 private feasibility investigation at pin
`34b7351f2e16028c636b20b7fc9fc72b543b706a` (report
`.temp/stage-e/cdx-e0-report.md`) returned **NO-GO, retain D**:

- Q1: shared cancellation/debugger control failures were reproduced; the two
  runtime defects were repaired in `e5e0ec78`, but the remaining control
  proofs were not done.
- Q2: the constructor/refusal matrix is partial; unproved cells block
  transfer.
- Q3: equal totals fail to determine future behavior for both name history
  and charged growth; a counterexample changed a guest result at a memory
  limit.
- Q4: no transfer arm exists; full-image resource, stack and teardown bounds
  remain unknown.
- Q5: only a finite custody model was tested under strong store/worker
  assumptions; no deployment satisfies them yet.

The future estimate was 470–752 file touches and 93–146 review steps,
conditional on a bounded profile and an approved deterministic resource
model. The user ruled the planned target unimplementable on this evidence
and revoked it.

## What remains in force

- D (the explicit-stack VM with in-process suspension, on-demand pause/step,
  cancellation and abandonment) remains; there is no successor stage.
- Existing UTF-8 host snapshot/restore, `DumpSave` and `Get` are unchanged.
- The security-hardening requirement for the process-level symbol table and
  a **binary snapshot format** is separate and remains open (`TODO.md`). It
  concerns the definitions/session image and interner identity, not
  continuation transfer, and is not revived by this revocation.
- The 2026-09-02 design discussion and the 2026-12-01 route decision remain
  as historical records; both carry a dated revocation note.
