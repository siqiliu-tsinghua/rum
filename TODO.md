# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow; the directive is
`docs/dev/overhaul-plan-2026-11-30.md`.

## Overhaul queue (2026-11-30)

- [x] Phase 1 rules: `CLAUDE.md` + `AGENTS.md` (`2851dd81`).
- [x] Phase 1 process-doc removal, link fixes, and the backup branch
  `archive/g15-cm-2026-11-28` at `d676c334`.
- [x] Phase 1 `TODO.md` rewrite (this file).
- [x] Phase 2.2: `crates/` reverted to `e66e8531~1` (`4e161e3a`; 39 D /
  182 M); the four zero checks hold; workspace 4,323 / 10 / 65, 0 new by name.
- [x] Phase 2.3: CM1–CM3 stripped (3,034 D + 15 M; `crates/` equals
  `85fdf7cb~1` except the regenerated `local-contracts.tsv` fingerprints);
  the six brief/gate scripts and `tools/perf-panel/` removed. Post-strip
  workspace: **4,261 / 12 / 61**, 0 new by name (12 unique, all baseline).
- [x] Phase 2.3b (user ruling 2026-11-30, option A): removed the local
  fingerprint/contract/promotion layer (`retention_closure/local/`, 36 files,
  and `local-contracts.tsv`, `promoted.tsv`, `local-covered.tsv`); the
  retention analyzer, census and compiler oracle stay for v0.4+.
  `typed-slot-stages.tsv` receipts and its census baseline updated. Workspace:
  **4,237 / 7 / 60**, 0 new by name.
- [x] Phase 3.1 audit items: JSON depth (`661e790b`), signature policy
  (`fb7f7fbf`), `$Context` docs+test (`d24b5acf`), `restore_from_bytes` docs
  (`e7c0a336`), threat-model section (`0d2a302a`). Workspace:
  **4,240 / 7 / 60**, 0 new by name.
- [x] Phase 3.3 release: `CHANGELOG.md` and the workspace version are updated
  to `0.3.0`; the release gate is green (4,240 / 0 / 67). `v0.3.0` is tagged
  (annotated, at `72b3e5d3`) and pushed.
- [x] Phase 4 architecture (user ruling 2026-12-01): **route B, explicit-stack
  bytecode VM**. Layer C and on-demand pause are required features, so route A
  (thread + channel) is ruled out. Decision note:
  `docs/dev/suspension-route-decision-2026-12-01.md`. Implementation is
  **paused** until the worker queue recovers (cdx quota); the first step is
  the VM vertical slice in the note §5.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the
  native stack on drop. Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured on the post-Phase 3.1 tree (2026-12-01, this host,
`RUST_TEST_THREADS=8`, `-j8`): 4,240 passed / 0 failed / 67 ignored. The
seven LP entries (five host LP tests and two runtime falsifiers) are gated:
the host five run under `RUM_PROFILE_LEXICAL_SUBSTITUTION=1` in the release
gate; the two runtime falsifiers are a known root-context gap in the direct
test entry (see Later). The two `cm_*` entries left with the CM1–CM3 strip
and the five `retention_closure::local` entries with the fingerprint-layer
removal, so the conservative list is 6 names. They depend on uncommitted
`.temp/` artifacts, profiler environment variables, or a rustc oracle; do not
chase them unless the task is about them. Compare by test name, not by count.

- `rum-stdlib` lib: `tests::retention_closure::census::tests::production_rejection_census_is_complete`, `tests::retention_closure::compiler_oracle::compiler_oracle_agrees_with_resolution_claims`, `tests::retention_closure::compiler_oracle::corpus::census_constructor_resolutions_are_compiler_observed`, `tests::retention_closure::compiler_oracle::exact::exact_types_and_constructor_claims_match_rustc`, `tests::retention_closure::compiler_oracle::methods::inherent_method_claims_match_rustc`, `tests::retention_closure::production_obligations_are_exact`

## v0.3.0

