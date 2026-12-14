import { expect, mock, test } from 'claude-code/testing'
import type { TestBody } from 'claude-code/testing'
import { backgroundProblems, dispatchProblems, isCommit, stagingProblem } from '../hooks/register.ts'

test('a dispatch must be one background call, alone', () => {
  expect(dispatchProblems('cdx exec -s workspace-write -', true)).toEqual([])
  expect(dispatchProblems('DRY_RUN=1 cdx exec --help && ls', false)).toEqual([])
  expect(dispatchProblems('cdx exec -s workspace-write - 2>&1 < /dev/null', true)).toEqual([])
  expect(dispatchProblems('git commit -q && cdx exec -s workspace-write -', true).length).toBe(1)
  expect(dispatchProblems('cdx exec -s workspace-write - | tee x.log', true).length).toBe(1)
  expect(dispatchProblems('cdx exec -s workspace-write - &', true).length).toBe(1)
  expect(dispatchProblems('cdx exec -s workspace-write -', false).length).toBe(1)
  expect(dispatchProblems('scripts/dispatch-worker.sh .temp/b.md .temp/d.log', true)).toEqual([])
  expect(dispatchProblems('scripts/dispatch-worker.sh .temp/b.md .temp/d.log', false).length).toBe(1)
  expect(dispatchProblems('git commit -q && scripts/dispatch-worker.sh .temp/b.md .temp/d.log', true).length).toBe(1)
  expect(dispatchProblems('ls -la', false)).toEqual([])
})

test('the dispatcher is matched where a command starts, not as an argument', () => {
  expect(dispatchProblems('grep -n dispatch-worker scripts/README.md', false)).toEqual([])
  expect(dispatchProblems('git add scripts/dispatch-worker.sh', false)).toEqual([])
  expect(dispatchProblems('bash scripts/dispatch-worker.sh .temp/b.md .temp/d.log', false).length).toBe(1)
  expect(dispatchProblems('grep -n CDX_FORK cdx exec', false)).toEqual([])
  expect(dispatchProblems('git add cdx exec', false)).toEqual([])
  expect(dispatchProblems('sed -n 1,40p cdx exec | head', false)).toEqual([])
  expect(dispatchProblems('echo "cdx exec"', false)).toEqual([])
  expect(dispatchProblems("git commit -q -F - <<'EOF'\ncdx exec -s workspace-write -\nEOF", false)).toEqual([])
  expect(dispatchProblems('CDX_FORK=abc GRK_RESUME=1 cdx exec -s workspace-write -', true)).toEqual([])
  expect(dispatchProblems("bash -c 'cdx exec -s workspace-write -'", false).length).toBe(1)
  expect(dispatchProblems('ls && ./cdx exec -s workspace-write -', true).length).toBe(1)
  expect(dispatchProblems('x=$(cdx exec -s workspace-write -)', false).length).toBe(1)
  expect(dispatchProblems('cdx exec -s workspace-write x', false).length).toBe(1)
})

test('a dispatch goes through the wrapper function, not the bare binary', () => {
  const bare = "scripts/run-bounded.py --timeout 7200 -- fish -c 'codex exec -s workspace-write -' < .temp/b.md > .temp/d.log 2>&1"
  expect(dispatchProblems(bare, true).length).toBe(1)
  expect(dispatchProblems('codex exec --help', false).length).toBe(2)
  expect(dispatchProblems('DRY_RUN=1 codex exec --help', false)).toEqual([])
  expect(dispatchProblems('grep "codex exec" log', false)).toEqual([])
  expect(dispatchProblems('echo codex exec', false)).toEqual([])
  const wrapped = "scripts/run-bounded.py --timeout 7200 -- fish -c 'cdx exec -s workspace-write -' < .temp/b.md > .temp/d.log 2>&1"
  expect(dispatchProblems(wrapped, true)).toEqual([])
})

