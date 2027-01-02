# Resource Limits And Sandbox

The runtime is designed to be embedded by a caller that chooses limits and
capabilities.

Limits bound work.

Capabilities bound access to builtin families.

The host hardening document gives the implementation background:
[host embedding and hardening](../host-embedding-and-hardening.md).

## Caller-Set Limits

`HostResourceLimits` exposes these caller-set budgets:

- `recursion_limit`
- `native_stack_limit` (default: 1,048,576 bytes)
- `replace_repeated_limit`
- `evaluation_pass_limit`
- `eval_memory_limit` (optional modeled-memory ceiling per request)
- `generated_element_limit`
- `integer_work_limit`
- `iteration_work_limit`

The parser also has a source nesting depth guard.

The orderless sequence matcher has a match-depth guard.

The default CLI session uses the runtime defaults.

## Generated Elements

Generated-element limits apply to builtins that would construct too many
elements.

```text
$ cargo run -q -p rum-cli -- --eval 'Range[1000000000000]' 2>&1
! General::reslim: evaluation exceeded generated element limit (100000)
TerminatedEvaluation["GeneratedElementLimit"]
```

The value identifies the reason.

The message includes the configured limit.

## Iteration Work

Iteration-work limits apply to loops and traversal-style work.

```text
$ cargo run -q -p rum-cli -- --eval 'Do[x = 1, 100000000]' 2>&1
! General::reslim: evaluation exceeded iteration work limit (100000)
TerminatedEvaluation["IterationWorkLimit"]
```

The session remains usable after a recoverable terminated evaluation.

## Integer Work

Integer-work limits apply to selected arithmetic and number-theory loops.

For example, large prime-index work can trip the budget:

```text
$ cargo run -q -p rum-cli -- --eval 'Prime[1000000000]' 2>&1
! General::reslim: evaluation exceeded integer work limit (100000)
TerminatedEvaluation["IntegerWorkLimit"]
```

The exact builtin coverage is in the standard library and reference limit
notes.

## Recursion And Pass Limits

`recursion_limit` guards recursive evaluator re-entry.

`native_stack_limit` guards the host thread's native stack while evaluator
recursion is active. Its default is the named calibration equation:

```text
DEFAULT_NATIVE_STACK_LIMIT
  = MIN_SUPPORTED_NATIVE_STACK_BYTES
  - NATIVE_STACK_POLL_HEADROOM_BYTES
  - NATIVE_STACK_NON_EVALUATOR_RESERVE_BYTES
  = 2 MiB - (4 * 128 KiB) - 512 KiB
  = 1 MiB
```

The four-level poll headroom follows `NATIVE_STACK_DEPTH_POLL_STRIDE`; the
non-evaluator reserve covers caller/host frames below the evaluator's base plus
error and drop paths above it. The default is calibrated for ordinary shallow
entry on a thread of at least `MIN_SUPPORTED_NATIVE_STACK_BYTES` (2 MiB). A
host with a smaller thread stack, or substantial native frames below the entry,
must lower the budget.

`native_stack_limit_for_declared_stack(stack_bytes)` derives a matching budget
for a caller-provisioned stack and returns `None` below the 2 MiB supported
minimum. This is a declared-stack contract, not stack discovery: safe Rust has
no portable way to verify the current thread's actual bounds.

The default `recursion_limit` of 1024 is a logical ceiling, not a guarantee
that every evaluation shape can reach that depth. The native byte guard can
bind first.

`evaluation_pass_limit` guards top-level fixed-point evaluation.

An evaluation cycle in the fixed-point loop is reported separately, but the
recoverable top-level value reason is currently `IterationLimit`.

Use these limits for recursive definitions, generated rewrite systems, and
hosted workloads that should not monopolize a session.

```text
$ cargo run -q -p rum-cli -- --eval 'f[n_] := f[n + 1]; f[0]' 2>&1
! General::reslim: evaluation exceeded native stack limit (1048576 bytes)
TerminatedEvaluation["StackLimit"]
```

## ReplaceRepeated Limit

