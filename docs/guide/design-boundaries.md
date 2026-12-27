# Design Boundaries

This chapter states deliberate limits.

Some are product boundaries.

Some are current implementation limits.

All are part of writing correct `rum` code today.

## Exact Numbers

`rum` has exact integers and exact rationals in the current language boundary.

There is no floating-point atom and no host typed floating-point value.

Decimal literals lower to exact rationals.

```text
$ cargo run -q -p rum-cli -- --eval '{1.25, MachineNumberQ[1.25]}'
List[5/4, False]
```

The decimal input becomes `5/4`.

`MachineNumberQ` returns `False`.

This is intentional. It keeps arithmetic deterministic inside the current
documented core.

## Arithmetic Scope

Arithmetic builtins operate on the exact-number subset they implement.

Several number-theory and combinatorics builtins use integer-work budgets.

Large exact-integer work can return
`TerminatedEvaluation["IntegerWorkLimit"]`.

The reference includes limit notes for selected builtins such as
[`Prime`](../reference/builtins.md#prime),
[`PrimePi`](../reference/builtins.md#primepi), and
[`Factor`](../reference/builtins.md#factor).

## Polynomial Helpers

Polynomial helpers are useful but bounded by their current implementation.

`Factor` currently handles rational-coefficient polynomial expressions and
extracts monomial factors and recursively discovered linear factors.

```text
$ cargo run -q -p rum-cli -- --eval 'Factor[x^3 - x]'
Times[x, Plus[-1, x], Plus[1, x]]
```

Check the generated reference before treating a symbolic algebra helper as a
complete algebra system.

## String And Pattern Scope

String builtins cover a useful first-pass string subset.

For example, `StringSplit` supports whitespace and exact delimiters in the
current reference entry.

Pattern matching is useful for rule authoring, replacement, and traversal, but
it is still a documented subset.

Known pattern limits include the match-depth guard and the exact combinator
surface listed in the generated reference. The former `Flat` plus `Orderless`
plus `Optional` TODO was closed; those implemented interactions are covered by
rum-native regression tests rather than carried as open debt.

## Replacement Scope

`Replace`, `ReplaceAll`, and `ReplaceRepeated` are the primary replacement
tools.

`ReplaceList` is currently described by the reference as first-pass root
replacement results across a rule list, with optional max-result limiting.

If you need broad replacement-list behavior, write tests against the exact
current behavior before relying on it as a public contract.

## DumpSave Is Textual

`DumpSave` writes a textual source image.

It is not a binary session image.

That is why the file can be inspected with ordinary text tools and restored
with `Get`.

[Host snapshots](embedding.md#snapshot-and-restore) use a binary v1 image
with indexed symbol identities. Restore accepts no source, stages the image
under the target configuration and swaps sessions only on complete success.
This preserves distinct generations with the same spelling and avoids
executing stored expressions during import. The runtime source dump and
source restore APIs remain available for explicit source replay.

## Filesystem Is A Capability

The kernel ships no general file utilities.

The remaining filesystem builtins are not removed from the binary for
sandboxing.

Instead, each builtin has a capability class and the host chooses a
`CapabilityPolicy`.

The filesystem surface is package loading/lookup (`Get`, `Needs`, `FindFile`,
`FileNames`) and session persistence (`Save`, `DumpSave`) only; a broader
filesystem surface is future downstream work.

`HostConfig::sandboxed()` allows only `Pure`.

That makes sandboxing a dispatch policy, not a source-text scanner.

## Determinism

The `sandboxed()` profile makes two claims: ambient authority is denied by
capability dispatch plus provider removal, and evaluation is deterministic for
the same session state and source.

The profile permits only `Pure`, excluding file read/write, clock, host entropy,
diagnostic, process, and interactive capabilities. Evaluation results therefore
depend only on session state and source unless the host grants more capability.

Randomness follows that same boundary. `RandomInteger`, `RandomChoice`,
`RandomSample`, `RandomString`, `BlockRandom`, `RandomUuid`, and `UuidQ` use a
deterministic session PRNG and are `Pure`. The algorithm is xoshiro256** with
splitmix64 seed expansion. A fresh session starts from default seed `0`, and
`reset()` restores that same default seed. The same seed yields the same
sequence on every platform and rum version; changing this algorithm or seed
expansion would be a documented breaking change.

`SeedRandom[n]` accepts an exact integer. The integer seed is folded by reading
little-endian magnitude bytes through splitmix64; negative seeds add a sign tag
before xoshiro256** state expansion. `SeedRandom[0]` matches the fresh-session
default stream. `BlockRandom[body]` evaluates `body` and restores the prior
PRNG state afterward.

Binary host snapshots retain the generated name counter and omit PRNG
position. A successful restore starts the fresh session's default stream.
It skips installer callbacks, including any random draws they made at build
or reset.

The session PRNG is not cryptographic. It is for reproducible symbolic scripts,
sampling, and session-local identifiers. Never generate secrets with
`RandomInteger`, `RandomChoice`, `RandomSample`, `RandomString`, or
`RandomUuid`. `RandomPassword` is the string path for secrets: it draws each
character directly from the host entropy provider and requires
`Capability::Random`. `RandomPassword[n, opts...]` and
`RandomPassword[alphabet, n, opts...]` accept string-keyed policy rules:
`"Require" -> {group, ...}` requires at least one exact character from each
non-empty group, `"NoAdjacentRepeats" -> True` forbids identical adjacent
characters, and `"Exclude" -> {substr, ...}` rejects passwords containing any
listed substring. `"IgnoreCase" -> True` applies only to `"Exclude"` matching;
`"Require"` remains exact character-set membership. Sequential runs such as
`abc` are not part of the adjacent-repeat policy. Policy-constrained passwords
are generated by whole-password rejection sampling, so accepted outputs remain
uniform over the satisfying set; policies that cannot be satisfied fail closed
after 10000 attempts. The protected character-class constants are
`UppercaseLetters`, `LowercaseLetters`, `DigitCharacters`,
`PunctuationCharacters`, and `Alphanumeric`; they are strings, and
`Alphanumeric` is the default alphabet.

```text
$ cargo run -q -p rum-cli -- --eval 'RandomString[DigitCharacters, 6]'
"409814"
```

```text
$ cargo run -q -p rum-cli -- --eval 'StringLength[RandomPassword[Alphanumeric <> PunctuationCharacters, 20, "Require" -> {UppercaseLetters, LowercaseLetters, DigitCharacters, PunctuationCharacters}]]'
20
```

Password-grade bytes come from `RandomBytes`, which also uses the host entropy
provider directly and requires `Capability::Random`. `ReseedRandom[]` reseeds
the session PRNG from host entropy and requires `Capability::Random`;
`SeedRandom[n]` remains deterministic.

There is no `RandomReal` in the current exact-number boundary. A script that
needs a rational value in `[0, 1)` should draw
`RandomInteger[{0, d - 1}]/d` explicitly.

## Date And Time Boundary

`AbsoluteTime[]` returns rum's timestamp value: exact rational seconds since
the Unix epoch, `1970-01-01T00:00:00Z`, by reading the host wall clock.

The folk date/time subset is UTC-first and exact. Date lists have the form
`{y, mo, d, h, mi, s}`; shorter lists fill omitted fields with Jan 1 and
midnight defaults, and `s` may be an exact rational so sub-second values round
trip through `DateList` and `FromDateList`.

Civil-calendar conversion uses the proleptic Gregorian calendar for all years,
including negative years. There is no leap-second model.

String parsing and rendering are deliberately narrow. `DateString` renders ISO
8601 UTC strings ending in `Z`, and `FromDateString` accepts the documented ISO
subset with optional `Z` or fixed `+/-HH:MM` offsets. There is no time-zone
database, daylight-saving rule table, locale calendar, or named-zone support.

`DatePlus` and `DateDifference` support only fixed-duration units: Seconds,
Minutes, Hours, Days, and Weeks. Calendar units such as Months and Years are
outside the current folk subset because they require additional civil-calendar
policy.

This is not a claim of functional-programming referential transparency. The
language has session state by design.

## Diagnostics Are A Capability

Diagnostic builtins are also capability-gated.

`RumProfileReset`, `RumProfileSnapshot`, `MemoryInUse`, and `MaxMemoryUsed` are
classified as `Diagnostic`.

A restricted host can hide that surface without feature-gating the binary.

## Deep Expr Trees Through Rust API

Source evaluation is protected by parser depth, evaluator recursion, and matcher
depth guards.

There is a separate host-side limitation: a Rust host must not directly build
pathologically deep `Expr` trees through the low-level Rust expression API.

Dropping a deeply nested `Expr` chain built directly by Rust can overflow the
native stack.

That route is outside normal source evaluation and outside the `rum-host`
facade.

If a host needs to manufacture very deep trees, it should use a depth-limited
builder or a dedicated explicit cleanup strategy rather than depending on
ordinary recursive drop.

## Protocols And File Formats

The current product boundary is the embeddable symbolic runtime and rule
engine.

It does not implement external notebook protocols as part of the language.

It does not implement other vendors' private binary session formats.

Adapters may exist in separate crates, but the language contract remains the
runtime, builtins, host facade, and documented source formats.

## Front-End Scope

`rum` is not a notebook UI.

It is not a plotting or visualization environment.

The core language and host facade are designed to be embedded by callers that
provide their own UI, transport, persistence policy, and trust boundary.

## Compatibility Scope

The normative behavior is the guide, the generated reference, host rustdoc, and
the tests that protect those contracts.

Do not infer behavior by comparing against another engine.

If you need behavior not documented here or in the reference, treat it as a
feature request or a contract question.

## Practical Rule

When in doubt:

- check the generated reference entry
- check whether the builtin has a limit note
- check whether the operation needs file or diagnostic capability
- run a small current-build example
- add a focused test near the crate that owns the behavior

That workflow keeps code and documentation tied to `rum`'s own behavior.
