# Getting Started

This chapter gets from a checkout to running source code.

All commands are run from the repository root.

The workspace uses the Rust toolchain declared by the repository. The default
developer checks are:

- `cargo fmt --check`
- `cargo test -p rum-runtime`
- `cargo test --workspace`

For guide examples, the important binary is `rum-cli`.

The CLI can run a single expression, run a file, print syntax information, or
start the REPL.

## One Expression

Use `--eval` when you want one expression evaluated in a fresh session.

```text
$ cargo run -q -p rum-cli -- --eval 'Total[{1, 2, 1/2}]'
7/2
```

The output is the final expression after evaluation.

`Total` is a builtin. Its attributes and capability class are listed in the
[`Total`](../reference/builtins.md#total) reference entry.

## REPL

Running `cargo run -p rum-cli` with no arguments and terminal stdin starts the
prompt.

The REPL keeps one session alive, so definitions entered on one line are
available on later lines.

```text
$ cargo run -q -p rum-cli
rum> square[x_] := x * x
Null
rum> square[6]
36
rum> :quit
```

The first line stores a delayed downvalue for `square`.

The second line calls it.

`SetDelayed` returns `Null` when it stores the definition.

When an evaluation calls `InputString` or `Input`, the REPL displays the guest's
prompt and reads the next line as its answer. An empty prompt displays `input> `.
The REPL shows the committed prints and messages before each prompt. If an
earlier message is still provisional, a later print may wait for the answer.
The REPL resumes the same evaluation, including nested file loads and repeated
input requests.
The `:trace` command also resumes, retaining its trace renderer and all options.

```text
rum> answer = InputString["name: "]
name: Ada
"Ada"
rum> answer
"Ada"
```

Answers do not enter history or go through shell-command handling: even `:quit`
is literal text for `InputString`. Empty answers and whitespace are preserved;
only the line ending is removed. `Input` sends the answer to the host's source
parser without adding a REPL reprompt on a parse error. During an input wait,
the REPL uses the input request's prompt; `...> ` is for unfinished source.

EOF at an input prompt cancels the waiting evaluation, runs guest cleanup once,
and exits. On a Unix terminal, Ctrl-C while waiting for an answer cancels and
returns to `rum> `. Earlier definitions survive, and the abandoned remainder
does not run. Ctrl-C at the primary prompt or during an ordinary evaluation
keeps its existing behavior. Plain readers can also report an interrupted read
to cancel an answer.
An I/O error also retires the request before it is returned to the caller.
Cancellation is reported once; automatic abandonment retains the input-required
reason. A borrowed host session is reusable after the REPL's request ends.

The CLI's Unix terminal reader hides answers requested with `FieldMasked -> True`:
there is no character echo or placeholder, and answers never enter history or
reader diagnostics. Terminal settings are restored on normal return, EOF,
Ctrl-C, I/O error and panic unwinding. Masking protects entry only; guest code
can still print the answer afterwards. Plain buffered readers and platforms
without this terminal reader report `password input unavailable` and abandon
masked requests without reading an answer or falling back to visible entry.

## Script Files

Use `--file` to evaluate a source file.

The file is evaluated in one session, and the CLI prints the final result.

```text
$ cat > /tmp/rum-guide-start.rum <<'EOF'
square[x_] := x * x
square[6]
EOF
$ cargo run -q -p rum-cli -- --file /tmp/rum-guide-start.rum
36
```

A positional path works too:

`cargo run -q -p rum-cli -- /tmp/rum-guide-start.rum`

The guide examples use `--file` because it makes the command form explicit.

## Pipelines And Filter Mode

When stdin is not a terminal and no program argument is given, `rum-cli` reads
all of stdin as one script and prints the final result. It does not print the
REPL prompt.

```text
$ echo 'Total[{1,2,3}]' | cargo run -q -p rum-cli
6
```

Multiple input forms share one session, the same as a file.

```text
$ printf 'x=1\nx+1\n' | cargo run -q -p rum-cli
2
```

A positional `-` explicitly selects the same stdin-as-program mode.

```text
$ printf '2 + 3\n' | cargo run -q -p rum-cli -
5
```

With `--eval`, `--file`, or a positional file and non-terminal stdin, the CLI
reads all of stdin into the literal string ``Global`$ScriptInput`` before
evaluation. With terminal stdin, this binding is left unset. In stdin-as-program
mode (`-` or the non-terminal filter), stdin supplies source code and
`$ScriptInput` is left unset.

```text
$ printf 'a\nb\nc\n' | cargo run -q -p rum-cli -- --eval 'Length[StringLines[$ScriptInput]]'
3
```

Arguments after `--` are available as the list of literal strings
``Global`$ScriptArgs`` in every script mode. An explicit `--` with no following
arguments binds an empty list; without `--`, the binding is left unset.

```text
$ cargo run -q -p rum-cli -- --eval '$ScriptArgs' -- alpha beta
List["alpha", "beta"]
```

### Input Requests And Exit Status

All script modes (`--eval`, `--file`, a positional file, `-`, and the
non-terminal filter) are non-interactive, even when stdin is a terminal.
`$ScriptInput` and `$ScriptArgs` are data: setting these bindings consumes
exactly the responses queued for them, leaving no answers for later `Input` or
`InputString` calls. Text such as `InputString[]` in a binding stays literal.

If evaluation needs input, the CLI reports the original input requirement on
stderr, cancels that request, runs its `WithCleanup` cleanup once, and exits 1.
This also applies to input requested inside nested `Get` calls and to scripts
that ask more than once: evaluation stops at the first unanswered request, and
the abandoned remainder never runs. Output printed before the request is kept
without replay; cleanup `Print` output goes to stdout exactly once. Retirement
does not add a second cancellation error. A cleanup that fails reports its
error once, as top-level evaluation would. An `Exit[n]` in a cleanup is reported
as `Exit::abandoned` and does not change the exit status.

A public file (`--file` or a positional file) rolls back on cancellation;
nested file loads roll back from inner to outer. Messages produced during
cleanup are rolled back with their file. Messages already reported with the
input requirement remain visible. A stdin script has no enclosing file
transaction: earlier forms remain, and its own cleanup messages reach stderr
once. The same is true of `--eval` outside a nested file transaction. `Print`
output is not transactional in either case.

The CLI exits 0 on success, uses the requested status for `Exit[n]`, and exits
1 on syntax, file-load, evaluation, or input-required failure. A closed stdout
pipe retains the filter convention of exiting successfully; any request the
helper started is still retired before it returns.

### Ordered CLI output

By default the non-interactive CLI streams prints immediately and writes
messages when the request returns. Prefix a program with `--ordered-output`
to write surviving prints and messages in their original order. This works
with `--eval`, files and stdin. For example, combining the two streams shows
the order of writes.

```text
$ cargo run -q -p rum-cli -- --ordered-output --eval 'Print["A"];Message[General::stop];Print["B"];7' 2>&1
A
! General::stop: message emitted
B
7
```

Prints still go to stdout and messages to stderr. Readers of separate
descriptors may observe the writes in a different order. An unblocked print
is written immediately. A print behind an unresolved message can wait until
the next safe output boundary, including input retirement. The print survives
file rollback even if the earlier message disappears. A `ValueQ` trial still
keeps its output private.

The ordered writer limits blocked prints to 8 MiB including allocated slots
and string capacities. The evaluation memory limit also applies. A line that
cannot fit fails with the usual memory constraint. Previously accepted lines
and surviving messages are drained in order before the terminal error. The
closed-pipe success and cleanup rules above apply in both modes.

## First Definitions

`Set` stores the evaluated right-hand side immediately.

`SetDelayed` stores the right-hand side unevaluated and evaluates it each time
the definition fires.

Use `=` for stable values and `:=` when the right-hand side should be evaluated
at call time.

Rules have a similar split:

- `lhs -> rhs` creates `Rule[lhs, rhs]`
- `lhs :> rhs` creates `RuleDelayed[lhs, rhs]`

Definitions are session state. A new `--eval` command starts a new CLI session,
so definitions from a previous command are not present.

Use the REPL or a file when you want multiple inputs to share definitions.

## Getting Help

The generated reference is the compact builtin catalog:

- one entry per builtin
- the builtin's summary
- its attributes
- its capability class
- implementation limit notes where the catalog declares one

For example, start with:

- [`Set`](../reference/builtins.md#set)
- [`SetDelayed`](../reference/builtins.md#setdelayed)
- [`Rule`](../reference/builtins.md#rule)
- [`RuleDelayed`](../reference/builtins.md#ruledelayed)
- [`Function`](../reference/builtins.md#function)
- [`List`](../reference/builtins.md#list)

The reference is not a tutorial. Use it to check exact names and metadata while
you use this guide for the working model.

## Parse And Format Tools

The CLI also exposes parser and formatter helpers.

Use `--parse` when you need to see the parsed syntax tree and tokens.

Use `--format` when you need the formatter's rendering for one expression.

These helpers are diagnostics for source text. They do not replace evaluation
examples in this guide.

## Fresh Sessions

Each `cargo run -q -p rum-cli -- --eval ...` command constructs a new CLI
session, installs the core builtins, evaluates the expression, prints the
result, and exits.

That makes `--eval` examples deterministic and isolated.

It also means stateful examples should be written as one compound expression,
as multiple REPL inputs, or as a script file.

## Messages

The CLI writes runtime messages to stderr before the final value on stdout.
The interactive REPL and Jupyter use ordered output by default. A print can
appear after a prompt when an earlier message is still provisional.

Do not assume that a message means the top-level evaluation failed. Many
message-producing expressions still return a value.

The evaluation chapter shows `Message`, `Quiet`, and `Check`.

## File Extensions

The CLI accepts ordinary text files. The runtime does not inspect the file
extension, so any suffix evaluates the same way.

The examples use `.rum`, which is `rum`'s own source-file suffix. Because `rum`
has diverged from the Wolfram Language in documented ways, prefer `.rum` over
`.wl` for `rum` source: it names the file as `rum` code and avoids implying
Wolfram-Language compatibility that `rum` does not claim. A `.wl` file still
evaluates identically if you have one — the choice of suffix is a labelling
convention, not a runtime requirement.

`Get`, `Needs`, `Save`, and `DumpSave` also operate on text paths subject to the
host capability policy.

The scoping and resource chapters explain those boundaries.