`replace_repeated_limit` bounds `ReplaceRepeated` and the `//.` sugar.

If repeated replacement does not stabilize within the limit, the runtime
reports an iteration-limit condition.

This is separate from traversal work limits.

```text
$ cargo run -q -p rum-cli -- --eval '1 //. x_ :> x + 1' 2>&1
! General::iterlim: ReplaceRepeated exceeded iteration limit (256)
TerminatedEvaluation["IterationLimit"]
```

## Parse Depth

The parser has four independent guards.

`MAX_DELIMITER_NESTING_DEPTH = 128` bounds delimiter nesting —
`[...]`, `[[...]]`, `(...)`, `{...}`, and `<|...|>`.

`MAX_OPERATOR_CHAIN_DEPTH = 128` bounds operator-chain recursion —
right-associative chains such as `^` spines and prefix-operator runs. This
cap is sized by the native stack budget, not by the evaluator's recursion
limit: the parser spends about 4.6 KiB of stack per chain link, and a
2 MiB thread — Rust's default for a spawned thread — aborts at roughly
452 links. 128 fails gracefully well before the stack runs out.

`MAX_LEFT_ASSOCIATIVE_CHAIN_LINKS = 4096` bounds the binary links in one
precedence-climbing lhs spine, including implicit multiplication. Exactly
4,096 links are accepted; link 4,097 reports its explicit operator token, or
the first token of the rejected operand for juxtaposition. Nested and rhs
spines start fresh. The same bound applies during lowering to syntax trees
built directly by a host, including the total operators collected from
comparison subtrees. Hitting it reports —

```text
left-associative chain exceeded limit 4096 at bytes 8193..8194
```

`MAX_STATEMENT_CHAIN_DEPTH = 256` bounds how many `;`-separated statements
a single form may hold. The parser collects `;` chains iteratively, so
statements consume neither depth budget; a chain's length is bounded by
this cap instead, counted along the whole spine so that consecutive empty
statements cannot slip past it. Hitting it reports its own error —

```text
statement chain exceeded limit 256 at bytes 0..4321; split the statements across separate lines
```

— and the advice is literal: script sources are split into forms line by
line, so writing the statements on separate lines parses and runs the same
program.

All four source guards fail closed at parse time: overflow is a syntax failure
with a source span, not a normal evaluated expression. A host-built syntax tree
that bypasses parsing receives the same syntax failure during lowering.

## Match Depth

The current orderless sequence matcher has `MAX_MATCH_DEPTH = 512`.

When the match-depth guard trips through a recoverable top-level evaluation,
the terminated reason is `PatternMatchRecursionLimit` and the message tag is
`General::matchreclim`.

The patterns chapter and generated reference define the supported pattern
interactions; the former `Flat` plus `Orderless` plus `Optional` debt is closed.

## Interrupt And Cancel

`rum-host` exposes `HostSession::cancel_handle()`.

The host obtains a handle before starting evaluation and can call `cancel()`
from another thread.

The evaluator checks the cancel flag at cooperative poll points.

A cancelled evaluation returns `TerminatedEvaluation["Cancelled"]` on the
recoverable value path.

The handle is invalidated by `reset()`.

## Elapsed-Time Timeout

`HostSession::eval_with_timeout(source, duration)` installs a per-evaluation
deadline measured with Rust's monotonic `Instant`, not the civil wall clock.

When the deadline is exceeded, the recoverable value path returns
`TerminatedEvaluation["TimeConstraint"]`.

The same mechanism is also used by timeout-aware host adapters.

## Capability Classes

Every builtin is classified by capability in the generated reference.

The current capability classes are:

- `Pure`
- `FileRead`
- `FileWrite`
- `Clock`
- `Random`
- `Diagnostic`
- `Process`
- `Interactive`

Most language and rewrite work is `Pure`.

Filesystem readers such as `Get`, `Needs`, `FindFile`, and `FileNames` are
`FileRead`.

Filesystem writers such as `Save` and `DumpSave` are `FileWrite`.