test('the run-bounded cdx dispatch shape is recognised', () => {
  const dispatch = "scripts/run-bounded.py --timeout 21600 -- fish -c 'cdx exec -s workspace-write -' < .temp/b.md > .temp/d.log 2>&1"
  expect(dispatchProblems(dispatch, true)).toEqual([])
  expect(dispatchProblems(dispatch, false).length).toBe(1)
  expect(dispatchProblems(`cd /r && ${dispatch}`, true).length).toBe(1)
  expect(dispatchProblems("grep 'cdx exec' log", false)).toEqual([])
})

test('a background job is bounded and its stdin is closed', () => {
  expect(backgroundProblems('cargo build', true).length).toBe(2)
  expect(backgroundProblems('cargo build', false)).toEqual([])
  expect(backgroundProblems('python3 scripts/run-bounded.py --timeout 600 -- cargo build </dev/null', true)).toEqual([])
  expect(backgroundProblems('python3 scripts/run-bounded.py --timeout 600 -- cargo build', true).length).toBe(1)
  expect(backgroundProblems('cargo build </dev/null', true).length).toBe(1)
  expect(backgroundProblems('ALLOW_UNBOUNDED=1 cargo build', true)).toEqual([])
  expect(backgroundProblems('DRY_RUN=1 cargo build', true)).toEqual([])
  // A quoted mention is an argument, not a wrapper or a redirect.
  expect(backgroundProblems("grep 'run-bounded.py' x", true).length).toBe(2)
  // A dispatch keeps its own guard and its run-bounded shape.
  const dispatch = "scripts/run-bounded.py --timeout 21600 -- fish -c 'cdx exec -s workspace-write -' < .temp/b.md > .temp/d.log 2>&1"
  expect(backgroundProblems(dispatch, true)).toEqual([])
  expect(backgroundProblems('cdx exec -s workspace-write -', true)).toEqual([])
})

test('quoted text starts no command; the body of -c does', () => {
  expect(dispatchProblems('grep -n "AT_COMMAND\\|BARE_CODEX" register.ts | head', false)).toEqual([])
  expect(dispatchProblems('grep -n -E "WORKER|worker=|grk\\)" hooks/register.ts | head -20; ls', false)).toEqual([])
  expect(dispatchProblems("grep -c 'x|cdx exec' log", false)).toEqual([])
  expect(dispatchProblems('grep "a\\"|codex exec" f', false)).toEqual([])
  expect(dispatchProblems("bash -c 'cdx exec -s workspace-write -'", false).length).toBe(1)
  expect(dispatchProblems("fish -c 'cdx exec -s workspace-write -'", false).length).toBe(1)
  expect(dispatchProblems('sh -c "ls; cdx exec -s workspace-write -"', true).length).toBe(1)
  expect(dispatchProblems("/bin/bash -lc 'cdx exec -s workspace-write -'", false).length).toBe(1)
  expect(isCommit('git log --grep "x; git commit"')).toBe(false)
  expect(stagingProblem('git commit -q -m "then git add the rest"')).toBeUndefined()
})

test('a commit is recognised where a command starts, not inside text', () => {
  expect(isCommit('git commit -q -F - <<EOF\nmsg\nEOF')).toBe(true)
  expect(isCommit('cd /home/remi/dev/rum && git commit -q -F -')).toBe(true)
  expect(isCommit('git -C /x commit -m y')).toBe(true)
  expect(isCommit('echo "git commit"')).toBe(false)
  expect(isCommit('git commit-tree abc')).toBe(false)
  expect(isCommit('git log --oneline')).toBe(false)
  expect(isCommit("cat > x.sh <<'EOF'\ngit commit -m y\nEOF")).toBe(false)
})

test('staging and committing are separate calls', () => {
  expect(stagingProblem('git commit -q -F -')).toBeUndefined()
  expect(stagingProblem('git add TODO.md && git commit -q -F -')).toBeDefined()
  expect(stagingProblem('git commit -am "x"')).toBeDefined()
  expect(stagingProblem('git commit --all -m x')).toBeDefined()
  expect(stagingProblem("git commit -q -F - <<'EOF'\nstage with git add first\nEOF")).toBeUndefined()
})

