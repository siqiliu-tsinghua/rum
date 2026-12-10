#!/usr/bin/env bash
# Dispatch a prompt to a worker: cdx (Codex) or pi (the pi coding harness),
# both through the 127.0.0.1:10808 proxy.
#
#   scripts/dispatch-worker.sh <prompt-file> <log-file>
#   DISPATCH_WORKER=pi scripts/dispatch-worker.sh <prompt-file> <log-file>
#
# The prompt file is fed to the worker on stdin; the header and the run go to
# the log. A worker dispatch is one background Bash call, alone and unpiped:
# invoke this script with run_in_background: true (the rum-director mod
# enforces the shape). The script bounds itself with run-bounded.py
# (DISPATCH_TIMEOUT, default 7200 s) and runs inside scripts/memory-scope.sh,
# so the caller needs no wrapper.
#
# Only cdx and pi are supported. Each is a fish FUNCTION wrapping the binary
# in the proxy: cdx = `with_proxy codex`, pi = `with_proxy pi`. The bare
# binaries silently drop the proxy (2026-12-05: a bare `codex exec` died on
# workspace routing timeouts), so this script resolves the function and
# refuses to run without it.
#
# cdx keeps its old treatment: the workspace-write sandbox, no git fence (the
# sandbox is the fence). pi has no built-in sandbox — its tools run with the
# account's permissions — so this script fences git itself for pi: a refusing
# `git` shim goes first on the worker's PATH and every attempt is logged to
# <log>.git-attempts with its parent command (the retired dispatcher's kimi
# fence). It stops PATH lookups, which is what an agent's `git status` is; an
# absolute /usr/bin/git still gets through. The prompt must tell the worker
# not to commit, branch or push either way.
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
prompt=${1:?usage: dispatch-worker.sh <prompt-file> <log-file>}
log=${2:?usage: dispatch-worker.sh <prompt-file> <log-file>}
[[ -s "$prompt" ]] || { echo "error: prompt file is missing or empty: $prompt" >&2; exit 2; }
mkdir -p "$(dirname "$log")"

worker=${DISPATCH_WORKER:-${CDX_BIN:-cdx}}
case "$worker" in
  cdx)
    sandbox=${CDX_SANDBOX:-workspace-write}
    [[ "$sandbox" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "error: unsafe CDX_SANDBOX value: $sandbox" >&2; exit 2; }
    verb="exec -s $sandbox -"
    hint="cdx is 'with_proxy codex' over 127.0.0.1:10808"
    ;;
  pi)
    sandbox=none
    verb="-p"
    hint="pi is 'with_proxy pi' over 127.0.0.1:10808"
    ;;
  *)
    echo "error: unknown DISPATCH_WORKER '$worker' (supported: cdx, pi)" >&2
    exit 2
    ;;
esac
memory_max=${DISPATCH_MEMORY_MAX:-16G}
bound=${DISPATCH_TIMEOUT:-7200}
rust_log=${DISPATCH_RUST_LOG:-warn,codex_core=info}
if [[ "$worker" == pi ]]; then
  rust_note="n/a (pi; RUST_LOG is exported but unused)"
else
  rust_note=$rust_log
fi
[[ "$worker" =~ ^[A-Za-z0-9._-]+$ ]] || { echo "error: unsafe DISPATCH_WORKER value: $worker" >&2; exit 2; }
[[ "$memory_max" =~ ^[0-9]+[KMG]$ ]] || { echo "error: DISPATCH_MEMORY_MAX must look like 16G" >&2; exit 2; }
[[ "$bound" =~ ^[1-9][0-9]*$ ]] || { echo "error: DISPATCH_TIMEOUT must be seconds" >&2; exit 2; }

# Resolve the wrapper as a shell FUNCTION. A command named cdx/pi must not
# stand in for it: the bare binary drops the proxy.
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
  echo "error: no shell defines '$worker' as a function; refusing to run a bare worker binary" >&2
  echo "hint:  $hint" >&2
  exit 1
fi

# The git fence for workers with no sandbox of their own (pi). PATH is set
# here, in bash, which also clears bash's command hash.
install_git_fence() {
  fence_dir="$repo_root/.temp/worker-fence/bin"
  git_attempts="$log.git-attempts"
  mkdir -p "$fence_dir"
  cat > "$fence_dir/git" <<'EOF'
#!/bin/sh
# Written by scripts/dispatch-worker.sh: a dispatched worker must not run git.
printf '%s\t%s\tgit %s\n' "$(date -Is)" "$(ps -o args= -p "$PPID" 2>/dev/null)" "$*" \
  >> "${WORKER_GIT_FENCE_LOG:-/dev/null}"
echo "git: refused - the director owns git; a dispatched worker must not run it" >&2
exit 1
EOF
  chmod +x "$fence_dir/git"
  export WORKER_GIT_FENCE_LOG="$git_attempts"
  export PATH="$fence_dir:$PATH"
  if [[ "$(command -v git)" != "$fence_dir/git" ]]; then
    echo "error: the git fence is not first on PATH" >&2
    exit 1
  fi
  echo "git-fence: $fence_dir/git (attempts -> $git_attempts)"
}

# The dispatch shell's rc file could put something ahead of the shim.
check_git_fence_in_dispatch_shell() {
  local seen_git
  seen_git=$("$shell" -ic 'command -v git' </dev/null 2>/dev/null | tail -n 1 || true)
  if [[ "$seen_git" != "$fence_dir/git" ]]; then
    echo "error: in $shell the git fence is not first on PATH (got '$seen_git')" >&2
    exit 1
  fi
}

fence_note=none
if [[ "$worker" == pi ]]; then
  install_git_fence
  check_git_fence_in_dispatch_shell
  fence_note="$fence_dir/git (attempts -> $git_attempts)"
fi

scope_unit="dispatch-$worker-$(date +%Y%m%d-%H%M%S)-$$"
scope=("$repo_root/scripts/memory-scope.sh" "$scope_unit" "$memory_max")
cmd="cd '$repo_root' && $worker $verb"

{
  echo "# dispatch: worker=$worker prompt=$prompt started=$(date -Is)"
  echo "# command: $shell -ic \"$cmd\""
  echo "# sandbox: $sandbox"
  echo "# git-fence: $fence_note"
  echo "# rust-log: $rust_note"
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