Release on a bounded list; the tag needs the user's approval. The 2026-09-02
audit's two fixed items (memory-cap sampling gap, timeout lost while waiting
for input) belong in `CHANGELOG.md`; do not re-list them as open.

1. **Jupyter JSON depth limit (MEDIUM-HIGH).**
   `crates/rum-jupyter/src/json_support.rs:61` (`parse_value` /
   `parse_object` / `parse_array` recurse without a bound). Add a depth limit
   aligned with `MAX_JSON_DEPTH = 256` in `crates/rum-stdlib/src/json.rs:11`;
   add a unit test that a too-deep payload is rejected (do not actually
   exhaust the stack).
2. **Jupyter signature policy (LOW).** `crates/rum-jupyter/src/connection.rs:124-129`
   silently disables verification when the key or scheme is unrecognized.
   Refuse to start on an unknown scheme; keep an empty key as the protocol's
   "no signature" but warn. Switch `transport/codec/validation.rs:45,51` to a
   constant-time comparison. Add tests.
3. **`$Context` across requests (LOW).** Decide in the docs whether
   `$Context` is per-request or per-session, then implement and add a
   regression test for the request after a terminated one.
4. **`restore_from_bytes` consequences (LOW).** Document that restoring
   untrusted bytes executes them under the session's capability policy: a
   sandboxed session refuses the governed part, an unrestricted one does not.
   Update the rustdoc and `docs/host-embedding-and-hardening.md`.
5. **Threat-model section (3 critiques).** Add a "Threat-model boundary"
   section to `docs/host-embedding-and-hardening.md`: which state is
   per-request vs per-session; the bundled Jupyter kernel is a host with full
   permissions and no per-cell timeout or memory cap; the gap between the
   modeled memory cap and the host RSS watchdog is a known limitation for
   v0.4.

All five audit items are implemented (see the Phase 3.1 queue entry). Release
steps: `CHANGELOG.md` and `[workspace.package] version = "0.3.0"` are updated;
`cargo fmt --check` and the workspace suite against the baseline above (no new
failures by name) are the gate. The annotated `v0.3.0` tag was created on
`72b3e5d3` and pushed (user approval 2026-12-01).

## Later (v0.4+)

- G13's remaining per-frame steps (S10–S54, F1–F23, R) are superseded by the
  route-B VM port (user ruling 2026-12-01); E2 remains open.
- Retention line: resume at E0, then Q3, Q1/Q2/Q4/Q5; 13 regions / 195
  declarations. The fingerprint certification layer was removed on
  2026-11-30; the analyzer, census and compiler oracle remain, so rebuild the
  layer from git when the line resumes.
- Process-level symbol table and the binary snapshot format.
- Phase 2.4: remove the tests' dependency on untracked `.temp/` artifacts
  (the reproducibility debt behind most baseline reds).
- Remaining audit-adjacent details: the 165 `Incremental` declarations, the
  call-cache count-vs-bytes bound, the 1,668 unattributed bytes, and the
  doc/code inconsistencies.