// The world beneath the plugin: a repository whose answers each test sets.
type World = {
  staged: string[]
  heads: string[]
  unpushed: number
  tokens: number
  tokensLater?: number
  calls: string[]
}

function world(overrides: Partial<World> = {}): World {
  return {
    staged: ['docs/x.md'],
    heads: ['aaaaaaaa1111 1000', 'bbbbbbbb2222 2000'],
    unpushed: 0,
    tokens: 250_000,
    calls: [],
    ...overrides,
  }
}

function seat(on: Parameters<TestBody>[1], w: World) {
  // HEAD is the first entry until the commit runs beneath the plugin, then the last.
  let committed = false
  on('session.root', () => ({ value: '/repo' }))
  on('fs.exists', () => ({ value: true }))
  let usageCalls = 0
  on('session.usage', () => {
    const tokens = usageCalls++ === 0 ? w.tokens : (w.tokensLater ?? w.tokens)
    return { value: { startedAt: 0, context: { tokens, window: 1_000_000, percent: tokens / 10_000 }, rateLimits: [], cost: { usd: 0 } } }
  })
  on('process.run', (_, e) => {
    const argv = (e as { argv: readonly string[] }).argv
    const line = argv.join(' ')
    w.calls.push(line)
    const ok = (stdout: string) => ({ value: { exitCode: 0, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false } })
    if (line.startsWith('git diff --cached --name-only')) return ok(w.staged.join('\n') + '\n')
    if (line.startsWith('git log -1')) {
      const head = (committed ? w.heads.at(-1) : w.heads[0]) ?? ''
      return ok(head + '\n')
    }
    if (line.startsWith('git rev-list --count @{upstream}..HEAD')) return ok(`${w.unpushed}\n`)
    return ok('')
  })
  on('tool.call', () => {
    committed = true
    return { result: {} }
  })
  on('turn.complete', () => ({ text: 'done' }))
  on('ui.status', () => ({ value: undefined }))
  on('ui.toast', () => ({ value: undefined }))
}

test('a dispatch chained after a commit is refused', async ($, on) => {
  const w = world()
  seat(on, w)
  const ran = await $.tool.call({ tool: 'Bash', command: 'git commit -q -F - && cdx exec -s workspace-write -', run_in_background: true })
  expect(String(ran.deny)).toMatch(/dispatch guard/)
})

test('a commit with git add in the same call is refused', async ($, on) => {
  seat(on, world())
  const ran = await $.tool.call({ tool: 'Bash', command: 'git add TODO.md && git commit -q -F -' })
  expect(String(ran.deny)).toMatch(/stage in its own Bash call/)
})

test('a source commit without TODO.md or a brief goes through (direct workflow)', async ($, on) => {
  seat(on, world({ staged: ['crates/rum-runtime/src/a.rs'] }))
  const ran = await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  expect(ran.deny).toBeUndefined()
})

test('a commit while the previous one is unpushed is refused', async ($, on) => {
  seat(on, world({ unpushed: 1 }))
  const ran = await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  expect(String(ran.deny)).toMatch(/1 commit\(s\) ahead of its upstream/)
})

test('a dispatch is refused until HEAD is pushed, and goes through after', async ($, on) => {
  const w = world({ unpushed: 2 })
  seat(on, w)
  const refused = await $.tool.call({ tool: 'Bash', command: 'cdx exec -s workspace-write -', run_in_background: true })
  expect(String(refused.deny)).toMatch(/push guard: HEAD is 2 commit/)
  w.unpushed = 0
  const ran = await $.tool.call({ tool: 'Bash', command: 'cdx exec -s workspace-write -', run_in_background: true })
  expect(ran.deny).toBeUndefined()
})

