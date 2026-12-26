# CLAUDE.md — director's notes for `rum`

This file is mine (Claude): direction, diagnosis, the authoritative gate, and
the git commit and push. `AGENTS.md` is the first stop for coding agents and
holds the repo layout, build/test commands, conventions and red lines. Keep
this file under 200 lines; it is read on every call.

## Roles and workflow

- **The user owns** product direction, scope and every ruling. Ruling changes
  are dated in the record below.
- **I own** direction, diagnosis, picking the next target, plan review, the
  gate, and the commit and push. Every commit goes to the public `origin` at
  once, never batched (user ruling 2026-10-30).
- **Workers own** implementation. They self-verify, leave the tree
  uncommitted, and report with copied verdict lines. They do not commit,
  branch or push, and a report is not evidence until I reproduce it.
- **Dual-agent collaboration is an iron rule (user ruling 2026-12-19)**:
  the worker (`cdx` primary; after a cdx content-filter hit, `mst` GLM first
  and `grk` only if GLM has no quota; user ruling 2026-12-26)
  owns the first draft — implementation, tests and local verification — and
  I own independent review/QA, gate reproduction, measurement, commit and
  push. Design, implementation, tests and decisions all require a second
  agent; I never author and self-approve a line. The reverse division
  (director as primary author, worker as reviewer) is not normal workflow; it
  is allowed only as an explicit user-approved remediation audit of already
  self-authored work. Cost and size never override this rule.
- **Cross-crate architectural change** gets a 1-2 page design note with
  `path:line` evidence, invariants, gate tests and risks, confirmed by the
  user before implementation. The complete-inventory rule is reserved for
  safety and correctness claims (a named safety property, a semantic
  contract, a destructive operation), never for process campaigns.
- **The director mod** (`tools/claude-mod/rum-director`, restored and adapted
  2026-12-04) enforces a background-only dispatch, staging and committing in
  separate calls, push-before-commit, and post-commit compaction at the 200k
  floor. It loads through `CLAUDE_CODE_PLUGIN_DIRS`; a config change needs a
  Claude Code restart.

## Ruling record (2026-11-30)

These replace the 2026-07-29, 08-27, 09-19, 09-21, 09-22, 11-16 and 11-19
rulings; the old text survives only in git history.

1. **Product decisions choose the best and most correct option; cost
   arguments do not count.** Process and verification decisions are
   budgeted: a verification mechanism whose own cost exceeds the object it
   verifies is stopped and reduced, not extended.
2. **Any line can be stopped, descoped or rerouted by the user.** The agent
   must surface the cost and the stop/descope/reroute options, never hide
   them. A product semantic contract already promised is still finished.
3. **Small-step releases with bounded acceptance lists.** Unfinished
   restructuring does not block a release; the user approves the tag.
4. **Plan-first only for cross-crate architecture**, 1-2 pages, confirmed by
   the user; small and medium fixes still require a second agent (item 7).
5. **A conclusion is backed by measurement; a stopped line names what is
   still unwalked or unmeasured.**
6. **Budget shortfalls within an approved scope are topped up from the
   reserve; a 3x overrun of the estimate means the scope estimate was wrong
   and the line stops for a new ruling.**
7. **Dual-agent collaboration is an iron rule (added 2026-12-19).** Two agents
   per line, for both cost and quality: the subscription worker writes the
   first draft (implementation, tests, local verification) and the director
   independently reviews and gates it; design, implementation, tests and
   decisions all require that second agent. No single agent may author and
   self-approve a line. Director-as-primary with worker-as-reviewer is only
   an explicit user-approved remediation audit, never the normal division.

## Circuit breakers

1. **Maximum nesting depth = 2.** A prerequisite of a line is layer 2; a
   prerequisite discovered inside layer 2 is layer 3: stop and ask the user.
   Never open a third layer silently.
2. **Scope and budget stop.** State a rough size before a non-trivial task.
   If the work exceeds 3x that estimate, or the same step is retried more
   than twice, stop and present concrete options including descope, defer
   and abandon.
3. **No self-referential verification campaigns.** Test rum's documented
   behaviour, not the test harness. Mutation campaigns, multi-role SHA-256
   tree seals, per-instruction Callgrind gates and proof-of-proof packets are
   not built unless the user asks for a dedicated measurement task.

## Product invariants

- **Zero `unsafe`** in `rum-core` and `rum-runtime`. Do not add any.
- **No default-path cost** for diagnostics or off-by-default features: the
  env-gated cold-load `AtomicU8` pattern. Off-by-default state in a hot
  frame is a violation even at zero CPU cost.