Wall-clock and time-observing builtins such as `AbsoluteTime`, `Timing`,
`AbsoluteTiming`, `RepeatedTiming`, `TimeConstrained`, `Pause`,
`EvaluationData`, and `TestReport` are `Clock`. `AbsoluteTime` reads the civil
wall clock; elapsed-time operations use Rust's monotonic `Instant`. The shared
capability class controls access to time effects, not the choice of clock used
to measure an interval.

`AbsoluteTime[]` is the current-time reader and requires `Clock`. `DateList` and
`DateString` are pure UTC calendar conversions (`DateList[ts]`,
`DateString[ts]`, or `DateString[{y, mo, d, h, mi, s}]`) and remain available
under a `{Pure}` policy.

Entropy-effect builtins are `Random`: `RandomBytes` and `RandomPassword` draw
directly from the host entropy provider, and `ReseedRandom[]` reseeds the
deterministic session PRNG from that provider. `SeedRandom` takes an exact
integer seed and is deterministic/`Pure`.

General file utilities are deliberately outside the kernel; the filesystem
surface is the module system and session persistence only.

Instrumentation and resource-disclosure builtins such as `RumProfileSnapshot`,
`RumProfileReset`, `MemoryInUse`, and `MaxMemoryUsed` are `Diagnostic`.

`Process` is reserved for future downstream process-control integrations and
has no core builtins today.

`Interactive` covers builtins such as `Input` and `InputString` that may ask the
host for input or suspend a request pending a host response.

## Sandboxed Host Configuration

`HostConfig::sandboxed()` installs a `{Pure}` policy.

Sandboxed sessions are deterministic: results depend only on session state and
source. The deterministic PRNG is session state, starts from the fixed default
seed, and remains available to `Pure` random builtins. Grant `{Pure, Clock}`
when scripts need time, or `{Pure, Random}` when scripts need host entropy.

That denies every non-allowed builtin at dispatch.

Dispatch enforcement matters: runtime-constructed calls such as
`Symbol["Get"][...]` or parsed strings through `ToExpression[...]` are still
checked when the builtin dispatch is reached.

A denied call emits a `General::sandbox` message and returns `$Failed`.

Sandboxed host configuration also omits the file I/O and entropy providers, so
provider absence is a construction-level layer after capability dispatch.

Fine-grained policies can allow, for example, `{Pure, FileRead}` for read-only
file access, `{Pure, Clock}` for time, `{Pure, Random}` for entropy, or
`{Pure, Diagnostic}` for instrumentation without file access.

Role or identity mapping is the caller's job. `rum` supplies the capability
partition, policy object, and dispatch enforcement.

## Memory Ceilings And Hard RSS Limits

`HostResourceLimits::eval_memory_limit` installs a modeled-memory ceiling for
each request. If a breach reaches the request boundary, the evaluator returns
`TerminatedEvaluation["MemoryLimit"]`, classifies the termination as
`MemoryLimit`, emits `General::memlim`, and leaves the session usable.

`MemoryConstrained` uses the lower of its local limit and any enclosing limit.
The frame consumes a breach that reaches it, even when the request ceiling
is lower. It restores the enclosing limit and evaluates the fallback or
returns `$Aborted`. Handling the breach itself emits no
`General::memlim` and sets no termination reason. The
[host evaluation tests](../../crates/rum-host/src/tests/eval_contract.rs)
cover both cases.

While a memory limit is active, every existing per-expression resource
checkpoint checks the session-plus-expression model against that limit.
Projected-byte prechecks also check every time they are called. A single
construction larger than the limit is rejected before allocation only where
such a precheck exists; otherwise its excess is detected at the next existing
checkpoint that observes it. This does not bound transient allocations between
checkpoints or memory omitted from the model.

The model counts deterministic session/expression structures. It is not an
allocator meter or process RSS measurement, so a native host that requires a
hard process-wide memory bound must enforce one outside the kernel. One pattern
is to monitor process RSS with platform code and trigger a previously obtained
`cancel_handle()` when the process exceeds its budget.

