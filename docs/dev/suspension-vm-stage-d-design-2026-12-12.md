# Stage D design: cut the default over to the VM, then delete the walker

The user ruled on 2026-12-12 that D1 (selector flip) and D2 (walker deletion)
run in one cycle with no intervening release, and that the v0.4.0 tag is
deferred. This note is the execution design for that ruling. It was drafted by
the pi worker from a source census and reviewed by the director; the D0
appendix (plan, 7,079-row inventory, every scan and the gate card) is scratch
under `.temp/vm-d/` and is not committed. The staged plan's stage D is
[the stopping point](./suspension-vm-staged-plan-2026-12-02.md).

## Preconditions (re-pinned on `293ce0ca`)

- Oracle: 507/0 on the walker and 507/0 forced VM (rank-4 gate); profiles and
  language 858/858 in all five modes (C9 hashless, rank-4 feature build). No
  rank-4 hashless forced receipt exists, so D1 reruns both engines in both
  hash configurations over all 507 + 20 names.
- Workspace: 4,468/0/67 at rank 4 (72 verdicts: 71 unfiltered plus one
  filtered oracle child), 9 native ZeroMQ; roots, ownership, retention and
  typed-slot inventories green.
- Identity: default CLI `dab750bb...`, `.text` 8,575,392 `6024d361...`,
  `.rodata` 379,748 `88097e7d...`; D1 retires the equality pin and records the
  new bytes.
- Resume surfaces: the rank-4 workspace covers CLI, host and Jupyter;
  `host_breakpoint_steps_one_opcode_without_interactive_capability` last ran in
  the C9 host log, not at rank 4, so D1 reruns it.
- Stack: `crates/rum-stdlib/tests/suspension_vm/resources.rs:42-86` at 256
  KiB/1 MiB and depths 2/2,048, typed `StackLimit` + `General::reslim`, and
  `RecursionLimit` at 8.
- Spike: 11 cases in `spikes/vm-stage-a/tests.rs` plus one in `trace.rs`; one
  production calibration is missing and is a D3 obligation.

## D1 — select once at construction

- Ungate the VM; the 245 positive `cfg(any(test, feature = "suspension-vm"))`
  attributes and 9 inverse arms in 119 Rust files stop selecting behavior.
  The feature spellings stay inert until D2. Both ordinary and
  `--no-default-features` builds compile both engines, so no split
  runtime/stdlib build can lack a driver
  (`crates/rum-stdlib/tests/suspension_vm/resources.rs:162-179`).
- Add `Engine::vm()` and `selected()` beside `WALKER`; keep `enabled()`; drop
  the zero-size and always-false arms
  (`crates/rum-runtime/src/runtime/vm/mod.rs:179-249,334-340`). Factor
  `empty_with_engine`/`new_on`
  (`crates/rum-runtime/src/runtime/session/session_state.rs:622,723,729`);
  `Session::new`/`Default` and `with_config` select once. Preserve the no-core
  host build/reset and the canonical bindings registered before downstream
  overrides (`crates/rum-runtime/src/runtime/session/session_api.rs:64-71`,
  `crates/rum-stdlib/src/lib.rs:44`,
  `crates/rum-host/src/session.rs:179-201,217-224`).
- `#[doc(hidden)] pub fn new_legacy_walker()` pins `Engine::WALKER`;
  `new_suspension_vm()` pins the VM independently. No switch and no fallback.
  The D1 constructor audit lists 28 explicit VM uses in 17 files; 547 ordinary
  sites stay on the actual default.
- **Step 0 compatibility census** (user-confirmed 2026-12-12). On a scratch
  flip, build the default CLI and run the ordinary suites, enumerating
  failures by builtin. The VM's admitted-builtin set is a white list:
  `Factorial`, `Factorial2`, `Abs`, `GCD` and `Expand` are rejected by the
  rank-4 VM image while the walker succeeds. A mechanical admission-list
  extension continues D1 within the 3x stop; a required semantic port stops
  for a user ruling. The bar and the language are not narrowed, and a failing
  default test is not reclassified as walker-only.
- The legacy session in the dual binary is not a byte control. Time the
  archived C7c/C8 CLI (`dab750bb...`) against the D1 default CLI. Serial,
  CPU 4, one codegen unit both arms, fixed inode, scale 2, reps 7, four AB/BA
  pairs x three rounds; each round no label >2x and the median of the 120
  per-label medians <= +10%. The rank-4 image `a5231c38` is not a D1 pass.
- Gates: format; workspace by name against the rank-4 log; shape; both-engine
  oracles in both hash configurations (507 + 20 names); profiler 858/858;
  adapters (batch, PTY, deadlines, retirement, loopback, no-input step);
  stack debug and release; spike mapping; images/sections; three panel
  rounds; record the new `.text`/`.rodata`.
- Rollback: flip `selected()` to `WALKER` (semantic, not byte).

