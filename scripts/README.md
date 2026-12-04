# Scripts

Helper scripts for developing and testing `rum`. Run them from the repository
root. Each script also prints usage when run with `--help` or on a bad
invocation.

## Performance and profiling

- `core-language-microbench.sh` — the `rum`-vs-`rum` language-performance A/B.
  Runs a labeled workload and writes per-label `timings.tsv`; run it on two
  builds and compare. It measures with in-kernel `AbsoluteTiming` backed by
  Rust's monotonic `Instant`, not the wall clock. Run timing gates only on an
  otherwise idle machine and in the normal workspace sandbox.
- `core-memory-microbench.sh` — the `rum`-vs-`rum` memory-baseline A/B. Pass
  `--no-rss` in sandboxes that deny `peak-rss.py`'s process probes; Rum's
  memory proxies and any enabled allocation count/byte/peak-live profile are
  still recorded, while the RSS columns remain empty.
- `peak-rss.py` — run a command and report its peak RSS in bytes, reading
  `getrusage` rather than depending on which `time` the host ships.
- `sample-self-time.py` — compute per-function self-time from macOS `sample`
  call-graph output. macOS only: there is no Linux producer for this format.
- `sample-attribute-callers.py` — attribute a target leaf symbol's samples to its
  nearest interesting callers.
- `probe-build.py` — content-addressed probe builds: one assembled tree at one
  stable absolute path, reused when the tree, toolchain and flags hash match;
  measurements are never reused, and one arm per round is rebuilt with
  `--force` as a sha256 spot-check (user ruling 2026-11-07).
- `perf-panel.py` — rum-vs-rum instruction panels: `arms` builds two arms at
  one source path, `panel --engine cli` walks the labels in
  `tools/perf-panel/labels.json` (perf instruction slopes at N and 2N),
  `summary`, `attr` (callgrind attribution), `pathcal`/`structure`. The
  campaign `resume` engine needs `tools/perf-panel/harness`, which was not
  restored (2026-12-05); the cli engine is complete.

## Worker dispatch and workspace hygiene

- `dispatch-worker.sh` — dispatch a prompt to the cdx worker. `cdx` is the
  interactive-shell function `with_proxy codex` over 127.0.0.1:10808; the
  script refuses a bare codex binary. Only cdx is supported (2026-12-05). It
  feeds the prompt on stdin, runs under `memory-scope.sh` and its own
  `run-bounded.py` bound (`DISPATCH_TIMEOUT`, default 7200 s). Invoke it as one
  background Bash call; the rum-director mod enforces that shape.
- `clean-temp.py` — prune `.temp/` after a commit and push (dry-run by
  default, `--apply` deletes; `./target` is kept entirely). Deletion is
  allowlist-based: only Cargo `target*` caches outside sealed evidence and
  live roots are removed, never records. `docs/dev/preserved-evidence.txt`
  is authoritative (`brief-N`, `gate-N`, `gate-cN`, `path:<rel>`); a listed
  entry that is missing is a hard failure, in the dry-run too (ruling 858).
  Unregistered campaign-era roots are reported as RULING and left untouched
  until the user adjudicates them.

## Test and run safety

- `run-bounded.py` — run a command under a wall-time bound, killing its whole
  process group on timeout. Use it for anything that may run long or spawn
  children.
- `guarded-test-run.sh` — run a command under a resource (RSS) watchdog that kills
  it before it can threaten the machine.

## Jupyter adapter (optional)

- `rum-jupyter-home.sh` — manage a local Jupyter home for the development kernel.
- `write-rum-jupyter-kernelspec.sh` — write a kernelspec for the `rum` kernel.
- `smoke-rum-jupyter.sh` — a quick end-to-end Jupyter smoke check.
- `rum-jupyter-kernel-smoke.py` — `jupyter_client` smoke tests for the kernel.
- `rum-jupyter-browser-smoke.py` — a headless JupyterLab browser smoke check.