This keeps `rum-core`, `rum-runtime`, and `rum-host` free of platform-specific
RSS polling while allowing embedders to combine an in-kernel deterministic
ceiling with an OS-level hard boundary.

### Occurrence memory model

The proxy counts **occurrences**, not unique allocations. Each retained
expression root, head, argument, rule, cache entry, and traced frame root is
charged where it occurs. Two edges to the same shared subtree each charge the
whole subtree. Interned symbol text is likewise charged at each modeled symbol
occurrence. No `Arc` identity set or sharing discount is part of the model.
The two accepted-request wrappers remain explicit exceptions: their interrupt
state allocation is charged through `request_interrupt_control` alone.

`ByteCount[expr]` measures an expression with the following formula. Write
`S(T)` for Rust's `size_of::<T>()`, `E(x)` for the expression charge, and
`I(n)` for the length of an integer's signed little-endian bytes (at least one).
Sizes depend on the target layout; this is a structural proxy, not a portable
serialization size.

| Expression | Charge |
| --- | --- |
| Small integer | `S(Expr)` |
| Big integer | `S(Expr) + S(BigInt) + I(n)` |
| Rational | `S(Expr) + S(Rational) + I(numerator) + I(denominator)` |
| String | `S(Expr) + String.capacity()` |
| Symbol | `S(Expr) + context.len() + name.len()` |
| Call | `S(Expr) + E(head) + sum(E(argument)) + (args.capacity() - args.len()) * S(Expr)` |

`ByteArray` uses the call formula, including the **base64 String's capacity**
and its `Expr` slot, not decoded byte length. Malformed text and non-string
payloads use the same structural formula. Shared expression allocation headers
and allocator metadata are omitted.

The session total begins with `S(Session)`, including its inline bookkeeping,
then adds each classified field's contribution. An independent test oracle
reports those contributions without sampling the peak, clearing caches, or
building indexes. The runtime test build classifies **97 fields**. It
accounts for 54 and exempts 43, including two test-only counters for gensym
sweeps and elided rewrites. Production builds omit those counters, leaving
95 fields and 41 exemptions. An unclassified field fails test compilation.
The table describes the field contributions.

| Fields or payload | Contribution beyond `S(Session)` |
| --- | --- |
| `builtins` | Live entry count times `S((Symbol, BuiltinSpec))`; static catalog text omitted |
| Attribute, builtin-dispatch, stable-symbol and message-count caches; installed ownvalue and GC symbol sets | Container capacity times entry size, plus context/name text for every live key |
| Symbol call-effect cache | Capacity times key/value size, plus each live key's symbol text |
| Call-stability cache | Capacity times key/value size, plus each retained head and argument occurrence and argument spare slots |
| Association cache | Entry-vector capacity times entry size, plus each live index's hash capacity times `S((u64, usize))` and collision-vector capacity times `S(usize)`; stale entries remain charged until the owner prunes them |
| `current_context`, string vectors/deque | String capacities; vectors/deque also charge capacity times `S(String)` |
| Path vectors | Path **lengths**, plus vector capacity times `S(PathBuf)` |
| Context, evaluation-stack, dynamic-ownvalue, module, option, monitor and trace frames; message and selector vectors; sealed units | Each live element's inline size and specified payload, plus outer vector spare slots |
| `attributes` | Each live key's formatted symbol length |
| `definitions`, `options`, `syntax_information` | Each key's formatted symbol length plus definition, options, or expression charge |
| `declared_stubs`, `removed_symbols` | Each live symbol's `S(Symbol)` and context/name text; unused hash capacity omitted |
| `symbol_generations` | Each `S(((String, String), u64))` and the two String capacities |
| `once_values` | Each key's String capacity and value expression |
| Installed downvalues | Hash capacity times entry size, key text, each rule pair's expression occurrences and nested rule-vector spare slots |
| Message definitions | Formatted symbol length, tag **length**, immediate and delayed expression occurrences |
| Exception-type registry | Each `S((String, Option<String>))`, name capacity and optional parent capacity |
| Trace depths | Vector capacity times `S(usize)` |
| Reap scopes | Outer vector capacity times `S(ReapScope)`, pattern and handler expressions, bucket tags and values |
| Input request | When present, `S(RuntimeInputRequest) + prompt.capacity() + 1` |
| Pending evaluation request | While parked, `S(PendingRequest)` plus the cumulative report's messages, print strings, trace entries and spare slots. Ordered requests also charge the boxed report, committed tag capacity and both deferred queue capacities. Tags reference existing payloads. |
| Pending/resuming suspension and abandonment worklist | Each owner, saved live stack entries, saved `Get` message and error lists, frame queue capacity, frame allocations, traced expression/symbol occurrences and abandonment vector spare slots |
| File/entropy providers and request interrupt control | Two word-sized Arc counters plus the concrete object's immediate `size_of_val` |
| Print sink | Concrete boxed object's immediate `size_of_val` |
| Ordered CLI writer | Separate boxed writer, blocked queue slot capacity and each waiting line's string capacity. Slots and strings together have an additional 8 MiB ceiling. |
| Resource limits | An additional `S(ResourceLimits)` |

