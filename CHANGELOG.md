# Changelog

All notable changes to this project are documented in this file. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Pre-1.0,
minor versions may include breaking changes; the project aims to follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) once it reaches 1.0.

## [Unreleased]

### Added

- Runtime and Rust host requests can return a cumulative ordered view of
  public prints and messages. Existing outcome records, per-channel arrays
  and grouped host `outputs` stay available.
- Prefix a non-interactive CLI command with `--ordered-output` to order writes
  across stdout and stderr. Unblocked prints still stream immediately.
  Deferred prints survive file rollback and have an 8 MiB queue limit.
  The default CLI keeps its existing immediate print sink.

### Changed

- The REPL and Jupyter now emit surviving prints and messages in their original
  order. An unresolved earlier message can delay a print until after an input
  prompt. Trace output and the final result or error follow the stream events.
- `ReleaseHold` now has only the `Protected` attribute. It prepares its argument
  normally, removes the outermost hold wrapper on each branch, including in
  compound heads and held arguments, then evaluates the whole result. It emits
  `ReleaseHold::argx` once unless exactly one argument remains after preparation.
- The [embedding contract](docs/host-embedding-and-hardening.md#deliberate-limits-and-deferred-work)
  and [scoping guide](docs/guide/scoping-and-contexts.md#module) now state that
  a value returned to the host and held only outside the session is not a root
  for the generated-symbol collector: host-side copies, rendered text, and
  typed data do not keep generated `Module` locals alive across later
  evaluations unless the value is kept reachable through an ordinary guest
  definition.

### Fixed

- With a memory limit active, the restricted two-argument `Extract` form on a
  plain list of singleton positive integer paths or `{}` now checks the
  position plan, reserved result slots, live child copies and publication in
  fresh standard installations: CLI and `HostSession` builds and resets with
  core builtins enabled, stock kernel sessions, and the first `install_core`
  on a fresh `Session::with_config` or untouched `Session::new`/
  `Session::default`. Prior admitted or ticketed requests, unrelated
  registrations before install, repeated installs, `Extract` rewrites and
  binary restore keep the legacy route; failed host restore preserves live
  behavior. Other forms, diagnostics and retries also keep the legacy route.
  See [what the ceiling does not see](docs/guide/resource-limits-and-sandbox.md#what-the-ceiling-does-not-see).
- Native fallback loops for a host-registered builtin alias now keep
  `Module`-generated locals held only in their accumulators across a gensym
  sweep. Each nested evaluation in the loop lends its state through the
  session's lent-root slot and restores it before reuse, covering the
  sequencing, array/tensor, grouping/mapping/aggregation, sorting, collection,
  logic, lookup, schema, lazy and string-case native loops. Guest cursor
  routes are unchanged; after the loop result is released, a later sweep
  reclaims the generated locals.
- A failed `First` or `Part` call no longer runs again just because a wrapper
  returns it or its messages are suppressed or captured. Separate calls and
  later reads of stored values still evaluate afresh. Defining a previously
  unassigned index can make the selection succeed.
- [Immediate `Part` assignment](docs/guide/evaluation.md#immediate-part-assignment)
  (`a[[…]] = rhs`) now updates `Association` values, including on paths that
  also pass through lists. Association positions count values in insertion
  order from `1` at the front or `-1` at the end. List positions must be
  positive. Strings and `Key[expr]` select keys. Only a missing final key
  can be appended. `Set` reports invalid selectors (`Set::argform`), missing
  intermediate keys (`Set::kval`), out-of-range positions (`Part::partw`),
  paths past atoms (`Part::partd`) or protected owners (`Set::wrsym`) and
  still returns the evaluated right-hand side.
- [Assignment-style `Part` updates](docs/guide/evaluation.md#assignment-style-part-mutations)
  such as `a[[1]] += 9`, `a[[-1]]++` and `AppendTo[a[[1]], x]` now update
  association values without losing keys or changing rule order. This also
  works for groups, mixed list and association paths, and resumed input.
  A missing key gives `Set::kval` and leaves the association unchanged.
- [`ReplacePart` on associations](docs/guide/patterns-and-rules.md#replacepart-on-associations)
  now replaces values by position, span or position pattern without losing
  keys or disturbing untouched rules. Keyed and positional selectors for the
  same value now compete at the same position.
- [`ReplaceAt` on associations](docs/guide/patterns-and-rules.md#replaceat-on-associations)
  now rewrites values at signed positions, spans, `All` and nested paths
  while preserving keys, insertion order and each entry's rule head.
- [`SubsetMap` on associations](docs/guide/patterns-and-rules.md#subsetmap-on-associations)
  now maps selected values for positional and `All` paths while preserving
  keys, insertion order and each entry's rule head. Keyed and held physical
  paths keep their existing behavior.
- [`MapAt` on associations](docs/guide/patterns-and-rules.md#mapat-on-associations)
  now applies its operator to selected values for positional, negative, span,
  group and `All` paths while preserving keys, insertion order and each
  entry's rule head. Delayed bodies stay inert on positional association
  visits; keyed paths keep their attribute behavior, and mixed batches with a
  successful positional step use flattened order.
- `CompoundExpression` now releases each successful non-final result before
  evaluating the next item, including after input resume, in both the armed
  accounting companion and the plain native handler.
- Plain interactive input resume and cancellation cleanup now keep the
  cumulative output report's messages, prints and trace charged during the
  wake instead of leaving them outside the modeled ceiling; ordered delivery
  keeps its lease. Active-report trace roots also stay visible to the gensym
  collector during the wake.
- `Module`-generated definitions held only by a saved native `FoldList`
  history, a native `WithCleanup` primary outcome, an active option or
  accounting bridge prefix, or a `Block` restore queued during cancellation
  retirement now survive forced gensym sweeps until their owner releases
  them.
- `Block` now keeps detached message tag strings charged in modeled session
  memory while its body runs, so a long tag cannot be admitted under a ceiling
  that would refuse an equally long message value.
- Loader rollback snapshots now charge each message-definition tag's UTF-8
  length once from capture through commit or rollback, including waits and
  cleanup ([modeled session memory](docs/guide/resource-limits-and-sandbox.md#occurrence-memory-model)).
  Key symbols follow the bare-symbol rule while a native caller holds the
  snapshot; traced values, the live map and `Block`-detached keys keep their
  own charges. A displaced guest form restored after a local memory limit
  ends cold-seeds the armed projection, so a file opened or closed between
  waits is admitted against the current charge.
- `SameTest` two-list predicates and their saved native drivers now price the
  comparison matrix, copied side expressions, outgoing pair calls and option
  argument backing before allocation, and keep native rows charged across
  input waits ([modeled session memory](docs/guide/resource-limits-and-sandbox.md#occurrence-memory-model)).
  A saved handler no longer clones both lists eagerly or traces a per-reply
  history chain, so 32,768 `True` replies trace on a 2 MiB stack. Delayed
  option replies transfer without double counting; the modeled Session layout
  grows by 16 bytes. Armed SameTest timing (+4.9–5.9% median; saved 8×8
  +17.4–18.9%) and small per-label core shifts are accepted disclosed costs of
  this enforcement; ordinary SameTest is 2.2–3.4% faster.
- `Get` now keeps a saved guest form's last-message list and handled-error
  log charged in [modeled session memory](docs/guide/resource-limits-and-sandbox.md#occurrence-memory-model)
  while parked, and keeps the enclosing lists displaced during input wake
  charged while the resumed guest runs. This includes spare vector slots and
  output stamps; the active report stays in retained admission during wake.
- Saved native `FoldList` drives now account for the live cursor in
  [modeled session memory](docs/guide/resource-limits-and-sandbox.md#occurrence-memory-model):
  an armed limit holds the state through one retention lease, each adopted
  answer is checked at its clone/answer/history-growth peak, and an input wait
  moves the owner to the parked frame and back without double charging.
  Ordinary compiled `FoldList` calls keep the unchanged VM route.
- The resource-limits guide now describes the growth validator's actual
  checks and current Session field counts, and notes that none of the 166
  `Incremental` declarations is yet certified for construction admission.

## [0.4.1] — 2026-12-20

### Highlights

v0.4.1 completes the post-VM performance line (PVM1–PVM32). It closes the
last targeted regression against the pinned tree walker: the VM ran
`matcher-single-tiny` faster in all 12 timing pairs.

The three rounds of the final 120-label panel measured median time changes
of -26.42%, -24.59% and -27.20% against the walker. The median of the
per-label medians was -26.20%. Only two labels had higher median times
across rounds: `table-iterator-pair-list` (+3.56%, attributed to code
layout despite 4.74% fewer instructions) and `module-retained-gensym-gc-batch`
(+0.12%, allocator and garbage collection noise).

### Performance

- `MatchQ` can answer scalar `Blank` tests and compare plain exact calls
  directly. PVM32 joins adjacent cursor turns for unobserved exact matches
  while retaining cancellation polls. On `matcher-single-tiny`, Callgrind
  instruction counts (Ir) fell from 165,683,720 in PVM31 to 155,857,935 in
  PVM32 (-5.930%; matched repeats -5.894% and -5.566%).
- Unary downvalues have fast paths for literal matches, typed blanks and
  numeric comparison guards. Ownvalue reads can skip a stable `True` guard.
  Subvalue lookup checks candidates by reference before cloning and reuses
  compiled bindings for small structural matches.
- The VM can host canonical `Hold` calls as literals, build single-atom
  `Hold` results directly and recognize stable `Pattern` and `Blank` forms.
  `Module` reuses compiled body templates for held and directly evaluated
  locals while giving each invocation fresh symbols. Simple template calls
  can finish without rebuilding the source expression.
- Atom-only `Block` calls can bypass scope setup, and flat `Block` bodies
  reuse compiled templates. When the body of `Do` is a symbol with an
  immediate atom value, the VM can read it directly on each iteration.
  Clean dynamic iterator bindings update in place.
- On wide inputs, `Cases`, `Count`, `Position`, `MemberQ` and `FreeQ` can
  check atoms against typed `Blank` patterns inline. Iterative `DeleteCases`
  handles leaves inline and can return a flat call unchanged if no atom
  matches.
- Small canonical associations can run as literals. Association caches use
  specialized hashing for expression keys. Default `Sort` and `ReverseSort`
  now sort elements directly in structural order.
- Literal numeric `Plus` and `Total` calls avoid temporary bytecode. Faster
  canonical comparisons and reuse of stable `Times` and `Derivative`
  expressions reduce the work of differentiating nested `Sin` calls.
- `ReplaceAll` can apply a short rule list named by a symbol directly to an
  atom. At level `{1}`, `Replace` can skip traversal when an exact symbol
  rule cannot match any element of a flat list of small integers.
- `StringReplace` copies unmatched runs in bulk for a single literal and
  checks case-sensitive literals directly. It validates rules before reading
  options without splitting guarded right-hand sides twice.
- Positional `Part` assignment can update directly even with active upvalues.
  Level-zero `Apply` can replace just the outer head of a non-association
  call when `Heads -> False`.

### Changed

- The [post-VM performance history](docs/dev/post-vm-performance-line.md)
  and [route B VM history](docs/dev/suspension-vm-route-b-line.md) moved
  out of `TODO.md`. The refreshed Rust file-size census and
  [split plans](docs/dev/code-hygiene-split-plans.md) document the remaining
  cleanup work (audit F6).

### Fixed

- Following the 2026-12-19 independent audit, the Callgrind tooling now
  isolates captures and checks the ledger for overwritten, missing or
  mismatched data. Key benchmark targets were remeasured (F1).
- Performance reports now distinguish comparisons against the walker from
  direct comparisons between successive VM builds and include shifts on
  neighboring benchmarks (F2). The archived results incorporate corrections
  to timing and instruction counts (F3–F4).
- A regression test now checks that exact `MatchQ` preserves polling on
  nested subjects and declines the fast path for unequal arities (F5).

## [0.4.0] — 2026-12-16

### Highlights

v0.4.0 replaces the recursive tree-walking evaluator with the explicit-stack bytecode VM. The change is internal architecture rather than a new surface syntax, but it reaches every evaluation path:

- The default session now compiles lowered expressions into a flat bytecode program and runs them on managed value and frame stacks. Definitions, rules, patterns, held/structural forms, iteration, lazy sequences, package loading, input retirement, resources, tracing and logical profiling all run on the VM.
- The evaluator now supports in-process suspension, on-demand pause/step and cancellation/timeout/abandonment on the same explicit-state machine. Host, CLI and Jupyter resume and cleanup paths use the same checked boundaries.
- The recursive evaluator, its named suspension-frame layer and the old feature-selection plumbing are removed; the VM is the only engine.
- Semantics are guarded by the full 532-test suspension oracle (VM direct-vs-paused checks, typed profiles and resources in both hash configurations), the workspace suite and the 120-label performance panel; the VM is faster than the pinned walker on the panel median with no label above 2x.

### Changed

- `Session::new()` and `Default` select the suspension VM. The legacy walker constructor and the `suspension-vm` feature wiring are removed; `Session::new_suspension_vm()` remains as a doc-hidden equivalent alias for downstream code that named the selector during the transition.
- Suspension, pause/step, timeout, cancellation, abandonment, resource accounting and trace/report handling run on the VM's explicit frames, with checked polls at instruction turns, builtin work and parked boundaries.
- Logical profiling and depth-correct traces record VM evaluation ranges, definitions, arguments and assignments; `RumProfileSnapshot`/`Reset` remain the host-facing controls.
- The stage-A prototype under `spikes/vm-stage-a` is retired; every behavior case is mapped to production VM regression tests, and the staged plan's census link points at the last runnable revision.

### Performance

- The v0.4.0 VM crossed the cutover performance bar: three fresh 120-label panel rounds against the pinned walker measured medians -1.75% / -3.42% / -0.59% with zero labels above 2x, and three VM-vs-D1 rounds measured -2.45% / +2.76% / -2.21% (combined median -1.49%, max +3.01%).
- The Stage D optimization pass rejects non-digit-ending names before the reverse `$` scan in stability blooms and returns stable plain nested `List` own values without recompilation when the engine is unobserved, while skipping the redundant `stable_data` probe for `Set` completions. Callgrind instruction counts (D2 image vs final image) fell 42.3% on `table-count-null`, 41.3% on `table-iterator-null`, 35.3% on `with-deep-body-small` and 21.2% on `rule-rhs-deep-small`; three fresh 120-label panel rounds against the D2 image measured medians -1.15% / -0.43% / -0.09% with zero labels above 2x.

### Fixed

- Ported behavior keeps evaluation results, error/message text, option/attribute handling, definition/upvalue ordering and abandonment cleanup aligned with the prior engine; the oracle and workspace suites are green.

## [0.3.0] — 2026-12-01

### Highlights

v0.3.0 is the security-hardening release since v0.2.0; it has no new
language-family features. The user-visible highlights:

- Deep values no longer abort the process: the stability walk, the pattern
  matcher, four recursive descents and ten traversals stay on the 2 MiB native
  stack, and rebuilt results evaluate through the guarded path.
- The per-request memory ceiling measures the whole session, and every builtin
  declares a growth contract; the JSON/YAML/TOML/XML encoders refuse values
  nested past the decoder's depth limit.
- Cancellation is one mechanism: a suspended request, a queued input, and an
  overlapping request all terminate and clean up without leaking kernel state.
- The Jupyter adapter bounds its hand-written JSON parser at 256 levels and
  refuses to start on an unrecognized signature scheme; HMAC comparison is
  constant-time.
- The host contract documents `$Context`/`$ContextPath` as session state, the
  code-execution consequence of `restore_from_bytes`, and a threat-model
  boundary (request vs session, the bundled Jupyter host, modeled ceiling vs
  process RSS).

### Security

- The Jupyter connection-file parser now enforces a 256-level JSON nesting
  limit instead of recursing without a bound.
- The Jupyter kernel now refuses to start when the connection file declares an
  unrecognized signature scheme; an empty key remains the protocol's
  no-signature case and warns at startup. HMAC signature checks compare in
  constant time.

### Changed

- The host documentation now states that `$Context`/`$ContextPath` are session
  state: a terminated request leaves them where the evaluation left them, and
  `reset()` restores the configured context. A timeout-termination regression
  test pins the behavior.
- `restore_from_bytes` now documents the consequence that restoring untrusted
  bytes executes them under the session's capability policy.
- The embedding contract now has a threat-model boundary section covering
  request vs session state, the bundled Jupyter kernel's authority, and the
  modeled-memory-ceiling vs process-RSS gap.

### Fixed

- A deep rebuilt expression no longer ends the process. The
  evaluation-stability walk descends a freshly rebuilt tree without crossing
  `Session::evaluate`, so the native-stack guard had no poll point during that
  descent and a value past the walk's reach aborted the host. The walk now
  polls the same byte budget on a stride, at the one place that can grow the
  stack — a call-cache miss, immediately before it recurses — and on exhaustion
  returns a conservative "not stable", which is always safe because stability
  only decides whether evaluation may be skipped. The value is then evaluated
  through the evaluator's own guarded path and stops in band. At physical
  height 20,001 on a 2 MiB stack the result is
  `TerminatedEvaluation["StackLimit"]` where the process previously aborted,
  and the walk still succeeds to about 5,340 levels — 30% above the ruled
  4,097. Cache contents, counters and profiling output are unchanged.
- The TOML and YAML codec depth-acceptance tests now declare the stack they
  need, as their XML sibling already did. Both were passing by consuming more
  native stack than the declared budget permits, which only became visible once
  the stability walk began enforcing it. The accepted depth is unchanged.

- Off-by-default profiling state no longer occupies the evaluation-stability
  walk's recursive frame. The walk computed a source/head profiling key and a
  start instant at the top of each level and held both across the recursive
  call. The key constructor returns immediately when profiling is disabled, so
  no work was done on the default path — but the locals still occupied about 64
  bytes of frame per level, and on a recursive walk stack bytes per level are
  what the depth contract is made of. The key is now derived inside the cold
  profiling-enabled path from the head it already has, and the start instant
  moved to a thread-local stack, taking the walk from 256 to 192 bytes per
  level. A rebuilt result of physical height 9,500 now completes on a 2 MiB
  stack where 8,008 was previously the ceiling. Profiling output, cache
  contents and counters are unchanged.

- A traversal that rebuilds a deep result no longer ends the process. The
  rebuilt tree carries fresh identities at every level, so every
  evaluation-stability cache key misses and the stability walk descends the
  whole tree natively — and because that walk never crosses `Session::evaluate`,
  the native-stack guard has no poll point during the descent. `ReplaceAll` on a
  rule that matches, `Apply` at a descending level spec, and `Replace` at all
  levels all aborted at roughly 1,300 levels on a 2 MiB stack, while the same
  operations with a rule that never matches survived, because nothing was
  rebuilt. The walk's frame was the union of every branch it can take —
  thirteen data-constructor arms, cache insertion, head-effect computation and
  the profiling tokens — even though a deep descent executes almost none of
  them. Outlining those branches took it from 811 to 256 bytes per level, so a
  rebuilt result of physical height 4,097 now completes with room to spare.
  Semantics, cache contents and counters are unchanged.
- Three release depth certificates could not fail for the reason they existed.
  The `Map` and `Apply` certificates used a level spec that selects only the
  outermost level, so they wrapped the value once and handed it to an
  already-iterative `Depth`; the `ReplaceAll` certificate replaced a symbol
  absent from the value, so no rebuild ever ran. All three now assert the exact
  rebuilt expression, and each is paired with a shallow companion that pins its
  selector's semantics on a three-level value.

- The native stack guard no longer fails open on the stack an embedder
  actually gets. Its default budget was 6 MiB against the 2 MiB a spawned
  thread gets by default, so on that stack the guard could never fire and a
  deep evaluation ended the process instead of returning a value — while
  `SECURITY.md` promised the opposite. The budget is now derived by a checked
  equation from the smallest stack the default profile supports, minus poll
  headroom and non-evaluator reserve, and `native_stack_limit_for_declared_stack`
  lets a host that provisions a larger thread derive a matching budget from the
  same number it passed to `stack_size`. A strict residual construction on a
  2 MiB stack now returns `TerminatedEvaluation["StackLimit"]` where it
  previously aborted. The default profile is correspondingly shallower —
  measured at about 4.7 KiB of stack per level for a release strict call, 7.5
  KiB for release user recursion and 20.6 KiB for debug — so `recursion_limit`
  is documented as a ceiling rather than a reachable depth.

- Deeply nested input no longer ends the process in four recursive descents.
  `FromXml` had no depth bound where `FromJson`, `FromYaml` and `FromToml` were
  bounded at 256 in the same repair that skipped it; `RegularExpression` group
  nesting, the postfix-blank chain in the parser, and the four codec encoders
  had none either. All now refuse in band, naming the limit and the byte offset
  where the existing codecs already did.
- Pattern matching no longer grows the native stack in proportion to the height
  of the value being matched. Normalizing a match candidate was recursive, so a
  single match against a deeply nested value ended the process at about height
  4,600 on the 2 MiB stack a spawned thread gets by default — and that, not the
  traversals themselves, was the ceiling `Cases`, `Count`, `Position`,
  `MemberQ`, `FreeQ` and `ReplaceAll` shared at about 4,500. A single
  `MatchQ` against a non-trivial pattern now clears height 43,000 and those
  traversals clear 20,000. Results, argument order, `Flat` and `Orderless`
  normalization, and which values are rebuilt rather than shared are all
  unchanged.

- Ten traversals now handle values far deeper than before on the 2 MiB stack a
  spawned thread gets by default: `ToString` from about 1,550 to 43,000,
  `Level` from 4,000 past 20,000, `Map` and `Apply` from 3,600 to 20,000, and
  `ReplaceAll`, `Cases`, `MemberQ`, `Count`, `Position` and `FreeQ` from
  1,100-1,450 to 4,500. Results, traversal order, level semantics and where the
  short-circuiting predicates stop are unchanged.
- The per-request memory ceiling now measures the whole session. The proxy
  walked 34 of `Session`'s 93 fields, missing every cache, the installed
  system down-values, sealed package units and declared exception types; a
  `ByteArray` was charged its decoded payload while it holds base64 text.

### Changed

- Every builtin declares how it can grow, as a required argument to every
  `BuiltinSpec` constructor, so a new builtin cannot be added without choosing.
  Declaring `NonAmplifying` or `Preflight` falsely now fails a test: eleven
  declarations were wrong when the first check was added and eighteen more when
  the second was, and the ten repaired since project their result bytes before
  allocating.
- `ToJson`, `ToYaml`, `ToToml` and `ToXml` refuse to encode a value nested
  deeper than 256, matching what their own decoders already refuse to read.


- Discarding a suspended evaluation no longer leaks the kernel state its frames
  own. Abandoning a suspension dropped its saved continuation frames without
  unwinding them, so `Block` bindings, `Module` activations and gensym
  reclamation, loop iterator scopes, `OptionValue` scopes, open `Reap` and
  `Monitor` scopes, time and memory constraint nesting, trace and capture
  checkpoints, `AbortProtect` depth, `BlockRandom` state, and partial package
  installs all survived into the next request. The leaked `AbortProtect` depth
  let evaluation continue past `Abort[]`; a leaked deadline terminated an
  unrelated later evaluation. Abandonment is now a closed protocol that every
  suspension frame must classify — a supertrait with no default body, so a new
  frame does not compile until its behaviour is chosen — and `WithCleanup` is
  its one allowlisted evaluation.

- A cancellation is no longer erased by the evaluation it was meant to stop.
  The prologue cleared a session-global interrupt flag as its first act, so a
  cancel that arrived between obtaining a handle and starting the request was
  lost. Cancellation is now request-scoped and generation-qualified: a handle
  affects only the request that produced it, is inert after that request
  completes or the session is reset, and survives its own request's prologue.

- A cancellation accepted while an evaluation is suspended for host input now
  abandons that continuation before any input is converted, wrapped, or
  consumed, returns the documented structured termination, and leaves the
  session reusable.

### Changed

- A new evaluation request arriving while a single-source input continuation is
  pending is rejected with a documented failure instead of silently replacing
  it. The pending continuation is untouched and remains resumable through
  `resume_with_input`; `queue_input_response` remains pre-supply only. A
  script-shaped suspension, which has never been resumable, is escaped with
  `reset()` or by cancelling. Superseding a suspended request is no longer an
  accident of consuming queued input, and remains unimplemented as an explicit
  operation.

- Cancellation is observed through one mechanism. The legacy `AtomicBool`
  interrupt lane, its mirror synchronization, and its `Arc`-holder arming
  heuristic are gone; `rum-stdlib`'s lazy steppers observe the request phase
  word directly.

- The pending report and the request ticket now share one lifecycle. Every
  pending report is stored, retired, and resumed beside the suspension it
  names; a raw inspection resume that retires a published report ends that
  report's request ticket at the consume authority; a deferred reservation
  from `request_cancel_handle` is promoted only onto a request-owned owner,
  by the report-gated cancellation hand-off or by an admitting request entry
  after its overlap rejection; and the abandonment authority ends the request
  whose stored report it retires, after the registered cleanup drain and never
  before it — through the drain the ticket stays installed, so a cleanup that
  cancels its own request is still observed.

  A pending report now carries the identity of the accepted-request ticket it
  belongs to, minted by the entry that installs that ticket; a report published
  by a plain entry is ticketless, and every finish authority completes only a
  matching active ticket. One observable behavior changes, rooted in that
  borrowed composition: a nested plain publication running under a foreign
  active ticket can no longer retire that ticket. A cancellation of the
  foreign ticket leaves the nested report pair installed and the nested entry
  returns its existing overlap refusal instead of a borrowed cancellation; a
  raw takeover or an abandonment of the nested report retires it and leaves
  the outer ticket installed through the cleanup drain, ending at its own
  after-drain finish. Registered cleanup still runs exactly once, in the
  documented order, on every exit.

## [0.2.0] — 2026-08-31

### Fixed

- Comparison operators are not associative, and parentheses bound a chain.
  `(a == b) == c`, `a == (b == c)` and `(a < b) < c` all flattened to the n-ary
  form, so `(1 == 1) == 1` evaluated to `True` where it should reduce to
  `True == 1` and stay unevaluated. Chains are now collected while parsing, so a
  parenthesised operand is one operand of the outer chain by construction. A
  chain of one relation keeps its n-ary head (`a == b == c` is
  `Equal[a, b, c]`); a mixed chain lowers to `Inequality[e1, op1, e2, op2, …]`,
  which carries exactly `Protected` and no hold attribute — so every operand
  evaluates exactly once and nothing is skipped. Previously a mixed chain
  lowered to `And`, which repeated the middle operand and short-circuited.
  `Inequality[a, Less, b]` degenerates to `Less[a, b]`, and an undetermined
  chain is preserved.

- Preparation no longer evaluates inside pattern regions. The policy listed the
  wrappers it protected and the list was short: `Verbatim[Blank[typeAlias]]`
  stored `Verbatim[_Integer]`, evaluating the contents of a wrapper whose
  entire purpose is not to, and a call inside `PatternSequence` ran and was
  replaced by its result. `OrderlessPatternSequence`, `KeyValuePattern`,
  `Longest`, `Shortest` and `OptionsPattern` were equally exposed. Pattern
  syntax is now named once in a registry shared with the matcher, so the two
  cannot drift apart.

- Syntax errors report the location of the offending text. Spans were computed
  per form and rendered against the whole file, so a script failing in its
  fourth form reported the position of an unrelated character in its second.
  `Get` reported no line or column at all. Spans now leave the parser in file
  coordinates, so `--file`, stdin scripts, host script requests, `Get` and
  `Needs` are all correct, and the caret in the rendered excerpt points at the
  right character.

- A definition's left-hand side is prepared consistently, so the identity a
  definition is stored under matches the one a lookup constructs. Seven
  defects shared this shape and pointed in both directions. Where preparation
  was due but skipped: `AssociateTo[af[ii], …]` with `ii = 2` installed a
  second definition under `af[ii]` and left `af[2]` untouched; `TagSet`,
  `UpSet` and their delayed forms stored a raw lhs, so the rule they installed
  could not be reached from any input; `f[iD] = 8` under `iD := 1 + 1` stored
  `f[1 + 1]`, which `f[2]` could not reach; `Unset[f[i]]` could not remove what
  `Set` had just stored; and `DownValues[f] = {…}` imported raw rule
  left-hand sides. In the other direction, `f[xH] = 9` under a `HoldFirst`
  head normalized a position that had to stay raw, so the natural `f[xH]`
  lookup missed the rule it had just installed. A held ground nested `Flat`
  call was unreachable from both its source and its flattened form, because
  candidate matching normalized `Flat`/`Orderless` while the ground index did
  not.

  Arguments are now prepared by the head's hold attributes — active positions
  evaluate once, including delayed own-values; held positions keep their raw
  subtrees — and the same preparation serves storage, removal and lookup. A
  stored identity is a state snapshot: later own-value or attribute changes
  affect future preparation, never existing definitions, so removing after
  rebinding addresses a different identity and leaves the original in place,
  while `Clear` still removes everything. `m[ww] ^= 22` with `ww = 5` now
  prepares to `m[5]`, finds no symbol able to serve as a tag, and reports
  `UpSet::nosym` instead of silently installing an unreachable rule.
  Value-table assignment is transactional: an invalid entry late in the list
  leaves the previous table intact, including across a suspension.

  The repair is enforced rather than maintained. Storage and removal travel as
  tokens whose constructors are private to a single module, so storing a raw
  left-hand side from source-language evaluation does not compile; only static
  catalog installation and whole-state restoration bypass preparation, both
  explicitly.

- `lhs := rhs /; test` evaluates its guard. Right-hand-side `Condition` guards
  were stored as part of the body and never examined, so
  `b[x_] := x^2 /; x > 0` made `b[3]` return `9 /; True` and `b[-3]` return
  `9 /; False`. All eight candidate-selecting lanes now evaluate them —
  `DownValues`, `UpValues`, `SubValues`, `DefaultValues`, `Rule`/`RuleDelayed`
  through the replacement system, `ReplacePart`, string rules, and
  `OwnValues` — with only `True` accepting and a decline indistinguishable
  from the rule not matching. `Cases` no longer collects an element whose
  guard declined. Rules that differ only by their guard now coexist and are
  tried in order, where previously the later one replaced the earlier.
  Per-lane ordering contracts are documented in `docs/guide/patterns-and-rules.md`.
- Iterator variables are visible on an assignment left-hand side.
  `Do[f[i] = i, {i, 1, 3}]` installed a single `HoldPattern[f[i]] :> 3`
  without a message; it now installs `f[1]`, `f[2]` and `f[3]`. `Table`, `Sum`
  and `Product` share the repair. `SetDelayed` resolves the lhs key and leaves
  its rhs delayed on the iterator symbol.
- `ValueQ` no longer commits side effects during its trial evaluation: the
  deterministic PRNG is restored, host print output is suppressed for the
  trial's duration, and `FileWrite` and `Process` are refused. As a
  consequence `ValueQ[DumpSave[path, x]]` now answers `False`.

### Changed

- `Session::install_system_down_value` takes a `TrustedSystemDownValueLhs`
  rather than a name and an arbitrary expression. It previously accepted any
  expression and stored it without preparation, so a caller outside the crate
  could install a definition whose identity no lookup could reach. Constructing
  a valid left-hand side is now the caller's typed obligation. The
  `EvaluatedPartSelectors` wrapper likewise no longer participates in the
  continuation protocol, which had offered a third way to build one.


- Sorting with a user comparator is `n log n`. `Sort`, `SortBy` and
  `ReverseSort` built a full all-pairs table — 639 200 comparisons at n=800 —
  and now run on an iterative, stable, resumable merge engine that stays within
  `n*ceil(log2 n)`. Ties keep their input order.
- The ordering-callback schedule is documented as unspecified: a valid strict
  weak order determines the result, while comparison count, order and direction
  are not promised. Key functions still run exactly once per entry, in input
  order.
- Arithmetic, composition and variadic chains of three or more operands lower
  to one n-ary call rather than nested binary ones: `a + b - c + d` is
  `Plus[a, b, Times[-1, c], d]`, and `.`, `<>`, `|` and `~~` flatten likewise.
  Explicitly written canonical calls stay opaque, so `Plus[a,b] + c` remains
  `Plus[Plus[a, b], c]`.
- Left-associative operator chains are bounded at 4 096 links, reported with a
  dedicated diagnostic. The limit is enforced for programmatically built syntax
  trees as well as for parsed source.
- `ValueQ` answers without evaluating when the evaluator already proves the
  target unchanged, so its cost no longer scales with session history: at
  8 000 definitions, 332.6 us to 0.76 us per call.
- Reading one value out of an association no longer materializes every entry.
  Allocations per read are now independent of width (14 at both 4 000 and
  32 000 keys, against 12 083 and 96 101 before); positional reads are flat
  across width and keyed reads sublinear.
- `StringTrim` with a list of exact string literals takes the fast path its
  single-literal form already had, 31.6x at 4 000 characters and 36.1x at
  32 000.
- Sorting symbols no longer allocates two strings per comparison. The order is
  unchanged, including for nested contexts.
- The REPL runs one full completeness check per form rather than one per
  appended line, so pasting a multi-line definition is linear in its length.
- The Jupyter kernel sleeps at its launcher's idle interval while a cell runs
  instead of spinning a core.
- The generated-symbol sweep rearms at a watermark after a pass that reclaims
  nothing, so repeated `Module` calls that retain their symbols no longer each
  pay a full mark. Reclamation is still bounded: an unreachable symbol is
  collected within one further threshold of new candidates.

- Completed the P0 tranche of a safe-Rust repository-wide algorithmic
  performance sweep. Wide
  evaluation, matching, replacement, collection, association, string, and
  polynomial paths now avoid numerous repeated scans, suffix copies, and
  per-step continuation clones; small-input paths retain adaptive linear tiers.
- Ordered, non-`Flat` multi-argument matching now advances all-`Single`
  pattern/value cursors in place instead of rebuilding the remaining vectors
  at every argument, including across suspended matcher conditions.
- Incremental `AppendTo`, association mutation, and positional `Part`
  assignment now use conservative in-place/COW fast paths when ownership and
  evaluator-cache invariants permit it.
- The core-language microbench measures elapsed time with the kernel's
  monotonic Rust `Instant` clock rather than differencing the host wall clock.
- Native ZeroMQ tests skip when the environment denies loopback access instead
  of requiring an out-of-sandbox rerun.
- Loading a script is linear in its length. The splitter re-parsed the whole
  accumulated text once per line while a form stayed unterminated, so a
  10 000-line data literal took 7.75 s and the same data on one line took
  0.01 s; it now lexes once and drives the parser form by form, taking 0.01 s.
  Each form also carries the syntax tree that parse produced, so evaluation no
  longer parses it a second time.
- A further round of complexity reductions on wide inputs, each measured
  before and after: `ToToml` and `FromToml` no longer rescan or rebuild per
  entry; `StringReplace`, `StringCases` and `StringApply` no longer copy their
  remaining input and accumulated output per element; `KeyTake`, `KeyDrop` and
  `KeyDropFrom` index their key membership tests; `ReplacePart` merges exact
  positional rules into a single pass; `Together` merges addends pairwise
  instead of renormalizing after every one; `Reap` indexes its tag buckets; and
  UpValue dispatch discovers candidates only at the positions where a stored
  tag can live, which is what made installing many UpValues on one symbol
  quadratic.

### Fixed

- `While`, `For`, `Until` and `Module` bindings with initializers no longer
  consume a native stack frame per iteration or binding. A 20 000-iteration
  loop terminated the process; loops now run iteratively and an unbounded loop
  reaches an existing deadline or interrupt instead of aborting.
- Sixteen left-associative operators no longer exhaust the native stack on long
  chains. The parser's recursion guard never saw them, because such chains are
  parsed iteratively and the depth was deferred into the syntax tree.
- `FromYaml` and `FromToml` refuse over-deep documents with a message instead
  of exhausting the native stack, matching `FromJson`. All three accept 256
  nested collections and refuse the 257th.
- `KeySort` and `KeySortBy` with a custom ordering no longer overflow the stack
  — previously at 110 and 100 keys respectively — and no longer clone the whole
  sort state per comparison.
- `StringPadLeft`, `StringPadRight`, `DecimalString`, numeric `StringIndent`,
  `StringExpandTabs` and `Fibonacci` now charge their work against the existing
  resource budgets, as their siblings already did.
- Multi-iterator `Table`, `Do`, `Sum` and `Product` charge the product of their
  iterator counts, so iterators that each pass the limit can no longer multiply
  past it. Counts that come from a variable or from an enclosing iterator are
  included; constructs that discard their inner results are not charged for
  sequential repetition.
- Comparison-chain lowering no longer recurses, so long comparison chains no
  longer overflow the stack while being lowered.

- Added the previously missing `list[[i]] = value` assignment semantics.
- Bounded recursive operator parsing and made uninitialized `Module` binding
  processing iterative. The parser's single depth limit is now three separate
  caps — delimiter nesting, operator chains, and `;`-separated statements —
  because one number could not serve all three: statement count is not nesting
  depth. `;` chains are collected iteratively in both the parser and lowering,
  and a form holding too many statements reports its own error naming the limit
  and suggesting the fix (splitting the line), rather than a nesting message.
- Wide inputs no longer abort the process. `Replace`, `ReplaceAll`, `Cases`,
  `Count`, `Position`, `DeleteCases`, `ReplaceList`, `Reap`, `StringReplace`,
  `StringCases`, `StringApply`, and `UpValue`/`SubValue` dispatch each walked
  their input by recursing once per element, rule, or definition, so a flat list
  of a few thousand entries overflowed the native stack. All of them now
  iterate, with suspension and resume preserved; the boundary is the documented
  resource limit, which refuses gracefully.
- Building an association one key at a time no longer falls off a performance
  cliff. Writes stability-checked a freshly built rule on every store, so the
  cache filled with single-use entries; crossing its cap wiped the proof the
  direct write path needs, and the slow path never re-seeded it, disabling the
  fast path permanently. Twenty thousand keys took 55 seconds and thirty-two
  thousand took over eleven minutes.
- Replaced wide symbolic `Plus`/`Times` like-term linear scans with an adaptive
  group index; the former unconditional quadratic wide path is no longer
  current.

## [0.1.0] — 2026-07-21

Initial public source release. `rum` is an embeddable, sandbox-first symbolic
term-rewriting language and runtime written in Rust.

### Language and runtime
- Symbolic expression trees with exact rational arithmetic (no floating point).
- Definitions, rules, and pattern matching, including Orderless/Flat/OneIdentity
  and optional/default patterns.
- Scoping and held evaluation, sealed packages (real, kernel-enforced
  encapsulation), lazy sequences, and structured exceptions.
- A folk-scope standard library of 642 builtins; see
  [`docs/reference/builtins.md`](./docs/reference/builtins.md).

### Embedding and sandbox
- `rum-host`: a Rust embedding facade with structured outcomes, resumable input,
  a bidirectional typed value bridge, and named capability profiles
  (`sandboxed` / `hermetic` / `scripting`).
- Per-session capability policy, always-on resource limits, opt-in request
  memory ceiling and monotonic elapsed-time timeout, crash-only per-request isolation,
  interrupt/cancel, reset, and snapshot/restore. See [`SECURITY.md`](./SECURITY.md).

### Tooling
- `rum-cli` and `rum-repl` terminal front ends, and an optional `rum-jupyter`
  adapter.

[0.1.0]: the initial public snapshot; this project has no prior public release.
