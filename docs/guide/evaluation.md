# Evaluation

Evaluation starts after source has been parsed and lowered.

At a high level, a session:

1. parses source into syntax
2. lowers syntax into core expressions
3. evaluates expressions to a fixed point
4. returns the final value and any runtime messages

The runtime audit records the current evaluator model in more detail:
[runtime evaluation audit](../runtime-evaluation-audit.md).

## Fixed Point

Top-level evaluation repeats until the expression stops changing.

User definitions re-enter the same evaluator as ordinary source.

```text
$ cargo run -q -p rum-cli -- --eval 'f[x_] := x + 1; f[3]'
4
```

The first expression stores a delayed downvalue.

The second expression evaluates through that downvalue and then through exact
arithmetic.

A common memoization idiom is `f[x_] := f[x] = rhs`: the delayed definition
computes a value once for a matching argument, then stores an immediate
definition for that concrete call.

```text
$ cargo run -q -p rum-cli -- --eval 'calls = 0; fib[0] = 0; fib[1] = 1; fib[n_Integer] := fib[n] = (calls = calls + 1; fib[n - 1] + fib[n - 2]); {fib[8], fib[8], calls}'
List[21, 21, 7]
```

The counter increments for `fib[2]` through `fib[8]`; the second `fib[8]` reads
the stored immediate value.

## Call Pipeline

For calls, the evaluator currently follows this staged shape:

1. evaluate the head
2. build a dispatch plan from builtin metadata, attributes, and head traits
3. let special forms inspect raw arguments
4. evaluate ordinary arguments according to hold attributes
5. apply attribute-driven preprocessing
6. try upvalues attached to evaluated arguments
7. try downvalues on the evaluated head
8. try subvalues on nested heads
9. try builtin dispatch
10. try pure-function application
11. reconstruct the call if nothing fires

This order is important for rules, held forms, and embedding outcomes.

## Held Arguments

Hold attributes control which arguments evaluate before a builtin or definition
sees them.

`Hold` has `HoldAll`, so it holds its argument unevaluated.

`ReleaseHold` has only `Protected`. It prepares its argument normally, so it
can release a hold stored in a variable or returned by a function.

`Abs` is `Listable`, so it threads over lists.

```text
$ cargo run -q -p rum-cli -- --eval 'x = 3; {Hold[x + 1], ReleaseHold[Hold[x + 1]], Abs[{-2, 3, -4}]}'
List[Hold[Plus[x, 1]], 4, List[2, 3, 4]]
```

The held expression keeps `x` as a symbol.

The released expression evaluates `x + 1` to `4`.

The listable call maps `Abs` over each list element.

### Releasing one layer

`ReleaseHold` now looks below the root, including in compound heads, held
arguments and delayed rule bodies. On each branch it removes the first
`System` wrapper named `Hold`, `HoldForm`, `HoldComplete`, `HoldPattern`,
`HoldFirst`, `HoldRest`, `HoldAll` or `HoldAllComplete`. A wrapper with one
child exposes that child. Zero or multiple children produce `Sequence`.
The walk stops at each removed wrapper and leaves opaque `LazyList`
descriptors intact.

`ReleaseHold` evaluates the rebuilt expression as a whole. Each parent still
controls evaluation and sequence splicing. The walk itself runs no code,
and a hold produced during this final evaluation stays in place.

```text
s = Hold[1+1]; ReleaseHold[s]                 (* 2 *)
ReleaseHold[f[Hold[1+2]]]                   (* f[3] *)
ReleaseHold[Hold[Plus][1,2]]                (* 3 *)
ReleaseHold[Hold[f[Hold[1+1]]]]             (* f[Hold[Plus[1, 1]]] *)
SetAttributes[h, HoldAll];
ReleaseHold[h[Hold[1+1]]]                   (* h[Plus[1, 1]] *)
```

Ordinary preparation applies `Evaluate`, `Unevaluated`, `Sequence` and
upvalue lookup before release. Exactly one prepared argument is required.
Otherwise the call returns with its prepared arguments and emits
`ReleaseHold::argx` once. Effects of preparation remain visible.

## Attribute Families