A definition charges `S(SymbolDefinition)`, immediate/delayed ownvalues and
ownvalue guards, and each rule's inline size, left/right expressions and guards.
Options charge `S(SymbolOptions)`, entry-vector capacity times
`S(SymbolOptionEntry)`, each option name's formatted length and its value
expression. An option scope additionally charges its own inline size and target
name. Context frames charge their two String capacities and saved context-path
vector. Module activations charge their gensym vector's capacity and live symbol
text. Dynamic frames charge symbol text and optional value. Monitor frames
charge display/callback expressions and optional display String capacity.
Messages/selectors charge their String capacities. Trace events charge their
expression occurrences and any symbol String capacity. Sealed units charge
package String capacity, held wrapper, two symbol vectors and each private
index entry's `S((String, Symbol))`, String capacity and symbol text.

Definition dispatch metadata charges its inline size when present. A built
index adds its inline size, hash capacity times `S((u64, usize))`, and collision,
non-ground and wrapped-ground vector capacities times `S(usize)`. Each optional
tagged upvalue/subvalue index adds its own inline size, hash capacity and
collision-vector capacity. Merely measuring a lazy index does not build it.

A suspension charges `S(SuspendedEvaluation)`, each saved live stack entry's
`S(EvaluationStackEntry) + E(expr)`, frame-queue capacity times the frame Arc
slot size, and, for every queued frame, two word-sized Arc counters and its
concrete inline size. `FrameRootTrace` then contributes `E(expr)` for each
expression root and `S(Symbol) + context.len() + name.len()` for each bare
symbol root, including expressions inside pending throws/exceptions. Repeated
roots are charged again. The traversal protocol is shared with rooting; the
oracle's arithmetic is independent of the production memory walker.

Each loader snapshot charges the UTF-8 length of each message-definition
tag once from capture through commit or rollback, including waits and
cleanup. A cursor and its rollback marker share that tag charge. Key symbols
use the bare-symbol rule above, including while a native caller holds the
snapshot. Traced values keep their existing expression charges. The live
map and any keys detached by `Block` keep their own charges.

A suspended `Get` form saves its own last message list and handled-error log.
Each copy charges the same vector slots, output stamps and String capacities
as the corresponding live list. On wake the saved lists become live. The
enclosing lists they displace still count while the guest runs, including
spare slots left after truncating errors. Their charge ends when the lists
are discarded or moves back to the session when they are restored. The
cumulative output report is a separate owner.

Several conservative terms intentionally charge inline storage again: resource
limits, pending request wrappers, frame expressions, definition expressions,
and option structures. These are part of the existing ceiling, not deductions
to make when interpreting it as physical memory.