- Suspension VM (route B, ruled 2026-12-01): staged plan
  `docs/dev/suspension-vm-staged-plan-2026-12-02.md`; stage A `01d97ae0`,
  B1 `25fff031`, B2 `4e5f1e8d` (default build has no VM/pause code);
  C0: 229/235 paired (232/235 strict, 235/235 retirement-contract after
  C4/C6); C1-C6 ported feedback (25), prepared target (24), dynamic scope
  (29), match/comparison (48), loop/lazy (17), package/retirement (7);
  C7b+C7c `fd9879d3`: 235/235 rows, 2,771/2,771 variants, default CLI
  byte-identical to C7a. C8 `b7c8221f`: engine-relative profiler (ruled A).
  C9 `7301967b`: general language coverage (ruled B) — forced oracle
  507/507 in both hash configurations, profiler 858/858 on both axes in all
  five flag modes, cross-engine 2,771 local + 24 shared (18/18
  Evaluator.defaultFallback) + 209 historical, default CLI byte-identical.
  **A-measurement 2026-12-04 (`70eb34bd` coverage fixes):** the VM-default
  CLI now runs the full 120-label panel (Clear/ClearAll, typed SetDelayed
  patterns, 11 native builtins, inert Derivative). VM vs walker, 8 paired
  runs, control noise ±2-3%: 95/120 labels >1% slower, 82 >10%, 51 >100%,
  90 slower in 8/8 pairs; worst association positional read width32000
  +1,701,967% (17,000x; a 100-read probe 0.98ms walker vs 229ms VM),
  stringreplace literal +1,126%, list-literal +602%; 22 labels faster
  (best -26%). **D is blocked on a bounded VM performance line** (profile
  the association Part path and the top-10 labels first; default path
  unchanged, so the walker remains the default until D is ruled).
  **Perf milestone `48e204e3`:** association reads fixed (completion no
  longer walks the call-stability cache per entry; immediate own values
  verified symbol-free are returned directly, keyed by symbol-cache
  generation + attribute revision). 8-pair panel: median of medians
  +56.0% -> +26.7%, >1% levels 95 -> 84, >100% 51 -> 33; association key
  reads -96%/-99% (faster than walker), positional +5.5%. Remaining top
  targets: stringreplace literal +1,111%, list-literal +710%,
  with-deep-body +441%, do-count +378%, rule-rhs/replaceall +350%,
  matcher-tiny +228%; common mechanism = per-evaluation bytecode
  compilation (~16% inclusive) + dispatch loop, next lever is a block
  cache keyed by expression pointer and session generations. A block
  cache experiment was measured and rejected (net loss: the per-call
  closed-data scan outweighed the reuse). Perf `2520c78f`: the VM string
  cursor now copies non-matching runs in one step (StringReplace literal
  +1,111% -> +134%, pattern -5%); 8-pair median +24.4%, >1% 85, >10% 72,
  >100% 33. Remaining top: list-literal +722%, with-deep-body +441%,
  do-count +372%, rule-rhs/replaceall +350%, matcher +230%.
  Delete the 568-frame layer only after the D cutover is ruled.
- The trusted-leaf fingerprint in `retention_closure/inventory/leaves.tsv`
  includes `Cargo.lock`; a workspace version bump refreshes five rows.
  Consider hashing only the external dependency set when the retention line
  resumes.
- LP655/LP656: the direct `eval_catch`/`eval_control_data_builtin` test entries
  do not start a root logical call; the production host path is covered by the
  lp03–lp05 profiler gate. Re-enable after the profiler root-context fix.
- LP/typed-slot meta-layer (~7 MiB: `logical-profile-losses.json`,
  `logical-profile-*.tsv`, `typed-slot-*.tsv`, `plans.tsv`, and its tests):
  user ruling 2026-12-01 — keep it until after v0.4.0, because the losses data
  is the Phase 4 decision evidence; trim the frozen line's apparatus then,
  keeping the E1 oracle core.
- Code hygiene (measured read-only at `bff19354`; cleanup after the VM line):
  1,548 tracked `.rs` / 400,180 lines. Implementation 793 files — 293 >=10k,
  93 >=20k, 3 >35k (`profiling/logical/mod.rs` 51.9k,
  `profiling/logical/epoch.rs` 42.2k, `structure_ops/ordering_sets.rs` 35.6k).
  Tests 747 — 98 >=15k, 15 >=25k, 2 >45k
  (`frame_root_trace/derived_inventory.rs` 176.4k, generated data — record an
  exception or split by family; `profiling/tests/evaluator.rs` 49.8k).
  Directory fan-out over the ~20 soft ceiling: `rum-stdlib/src/tests` 93,
  `rum-runtime/src/runtime/tests` 81, `profiling/tests` 40. Policy:
  `docs/code-organization-guidelines.md`; order: test side, the 3 >35k, then
  assess-on-touch the 20-35k; splits move bodies verbatim.
  `session_requests.rs` crossed 35k during B2 (35.7k); split at the
  ticket/checkpoint boundary.