Attributes are data on heads.

The current core includes useful coverage for:

- hold behavior: `HoldAll`, `HoldFirst`, `HoldRest`, `HoldAllComplete`
- threading behavior: `Listable`
- associative and ordering behavior: `Flat`, `Orderless`, `OneIdentity`
- sequence behavior: `SequenceHold`
- selected protection and numeric metadata used by the builtin catalog

The implemented attribute set is deliberately bounded to these documented
families. The generated reference lists the exact attributes for each builtin
entry.

Attribute-driven behavior is part of evaluation, not syntax lowering.

## Evaluation Order

The evaluator is head first.

After the head is stable, the call's argument evaluation is controlled by the
evaluated head's hold behavior.

Definitions see evaluated arguments unless a hold attribute or special form
keeps an argument raw.

Upvalues run before ordinary downvalues for ordinary calls unless
`HoldAllComplete` blocks them.

Subvalues run after downvalues once the nested head is stable.

Definition assignment prepares the identity it stores without applying the
outer call. `Set` evaluates its right-hand side first; `SetDelayed` keeps its
right-hand side raw. Both then evaluate a callable left-hand-side head, take
one snapshot of that head's attributes, and prepare arguments from left to
right under the same hold, `Evaluate`, `Unevaluated`, `Sequence`, `Flat`, and
`Orderless` rules used for ordinary call lookup. Active positions complete
evaluation, including delayed own-values and nested definitions. Held
positions retain their raw subtree. Preparation classifies pattern syntax from
the same head registry as the matcher. Pattern binder names and deferred
`PatternTest`/`Condition` predicates remain raw, while their pattern operands
and typed blank constraints are prepared. `PatternSequence`,
`OrderlessPatternSequence`, `KeyValuePattern`, `Longest`, and `Shortest`
traverse their pattern structure without evaluating literal calls inside it;
nested typed constraints are still prepared. `Verbatim` contents and
`OptionsPattern` targets are entirely raw. Opaque assignment forms such as
`HoldPattern`, `MessageName`, and `Default` are not user-evaluated.

List-destructuring `Set` validates the complete left/right list shape before
storing anything. It then stores leaves from left to right, descending into
nested lists in that order, and returns the complete evaluated right-hand side.
If a target asks for input, its pending store resumes once before the remaining
stores continue. Completed stores remain committed if a later target fails or
the request is cancelled or abandoned; pending stores do not run on abandonment.

The resulting definition identity is a snapshot. Later own-value or attribute
changes affect identities prepared by later assignments and lookups, but do
not rewrite definitions that are already stored.

Tagged assignments use that same prepared identity. `TagSet` normalizes its
explicit tag, evaluates an immediate right-hand side, and then prepares the
left-hand side; `TagSetDelayed` skips right-hand-side evaluation. Ownership is
classified only after preparation. `UpSet` and `UpSetDelayed` likewise infer
their tag symbols from the prepared left-hand side. Consequently, if preparing
an `UpSet` left-hand side leaves no valid tag symbol, the assignment reports
`UpSet::nosym` (or `UpSetDelayed::nosym`) and stores nothing. `TagUnset`
prepares its left-hand side under current state before classifying and removing
the explicitly tagged identity.

`Unset[lhs]` and its `lhs =.` syntax prepare an ordinary definition lhs by the
same rules before removing it. Removal therefore addresses the identity named
by current state: if `i = 2`, then `f[i] = 1; Unset[f[i]]` removes `f[2]`, but
rebinding `i` to `3` before `Unset[f[i]]` addresses `f[3]` and leaves the
stored `f[2]` definition intact. `Clear[f]` remains the owner-wide operation
that removes every identity stored for `f`.

Assignments to `OwnValues`, `DownValues`, `UpValues`, and `SubValues` are
definition stores. Every imported rule lhs is prepared under the same identity
rules before installation. Replacement is transactional: the runtime parses,
prepares, and validates the entire incoming table and rechecks protection
before clearing the old table. If any entry is invalid, or preparation
suspends and later fails validation, the existing table is left intact.

