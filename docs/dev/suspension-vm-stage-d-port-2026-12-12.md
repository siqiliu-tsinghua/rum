# Stage D precondition: port the VM's missing surface (option A)

The user ruled on 2026-12-12 that the Stage D cutover runs only after the
VM's missing language surface is ported: the step-0 census showed 1,348
failing tests in the D1 end state, 156 documented builtins absent from
every VM table, and a test-observation model the VM withdraws. This note
is the confirmed plan for that port; the staged plan's stage D and
the committed cutover design remain
[unchanged](./suspension-vm-stage-d-design-2026-12-12.md) once the port
is green. The planning appendix (packages, cohorts, trials) is scratch
under `.temp/vm-d/port/`.

## Measured basis

- R3 (D1 end state, scratch default flip, feature on): 3,152 passed /
  1,348 failed / 67 ignored across 71 targets; walker baseline 4,468/0/67.
- R4 (156 documented symbols admitted through the VM's native leaf route):
  986 failures; 366 tests closed, 4 rejection pins now return values, 982
  kept.
- R5 (540 catalog names): 992 failures; 425 closed, 69 new, 923 kept. R5
  inserts before the original NATIVE entries, moving 227 already-slotted
  names behind their families; it is a ceiling experiment, not the
  implementation. R4 (2/156 overlap) is the clean adjudication witness.
- Of the 540 trial names, 515 join the catalog ledger: 348
  `NoLocalGuestEffect` leaves and 167 `GuestEntries`. The 1,417 test names
  due are grouped into P1..P10 (`packages.tsv`, `tmp/cohorts/`).

## Admission contract

One VM-only index, feature-gated, keyed by qualified interned identity at
trusted installation, with one primary owner per head and explicit
form-specific routes. Classes:

- **A, native leaves (284):** installed canonical handlers that never
  return a child guest expression, including through options, malformed
  forms and provider boundaries. Each new leaf must pass the real
  preparation contract (hold/splice/normalization/upvalue precedence,
  capability, memory, listable staging, fixed point) before exposure.
- **B, compiler/preparation (66):** handlerless patterns, metadata, held
  and data heads, reserved selectors; no dummy handlers.
- **C, guest work (167):** existing Instruction/Scope/Prepared/Reconstruct/
  Feedback/Library phases; a route that can suspend must park a real
  continuation, never fall back to the walker.
- **D, fixtures (23):** test registrations exercise real APIs; no
  production entry for a fixture string.

The dispatch check's conflation of replacement and attribute inequality
is replaced by an explicit state distinction (canonical, absent,
structural, dynamic registration, replaced) validated against the actual
spec, attributes and binding generation after every callback. Negative
cache decisions stay protected (`vm/mod.rs`, `vm/dispatch.rs`,
`vm/bytecode/reads.rs`).

## Observe without changing the subject

The runtime fixture sessions register test handlers after construction;
`registering_builtin` marks table symbols `Replaced`, and dispatch then
refuses them. The port does not execute replacements as primitives and
does not globally reset bindings. Instead, each fixture session binds only
reviewed trusted delegates to their canonical VM routes, after fixture
registration and before actual overrides, and receives typed per-session
events keyed by symbol and binding identity/generation: real body
compilation/entry, actual callback invocation, negative-native traps,
input arming/cancel. Emission happens at the semantic issue/return site
of each route, including specialized opcodes; roots and charges are
observed on the same machine across step/input/abandon; stale generations
and nested sessions are isolated. Production paths carry no event,
allocation, lock or counter. Real host override semantics (registration,
ordering, reset, replacement) are handled in P2, not by test-only binds.

## Packages and gates

| Stage | Work (falsifiable exit) | Names due | Files/steps |
|---|---|---|---:|
| P1 | Fixture observers and route exclusivity; a wrong router turns a trap/counter red | 69 | 22/5 |
| P2 | Installed vs absent vs canonical; live arg plan/arity/permissions; no-core Plus symbolic; installer order/sandbox/reset | 5 | 26/5 |
| P3 | Structural prepare/build, holds, selectors, absent/metadata distinctions | 36 | 18/4 |
| P4 | Leaf admission by catalog owner, with invalid-arity/capability/hash negatives | 441 | 32/6 |
| P5 | Computed heads, attribute/primitive calls, capture before side effects, fixed point | 81 | 40/7 |
| P6 | Assignment targets, definitions/upvalues, matcher and option scopes | 279 | 48/8 |
| P7 | Real guest edges: input, scan, lazy/default/delayed reads, matcher, iteration, retirement | 118 | 42/7 |
| P8 | Resources, boundaries, retirement, adapters, stack and interrupt parity | 218 | 38/7 |
| P9 | Profiler, depth-correct trace, inventories, calibrated observers | 163 | 36/6 |
| P10 | Localize the unlocalized names; fresh zero-by-name rehearsal on the untouched shipping selector | 7 (plus all) | 16/4 |

Every stage gate runs the plain and feature-on workspace by test name
against the rank-4 baseline and the last accepted gate, a rehearsal with
the reviewed selector patch, the unsafe compile check, identity bytes,
the native ZeroMQ count and a warning/OOM scan. A changed error is not a
success: each closed family keeps a real-pause, cancel, root, charge or
absence check on unlike engines, with a negative control that must fire.
The default CLI stays byte-identical to `dab750bb...` (`.text` 8,575,392,
`.rodata` 379,748) until the flip.

The four rejection pins from R4 are transferred, not deleted:
`unsupported_patterns_heads_and_operands_are_rejected`,
`nonlocal_exits_release_the_body_and_restore_iteration_state`,
`unsupported_scope_body_is_reported_after_restoring_the_caller` and
`replacement_feedback_handler_and_unsupported_selected_callback_fail_on_vm`
each pair a documented positive value with an independent negative (a
test-only injected fault or invalid identity), calibrated to fire. The
pinned `Factorial[3]==6` test is kept.

## Budget, stops and risks

Port P1..P10: 318 file-touches / 59 review steps; 3x stop at 954/177.
Through the D1 flip 493/64 (3x 1,479/192); through D2 deletion 1,033/72
(3x 3,099/216). D1 (175/5) and D2 (540/8) keep their committed design and
gate card; D3 (13/3) is separate. A failed gate, an unbudgeted newly
reachable guest suffix, contract or identity drift, a need for `unsafe`
or a default-path cost, or a non-narrowing fix stops the line for a
ruling.

Risks: a handler that suspends only under a real pause must not pass
through a synchronous leaf; listable threading and the attribute-equality
check need live-spec validation; the observer machinery must stay
test-only and out of hot paths; profiler and frame inventories must be
regenerated from actual routes, not synthesized; seven unlocalized names
may hide an unowned layer.

## Product decision

Replacing a canonical VM instruction must never run the replacement as
that instruction; a fresh, valid downstream override runs by its own
contract; stale or incompatible compiled work stays fail-closed with no
pre-denial effect or partial store. The four rejection pins move to
positive + independent negative pairs under that contract. The user
approved this contract together with the staging and budget on
2026-12-12.
