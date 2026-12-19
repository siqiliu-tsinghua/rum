# rum-director (a Claude Code mod)

The director's session discipline for this repository, as Claude Code hooks.
Outside the rum repository every hook passes through.

- **Dual-agent iron rule (user ruling 2026-12-19).** The subscription worker
  writes the first draft (implementation, tests, local verification) and the
  director independently reviews and gates it; design, implementation, tests
  and decisions all require the second agent. No single agent authors and
  self-approves a line. Director-as-primary with worker-as-reviewer is only
  an explicit user-approved remediation audit, never the normal division;
  cost and size never override this rule.

- **Dispatch guard.** A worker dispatch (`scripts/dispatch-worker.sh <prompt>
  <log>`, `cdx exec`, `grk exec`, `mst exec`)
  must be its own Bash call with `run_in_background: true`: not chained,
  piped or `&`-detached. `DRY_RUN=1` is exempt. The worker entry is the
  wrapper function, never the binary: `cdx` is `with_proxy codex` over
  127.0.0.1:10808, so a bare `codex exec` is refused — it silently drops the
  proxy (2026-12-05: it died on workspace routing timeouts in four minutes).
  The dispatcher is matched only where a command starts (after any
  `VAR=value` assignments and a runner such as `bash`), so a `grep` or a
  `git add` naming it passes. The 2026-11-30 overhaul retired
  `scripts/dispatch-brief.sh`; a path naming it is no longer a dispatch.
  This replaces the old `.claude/hooks/guard-dispatch.py`, which had not been
  wired since the move to Linux.
- **Background guard.** Every other `run_in_background` Bash call must be
  wrapped in `scripts/run-bounded.py --timeout` and must redirect stdin
  (`</dev/null` for a CLI). A hung job never exits, so its completion notice
  never fires and the session can wait unbounded; 2026-12-05 a valgrind
  client blocked on the inherited socket stdin for two hours. Dispatches are
  exempt (their own guard and wrapper cover them); `ALLOW_UNBOUNDED=1` is the
  escape.
- Every guard ignores heredoc bodies: a commit message is text, not commands.
  It also ignores quoted text (a grep pattern naming the dispatcher), except
  the body of a shell's `-c`, which is a command.
- **Commit guard**, before `git commit` runs: staging and committing are
  separate Bash calls (no `git add … && git commit`, no `commit -a`), so the
  guard reads the final staged set. The 2026-11-30 direct workflow retired the
  brief and handoff-file requirements: a source commit needs neither a brief
  nor a `TODO.md` update.
- **Compaction after every commit.** When the turn that committed ends with
  the context at 200,000 tokens or more, the mod compacts
  (`$.session.compact`) with handoff instructions naming the harness summary,
  `TODO.md` and the memory index as the authoritative records. If a new turn
  has already started, it retries at that turn's end. The owed compaction is
  kept in `$.state` (`types/index.d.ts`), not in a module variable: an edit
  to the mod reloads it at the turn end and cancels its timers, and the
  reloaded copy's `session.start` schedules the compaction again.
- **Cleanup after every commit.** A commit that moved HEAD schedules
  `python3 -B scripts/clean-temp.py --post-commit` (bounded at 300 s; it
  skips while cargo/rustc/dispatch run, and the next commit retries). It
  keeps the newest two port-gate receipt trees and the newest worker
  dispatch. Older verdict-bearing receipts lose only their regenerable
  `plain/`, `sim/`, `target-plain/` and `target-sim/` copies; `log/`, `id/`,
  `repair/` and verdict files stay. Older delivered worker trees lose
  `probe/`, `bench-base/`, `bench-new/` and Cargo caches. Free-space valves:
  below 120 GiB keep one gate tree, below 60 GiB none beyond the running
  one. A gate with no verdict and every sealed evidence path are never
  touched. Reports append to `.temp/logs/clean-temp-postcommit.log`. (Added
  2026-12-14 after the P8 gate filled `/home`; the old manual-only script let
  19 gate receipt trees accumulate 644 GiB.)
- **Every other compaction** (manual, automatic, precomputed) gets the same
  instructions.
- The status line shows the context size after each turn.

Loading: `CLAUDE_CODE_PLUGIN_DIRS` in the `env` block of `~/.claude/settings.json`
names this folder (a project's settings cannot set it).

Checks: `claude plugin validate tools/claude-mod/rum-director` and
`claude plugin test tools/claude-mod/rum-director`.