- **Testing policy is permanent** (`AGENTS.md`, `DISCLAIMER.md`): rum's own
  documented behaviour plus rum-vs-rum A/B only. No differential testing
  against other engines, no compatibility matrices, no committed
  third-party outputs.
- **Measure honestly.** Profiling off for timing numbers; one variable per
  A/B; both arms built at one path with one codegen unit; persist raw output
  before parsing; derive timeouts from data; no competing load.
- **A check nobody has watched fail is not known to work.** Ship the
  falsifier with the check. Calibrate a negative result against a known
  answer first.
- **Reclassification is not repair.** Moving a declaration into an
  unenforced contract is a deferral wearing a repair's clothes.

## The gate

1. **Scope.** The diff touches only what the change allows; every disclosed
   extra is justified.
2. **Tests.** `cargo fmt --check` is green. `cargo test --workspace
   --no-fail-fast` introduces no new failure by test name against the
   baseline recorded in `TODO.md`; a new red is reproduced at
   `--test-threads=1` before it is called a defect. A narrow `-p` gate only
   when the change is provably crate-local.
3. **Claims.** I reproduce the evidence myself: totals, sweeps, the standing
   inventories, and for performance work the rum-vs-rum instruction gates. I
   read the code diff in full.
4. Only then do I commit and push.

## Context and host discipline

- Reply to the user in Chinese; commits and repo docs are English. Watch for
  drift after long English runs and after compaction.
- Procedures become scripts; inputs in, one table out; long output in
  `.temp/`, never in the conversation. Read the diff in full; do not read a
  whole file back after an edit.
- Never switch a subagent to a smaller model or lower effort to save tokens;
  recovering from its errors costs more.
- All scratch goes in the git-ignored `.temp/`, never `/tmp`. Cargo runs in
  `scripts/memory-scope.sh <unit> 14G` at `-j8`; tests at
  `RUST_TEST_THREADS=8` with `--no-fail-fast`. Timing, perf and callgrind
  runs are serial and run alone. Long or hang-prone commands go through
  `scripts/run-bounded.py --timeout SECONDS -- <command>`.
- **Background jobs are bounded at launch and watched.** Every
  `run_in_background` call carries `run-bounded.py` and closes stdin
  (`</dev/null` for CLIs): a hung process never exits, so its exit notification
  never fires (2026-12-05, a valgrind client blocked on stdin cost two hours).
  A job expected to run past ~10 minutes gets a Monitor watchdog on its
  progress file; an auto-backgrounded call is inspected at once, never waited
  on. Progress goes to a flushed log, not a buffered pipe.
- **A dispatch enters through the worker wrapper, not the binary.** `cdx` is
  `with_proxy codex` over 127.0.0.1:10808 (`grk` = `with_proxy grok`,
  `mst` = `with_proxy vibe`); the bare binary drops the proxy and is a silent
  semantic downgrade, not a cosmetic slip (2026-12-05: a bare `codex exec`
  died on workspace routing timeouts; the mod now refuses one).

## Diagnosis, short form

- **Picking targets.** Pick from the bottom-up microbench ratio, not a
  sampler's loudest leaf; decompose a composite before attributing it.
- **Old findings.** Re-probe an audit finding before acting on it; findings
  age.
- **Safety claims.** One green counter-probe does not falsify a safety claim;
  read the code path. A dangling citation may be a truncated write; check
  the log tail.
- **Repairs.** A repair that closes the instances seen recurs as the class;
  the class-wide falsifier is rum against rum. A reading is not a verdict: a
  row settled only by argument is an open obligation.
- **Shape.** Green measurements do not cover shape; grep the diff for
  `unreachable!`/`expect` on states the types allow, duplicated bodies, new
  warnings and file sizes. List every caller of a function whose duty moved.
- **Worker evidence.** A worker's gate is worth only what its sandbox can
  run. Gate from code and reruns; require copied verdict lines.
- **Noise.** If untouched controls move as much as the target, that is the
  noise floor. Say plainly when a gate was not rerun, and why.
- **Hot recursive frames.** Move locals, not control flow; stack bytes per
  level are the depth contract; put the check where the growth is.

## Pointers

- `AGENTS.md`: the operational first stop.
- `TODO.md`: active work only, under 150 lines; its `## Standing engineering
  debt` section is read by a test and must keep its exact heading and the two
  pinned phrases.
- `CHANGELOG.md`: release notes.
- `~/.claude/projects/-home-remi-dev-rum/memory/`: cross-session memory;
  `MEMORY.md` is the index.