`AssociateTo` and `KeyDropFrom` keep dedicated symbol and `Part` mutation
paths. For a definition-lvalue fallback such as `f[i]` or `f[p][q]`, they
prepare the target once, read it by continuing the captured outer-call plan
after argument preparation, and store a successful update under that same
prepared identity. Active target arguments and the selected outer definition
therefore run at most once, including when either phase suspends, while held
target positions remain raw.

### Assignment-style Part mutations

Assignment-style `Part` mutations have a stricter callback order. For the
binary heads `AddTo`, `SubtractFrom`, `TimesBy`, `DivideBy`, `ApplyTo`,
`AppendTo`, and `PrependTo`, ordinary `HoldFirst` preparation evaluates the
second argument once before target selection. When a mutation reaches target
selection, the `Part` selectors evaluate exactly once from left to right. Only
after the final selector does the mutation read the owner's removal,
protection, and value state; both the selected paths and their current values
come from that post-selector value. The update evaluates once, and protection
is checked again immediately before the result is stored. `AssociateTo` and
`KeyDropFrom` use the same selector-then-owner order for `Part` targets after
their evaluated mutation specification passes validation.

`Increment` and `Decrement` return the selection from before their update.
`PreIncrement`, `PreDecrement`, and the seven binary update heads return the
updated selection. Selector diagnostics describe the evaluated selector value,
not the held source expression that produced it.