Deliberate omissions include allocator overhead, hash control bytes and B-tree
node overhead, process-global interner storage, unobserved temporaries, opaque
host objects' nested heaps, bigint limb spare capacity, definition matcher
payloads and rule-vector spare capacity, dispatch shallow-signature heaps,
Reap bucket/group storage and tag-position indexes beyond the expression roots,
and saved suspension-stack spare capacity. Root tracing alone omits nested
container capacity, strings and other non-root heap payloads outside a frame's
inline size. Explicit VM capacity visits and the saved `Get` lists above
contribute separate charges. The session uses length for paths and installed
message-definition tags. While `Block` holds a detached definition, the VM
charges its tag capacity both during execution and while parked.
Storage omitted from the proxy can still consume physical memory.

**Arithmetic specification:** every charge, product and intermediate sum must
saturate conservatively on overflow. Exact `usize::MAX` is distinct from an
invalid (information-losing) total. An invalid total projects to `usize::MAX`
and must reject every ceiling, including `usize::MAX`. Releases must either
retain non-lossy information or leave the total explicitly invalid and too high;
subtracting from a saturated number is insufficient. An over-release or a
non-representable release also invalidates the result. Only a fresh independent
walk can re-establish an exact total. Synthetic tests exercise this rule without
large allocations. The current production walker still contains unchecked
intermediate sums/additions (which can panic or wrap). Its saturated `usize`
also loses the invalid-state distinction, so `projected > limit` can admit an
overflow when the ceiling is `usize::MAX`. These are recorded gaps against the
specification, not changes to runtime enforcement in this step.

Accounting metadata is charged too: inline bookkeeping grows `S(Session)` or
its containing owner, and added heap storage and spare capacity receive a
contribution. The accounting route includes the per-owner ledger and its total.
Existing omissions do not authorize an exemption for new accounting metadata.

Armed checkpoints read a maintained total for all modeled Session owners, with
no session traversal, stride or adaptive sampling. Maintenance runs only while
a memory limit is active. Each arming seeds every owner once from its actual
retained state, including roots retained before entry. Repeated local
`MemoryConstrained` entries therefore repeat that cold walk. Mutation hooks
reconcile changed owners; replacements and map updates can still walk the
affected owner. Evaluation-stack pushes, Sow appends, buffered diagnostic
appends and Monitor display replacement charge their incoming occurrences and
modeled capacity changes without revisiting an existing append prefix. Shared
expressions remain charged per occurrence, and retained capacity remains
charged after removals. Resume, abandonment and rollback reconcile actual
ownership transfers; a queued resume frame remains charged during its callback.
Checked ledger arithmetic stays invalid after overflow or over-release until a
fresh cold seed. The production payload-weigher arithmetic gaps above remain.

`MemoryInUse[]` always samples the complete authoritative walker.
`MaxMemoryUsed[]` returns the high-water mark sampled by observations and armed
checkpoints, not a continuously observed allocator peak. Session accounting
alone leaves gaps during result construction.

Explicit retention scopes add a separate **R** term to armed admission:
expression checkpoints use `S + W + R`, and projected-byte checks use
`S + projected bytes + R`. R counts leased local expression occurrences and
their vector spare capacity. Shared children count once per occurrence.
`MemoryInUse[]`, `MaxMemoryUsed[]` and `ByteCount` exclude R. Session accountant
controls and registry/bridge capacity are ordinary S storage. A frozen receipt's
separate control allocation stays in its R complement.

During input or VM pause resumption and cancellation cleanup, the cumulative
report's buffers move from S to R. Plain delivery weighs them at the first
armed check, even if a nested `MemoryConstrained` sets the first limit.
Ordered delivery leases them together with its order buffers. Any original
session logs still count separately in S. The active bridge charges its
prefix capacity and each live report box in S, keeping spare capacity charged
after release. An empty report with no backing storage needs no bridge.
Reparking returns the buffers to S. This covers retention during guest work,
leaving output construction and host copies outside this guarantee.

