# Security Policy

## Reporting a vulnerability

`rum` is an independent, personal open-source project (see [DISCLAIMER.md](./DISCLAIMER.md)).
If you find a security issue, please report it privately by email to
**liusq@tsinghua.edu.cn** rather than opening a public issue.

Please include enough to reproduce it: the input script, the configured
`HostConfig` / capability policy and resource limits, the observed behavior, and
what you expected. You will get a good-faith, best-effort response. This is a
small project with no formal embargo, bounty, or CVE process; fixes land in the
public git history.

## Scope and supported versions

`rum` is pre-1.0 and source-available; the supported version is the current
`main`. `rum` is a **language kernel and embedding library**, not a network
service or an application — its security model is about evaluating *untrusted
`rum` scripts* safely inside a trusted Rust host.

## Security model

`rum` is sandbox-first. Every session runs under a host-chosen policy.

### Capabilities

Each builtin declares a capability (`Pure`, `FileRead`, `FileWrite`, `Clock`,
`Random`, `Diagnostic`, `Process`, `Interactive`). A session's
`CapabilityPolicy` is a default-deny allowlist checked at a single dispatch
checkpoint before any builtin runs. `HostConfig::sandboxed()` allows only
`Pure`, installs no file provider, and installs no entropy source — so a
sandboxed session is deterministic and cannot read the clock or host entropy,
touch the filesystem, request host input, or terminate the host. The internal
package-loading paths (`Get`/`Needs`, and `BeginPackage`/`DeclarePackage`
dependencies) are additionally gated at the effect, so they fail closed when
`FileRead` is not allowed.

`Protected` is **not** a security boundary — it is a redefinition mistake-guard
and a Wolfram-Language-conformance feature. Isolation comes from the capability
policy plus the resource limits below, not from `Protected`.

### Binary host snapshots

`HostSession::restore_from_bytes` accepts binary v1 only. It rejects source
even when empty. Validation and reconstruction run in a fresh session with
the target's configured policy, providers, limits, optional core and builtin
registrations captured at build or reset. Import runs no guest code or
installer callbacks. A complete image replaces the live session atomically.
An ordinary failure preserves pending work, handles and poison state.

**Treat imported rules as untrusted code.** A definition can invoke a
capability-gated builtin later, including during an otherwise ordinary
evaluation. The target's policy and providers govern that use. Choose the
target's authority before loading an image. Binary validation does not
authenticate its origin. Rebuild from trusted originals when migrating.
Keep the old binary and a matching backup for rollback.

### Always-on resource limits

Every session enforces these by default; they bound the *shape* of a
computation:

| Limit | Default |
|---|---|
| Recursion depth | 1024 |
| Native stack | 1 MiB evaluator budget |
| Iteration work | 100 000 |
| Generated elements | 100 000 |
| Integer work (`Factorial`, `Power`) | 100 000 |
| Parse nesting depth | 128 |
| Pattern-match depth | 512 |
| `ReplaceRepeated` | 256 |
| Evaluation passes | 256 |

Exceeding one yields an in-band `TerminatedEvaluation[...]` value, not a crash,
provided the native-stack contract is met. The default native-stack budget is
calibrated for ordinary shallow entry on a thread whose caller declares at
least `MIN_SUPPORTED_NATIVE_STACK_BYTES` (2 MiB). A host using a smaller stack,
or entering evaluation beneath substantial caller frames, must lower
`native_stack_limit`. Stack capacity is caller-declared because safe Rust has
no portable API for discovering the current thread's actual stack bounds.

### Evaluating untrusted scripts — required host settings

The always-on limits bound the *shape* of a computation (depth, count,
iterations), **not** the elapsed time or memory of a single expensive
operation. To evaluate untrusted input safely you MUST also set the two opt-in
bounds, which are **off by default**:

- a **request memory ceiling** (`eval_memory_limit`, or `MemoryConstrained` in
  the language), and
- an **elapsed-time timeout** (`Session::set_eval_timeout`), enforced against
  Rust's monotonic `Instant` rather than the civil wall clock.

Without them, a single script can consume unbounded CPU time or memory (for
example, by producing a very large exact integer). With them, such a request is
terminated in-band.

The memory ceiling is a structural model, not an allocator bound. It charges
session state and the expression under evaluation; memory a builtin holds in a
Rust-local buffer before publishing is visible only where that builtin has been
converted to the lease protocol and certified, which today is the option
region. Elsewhere, bounded local construction can exceed the ceiling by a
constant factor of already-charged input, and unconverted builtins that
accumulate across guest evaluation remain open work. Pair the ceiling with an
OS-level process memory limit; see
`docs/guide/resource-limits-and-sandbox.md` ("What the ceiling does not see").

### Snapshot resource limits

[Binary v1](docs/guide/embedding.md#snapshot-and-restore) bounds the image
at 16 MiB, modeled staging at 128 MiB and expression depth at 128. Import
honors tighter target memory, integer, stack and positive recursion limits.
The two-second monotonic codec deadline is cooperative. Allow for both
sessions during staging and use OS limits for hard isolation. New interned
text persists for the process lifetime and fresh identity ranges can be
consumed even if a later import step fails. Bound repeated imports as well
as individual images.

### Isolation

A panic caught during evaluation or restore becomes a structured failure
and poisons the session. Reset or successful binary restore clears poison.
Both discard pending work without guest cleanup and invalidate old handles.

## Out of scope

- The default catalog includes a narrow, provider-mediated filesystem surface
  for package loading/lookup and textual persistence. It is capability-gated,
  and `HostConfig::sandboxed()` removes its provider. General filesystem, OS,
  process, and network APIs remain outside the kernel and belong in downstream
  integrations.
- `rum` makes no compatibility claims about any other language or product
  (see [DISCLAIMER.md](./DISCLAIMER.md)).
