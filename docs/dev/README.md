# rum Development Record

This directory is `rum`'s **internal working history**, kept public as part of
the project's transparent development. **You do not need anything here to use or
embed `rum`** — for that, read the [guide](../guide/) and
[reference](../reference/builtins.md).

It is a record, not a contract: documents here describe how a piece of work was
designed and executed at a point in time, and may lag the current code.

## What's here

- **[overhaul-plan-2026-11-30.md](./overhaul-plan-2026-11-30.md)** — the v2
  remediation plan the 2026-11-30 overhaul executed; `TODO.md` is the live
  state.
- **[stage-e-revocation-2026-12-21.md](./stage-e-revocation-2026-12-21.md)**
  — the user revocation of the Stage E / Layer C durable-suspension goal
  after the E0 NO-GO; D remains, on-demand pause/step stays delivered.
- **[suspension-route-decision-2026-12-01.md](./suspension-route-decision-2026-12-01.md)**
  — the v0.4 suspension architecture ruling: route B, an explicit-stack
  bytecode VM (Layer C later revoked; on-demand pause remains).
- **[suspension-vm-staged-plan-2026-12-02.md](./suspension-vm-staged-plan-2026-12-02.md)**
  — the confirmed stage plan for the route-B port: stage 0 guard, B core,
  C families, D cutover; E (Layer C) was separated and then revoked.
- **[suspension-vm-stage-d-design-2026-12-12.md](./suspension-vm-stage-d-design-2026-12-12.md)**
  — the confirmed stage-D design: cut the default over to the VM and delete
  the walker, with the step-0 compatibility census and its stop rule.
- **[suspension-vm-stage-d-port-2026-12-12.md](./suspension-vm-stage-d-port-2026-12-12.md)**
  — the confirmed compatibility-port plan (option A) that runs before the
  stage-D cutover: admission contract, observation model, P1-P10 packages,
  gates, budget and the override decision.
- **[suspension-vm-route-b-line.md](./suspension-vm-route-b-line.md)** —
  the route-B VM port, performance rounds, cutover and v0.4.0 release.
- **[post-vm-performance-line.md](./post-vm-performance-line.md)** —
  PVM1–PVM32 landings, gates and walker-referenced measurements for v0.4.1.
- **[code-hygiene-split-plans.md](./code-hygiene-split-plans.md)** —
  the 2026-12-20 Rust file census, split maps and temporary exceptions.
- **Design docs, contracts, and surveys** (this directory's top level) — per-line
  design documents and behavioral contracts (for example
  `lazy-sequences-design.md`, `sealed-scoping-design.md`,
  `structured-exceptions-contract.md`, `matcher-flat-optional-contract.md`) and
  the line records (`*-line.md`).
- **[usability-pass/](./usability-pass/)** — per-unit findings ledgers from the
  builtin usability sweep.
- **[publication-audit/](./publication-audit/)** — the pre-publication security
  and capability-consistency audit findings.

The active roadmap lives in [`TODO.md`](../../TODO.md). The retired process
apparatus — Codex task briefs, the director method and log, campaign progress,
and the brief/gate scripts — was removed from the working tree by the
2026-11-30 overhaul. Its history is in git at `d676c334` and on the
`archive/g15-cm-2026-11-28` branch.