The lease protocol currently supports one branded expression accumulator per
scope. A callback bridge exposes the complete live prefix before guest code,
including an unarmed prefix when a later nested constraint arms. Callback
outcomes own the context and its leased prefix until adoption or scope exit.
A raw callback error cannot be extracted and retained across another step.
Only scope completion publishes the outgoing expression. Normal return,
errors and unwinding release local receipts. A real input suspension moves the
accumulator into a kernel-owned traced frame: its expressions become existing
S roots, and its spare capacity stays in R. Resumption charges any working copy while the
frozen occurrence remains owned; abandonment releases on actual destruction.
These mechanisms were first proved on a test-only builtin and now carry the
option region: the snapshot of default options, the merge loop over delayed
(`:>`) options, its suspension frames, and the handoff to the consuming
builtin. The two bodies of that region —
`Session::merged_option_exprs_for_symbol` and
`Session::evaluate_runtime_option_expr` — are the first production bodies
certified by the local retention lint. The certificate covers those two
bodies for the declared instances. Callers and consuming builtins have
separate obligations. Unarmed, the region costs nothing measurable over the
pre-conversion build.

For a custom `SameTest` on the two-list Boolean predicates, the VM checks
room for both side vectors, the copied expressions, the cursor and the
comparison matrix before building the cursor. Matrix storage in S includes
the outer vector's row slots and the capacity of each Boolean row. An empty
left side needs no rows. An empty right side still needs the row slots.
The VM also counts the shared argument header and unused argument slots
while starting a library call and in the option cursors that hold them.

A saved native handler borrows both lists and the selected rule. Its matrix
counts in S even if a pair callback first installs the limit. A pair wait
transfers the rows to the traced receiver. Resumption moves them back to
the driver. `DuplicateFreeQ` compares pairs without a matrix. A native
merge that needs a temporary array for several groups of `SameTest` rules
counts those occurrences and their backing in R during the merge. A delayed
option reply retains one receipt until adoption by the merged prefix.
These checks cover the retained state. Matching scratch and general
construction of option snapshots and suspension queues remain separate.

When a native registration calls the saved `FoldList` handler, the kernel
counts the cursor held across guest callbacks in R. An uncharged entry
contributes its traced bytes directly. Arming a limit moves that charge
into a retention lease. Before adopting an answer the kernel allows for
the answer, its clone and any history growth together. It records the
actual clone size and removes the history charge when publishing the result.

At an input wait the kernel verifies the cursor's bytes, checks room for
the frame shell and releases the entry before parking the frame. S then
counts the payload, including its `Arc` allocation, and the frame shell.
On resumption the payload leaves the frame before the kernel admits it
back into R. A later wait repeats the transfer to a successor frame. A
return, error or panic releases any remaining entry.

These checks cover the saved `FoldList` cursor and both frame shells.
Initial cursor construction, temporary callback operands, the rest of the
parking transaction and growth of the resuming queue have no advance
guarantee here. Accounting for displaced callers remains separate. The
other eleven prepared handlers and ordinary VM calls keep their existing
behavior.

During native option re-entry, collection predicates and set operations
borrow the selected `SameTest` value. If a comparison pauses for input, the
suspended frame shares the original rule slots and charges both the key and
value in S. The VM uses its own traced comparison cursor.

Two string fields use bounded local construction. `AlignColumns` can copy
each separator once, and `UrlParse` can copy the final validated default
scheme once. The variable bytes in these fields are bounded by the
corresponding live option bytes already charged in S or R. Neither field
has a separate retention receipt. The projected-byte check for `UrlParse`
also includes the scheme copy, even for a URL with an explicit scheme.
This bound covers the option fields alone. Output construction, including
repeated separators in the rendered text, has its own costs.

The kernel's option loop invokes only reentry types in the **certified domain**:
a declaration in `rum-stdlib` drives both the installer and the lint's checked
set, and the loop checks membership and the domain's generation on entry and
on resume. A plain registration outside that domain produces
`General::optreentry` and `$Failed`. The domain installer is itself public, so
a host can install its own declaration and so assert its own trust; that host's
reentry types are outside this repository's certificates. External direct
calls to `OptionReentry::resume` are outside the guarantee as well.