test('a dry-run dispatch is not held by the push guard', async ($, on) => {
  seat(on, world({ unpushed: 3 }))
  const ran = await $.tool.call({ tool: 'Bash', command: 'DRY_RUN=1 cdx exec -s workspace-write -', run_in_background: true })
  expect(ran.deny).toBeUndefined()
})

test('a commit schedules the post-commit cleanup once', async ($, on) => {
  const clock = mock.clock(on)
  const w = world()
  seat(on, w)
  await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  await clock.advance(600)
  expect(
    w.calls.filter(c => c === 'python3 -B scripts/clean-temp.py --post-commit').length,
  ).toBe(1)
})

test('a failed commit does not schedule the cleanup', async ($, on) => {
  const clock = mock.clock(on)
  const w = world({ heads: ['aaaaaaaa1111 1000'] })
  seat(on, w)
  await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  await clock.advance(600)
  expect(
    w.calls.some(c => c === 'python3 -B scripts/clean-temp.py --post-commit'),
  ).toBe(false)
})

const TURN = { answer: 'done', durationMs: 1, isAborted: false, turnId: 't1', reason: 'answer' } as const

test('a commit above the floor compacts at the turn end with the handoff instructions', async ($, on) => {
  const clock = mock.clock(on)
  const w = world()
  seat(on, w)
  const compacted: (string | undefined)[] = []
  on('session.compact', (_, e) => {
    compacted.push(e.instructions)
    return { messages: [{ role: 'user', text: 'summary', toolUses: [] }], tokensBefore: 250_000, tokensAfter: 70_000 }
  })
  await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  await $.turn.complete(TURN)
  expect(compacted.length).toBe(0)
  await clock.advance(600)
  expect(compacted.length).toBe(1)
  expect(String(compacted[0])).toMatch(/Director handoff/)
  expect(String(compacted[0])).toMatch(/TODO\.md/)
})

test('a commit below the floor does not compact', async ($, on) => {
  const clock = mock.clock(on)
  seat(on, world({ tokens: 150_000 }))
  let compacted = 0
  on('session.compact', () => {
    compacted += 1
    return { messages: [{ role: 'user', text: 'summary', toolUses: [] }] }
  })
  await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  await $.turn.complete(TURN)
  await clock.advance(600)
  expect(compacted).toBe(0)
})

test('a failed commit (head unchanged) does not compact', async ($, on) => {
  const clock = mock.clock(on)
  seat(on, world({ heads: ['aaaaaaaa1111 1000'] }))
  let compacted = 0
  on('session.compact', () => {
    compacted += 1
    return { messages: [{ role: 'user', text: 'summary', toolUses: [] }] }
  })
  await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  await $.turn.complete(TURN)
  await clock.advance(600)
  expect(compacted).toBe(0)
})

test('a compaction that another instance already made is not repeated', async ($, on) => {
  const clock = mock.clock(on)
  seat(on, world({ tokens: 250_000, tokensLater: 70_000 }))
  let compacted = 0
  on('session.compact', () => {
    compacted += 1
    return { messages: [{ role: 'user', text: 'summary', toolUses: [] }] }
  })
  await $.tool.call({ tool: 'Bash', command: 'git commit -q -F -' })
  await $.turn.complete(TURN)
  await clock.advance(600)
  expect(compacted).toBe(0)
})

test('a compaction an earlier copy left owed is made after a reload', async ($, on) => {
  // What the copy before the reload stored stays; its timer did not.
  const clock = mock.clock(on)
  seat(on, world())
  let seeded = false
  on('state.get', (_, e, next) => {
    if (seeded || e.key !== 'pending') return next(e)
    seeded = true
    return { value: { value: { hash: 'abcd1234' }, version: 1 } }
  })
  on('session.start', (_, e) => ({ cwd: e.cwd }))
  let compacted = 0
  on('session.compact', () => {
    compacted += 1
    return { messages: [{ role: 'user', text: 'summary', toolUses: [] }] }
  })
  await $.session.start({ cwd: '/repo', surface: 'terminal', isInteractive: true })
  await clock.advance(600)
  expect(compacted).toBe(1)
})
