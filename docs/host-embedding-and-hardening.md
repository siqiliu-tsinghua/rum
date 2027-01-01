# Host Embedding And Hardening

Status: refreshed 2026-08-23 against the post-`v0.1.0` codebase.

This document is a compact map of the current embedding and hardening
boundaries. The normative API is the `rum-host` crate rustdoc; the tutorial and
examples live in [the embedding guide](./guide/embedding.md), and the threat
model lives in [SECURITY.md](../SECURITY.md).

## Embedding Boundary

Rust applications embed `rum` through `rum-host`. The `HostSession` API
supports the following operations.

- Evaluate source, scripts, files and typed calls.
- Collect structured values, messages, prints, traces, termination reasons
  and failures.
- Suspend and resume input, cancel requests and set elapsed-time deadlines.
- Reset a session, save binary v1 snapshots and restore them atomically.
- Use the parser, lowering, completion, inspection and completeness requests
  that adapters use.
- Install downstream builtin families through stored `BuiltinInstaller`
  callbacks.

`rum-cli`, `rum-repl`, and `rum-jupyter` all consume this same facade. Protocol,
terminal, and transport types stay outside `rum-runtime`.

## Configuration Profiles

`HostConfig` exposes three named profiles:

- `scripting()` (also `default()`) is the trusted local profile. It has an
  unrestricted capability policy plus standard file-I/O and host-entropy
  providers. Never use it for untrusted source.
- `sandboxed()` permits only `Capability::Pure` and removes the file-I/O and
  entropy providers. Runtime-constructed calls are checked at dispatch, so
  constructing a denied head through `Symbol` or `ToExpression` does not bypass
  the policy.
- `hermetic()` is the deterministic build-step profile. It currently has the
  same implementation as `sandboxed()` but is a separate named contract.

Fine-grained allowlists use `CapabilityPolicy`. The current capability classes
are `Pure`, `FileRead`, `FileWrite`, `Clock`, `Random`, `Diagnostic`, `Process`,
and `Interactive`; `Process` is reserved for downstream integrations. Role,
identity, and per-plugin policy selection belong to the embedding application.

The in-tree filesystem surface is provider-mediated. Current file operations
are package loading and lookup (`Get`, `Needs`, `FindFile`, `FileNames`) plus
textual persistence (`Save`, `DumpSave`). There is no general network or process
API in the kernel.

## Threat-Model Boundary

This document is the embedding contract, not a complete threat model; the
security policy is [SECURITY.md](../SECURITY.md). Three boundaries matter:

- **Request vs session state.** A request carries its source and its accepted
  cancellation/deadline handle. Definitions, attributes, options, messages,
  loaded-package state, the print sink, and `$Context`/`$ContextPath` are
  session state; cancellation, timeout and failure end the request, not the
  session, and side effects installed before termination remain (see
  [Lifecycle And Isolation](#lifecycle-and-isolation)). Isolation needs a fresh
  session or `reset()`.
- **The bundled Jupyter kernel is a host.** The `rum-jupyter` launcher builds
  `HostSession::new()`: the unrestricted scripting profile, with no per-cell
  timeout and no per-request memory ceiling. A notebook user who can execute
  cells can do what the kernel process can do. Deploy it only where that
  authority is intended; the notebook UI is not a sandbox.
- **Modeled ceiling vs process RSS.** As [Resource And Failure
  Boundaries](#resource-and-failure-boundaries) states, `eval_memory_limit` is
  a structural proxy, not process RSS, and does not cover Rust allocator
  overhead or the process-level symbol table. A hard process bound needs an
  external RSS watchdog; the remaining gap (including the symbol table's
  process-level growth) is deferred to v0.4.

## Resource And Failure Boundaries

`HostResourceLimits` configures evaluator recursion, native-stack use,
`ReplaceRepeated` iterations, fixed-point passes, generated elements, exact
integer work, iterative builtin work, and an optional per-request modeled-memory
ceiling (`eval_memory_limit`). The memory ceiling is a deterministic structural
proxy, not process RSS; a host that requires a hard process-wide RSS limit must
still enforce that outside the kernel.

The default native-stack evaluator budget is 1 MiB, derived from
`MIN_SUPPORTED_NATIVE_STACK_BYTES` (2 MiB) minus 512 KiB of four-poll headroom
and 512 KiB of non-evaluator reserve. It assumes ordinary shallow evaluator
entry on a caller-declared thread stack of at least 2 MiB. Safe Rust provides no
portable stack-bound discovery, so the kernel cannot verify this precondition.
Embedders provisioning a larger worker stack should pass the same byte count to
`native_stack_limit_for_declared_stack` and install the returned budget; hosts
on smaller stacks or beneath substantial caller frames must lower the budget.

`HostSession::eval_with_timeout` installs a per-request elapsed-time deadline.
The evaluator checks cancellation and deadlines cooperatively at amortized poll
points using Rust's monotonic `Instant`. A `HostCancelHandle` is cloneable and
may be triggered from another thread. Normal cancellation, timeout, and
resource-limit outcomes leave the session usable.

Every public guest-code entrypoint catches Rust panics at the host boundary. A
caught panic becomes `HostFailureCode::Panic` and poisons the session. Later
guest requests return `Poisoned` until `reset()` or successful binary restore. Use
`HostFailureCode::requires_reset()` instead of matching error text. This boundary
does not catch process-aborting failures such as a native stack overflow.
Meeting the declared-stack precondition is what lets the byte guard return an
in-band stack-limit outcome before that boundary is reached.

## Lifecycle And Isolation

`HostSession::reset()` rebuilds the runtime from the stored `HostConfig`.
It preserves configured limits, contexts, providers and capability policy.
It reinstalls the selected core and downstream builtin families and captures
the resulting registrations and fallbacks for binary restore.

Reset clears user definitions, attributes, options, messages, loaded-package
state, queued input, poison and the print sink. It restarts the generated
name counter and PRNG and invalidates all earlier cancellation handles.

`$Context` and `$ContextPath` are session state, not request-local. A request
that changes them — including one terminated by timeout, cancellation,
failure, or input abandonment — leaves them as the evaluation left them, and
the next request sees that state. `reset()` restores the configured
`current_context` and `context_path`. A host that needs request isolation must
reset or restore before the next request.

`snapshot_to_bytes()` encodes a binary v1 image of visible definitions,
including any partial state visible while a file is blocked. The image
preserves symbol identities, reservations, the generated name counter and
attached attributes, options, syntax information and message templates.
Standalone metadata, PRNG position, queued input, handlers and pending work
are omitted. Supported sealed units keep current public and package-scope
state. Their private defaults are derived structurally from the registration
form. Dynamic or ambiguous units and orphaned links fail explicitly.

`restore_from_bytes()` rejects source, including empty input. It stages a
fresh session with the target's configured limits, providers, policy,
optional core and registrations captured at build or reset. It runs no
installer callbacks or guest code and never requests input. Other effects
of an installer, such as evaluating guest definitions, are skipped. Treat
stored rules as untrusted code on later use under the target's policy.

A complete import swaps sessions and retires old handles and suspended work
without guest cleanup. It clears poison, queued input and the print sink.
Ordinary snapshot failures return `HostFailureCode::Other` with a reason
and empty output channels. The target retains all state, including deadlines,
handles, pending requests, poison and the sink. Process-wide interned names
and fresh identity reservations can outlive a failed stage. A caught panic
during restore poisons the session.

See [Snapshot And Restore](guide/embedding.md#snapshot-and-restore) for the
wire header, image limits and migration. Rebuild from trusted originals.
Keep the previous binary and a matching backup for rollback.

`HostSession` is `Send` and intentionally not a concurrently shared mutable
object. Move one session to one worker thread and use one session per worker for
parallel evaluation. `HostCancelHandle` is the cross-thread control object.

## Structured I/O

`HostEvalOutcome` distinguishes `Success`, `InputRequired`, and `Failure`.
Successful values carry canonical text plus `HostTyped` data for exact
integers/rationals, booleans, symbols, strings, lists, ordered associations, and
immediate rules. Typed trees are depth-capped; delayed rules and unsupported
shapes remain `Other`. `HostSession::call` constructs typed arguments directly
and does not parse their text.

The kernel does not write guest output to process stdout/stderr. Prints are
buffered in structured outcomes unless the host installs an exclusive print
sink. `Input` and `InputString` suspend a single-source evaluation and resume
through `resume_with_input`. Script/file evaluation supports pre-queued input;
if a multi-form script suspends with an empty queue, that script-shaped request
is not currently resumable.

For [ordered delivery](guide/embedding.md#ordered-prints-and-messages), use
`eval_ordered` and `resume_ordered_with_input`. Use the same mode to retire
a cancelled request. Changing modes while suspended or starting an ordered
request with an exclusive print sink returns `Other` before admission.
Consume the committed print/message suffix and the independent trace delta at
each pause. An earlier provisional message can delay a print across a prompt.
The raw arrays and grouped `outputs` keep their ordinary publication rules.

A malformed `Input` answer is a `Syntax` failure on both the pre-queued and
resumed paths (`SessionRequestError::Syntax` and `HostFailureCode::Syntax`).
Its structured diagnostic and rendered text describe the original answer,
including its spans, lines, and columns. The failed request releases pending
input so a fresh request can succeed.

## Nested Evaluation In Native Callbacks

Native builtin callbacks receive a runtime `Session`. A same-session nested raw
`eval_text`, `eval_script`, or `eval_file` call finishes synchronously when input
is already queued. If that entry would actually suspend for host input, it
returns `EvalError::NestedEvaluationInputBoundary`. Request and host adapters
preserve the distinction as `SessionRequestError::NestedEvaluationInputBoundary`
and `HostFailureCode::NestedEvaluationInputBoundary`, with the message
"nested top-level evaluation cannot suspend for host input".

The refused entry retires its captured continuation through ordered abandonment,
including cleanup exactly once from the inner scope outward. It leaves no new
pending owner to resume. A pre-existing pending request owner is preserved and
can still resume; fresh requests work after the owner completes. Overlapping
request admission continues to reject a new evaluation while input is pending.

A native callback can map a successful nested value, for example wrapping it in
a list. That transformation still runs when queued input lets the call finish.
On actual suspension the callback receives the typed failure and must handle or
propagate it: its Rust frame and return processing are never replayed.

The ordinary source/Expr request drivers, including accepted requests, keep
their input/resume protocol. Lower-level `lower_text`/`evaluate` calls retain
their existing contract. Script/file request batches remain non-resumable after
empty-queue input. Queued input is supported. The separate runtime source
API `Session::restore_snapshot_request` reports `Other` with "snapshot restore
unexpectedly requested input", retires its own suspension, runs cleanup and
preserves state already installed. `eval_snapshot_restore_request` keeps the
batch input behavior. Binary host restore never uses either API. Ordinary guest
`TestReport` capture and `Get` loading still resume; their own failure handling
also applies when guest code calls a native builtin that receives the new error.

## Pending Report And Request Ticket Lifecycle

Every pending report is stored, retired, and resumed beside the suspension it
names. A request-driven evaluation that suspends for input publishes exactly
one pending report, and each retirement — the request resume, a raw public
inspection resume, the queued-input discard through the public input path, or
a checkpoint rollback — publishes the reported prefix exactly once while it
retires that same suspension. A raw consumption that retires a published
report now also ends that report's request ticket at the consume authority:
the takeover does not leave a report-less ticket half-installed. The
abandonment authority ends the request whose stored report it retires, and it
does so after the registered cleanup drain and never before it; through the
drain the ticket stays installed, so a registered cleanup that cancels its own
request is still observed.

An accepted request's ticket is the generation-qualified cancellation lane of
`accept_cancellable_request`. It ends at its own driver tail — completion,
at-entry cancellation, or cancelled pause — or at a retirement authority
acting on a report that names it, and never on a borrowed close. Tickets
minted by `request_cancel_handle` before any request is admitted are deferred
reservations; a reservation is promoted only onto a request-owned owner, by
the report-gated cancellation hand-off or by an admitting request entry after
its overlap rejection, never by a plain evaluation.

The pending report carries the identity of the accepted-request ticket it
belongs to, minted by the entry that installs that ticket. A report published
by a plain entry — a plain driver entry, or a nested publisher running under a
foreign active ticket — is ticketless. Every finish authority takes the stored
identity and finishes only a matching active ticket, so a ticketless
retirement leaves an active foreign ticket installed. In that borrowed
composition this is observable: a nested plain publication under a foreign
active ticket can no longer retire that ticket. A cancellation of the foreign
ticket leaves the nested report pair installed, and the nested entry returns
its existing overlap refusal instead of a borrowed `TerminatedEvaluation`
cancellation; a raw takeover or an abandonment of the nested report retires it
and leaves the outer ticket installed through the cleanup drain, ending at its
own after-drain finish. Registered cleanup still runs exactly once, in the
documented order, on every one of those exits.

## Deliberate Limits And Deferred Work

- Source-created trees are protected by parser, evaluator, matcher, and native-
  stack limits. A host can still construct a pathologically deep `Expr` directly
  through the Rust API and overflow the stack during recursive drop. Three safe
  iterative-drop designs regressed the normal hot path by 20-50% and were
  rejected; hosts must depth-limit directly constructed trees.
- An `Expr` returned by `Session::eval_request` or `Session::eval_expr_request`
  and held only by the host does not keep generated `Module` locals alive.
  The same applies to host-side copies, rendered text, and typed data derived
  from that result.
  By default, the session sweeps after admitting 200,000 generated locals
  as candidates. `ReleaseHold` on the result of `Module[{x = 711}, Hold[x]]`
  yields `711` without a sweep. If a later request sweeps the local first,
  `ReleaseHold` yields the bare generated symbol, for example `x$199999`.
  Finish using the value before another evaluation can trigger a sweep, or
  keep it reachable through an ordinary guest definition.
- The modeled-memory ceiling is not an allocator or RSS meter. Treat a process
  boundary, OS quota, or external watchdog as the hard limit when hostile work
  must not threaten other tenants.
- Binary v1 caps images at 16 MiB and modeled staging at 128 MiB. Its
  two-second monotonic deadline is cooperative. Import honors tighter target
  memory, stack, integer and positive recursion limits. Zero recursion stops
  evaluation and still allows import. Plan for the live session and the
  staging session to coexist until the swap.
- Broader filesystem, process, compression, and language-binding integrations
  belong in downstream crates built through `rum-host`; they do not expand the
  kernel's ambient-authority surface.