The installed `CompoundExpression` accounting handler and its plain native
handler release each successful nonfinal result before evaluating the next
item, including when input resumes. This ends the sequence's own reference.
Values held elsewhere, such as in a definition, keep their existing charges.

### What the ceiling does not see

A builtin can build a result in a Rust-local buffer before the result reaches
a checkpoint. **Construction admission** asks whether the ceiling checks that
growth as it happens. For example, `Extract[{a, b}, {{1}, {-1}, {3}}]`
uses a negative index. It can build a prefix and discard it when the last
position fails. Checking the final expression misses that prefix.

With a memory limit active, a guest call such as
`Extract[{a, b}, {{2}, {1}, {2}}]` checks the position plan, result slots,
live copies and publication. The source must be an ordinary list and the
second argument must be a list of single positive integer paths, or `{}`.
An out-of-range index in this form is detected before building a prefix.
A tight limit can trigger the memory fallback earlier. Other forms,
diagnostics and retries remain outside these checks.

This coverage applies in a fresh CLI or `HostSession` with core builtins
enabled, including after reset. It also applies to the stock kernel and to
the first `rum_stdlib::install_core` on a fresh `Session::with_config` or
untouched `Session::new` or `Session::default`. A host that disables core
builtins can install them manually on a fresh session. Registering other
builtins afterward preserves coverage.

For a first standard installation to qualify, install before registering
other builtins, reserving a request ticket or submitting a request that
the runtime accepts. Even a request that later fails to parse counts.
Running requests keeps existing coverage. Installing over a used session,
repeating the installation or rewriting `Extract` removes coverage, even
with the same handler. Successful binary restore also leaves these checks
off. A failed host restore leaves the live session unchanged.

The runtime records each admitted request with one store. Fresh standard
installation also has a [one-time setup cost](../dev/incremental-declarations.md#measured-cost-of-standard-installation).

**Retention across guest calls** asks what stays live while guest code runs
again. The two option bodies above have local retention certificates. Those
certificates do not cover all construction inside the calling builtins.

The catalog has **166 `Incremental` declarations** with or without the `hash`
feature. Each declares an obligation to charge retained growth as construction
proceeds. **None is certified end to end.** An `Incremental` declaration alone
gives no assurance that every construction step checks the ceiling.

The [construction review](../dev/incremental-declarations.md) covers canonical
installed guest routes and supported in-tree native reentry, including
continuations and fallbacks in both feature configurations. It tests actual
grants and replacements. Custom host handlers and direct calls through raw
function pointers are separate.

A proven live-source bound (**P**) can close an obligation only as an
explicitly **weaker** result. The extra storage must stay within a proven
factor of source storage that remains live and charged throughout. Those
extra bytes can still exceed the ceiling. This bound does not establish
strict admission. Unproved bounds remain pending.

### What a `Preflight` declaration means

`Preflight` indicates that a conservative result-size projection can run
before construction. The growth validator is a diagnostic. It runs in runtime
unit tests, with the `test-builtin-memory-growth` feature, or when
`RUM_TEST_BUILTIN_MEMORY_GROWTH` is nonempty and differs from `0` at first
use. Otherwise it is off.

For successful results that reach the validator, `NonAmplifying` allows the
sum of the argument `ByteCount` estimates plus 1,024 bytes. For `Preflight`,
the validator applies that same check only when the projection counter has
not changed. It exempts `FromCsv`, `FromIni`, `FromJson`, `FromToml`,
`FromXml`, `FromYaml`, `RumTokens` and `TokenizeWith`. A changed counter
suffices even though it records neither the projected amount nor whether
the check preceded allocation. The validator does not compare the result
with a projection. It performs no growth check for `Incremental` or
`Delegated`.

## Poison Recovery

Public `HostSession` entrypoints catch panics from guest execution.

A caught panic returns `HostFailureCode::Panic` and poisons the session.

Further calls fail with `HostFailureCode::Poisoned` until the host calls
`reset()`.

Stack-overflow aborts are not caught by this boundary. The parser and matcher
depth guards prevent the covered source-evaluation paths that would otherwise
reach the known deep-source crash class.
