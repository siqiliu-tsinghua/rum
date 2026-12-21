# Suspension route decision — v0.4

**Status: RULED, route B, 2026-12-01; updated 2026-12-21.** The original
2026-12-01 ruling made Layer C and on-demand pause/step required product
features and ruled out route A; implementation was paused until the worker
queue recovered. On 2026-12-21 the user revoked the Layer C product goal
([stage-e-revocation-2026-12-21.md](./stage-e-revocation-2026-12-21.md));
route B and on-demand pause/step remain delivered by the VM. This note is the
1-2 page plan required before a cross-crate architectural change.

## 1. The decision

`InputString` / `Input` / `Dialog` can stop an evaluation mid-computation, the
host supplies a line, and the evaluation continues. That is the only
suspension trigger today. Three routes compete for the v0.4 architecture:

- **A — dedicated worker thread + channel.** Evaluation runs on an OS thread;
  input blocks that thread; the native stack is the continuation. The
  `SuspensionFrame` layer is deleted.
- **B — explicit-stack bytecode VM.** A flat dispatch loop with a value stack
  and call frames replaces recursive tree-walking. The continuation becomes
  data.
- **C — freeze + refuse.** Keep today's frames, stop the G13 campaign, and
  fail closed where a continuation cannot be represented.

A and C need no new evaluator; B is a rewrite. The routes differ in product
capability before they differ in cost: A permanently gives up cross-process
continuation (Layer C) and on-demand pause/step; B is the only route that
keeps both; C preserves the option without exercising it.

**The user ruled route B on 2026-12-01 (§5).**

## 2. What exists today

- One production trigger: `builtins_input.rs:246` calls
  `begin_input_suspension` (`suspension/core.rs:513`), gated by
  `Capability::Interactive`.
- The continuation is explicit data: `SuspendedEvaluation { active_stack,
  frames }` (`suspension/core.rs:36-41`), a queue of
  `Arc<dyn SuspensionFrame>`. The repository enforces **568 named frames**
  (`runtime/tests/frame_root_trace.rs:588`); the 60 files that contain frame
  impls total 18,956 lines, with 302 `resume_or_suspend!` invocations.
- Resume: `Session::resume_eval_request_with_input`
  (`session/session_requests.rs:342`), exposed as
  `HostSession::resume_with_input` (`rum-host/src/session.rs:608`). The
  timeout clock survives suspension (`session.rs:604-607`;
  `rum-host/tests/suspended_timeout_contract.rs`); abandoned continuations
  follow the abandonment contract
  (`runtime/tests/suspension_abandonment.rs`).
- Jupyter runs each execute or resume segment on a worker thread that owns the
  session and is joined when it returns
  (`rum-jupyter/src/adapter/worker.rs`, `spawn_worker`; a resume enters at
  `ExecuteSegment::Resume`, line 369). A suspension ends the thread; a resume
  starts a new one.
- The guest-callback census is complete: 643 catalog entries, **235 builtins
  with guest callback phases**
  (`suspension_oracle/inventory/catalog.tsv`), and 303 oracle tests over 133
  fixture files compare a direct run with a paused run
  (`suspension_oracle/descriptors.rs:219`).
- Layer C does not exist; it is **DEFERRED by user ruling 2026-09-02**
  (`docs/dev/durable-suspension-design.md:3,67-95`).
- G13 has **69 steps left** (S10–S54, F1–F23, R; see the
  [2026-11-30 overhaul plan, §3.2](./overhaul-plan-2026-11-30.md)).

## 3. Routes

### A — worker thread + channel

Evaluation runs on a per-session OS thread; `InputString` blocks that thread
on a channel until the host sends a line; the native stack is the
continuation. Two API shapes:

- **A1 broker:** the session moves to the worker; `HostSession` becomes a
  channel client. The poll API (`eval` → `InputRequired` →
  `resume_with_input`) can be preserved, but while suspended the session
  belongs to the worker, so `snapshot_to_bytes`, `inspect`, options and reset
  are unavailable or must be marshaled; every eval pays a thread handoff.
