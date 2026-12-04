#!/usr/bin/env bash
# Dispatch a prompt to the cdx worker (Codex through the 127.0.0.1:10808 proxy).
#
#   scripts/dispatch-worker.sh <prompt-file> <log-file>
#
# The prompt file is fed to `codex exec` on stdin; the header and the run go to
# the log. A worker dispatch is one background Bash call, alone and unpiped:
# invoke this script with run_in_background: true (the rum-director mod
# enforces the shape). The script bounds itself with run-bounded.py
# (DISPATCH_TIMEOUT, default 7200 s) and runs inside scripts/memory-scope.sh,
# so the caller needs no wrapper.
#
# Only cdx is supported. The other workers are unavailable (user ruling
# 2026-12-05). cdx is the fish FUNCTION `with_proxy codex`; the bare `codex`
# binary silently drops the proxy and dies on workspace routing timeouts
# (2026-12-05). This script refuses to run unless an interactive shell defines
# the function, so the cdx-for-codex trap cannot recur.
#
# cdx keeps its old treatment: the workspace-write sandbox, no git fence (the
# old dispatcher fenced only the workers without their own sandbox). The
# prompt must tell the worker not to commit, branch or push.
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
prompt=${1:?usage: dispatch-worker.sh <prompt-file> <log-file>}
log=${2:?usage: dispatch-worker.sh <prompt-file> <log-file>}
[[ -s "$prompt" ]] || { echo "error: prompt file is missing or empty: $prompt" >&2; exit 2; }
mkdir -p "$(dirname "$log")"

worker=${CDX_BIN:-cdx}
sandbox=${CDX_SANDBOX:-workspace-write}
memory_max=${DISPATCH_MEMORY_MAX:-16G}
bound=${DISPATCH_TIMEOUT:-7200}
rust_log=${DISPATCH_RUST_LOG:-warn,codex_core=info}
[[ "$worker" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "error: unsafe CDX_BIN value: $worker" >&2; exit 2; }
[[ "$sandbox" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "error: unsafe CDX_SANDBOX value: $sandbox" >&2; exit 2; }
[[ "$memory_max" =~ ^[0-9]+[KMG]$ ]] || { echo "error: DISPATCH_MEMORY_MAX must look like 16G" >&2; exit 2; }
[[ "$bound" =~ ^[1-9][0-9]*$ ]] || { echo "error: DISPATCH_TIMEOUT must be seconds" >&2; exit 2; }

# Resolve the wrapper as a shell FUNCTION. A command named cdx must not stand
# in for it: the bare binary drops the proxy.
shell=
for candidate in "${BRIEF_SHELL:-}" "$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7)" "${SHELL:-}" fish zsh bash; do
  [[ -n "$candidate" ]] || continue
  command -v "$candidate" >/dev/null 2>&1 || continue
  case "$(basename "$candidate")" in
    fish)
      "$candidate" -ic "functions -q $worker" </dev/null >/dev/null 2>&1 || continue
      ;;
    bash)
      [[ "$("$candidate" -ic "type -t $worker" </dev/null 2>/dev/null || true)" == function ]] || continue
      ;;
    zsh)
      "$candidate" -ic "whence -w $worker" </dev/null 2>/dev/null | grep -q ': function' || continue
      ;;
    *)
      continue
      ;;
  esac
  shell=$candidate
  break
done
if [[ -z "$shell" ]]; then
  echo "error: no shell defines '$worker' as a function; refusing to run a bare codex binary" >&2
  echo "hint:  cdx is 'with_proxy codex' over 127.0.0.1:10808" >&2
  exit 1
fi

scope_unit="dispatch-cdx-$(date +%Y%m%d-%H%M%S)-$$"
scope=("$repo_root/scripts/memory-scope.sh" "$scope_unit" "$memory_max")
cmd="cd '$repo_root' && $worker exec -s $sandbox -"

{
  echo "# dispatch: worker=$worker prompt=$prompt started=$(date -Is)"
  echo "# command: $shell -ic \"$cmd\""
  echo "# rust-log: $rust_log"
  echo "# memory-scope: $scope_unit MemoryMax=$memory_max"
  echo "# bound: ${bound}s (scripts/run-bounded.py)"
} > "$log"

echo "dispatch: $worker via $shell, sandbox=$sandbox, scope=$scope_unit, bound=${bound}s"
echo "log: $log"

if [[ "${DRY_RUN:-0}" == "1" ]]; then
  echo "DRY_RUN: not dispatching"
  echo "would run: ${scope[*]} $shell -ic \"$cmd\""
  exit 0
fi

"$repo_root/scripts/memory-scope.sh" "${scope_unit}-probe" "$memory_max" true 2>/dev/null \
  || { echo "error: cannot create a memory scope (systemd-run --user); nothing dispatched" >&2; exit 1; }

export RUST_LOG="$rust_log"
set +e
"$repo_root/scripts/run-bounded.py" --timeout "$bound" -- \
  "${scope[@]}" "$shell" -ic "$cmd" < "$prompt" >> "$log" 2>&1
rc=$?
set -e
echo "# exit: rc=$rc at $(date -Is)" >> "$log"
echo "exit: $rc"
exit "$rc"