For these eleven update heads, an association position selects a **value**
in insertion order. Use `1` for the first, `-1` for the last, a string for
that key, or the system `Key[expr]` for an arbitrary key. On paths through
both lists and associations, list positions must be positive. The write
keeps the keys and their order, makes each touched rule immediate and
leaves aliases and untouched rules alone. As in
[immediate Part assignment](#immediate-part-assignment), traversal never
runs a delayed body to discover a container. A postfix update reads a
delayed value once for both its result and the update.

```rum
a = <|"k" -> 1, "j" -> {2, 3}|>
a[[1]] += 9                    (* returns 10 and keeps "k" *)
AppendTo[a[[-1]], 5]           (* "j" now holds {2, 3, 5} *)
a[[Key["j"], 2]]++             (* returns 3 and stores 4 *)
b = <|x -> 1, y -> 2|>
b[[{-1, 1}]] += {10, 20}       (* returns {12, 21}, stores x -> 21, y -> 12 *)
```

An update can also select a group with `All`, a span, a list of positions
or a list of keys. Each group supplies a list of values in selector order.
The operation runs once on the whole selection. At each group, a result
list of the same length supplies one replacement per member. Any other
result replaces each member as a whole. For repeated positions the last
replacement wins. An empty group writes nothing. One inaccessible member
prevents the entire write.

Every selected value must exist. A missing key, even at the last step,
gives `Set::kval`. Only `=` can append a missing final key. The first
inaccessible step otherwise follows the assignment diagnostics below.
A standalone unsupported call such as `f[1]` as a selector retains the
`Part::pkspec1` and `Set::pkspec1` diagnostics. On ordinary refusal, a binary
update returns its evaluated right-hand side. A unary update returns
`Missing["KeyAbsent", Key[expr]]` for a missing key and `$Failed` for other
association target errors.

The selected owner and values survive a wait for input. A writable
rebinding during the update is overwritten using that captured value.
Protection (`Set::wrsym`), removal or clearing (`Set::argform`) prevents
the store. If a selector itself removes or clears the owner, a key still
requires an association. A purely positional update then has no current
container and reports the update head's `rvalue` diagnostic.

### Immediate Part assignment

`a[[s1, s2, …]] = rhs` replaces one value. `Set` evaluates `rhs` first,
then prepares the selectors once from left to right. A protected association
blocks selection after the right-hand side. The list route checks protection
after selection. After the last selector, `Set` checks the owner again and
uses its **current** immediate value. A symbol may have changed from a list
to an association or vice versa. A string owner such as `Part["a", 1]` must
name an association both times.

Each selector applies to the container reached by the previous one.

- A list takes one positive machine-sized integer.
- An association takes a nonzero machine-sized integer, a string, or a unary
  system `Key[expr]`. Positions count **values** in insertion order, starting
  at `1` from the front or `-1` from the back. Repeated keys keep their first
  position and last rule. A string selects its own key. `Key[expr]` selects
  the key `expr`, even when that key is an integer.
- A missing final key appends a rule. A position must already exist. Every
  intermediate value must already exist as a list or association. Zero, `All`,
  spans and lists of selectors cannot designate a write.

```rum
a = <|2 -> 20, 1 -> 10|>
a[[1]] = 9                  (* key 2 now holds 9 *)
a[[Key[1]]] = 8             (* key 1 now holds 8 *)
a[[-1]] = 7                 (* key 1 now holds 7 *)
b = {<|"k" -> {1, 2}|>}
b[[1, "k", 1]] = 5          (* b is {<|"k" -> {5, 2}|>} *)
b[[1, "new"]] = 6           (* append after "k" *)
```

The write retains each key and makes the touched rules immediate. It can
replace a delayed value or enter a literal association held by a delayed rule.
It never runs a delayed body to discover a container. Descent through a
delayed list gives `Set::argform`. Unselected rules keep their order and
delay, and aliases keep the original value.

An ordinary assignment diagnostic leaves the owner as the callbacks left it
and returns the evaluated right-hand side. An invalid selector or unsupported
container gives `Set::argform`, a missing intermediate key gives `Set::kval`,
an out-of-range position gives `Part::partw` for that container, and an atom
before the end gives `Part::partd` for the full evaluated specification.
A protected owner gives `Set::wrsym`. A removed owner or an association
owner that lost its required current value gives `Set::argform`.

After preparation, the first inaccessible step takes precedence on a mixed
path. Pure list writes check all selector forms before bounds and depth.
Messages from preparing the right-hand side or selectors remain independent.
For example, `Key[]` can emit `Key::argx` before `Set::argform`. A throw,
error or cancellation stops further work. Writes already completed by a
callback survive.

## Ordering Callbacks

The binary ordering callback accepted by `Sort`, the three-argument form of
`SortBy`, and `ReverseSort` is expected to define a deterministic strict weak
order over the values or evaluated keys it compares. For a callback satisfying
that contract, the ordered result is defined; the implementation's comparison
schedule is not. The implementation may select, omit, reorder, or reverse
comparison pairs. Comparator call count, direction, order, and relative timing
are therefore not a sequencing API, and programs must not depend on comparator
side effects occurring in a particular schedule.

`Sort` and custom `SortBy` preserve input order when the callback does not say
that either tied value strictly precedes the other. `SortBy` evaluates its key
specification exactly once per input element, in input order, before comparator
sorting begins. `ReverseSort` produces the complete ascending arrangement and
then reverses it, so reversing also reverses the input order of a tied run.

If a selected callback comparison requests input, evaluation preserves that
pending comparison and the partial sort state. Resuming continues that
invocation, applies its result, and proceeds without restarting the sort.

## Messages

Messages are runtime outputs attached to an evaluation.

The CLI writes messages to stderr before the final value on stdout. Combining
the two streams shows the order of writes.

```text
$ cargo run -q -p rum-cli -- --eval 'Check[Message[General::stop]; 1, fallback]' 2>&1
! General::stop: message emitted
fallback
```

`Message` emits `General::stop`.

`Check` sees that a message was emitted and returns the fallback.

`Quiet` suppresses selected message output. If a message is quieted, `Check`
does not treat it as a visible message for fallback selection.

### Failed selections

When `First` or `Part` cannot select a value, it can return a call as its
result. That occurrence has already run. Returning it through a wrapper,
putting it in a list, or copying an evaluated argument through a binding
preserves the result and the messages of that execution. A single call can
still produce several diagnostics. Suppressing or capturing those messages
does not make the call run again.

For example, `Check[Quiet[{1}[[3]]], fallback]` returns `Part[List[1], 3]`
without a message. In `Quiet[Check[{1}[[3]], fallback]]`, the inner `Check`
sees the message and selects `fallback` before the outer `Quiet` suppresses it.

Other parts of the expression continue to evaluate. A change that affects
the selection can give it a new result. Start with an unassigned `idx`.

```text
$ cargo run -q -p rum-cli -- --eval '{Quiet[{1}[[idx]]], idx = 1}'
List[1, 1]
```

An assignment to an unrelated symbol leaves the failed selection alone.
A later argument of the same call can also change an earlier operand.
For example, with a fresh `idx`, `Part[{{1}}, idx, (idx = 1; 1)]` first
reports `Part::pkspec1` for the unresolved index. The next pass uses the
new value of `idx` and returns `1`. Enclosing this expression in `Quiet`
suppresses that message and still returns `1`.

Two explicit selections run independently, even when they are equal. A
new call built by a rule, a newly forced delayed right-hand side, and each
later read of a stored value start fresh evaluations. For example,
`x = Quiet[{1}[[3]]]; x; x` issues two visible `Part::partw` messages.

## Limits As Values

Several evaluator limits are converted into
[`TerminatedEvaluation`](../reference/builtins.md#terminatedevaluation) values
when the top-level request path handles them as recoverable evaluation
outcomes.

```text
$ cargo run -q -p rum-cli -- --eval 'Do[x = 1, 100000000]' 2>&1
! General::reslim: evaluation exceeded iteration work limit (100000)
TerminatedEvaluation["IterationWorkLimit"]
```

The value says which budget was tripped.

The message gives the concrete limit and category.

Host APIs expose the same rendered value in successful outcomes for these
recoverable cases.

## Cycles And Pass Limits

Fixed-point evaluation has guards.

If the same expression reappears in the same fixed-point loop, the runtime
reports an evaluation cycle.

If evaluation keeps changing without stabilizing past the configured pass
limit, the runtime reports an evaluation pass limit.

Both map to the `IterationLimit` terminated-evaluation reason in the current
top-level value path.

The resource chapter lists the caller-set limits.

## Recursion

Recursive evaluator re-entry is guarded by `recursion_limit`.

Native stack headroom is guarded separately by `native_stack_limit`; unbounded
definitions can therefore terminate as `TerminatedEvaluation["StackLimit"]`
before the logical recursion counter reaches `recursion_limit`.

The default recursion limit of 1024 is a ceiling, not a reachable guarantee.
Native stack consumed per level depends on the evaluation path and build
profile: calibration measured about 4.7 KiB for a release strict residual call,
7.5 KiB for release user recursion, and 20.6 KiB for debug user recursion. The
byte guard may therefore bind at very different logical depths, and can bind
well before 1024 on the default 1 MiB evaluator budget.

Those limits are separate from the fixed-point pass limit and the pattern-match
depth guard.

Hosts should set resource limits according to their workload, especially when
evaluating untrusted source.

## Suspension

Host-driven input is part of the evaluator model.

`Input` and `InputString` can suspend a request. The host then resumes the same
request with input instead of replaying the whole source string.

This includes guest files reached through `Get`, `Needs`, `BeginPackage`
dependencies, and `DeclarePackage` autoloads within a resumable evaluation
request. The paused form resumes before the rest of the file and its caller
complete. File forms and resumes keep the enclosing resource budget and
absolute deadline; they do not start a fresh timeout.

Buffered output inside an unsettled capture is provisional. At an input pause
it remains available to the capture and nested observers, but is absent from
the host response. Completion settles it once using that capture's normal
consume, filter, or release policy; abandonment discards the provisional
suffix. An inner capture completing cannot expose output still owned by an
outer capture.

`EvaluationData` and a `TestReport` input capture own buffered prints, messages,
and raw trace events while their bodies are unsettled. `EvaluationData[expr,
properties]` applies the prepared property selector once after capture completion,
including after resume. A successful `TestReport` input consumes its prints and
messages into the case result. An input evaluation that fails keeps the existing
copy-and-release policy: its output is copied into the case result and remains
public after the capture settles. A wrong expected value or false `SameTest`
alone does not release a successfully evaluated input's captured output.
Expected-output and `SameTest` evaluations belong to the surrounding request.

`Check`, `Quiet`, and `ConfirmQuiet` hold messages provisionally while their
bodies are unsettled; their prints pass through. Their normal message matching,
suppression, and release rules run on completion. A `Check` fallback or
confirmation information expression runs after that body capture has settled.
Abandonment runs neither callback. `Trace`, `TraceDetail`, and `TracePrint` own
the raw trace channel until their capture settles; `TracePrint`'s rendered
lines follow the print channel's rules. `Reap`, timing, constraints, and
`Monitor` own no buffered output.

Output outside every active capture becomes public at the next response, in
order within each channel. Pause and terminal responses are cumulative:
already exposed output remains a prefix, with no duplicated elements in the
cumulative arrays. Prints, messages, and raw traces remain separate channels.

The [ordered request view](embedding.md#ordered-prints-and-messages) merges
surviving prints and messages in original emission order. Selective `Quiet`
and `ConfirmQuiet` filtering leaves each survivor in place. A later print may
wait across a prompt for an earlier provisional message. With no earlier
withheld item a capture alone does not delay a print. During an active file
load or a `ValueQ` trial a snapshot may restore earlier output. The view then
stops at the earlier of the print and message boundaries, which can delay
even a print inside an otherwise empty capture. Raw tracing has no effect
on this cut.

## Structured Exceptions

Structured exceptions are a typed, hierarchical alternative to tagged
`Throw`/`Catch`.

An exception type is a string registered in a single-parent hierarchy.

```text
$ cargo run -q -p rum-cli -- --eval 'RegisterExceptionType["NetError"]; RegisterExceptionType["Timeout", "NetError"]; ExceptionTypes[]'
List[Rule["NetError", "Exception"], Rule["Timeout", "NetError"]]
```

Registration is required. Every registered type descends from the implicit
root `"Exception"`. Re-registering a type with a different parent is refused
and leaves the registration unchanged.

`ThrowException[type, payload]` raises. The payload is an `Association`.
`CatchExceptions[expr, handlers]` runs `expr` and matches each raised
`Exception[type, payload]` object against the handler rules.

A handler registered for a parent type catches its registered subtypes.

```text
$ cargo run -q -p rum-cli -- --eval 'RegisterExceptionType["NetError"]; RegisterExceptionType["Timeout", "NetError"]; CatchExceptions[ThrowException["Timeout", <|"ms" -> 30|>], {Exception["NetError", p_] :> {"caught-by-parent", p}}]'
List["caught-by-parent", Association[Rule["ms", 30]]]
```

Handlers are tried in list order. Within a handler, the nearest matching
ancestor binds. A handler list that matches nothing re-raises the exception
outward. `CatchExceptions[expr]` without handlers catches any exception and
returns the exception object.

An uncaught exception is an in-band value at the request boundary, not a host
failure. It becomes a `Failure["UncaughtException", …]` result carrying the
type and payload, plus a `ThrowException::nocatch` message.

```text
$ cargo run -q -p rum-cli -- --eval 'RegisterExceptionType["NetError"]; ThrowException["NetError", <|"url" -> "x"|>]' 2>&1
! ThrowException::nocatch: Uncaught Exception["NetError", Association[Rule["url", "x"]]] returned to top level.
Failure["UncaughtException", Association[Rule["Type", "NetError"], Rule["Payload", Association[Rule["url", "x"]]]]]
```

Throwing an unregistered type fails closed the same way: a message plus a root
`Exception` carrying the original type and payload.

The two channels are separate. `Catch` never catches a `ThrowException`, and
`CatchExceptions` never catches a classic `Throw`. `WithCleanup` still runs its
cleanup when an exception unwinds through it. `Enclose` does not confine
exceptions.

The registry is session state. It is captured and restored with the loader
snapshot like other definitions.

## Lazy Sequences

A lazy sequence is an opaque value that describes elements without computing
them. Generators build one; realizers force as many as you ask for.

`LazyRange` is the basic generator. It is infinite, and it prints as a
descriptor, not as elements.

```text
$ cargo run -q -p rum-cli -- --eval 'LazyRange[1, 1]'
LazyList[LazyRange[1, 1]]
```

`LazyList[...]` is not a `List`. It does not match `_List`, and no ordinary
list operation forces it — it stays symbolic until a realizer touches it.

```text
$ cargo run -q -p rum-cli -- --eval 'MatchQ[LazyRange[1, 1], _List]'
False
$ cargo run -q -p rum-cli -- --eval 'Total[LazyRange[1, 1]]'
Total[LazyList[LazyRange[1, 1]]]
```

The realizers are `Normal`, `Take`, `First`, `Rest`, and `Part` (`[[i]]`).
`Take`/`First`/`Part` pull a bounded number of elements and return an ordinary
`List` or element, so they are safe on an infinite sequence.

```text
$ cargo run -q -p rum-cli -- --eval 'Take[LazyRange[10, 5], 4]'
List[10, 15, 20, 25]
$ cargo run -q -p rum-cli -- --eval 'First[LazyRange[7, 2]]'
7
```

`Normal` realizes everything. On an infinite sequence it fails closed at the
iteration work limit — it returns a `TerminatedEvaluation`, it does not hang.

```text
$ cargo run -q -p rum-cli -- --eval 'Normal[LazyRange[1, 1]]' 2>&1
! General::reslim: evaluation exceeded iteration work limit (100000)
TerminatedEvaluation["IterationWorkLimit"]
```

The `Lazy*` transformers stay lazy — they take a lazy sequence and return a
lazy sequence, so they compose without computing anything. `LazyTake` is what
caps an infinite sequence down to a finite one; `Normal` of that finite
sequence then terminates naturally.

```text
$ cargo run -q -p rum-cli -- --eval 'Normal[LazyTake[LazyMap[Function[x, x^2], LazyRange[1, 1]], 5]]'
List[1, 4, 9, 16, 25]
```

`LazySelect` keeps elements whose predicate returns `True`. Under a bounded
realizer it pulls the source until enough have passed.

```text
$ cargo run -q -p rum-cli -- --eval 'Take[LazySelect[EvenQ, LazyRange[1, 1]], 4]'
List[2, 4, 6, 8]
```

`LazyTable` is a lazy `Table`; its body is held and evaluated once per realized
element. `LazyNestList` iterates a function; `LazyFoldList` is a lazy
`FoldList` that emits the initial value first.

```text
$ cargo run -q -p rum-cli -- --eval 'Normal[LazyTable[i^2, {i, 1, 5}]]'
List[1, 4, 9, 16, 25]
$ cargo run -q -p rum-cli -- --eval 'Normal[LazyTake[LazyNestList[Function[x, 2 x], 1], 6]]'
List[1, 2, 4, 8, 16, 32]
$ cargo run -q -p rum-cli -- --eval 'Normal[LazyFoldList[Plus, 0, LazyTake[LazyRange[1, 1], 5]]]'
List[0, 1, 3, 6, 10, 15]
```

The combinatorial sources — `LazySubsets`, `LazyTuples`, `LazyPermutations` —
enumerate finite but often enormous spaces. They never materialize the whole
space, so a bounded `Take` is cheap even when the full result would be
astronomically large. Their order matches the eager `Subsets`/`Tuples`/
`Permutations` builtins exactly.

```text
$ cargo run -q -p rum-cli -- --eval 'Take[LazySubsets[Range[100]], 4]'
List[List[], List[1], List[2], List[3]]
$ cargo run -q -p rum-cli -- --eval 'Normal[LazyTuples[{{1, 2}, {3, 4}}]]'
List[List[1, 3], List[1, 4], List[2, 3], List[2, 4]]
$ cargo run -q -p rum-cli -- --eval 'Take[LazyPermutations[Range[20]], 2]'
List[List[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20], List[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 19]]
```

Lazy sequences are pure. A realizer runs under the iteration work ceiling and
observes cancellation at each source pull and after each callback returns,
before applying its value. An unbounded pull fails closed. If a callback asks
for input, the suspended realization resumes into its remaining work and then
completes its `Normal`, `Take`, `First`, or `Part` consumer; completed callbacks
and source pulls are not repeated. A lazy value is an ordinary immutable
expression, so it is captured and restored with the session snapshot and
re-derives identically. There is no mutable cursor: `Rest` returns a new lazy
tail, and realizing the same value twice recomputes it.