- **A2 blocking callback:** eval stays on the caller's thread and blocks on a
  condvar/channel while the host feeds input from another thread. No per-eval
  thread, but the session is exclusively borrowed for the whole request and
  the API stops being poll-based.

Deletes: 568 frames, 302 seams, `SuspendedEvaluation`, and the abandonment
machinery (native unwinding replaces it).
Preserves: in-process suspension is complete by construction — no per-site
gaps, no silent loss.
Gives up: Layer C and pause/step (a stack is not data); the v0.3.0
whole-session memory accounting (`MemoryOwner::PendingSuspension` counts
frame bytes; a native stack is invisible to it); session access during
suspension (A1) or the poll API (A2).
New work: session ownership, timeout/cancellation across a blocked wait,
thread lifecycle and stack memory, re-contracting the abandonment and timeout
tests, and the Jupyter worker model (which simplifies to one thread across the
suspension). Jupyter already threads each execute, so A adds no cost there.
Order of magnitude: weeks, not months; the host API is the real work, not the
deletion.

### B — explicit-stack bytecode VM

A flat `loop` with a value stack and call frames; syntax evaluation,
definitions, matching and rewrite rules become instructions; pure builtins
stay Rust; the 235 guest-callback builtins become a small set of VM frame
kinds. Suspension saves VM stacks, which are already data.
Preserves: Layer C as a later serialization step (still deferred), pause/step,
uniform interrupt/cancellation polling, and no native-stack depth limit.
Deletes: the 568 frames and 302 seams together with the recursive evaluator.
New work: the evaluator rewrite and the reclassification of 235 guest-callback
builtins; performance re-baselining. The "568 frames → a few frame kinds"
claim is plausible but unproven; it needs a vertical slice before a broad
port.
Risk: language-semantics regression over a months-scale rewrite. The guard is
strong: 4,240 tests by name, the 303 direct-vs-paused oracle tests, and
rum-vs-rum instruction gates for the hot path.

### C — freeze + refuse

Keep the frames; stop G13 at its 69 remaining steps; extend the existing
fail-closed stance (the driver already faults on a structural slot mismatch,
`suspension/core/fault.rs:1-33`) so a suspension that cannot be represented
returns a host-visible failure instead of a wrong resume.
Preserves: current capability, every asset, and the Layer C option.
Exposes: the unfinished 69-step tail as refusals; 60 files / 18,956 lines of
frame maintenance stay.
Order of magnitude: days. It is a containment posture, not a destination.

## 4. Comparison

| | A (thread) | B (VM) | C (freeze) |
|---|---|---|---|
| In-process suspension | complete by construction | complete by construction | today's coverage |
| Layer C / pause+step | lost | kept (future work) | kept as option |
| Session while suspended | worker-owned | data in session | data in session |
| v0.3.0 memory accounting | stack not counted | VM stacks counted | frame bytes counted |
| Maintenance surface | frames deleted | frames deleted | 568 frames stay |
| Effort | weeks | months | days |
| Regression risk | host/API contracts | evaluator semantics | none new |

## 5. Ruling (2026-12-01) and next step

**The user ruled: Layer C and on-demand pause/step are required product
features, so route B is chosen.** Route A is ruled out because it forecloses
a required feature; route C is ruled out as the destination (its fail-closed
guard remains the recommended interim measure while the VM lands).

Implementation is **paused** until the worker queue recovers (expected when
cdx quota returns); no code work starts before then. The first step is one
vertical slice on the VM — definitions plus one higher-order family (e.g.
`Map`/`Scan`) — driven by the oracle, to turn the size estimate into a
measurement. No broad port and no deletion of the 568-frame layer before that
slice is green.

## 6. Gate (all routes)

`cargo fmt --check`; the workspace suite against the 4,240/0/67 baseline by
name; the oracle's direct-vs-paused fixtures unchanged; the hot path gated
only by a one-codegen-unit rum-vs-rum A/B when the evaluator changes.
