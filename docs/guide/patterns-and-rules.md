# Patterns And Rules

Patterns are the main way to select expression shapes.

Rules use patterns to rewrite expressions.

Definitions use pattern-like left-hand sides to attach behavior to symbols.

The generated reference entries for this chapter include
[`MatchQ`](../reference/builtins.md#matchq),
[`Cases`](../reference/builtins.md#cases),
[`ReplaceAll`](../reference/builtins.md#replaceall),
[`ReplaceRepeated`](../reference/builtins.md#replacerepeated), and
[`Replace`](../reference/builtins.md#replace).

## Blanks

The most common pattern atoms are blanks:

- `_` matches one expression
- `_Integer` matches one expression with head `Integer`
- `__` matches one or more expressions in a sequence position
- `___` matches zero or more expressions in a sequence position

Named patterns bind a matched expression:

`x_` and `x_Integer` are named patterns.

The name can then be used on the right-hand side of a rule or definition.

## Pattern Combinators

The current matcher supports a useful subset of pattern combinators:

- `Alternatives`, written with `|`
- `Condition`, written with `/;`
- `PatternTest`, written with `?`
- `Optional`
- `Except`
- `Repeated`
- `RepeatedNull`
- `PatternSequence`
- `OrderlessPatternSequence`
- `Verbatim`
- `Longest`
- `Shortest`

```text
$ cargo run -q -p rum-cli -- --eval '{MatchQ[f[1, 2, 3], f[__, _Integer]], MatchQ[3, 1 | 2 | 3], MatchQ[4, x_ /; EvenQ[x]], MatchQ["rum", _String?StringQ]}'
List[True, True, True, True]
```

The four results demonstrate a sequence blank, alternatives, a condition, and
a pattern test.

## Defaults

`Optional` can provide a default value.

The shorthand `x_:10` means an optional named pattern with default `10`.

```text
$ cargo run -q -p rum-cli -- --eval 'p[x_:10] := x; {p[], p[7]}'
List[10, 7]
```

The first call uses the default.

The second call binds the explicit argument.

## Testing Matches

Use `MatchQ[expr, pattern]` when you need a boolean answer.

Use `Cases[expr, pattern]` when you need the matching subexpressions.

`Cases` traverses expression trees and returns matches in the current traversal
order.

The traversal subset is association-aware for the currently implemented cases,
delete, count, member, free, position, and level families.

## Replacement

Use `ReplaceAll` or the `/.` sugar for tree replacement.

```text
$ cargo run -q -p rum-cli -- --eval '{1, 2, a} /. x_Integer :> x + 10'
List[11, 12, a]
```

Only integer elements match.

The delayed rule evaluates the right-hand side after binding `x`.

Use `Replace` when you need controlled levels or one replacement at a selected
position.

Use `ReplaceRepeated` or `//.` when you want to keep applying rules until the
expression stabilizes or hits the replace-repeated iteration limit.

The current `ReplaceList` entry is a first-pass root replacement implementation
with optional max-result limiting. See the reference before depending on broad
replacement-list behavior.

### ReplacePart on associations

[`ReplacePart`](../reference/builtins.md#replacepart) counts association
**values** in insertion order. Use `1` for the first value, `-1` for the last,
`Span[All]` for all values, or `Key[expr]` for a specific key. A bare string
does not select a key. Missing positions and keys leave the expression
unchanged. Use positive list indices on paths through lists and associations.

```rum
ReplacePart[<|"k" -> {1, 2}|>, {1, 2} -> 9]         (* <|"k" -> {1, 9}|> *)
ReplacePart[<|"k" -> {1, 2}|>, {Key["k"], 2} -> 9]  (* same result *)
ReplacePart[<|x -> a, y -> b|>, i_ :> p[i]]          (* <|x -> p[1], y -> p[2]|> *)
```

Position patterns match integer paths. Each association value adds one
position to the path. The stored rule and key add none. Position `0` still
selects a call's head unless `Heads -> False`. A key and an ordinal that
select the same value compete at the same position for
[guard selection](#right-hand-side-guards).

Each changed entry keeps its key and becomes an immediate rule. Other entries
retain their order and delay. Selection never runs a delayed body to find a
part. A delayed replacement is inserted after substitution, so an enclosing
hold can still prevent its evaluation.

### ReplaceAt on associations

[`ReplaceAt`](../reference/builtins.md#replaceat) applies a rewrite rule to
each selected **value**. Positions count from `1` at the front or `-1` at the
end in insertion order. Use `All` or a span to select several values.
`Key[expr]` and bare strings select a value by key. Each value takes one
step. List steps can be positive or negative, including on paths through
associations. Use `0` for a call's head and `{}` for the whole expression.

```rum
ReplaceAt[<|"k" -> {1, 2}|>, _ -> 9, {1, -1}]      (* <|"k" -> {1, 9}|> *)
ReplaceAt[<|"k" -> {1, 2}|>, _ -> 9, {"k", 2}]     (* same result *)
ReplaceAt[<|x :> 1, y -> 2|>, _Integer -> 9, All]   (* <|x :> 9, y -> 9|> *)
ReplaceAt[<|x -> 1|>, {1 -> 2, 2 -> 3}, {{1}, {Key[x]}}]  (* <|x -> 3|> *)
```

`ReplaceAt` finds positions in the original expression, resolving keys to
their insertion positions. It visits those positions in selector order on
the current result. A repeated position sees the preceding edit. The first
accepting rule wins at each visit. A missing position or an unmatched
value leaves that part alone.

A changed entry keeps its key, place and original `Rule` or `RuleDelayed`
head. Selection never runs a delayed body. A delayed replacement is inserted
after substitution and evaluates only where the rebuilt result allows it.

### MapAt on associations

[`MapAt`](../reference/builtins.md#mapat) applies its operator to the
selected **values**. Positions count in insertion order, starting at `1`
from the front or `-1` from the end. Use `All` or a span to visit several
entries. A group can mix positions, `Key[expr]` and string keys.

```rum
MapAt[f, <|x -> 1, y -> 2|>, 1]           (* <|x -> f[1], y -> 2|> *)
MapAt[f, <|x -> 1, y :> 2|>, All]         (* <|x -> f[1], y :> f[2]|> *)
MapAt[f, <|x -> 1, y -> 2|>, {{1}, {2}}]  (* <|x -> f[1], y -> f[2]|> *)
MapAt[f, <|x -> {a, b}|>, {1, 2}]         (* <|x -> {a, f[b]}|> *)
```

A flat list such as `{1, 2}` is one path. It selects part `2` of the first
value. If that value is the integer `1`, the path fails. For an integer
or paths made entirely of integers, the first missing part raises
`MapAt::partw` and returns the input before the operator runs. Other
specifications skip missing paths. An empty group or a group with a missing
member selects nothing at that step. Invalid syntax raises `MapAt::argform`.
Use `{}` for the whole expression and `0` for a call's head. Atoms have
no editable head.

`MapAt` resolves positions in the original expression, then visits them
in selector order on the current result. A repeated position sees earlier
edits. An unreachable position is skipped. Each entry keeps its key,
place and `Rule` or `RuleDelayed` head. If a path uses a positional
association step and crosses a delayed entry, `MapAt` inserts the operator
application as syntax. The body stays unevaluated. For a separate path
that uses only keys at association steps, the operator's attributes
govern evaluation.

In held input, a positional visit flattens valid bundles of lists and
associations. A repeated key keeps its first position and last rule.
Malformed associations expose their ordinary arguments. When all successful
association steps use keys, their original physical addresses are preserved,
even alongside an empty span. In a bundle this can reach another rule or
no slot. Once a positional association path succeeds, keyed visits in the
same batch use the flattened order too.

### SubsetMap on associations

After selection, [`SubsetMap`](../reference/builtins.md#subsetmap) calls the
operator once per evaluation with all selected **values** in selector order.
Positions count from `1` at the front or `-1` at the end in insertion order.
A flat list such as `{1, 2}` selects two entries. Use `{{1, 2}}` for one path
into the first value. You can also use `All`, spans, groups, `Key[expr]` and
string keys.

```rum
SubsetMap[Reverse, <|x -> 1, y -> 2|>, All]           (* <|x -> 2, y -> 1|> *)
SubsetMap[Reverse, <|x -> 1, y :> 2|>, {1, 2}]        (* <|x -> 2, y :> 1|> *)
SubsetMap[Reverse, <|x -> {1, 2}, y -> 3|>, {{1, -1}, {Key[y]}}]
(* <|x -> {1, 3}, y -> 2|> *)
```

Selection reads the original expression. Duplicate and overlapping paths
raise `SubsetMap::path` before the operator runs. The operator receives an
ordinary `List` and its attributes govern evaluation. An eager operator such
as `Reverse` evaluates selected delayed bodies. A holding operator can inspect
the list unevaluated.

The arguments of the operator's result supply one replacement per selected
value, regardless of the head. For one selection, `Hold[v]` and `g[v]` both
supply `v`. Each entry keeps its key, place and `Rule` or `RuleDelayed` head.
If the result is an atom or has the wrong number of arguments, `SubsetMap`
returns the original call. Evaluating that call again can repeat side effects.

In held input, a successful positional selection uses flattened entries
for the selected associations. A repeated key keeps its first position and
last rule. If all successful association steps use keys, `SubsetMap` keeps
the original physical addresses, even alongside an empty span. With bundled
rules a physical address can be missing, leaving the call unevaluated.

## Definitions

Definition categories are stored separately:

- ownvalues for symbols
- downvalues for ordinary calls headed by a symbol
- upvalues attached to an argument-owned symbol
- subvalues for nested heads

The evaluator tries ownvalues when evaluating symbols.

For ordinary calls, it tries upvalues before downvalues, then subvalues after
nested heads become stable.

```text
$ cargo run -q -p rum-cli -- --eval 'tag /: h[tag[x_]] := x + 10; g[x_][y_] := x + y; {h[tag[5]], g[2][3]}'
List[15, 5]
```

The first definition is an upvalue attached to `tag`.

The second definition is a subvalue for the nested call shape `g[x_][y_]`.

## Immediate And Delayed

Immediate rules and definitions evaluate their right-hand side before storage:

- `Set`
- `Rule`

Delayed rules and definitions store the right-hand side and evaluate it when
the rule or definition fires:

- `SetDelayed`
- `RuleDelayed`

Use delayed forms when the right side depends on pattern bindings.

When `Rule` or `RuleDelayed` prepares its left-hand side, ordinary
subexpressions can request input. Resuming continues that preparation and
then completes the rule. Pattern binders, the test operands of `Condition` and `PatternTest`,
and a delayed right-hand side stay held during this preparation.

When resolving a held matcher pattern, ordinary subexpressions and prepared
calls resume in order after input. Recognized pattern constructs remain held
during this resolution.

## Right-Hand-Side Guards

A `Condition` on the right-hand side guards the stored result rather than
becoming part of that result. For example:

```text
lhs := rhs /; test
```

After `lhs` matches, rum evaluates `test` with the candidate's pattern
bindings and option scope. Only the exact result `True` accepts the candidate;
any other result declines it without a message. On acceptance, rum evaluates
`rhs`. On decline, evaluation proceeds exactly as though that rule or
definition had not matched. Nested right-hand-side conditions run their tests
from left to right, stopping at the first decline.

Guards run user code. Their side effects occur when a candidate is tried, and
a guard can suspend for host input. Use delayed forms when the guard should run
only when the rule or definition is used: an immediate `Set` or `Rule`
evaluates its complete right-hand side while constructing the definition or
rule, before the stored guard is separated.

Candidate ordering depends on the lane:

- Definition tables and rewrite-rule lists try candidates in their normal
  order; the first accepting candidate wins.
- At a contested `ReplacePart` position, rules are tried from the last rule to
  the first. Once a rule accepts, its earlier rivals are not evaluated.
- String rules are first-match-wins: at each string position, rules are tried
  in list order.
- If a `Default` guard declines, the optional argument has no default from that
  candidate.
  A direct `Default[...]` call first tries the direct default lookup. If that
  lookup declines, the call continues into the ordinary down-value scan using
  the live definitions, including when a guard resumes after host input. The
  caller continues after the direct lookup; it does not restart that lookup.

An ownvalue has one immediate or delayed storage slot. Consequently, multiple
guarded ownvalues for one symbol are not retained as candidates: a later
definition replaces the earlier one.

## Definition Precedence

The current implemented precedence is:

1. symbol ownvalues during symbol evaluation
2. special forms and argument preparation
3. upvalues on evaluated arguments
4. downvalues on the evaluated head
5. subvalues for nested heads
6. ordinary builtin dispatch
7. pure-function application

This is the user-facing model for the current core subset.

The generated reference defines the supported definition and pattern forms;
additional forms require an explicit rum contract rather than an assumed
definition-lattice extension.

## Limits

The matcher has a documented match-depth guard.

The current orderless sequence matcher uses `MAX_MATCH_DEPTH = 512`. When that
guard trips through a top-level recoverable evaluation path, the terminated
reason is `PatternMatchRecursionLimit`.

The previously recorded `Flat` plus `Orderless` plus `Optional` gaps are closed:
flat-wrapped singleton candidates, optional omission collection, and their
compound interactions have rum-native regression coverage. Rule sets that
depend on subtle candidate ordering should still pin the exact documented rum
behavior in their own tests.