## D2 — close shared entrances, then delete

Freeze the green D1 source, images, names and observations. The census
(`census_complete`) has 6,416 D2 rows in 536 files: 36 walker-only (delete),
5,666 shared or held (port or prove closed), 714 test-only (transfer the
assertion). Runtime and stdlib `src/` hold 423 exact-suffix frame structs
(269+154) and 508 `resume_or_suspend!` tokens (304+204; six are test strings).
The populations differ by counting rule and are not deletion totals (the 569
at `crates/rum-runtime/src/runtime/tests/frame_root_trace.rs:602` is another
rule).

1. Cut the fixed-point island (`resolution.rs:319-348,555-590`), which the VM
   bypasses at entry.
2. Port the mixed owner first: the VM parks and retires through legacy frames
   (`vm/machine.rs:135`, `vm/retirement.rs:133`), mixed wakes enter the old
   driver (`suspension/core.rs:896-923`), and package loading retains an old
   type (`builtins_context_loader/vm.rs:25,83`). Preserve generation,
   ordering, charges, output marks and exactly-once retirement. Fold/Nest
   stays shared until its 12 callable catalog bindings are redirected
   (`crates/rum-stdlib/src/catalog/functional.rs:199-330`).
3. For each shared row: port it to the cited VM receiver (record the old
   payload, VM frame/phase/result slot, charge, root visit, restore order and
   test; exercise it at the same real pause/cancel through all inlets), or
   prove all entrants closed by code review and compile controls, then
   calibrate a test-only trap on the old producer and require zero forced-VM
   hits. A head name, a coverage zero, a green build or two matching values is
   never a closure proof.
4. Transfer assertions before deletion: rooting
   (`tests/scoping_gensym_gc/suspension_frames.rs:265`) and nested cleanup to
   `Frame::Scope(Phase::CleanupPrimary)`/`Retirement::Cleanup`
   (`tests/suspension_abandonment.rs:519`). Omit each root/guard and require
   the predicted red.
5. Repoint, never drop, the retention frontiers and obligations, ownership
   graph, host-payload ledger, derived/manual roots, abandonment and
   LP/typed-slot inventories.
6. After all entrances close, delete walker dispatch, the return machinery,
   the legacy constructor and the feature wiring. Hashless remains VM; the
   stepping API needs no selector.
7. Gate: the D1 list with `post_oracle` (VM-only names and profiles) in place
   of the two-engine oracle, plus a D2-vs-green-D1 per-label comparison. The
   post-deletion oracle is weaker by construction (prequeued and paused can
   agree on the same bug); independent expected results, effects, transcripts,
   post-state and abandonment checks stay.

Rollback: the last green dual-evaluator revision.

## D3 — archive the spike after the VM-only mapping

The 12 cases map to production tests (`crates/rum-stdlib/tests/suspension_vm.rs`
147/152/166/175/197/230/253/269/278/332 and
`crates/rum-runtime/src/runtime/tests/suspension_vm.rs` 36/86/131). The binder
calibration (`spikes/vm-stage-a/trace.rs:80`) has no production counterpart
and must be ported (aliasing and ordinary identity), then both suites run.
Cover now-admitted typed blanks, Table and symbolic Plus positively. Then
archive or delete the spike, keep the historical permalink, repoint the
executable census link to the last runnable revision, and gate
`format; workspace; post_oracle`.

## Risks and stops

- **Compatibility** is the one open item. `crates/rum-stdlib/tests/suspension_vm.rs:327-329`
  pins the VM's rejection of `Factorial[3]`; the ordinary test
  `crates/rum-stdlib/src/tests/incidental_structure_ops_surface.rs:15-28`
  calls `Factorial[{3,4}]` on `Session::new()`. The census above sizes the
  class; a language-affecting port stops D1 for a ruling.
- **Resources:** keep native guards and logical depth; charge code,
  capacities, locals and occurrences; compare maintained against walked bytes
  through active/parked/released, cancellation and a live `MemoryLimit`;
  preserve interior polls and the absolute deadline; compare worst
  interruption latency on long native work (no rank-4 worst bound exists).
- **Layout:** ungating changes codegen even for the legacy engine;
  `merge-nested-small` (+96.1/+94.7/+96.9%) and `matchq-integer-fail`
  (+94.6/+98.3/+97.1%) are the near-bar watch; review every label.
- Estimates (planning, not measured): D1 175 files / 5 steps (3x: 525 / 15);
  D2 540 / 8 (1,620 / 24); D3 13 / 3 (39 / 9). Stop at >3x, non-narrowing
  fixes, contract drift or a failed gate. Rollbacks as above.

## Product decisions

The user ruled the one-cycle D1/D2 split on 2026-12-12. The compatibility
census is D1's first checkpoint, and a semantic port stops for a ruling.
Persistence (Stage E) stays out of scope.
