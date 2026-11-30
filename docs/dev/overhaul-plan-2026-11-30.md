# `rum` 项目脱困与整改执行方案（v2，已对照仓库实测修订）

本方案面向 [siqiliu-tsinghua/rum](https://github.com/siqiliu-tsinghua/rum)（基准提交 [d676c334](https://github.com/siqiliu-tsinghua/rum/commit/d676c334)，2026-11-28；写本版时远端 HEAD 仍是它），可直接交给 Antigravity CLI 分阶段执行。文中所有数字、路径、行号都已在 `d676c334` 的本地克隆上核对过；凡是依赖本机环境的结论都单独注明。

**核心原则：先改流程与规则文档、清除无用过程文档（Phase 1），再做代码拆弹（Phase 2），随后收尾发 `v0.3.0`（Phase 3），最后由用户决定 `v0.4` 的挂起架构（Phase 4）。** 切忌在旧 [`CLAUDE.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/CLAUDE.md) 规则生效时直接让 agent 动代码。

**本轮验收口径（重要）：** 本仓库在任何机器上都不是全绿的（作者自己的 director 机器上，HEAD 的记录是 4,553 passed / 16 failed / 71 ignored，见 [3ded6ae3](https://github.com/siqiliu-tsinghua/rum/commit/3ded6ae3) 的提交说明）。所以本方案所有“测试通过”的要求，一律改为 **“相对附录 B 的基线不新增失败”**，不要求全绿，也不要去追附录 B 里的那些红项。

## Phase 1：开发文档整改与无用文档清除（最高优先级）

### 1.1 废除并替换 `CLAUDE.md` 中的五条“失控条款”

以下条款叠加，是 `v0.2.0` 之后产生 1,382 个提交（`git rev-list --count v0.2.0..HEAD`）、三层嵌套（主线 → 保留线 → 挂起续接分支，见 [`security-hardening-progress.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/docs/dev/security-hardening-progress.md)）和约 57 MiB 简报文档的直接原因：

| 现行条款（`CLAUDE.md`） | 导致的失控后果 | 替换方案 |
| --- | --- | --- |
| `Pick the best and most correct option; cost arguments do not count.` / `Never score an option down for its size.` | 取消了一切工程 ROI 阻尼，agent 会为极小的边际收益投入数周和数百个 brief | **引入明确预算与止损阈值**：任何方案必须同时评估收益与复杂度成本；规模超过预期 3 倍必须停机由人类重审 |
| `A line, once opened, is finished` … `Present the cost of finishing, never a menu that includes abandonment.` | 即使子线已经严重失控，也禁止 agent 提议止损或砍范围 | **允许并鼓励提出止损选项**：子任务失控或出现更简洁的替代架构时，agent 必须主动给出“止损/降级/换路线”选项 |
| `Do not tag`（`v0.3.0` is considered only once hardening is finished） | 消除了发版节奏的倒逼机制，真实成果被无限期压仓 | **恢复小步发版**：每个版本只绑定明确、有限的验收清单；未完成的长期重构不阻塞发版 |
| `Proof-carrying work gets the complete inventory first … zero-unknown-cases statement` + `ship its falsifier` + 指令斜率门禁 | 把“测试工具本身”做成比被测代码更重的工程，触发 `brief-807` 到 `brief-816` 的元验证官僚化 | **分级验收**：常规功能/修复以行为测试 + “相对基线不新增失败”为准；仅在明确的性能优化任务中运行 microbench，禁止为测试脚手架做 Callgrind 级指令核算 |
| `Plan-first is the default` → design-only brief → review → implementation brief → `rum-report/1` JSON → 每次提交前重写 `.temp/director/state.md` | 84.3% 的提交（1,165/1,382，只改 `docs/` 或根目录 `*.md`）是纯文档提交，`TODO.md` 膨胀到 1.21 MB（1,214,050 字节） | **轻量直做优先**：中小型修复和单模块重构直接改代码、跑测试、提交；仅跨 crate 重大架构变更才写简短设计文档（1–2 页） |

### 1.2 精简版 `CLAUDE.md`（直接替换现有内容）

将 [`CLAUDE.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/CLAUDE.md) 替换为以下精简版本（控制在 80 行以内）：

```markdown
# CLAUDE.md — working rules for `rum`

Read `AGENTS.md` for repo layout, build/test commands, and code conventions.
This file sets engineering judgment and scope-control boundaries.

## Core Principles

- **Reply to the user in Chinese.** Code, commits, and repo docs stay in English.
- **Optimize for shipping a clean, maintainable language kernel — not for
  formal-verification theatre.** Every engineering decision must weigh value
  against complexity and maintenance cost.
- **Keep the repository light.** Do not check in large generated corpora,
  multi-thousand-file oracle trees, or multi-megabyte planning logs.

## Hard Circuit Breakers (Anti-Nesting Rules)

1. **Maximum nesting depth = 2.** If working on Task A reveals prerequisite B,
   and B reveals prerequisite C, **STOP immediately** and ask the user before
   starting C. Never silently open a third layer.
2. **Scope & budget stop.** Before starting a non-trivial task, state a rough
   size estimate (files touched, expected steps). If actual work exceeds 3x the
   estimate or spawns repeated rework (>2 retries on the same step), **STOP**
   and present concrete options — **always including "descope / defer / abandon"**.
3. **No self-referential verification campaigns.** Test rum's documented
   behavior, not the test harness itself. Do not build mutation-testing
   campaigns, multi-role SHA-256 tree seals, or per-instruction Callgrind gates
   unless explicitly requested for a dedicated performance task.
4. **Ship incrementally.** Small, verified improvements should land and release
   rather than waiting for an unbounded hardening arc.

## Engineering Guardrails (Retained)

- **Zero `unsafe`** in `rum-core` and `rum-runtime`.
- **Testing policy** (`AGENTS.md`, `DISCLAIMER.md`): test `rum`'s own
  documented behavior and `rum`-vs-`rum` A/B only. No differential testing
  against third-party engines.
- **Verification gate**: `cargo fmt --check` passes, and `cargo test --workspace
  --no-fail-fast` (or `-p <crate>` for strictly crate-local edits) introduces
  **no new failures versus the recorded baseline** in `TODO.md`
  ("Known environment-dependent test failures"). Do not chase baseline reds
  unless the task is about them. Reproduce a new red at `--test-threads=1`
  before calling it a defect.
- **Resources**: the full suite needs a lot of memory; keep `RUST_TEST_THREADS`
  at or below 8 and wrap long or hang-prone commands in
  `scripts/run-bounded.py --timeout SECONDS -- <command>`.
- **Performance checks**: run `scripts/core-language-microbench.sh` only when
  explicitly optimizing or making major hot-path structural changes. Do not
  block correctness or cleanup work on sub-percent microbench noise.

## Workflow

- For small/medium fixes and refactors: inspect, edit, test, and commit
  directly. Do not create brief documents or JSON reports.
- For major cross-crate architectural changes: write a short (<150 lines)
  design note first and confirm with the user before implementing.
- Keep `TODO.md` under 150 lines (active work only). Its
  `## Standing engineering debt` section is read by a test; see `AGENTS.md`.
```

### 1.3 无用文档与过程产物清除清单

先创建备份分支 `archive/g15-cm-2026-11-28`（见 2.1）。**不要在工作树里再建 `docs/archive/`**，git 历史和备份分支已完整保留。下表每一项都已核对存在，并用 `rg` 确认删除后不会被保留下来的代码、测试或构建脚本引用（剩下的只有注释和文档链接，按 1.5 处理）：

| 路径 | 当前体积（实测） | 处置 | 原因 / 依赖处理 |
| --- | --- | --- | --- |
| `docs/dev/codex/` | 59,855,465 字节（约 57.1 MiB），690 个文件 | `git rm -r` | 历史 brief/amendment/gate 过程产物。唯一的代码引用是 `crates/rum-stdlib/tests/suspension_oracle/ledger/known_losses.rs:4` 和 `inventory/obligations/{known-losses,provenance,class-provenance}.tsv` 里钉住的 `brief-622-g15c1-replaceall-application-tail.md` 路径加哈希。读取它的测试 `obligations_audit_provenance`（`suspension_oracle/obligations/tests.rs:515`）默认是 `#[ignore]`，文件缺失时只报 `PortBlocked`，不会判失败。**本轮不改这些文件**，等 Phase 2.3 或 Phase 4 处理 `suspension_oracle` 时一并去掉 |
| `TODO.md` | 1,214,050 字节 | **重写，不能删除或移走** | `crates/rum-stdlib/src/tests/ownership_graph/host_payload_ledger.rs` 在编译期 `include_str!("../../../../../TODO.md")`，删掉 `rum-stdlib` 的 lib 测试就编不过。重写要求见 1.6 |
| `PROGRESS.md` | 243,518 字节 | 精简或移除 | 没有代码依赖。移除的话要同步修 `README.md:124` 和 `docs/dev/README.md:33` 的链接 |
| `docs/dev/spike-brief-499-a1-symbol-non-copy.patch` | 419,663 字节 | `git rm` | 已否决方案的废弃 patch |
| `docs/dev/director-method.md`、`docs/dev/director-log.md` | 67,448 字节 | `git rm` | 旧 Director 流程规范与日志。同步删掉 `docs/dev/README.md:23-24` 的条目 |
| `docs/dev/preserved-evidence.txt` **和 `scripts/clean-temp.py`** | 2,499 + 10,426 字节 | **两个一起 `git rm`** | `clean-temp.py:47` 硬编码读取 `preserved-evidence.txt`，单删 txt 会让这个脚本坏掉。这个脚本只服务于 `.temp/brief-*` 和 `.temp/director/gate-*` 的 brief 流程。以后清理用 `rm -rf .temp/` 即可（`.temp/` 在 git-ignore 里） |
| `docs/dev/residual-cost-decisions.md`、`docs/dev/lease-delayed-option-rule.md` | 5,631 + 4,215 字节 | `git rm` | 阶段性过程账本，没有代码引用 |
| `docs/dev/security-hardening-progress.md` | 33,694 字节 | **先迁移、再 `git rm`** | 它第 44 行附近的审计状态表（7 项发现 + 3 条威胁模型批评）是唯一的中文汇总。删除前，把仍然 open 的项迁进新 `TODO.md` 的 `## v0.3.0` 一节（内容见 Phase 3.1），已修项不迁 |
| `tools/claude-mod/` | 29,381 字节 | `git rm -r` | 强制 brief/gate/state 交接的 Claude 专用插件。只有被删的 `CLAUDE.md` 旧版引用它 |

**明确保留（不要删）：**
- 根目录：`README.md`、`ARCHITECTURE.md`、`CHANGELOG.md`、`AGENTS.md`、`CLAUDE.md`（精简版）、`DISCLAIMER.md`、`SECURITY.md`、`CONTRIBUTING.md`、`CODE_OF_CONDUCT.md`、`LICENSE`、`TODO.md`（重写版）。
- `docs/` 下的对外与架构契约文档：`docs/guide/`、`docs/reference/`（**`docs/reference/builtins.md` 被 `crates/rum-stdlib/src/tests/builtin_reference_docgen.rs:9` 用 `include_str!` 读取，绝不能删或移动**）、`docs/testing-strategy.md`、`docs/host-embedding-and-hardening.md`、`docs/runtime-evaluation-audit.md`、`docs/lowering-canonical-forms.md`、`docs/code-organization-guidelines.md` 等。
- `docs/dev/` 下的设计文档：`durable-suspension-design.md`、`sealed-scoping-design.md`、`lazy-sequences-design.md`、`profiling.md`、`retention-closure-design.md`、`structured-exceptions-contract.md`、`matcher-flat-optional-contract.md`。
- `scripts/` 下被测试调用的脚本：**`scripts/run-bounded.py`**（被 15 处以上的测试通过子进程调用，例如 `crates/rum-stdlib/tests/typed_slot_census.rs`、`crates/rum-stdlib/src/tests/retention_closure/compiler_oracle/*.rs`）和 **`scripts/check-host-payload-destruction.py`**（被 `crates/rum-host/tests/host_payload_destruction_contract.rs:22` 调用）。

### 1.4 同步微调 `AGENTS.md`

- 保留 [`AGENTS.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/AGENTS.md) 中的核心工程红线：零 `unsafe`、`.rum` 后缀、自有契约测试、模块大小建议、`run-bounded.py` 防孤儿进程（第 91 行附近）。
- 把第 117 行附近的 `Hot-path changes are measured, not asserted` 改为只适用于“显式性能优化或核心热路径大改”，普通 bugfix 不用跑完整 microbench 面板。
- 删除第 8–9 行和第 153–154 行对旧 Codex task-brief 工作流的引用。
- 新增一条说明：`TODO.md` 的 `## Standing engineering debt` 一节被 `host_payload_ledger.rs` 的测试读取，改 `TODO.md` 时不得删掉这一节或其中的两段固定措辞（见 1.6）。
- 新增“验收口径”：相对 `TODO.md` 里记录的基线不新增失败（同 1.2）。

### 1.5 修失效链接（删除后必须做）

用 `rg` 实测，删除后还会指向被删文件的位置：
- `docs/dev/README.md:13`（`./codex/`）、`:23-24`（director-method/log）、`:33`（如果删 `PROGRESS.md`）；
- `docs/README.md:50`（`./dev/codex/`）；
- `README.md:124`（如果删 `PROGRESS.md`）；
- `scripts/README.md`：第 45 行附近的 `docs/dev/codex/` 链接，以及对 `dispatch-brief.sh`、`report.py`、`director-gate.py`、`perf-panel.py`、`clean-temp.py` 的说明（第 43–54 行附近）；
- `docs/dev/matcher-flat-optional-contract.md:6`（链到 `codex/brief-276-flat-optional-respec.md`）、`docs/dev/retention-closure-design.md:4`、`docs/dev/usability-pass/kernel-c-findings.md:815`、`scripts/check-host-payload-destruction.py:78`（注释）。

这些都改成固定在 `d676c334` 的链接，例如 `https://github.com/siqiliu-tsinghua/rum/blob/d676c334/docs/dev/codex/brief-276-flat-optional-respec.md`，或者直接删掉那句话。`crates/rum-stdlib/src/tests/retention_closure/census/tests.rs:167` 的注释提到 `scripts/director-gate.py`，本轮不动 `crates/` 下的注释。

### 1.6 新 `TODO.md` 的硬性要求

1. **必须保留** 二级标题 `## Standing engineering debt`（测试用 `split_once("## Standing engineering debt\n")` 定位，这一节到下一个 `\n## ` 为止）。
2. 这一节里**必须逐字包含**这两段文字（来自 `host_payload_ledger.rs` 的断言 `debt.contains("Deep `Expr` trees") && debt.contains("native stack on drop")`）：
   - `` Deep `Expr` trees ``
   - `native stack on drop`

   保留原条目开头这句话就能同时满足两条：`` - Deep `Expr` trees constructed directly through the Rust API can overflow the native stack on drop. ``（换行位置不能把 `native stack on drop` 拆到两行里。）
3. 锚点 `TODO.md#standing-engineering-debt` 还被 `host_payload_ledger.rs:20` 和 `inventory/host_payload_ledger.tsv` 当作 `owed_by` 字符串使用，所以标题文字不要改。
4. 新增一节 `## Known environment-dependent test failures`，原样放入附录 B 的基线清单。
5. 新增一节 `## v0.3.0`，放 Phase 3.1 的 open 项（替代被删的 `security-hardening-progress.md` 状态表），以及 CHANGELOG/发版。
6. 新增一节 `## Later`，放 Phase 2.4（去掉测试对 `.temp/` 的依赖）和 Phase 3.2 移出的项目。
7. 全文控制在 150 行以内。改完以后跑 `cargo test -p rum-stdlib --lib -- production_host_payload_ledger`，必须通过。

## Phase 2：代码库“拆弹”（剥离 `g15-cm` / `cm740_probe`）

实测：HEAD 上 `crates/` 中 `cm740_probe` 出现 **1,038 次，分布在 149 个文件里**（`git grep -c cm740_probe -- crates`），其中 `crates/rum-runtime/src/lib.rs` 从 20 行涨到 6,479 行（`pub mod cm740_probe` 内联在里面）。`cm740_driven` 分支散布在 146 个文件里，包括正式代码路径，例如 `crates/rum-runtime/src/runtime/suspension/core.rs:562` 的 `begin_input_suspension_cm740_driven`、`rum-stdlib` 的 lazy 列表分发、`crates/rum-jupyter/src/adapter/worker.rs:339`。

在 [2347421e](https://github.com/siqiliu-tsinghua/rum/commit/2347421e)（即 `e66e8531~1`，2026-11-25，纯文档提交）上，`crates/` 中 `cm740_probe` 的出现次数为 **0**。

### 2.1 创建安全备份分支（零风险兜底）

```bash
git checkout main
git branch archive/g15-cm-2026-11-28 HEAD
```

### 2.2 回退污染生产代码的 4 笔提交

`git log --oneline e66e8531~1..HEAD -- crates/` 正好是这 4 笔，全部属于 `g15-cm`（R4 与 D.2 安装），这段区间里没有别的提交动过 `crates/`，所以回退不会丢掉其它工作：
- [3ded6ae3](https://github.com/siqiliu-tsinghua/rum/commit/3ded6ae3)（2026-11-26，D.2 render installed）
- [7b0134f9](https://github.com/siqiliu-tsinghua/rum/commit/7b0134f9)（2026-11-26，brief 805 D.2 package）
- [2415f698](https://github.com/siqiliu-tsinghua/rum/commit/2415f698)（2026-11-25，install R4 package）
- [e66e8531](https://github.com/siqiliu-tsinghua/rum/commit/e66e8531)（2026-11-25，R4 sealed four-role release）

合计 221 个文件、+63,094 / −3,004 行，其中 39 个是这几笔**新增**的文件，这段时间没有删除过文件。

**不要用 `git checkout e66e8531~1 -- crates/`**：它不会删掉之后新增的 39 个文件（例如 `crates/rum-runtime/src/cm740_probe/*.rs`、`crates/rum-stdlib/tests/suspension_oracle/mutations/source_auth/*`），会留下孤儿文件，扫描源码树的测试可能因此误报。改用：

```bash
git restore --source=e66e8531~1 --staged --worktree crates/
```

核验命令（四项都必须满足）：

```bash
grep -rn "cm740_probe" crates/ | wc -l                              # 必须是 0
git diff --name-only --diff-filter=A e66e8531~1 -- crates/ | wc -l  # 必须是 0（没有 e66e8531~1 上不存在的已跟踪文件）
git ls-files --others --exclude-standard crates/ | wc -l            # 必须是 0（没有未跟踪的残留文件）
git diff --stat e66e8531~1 -- crates/ | wc -l                       # 必须是 0（crates/ 与 e66e8531~1 完全一致）
cargo fmt --all -- --check
cargo test --workspace --no-fail-fast    # 判定标准见附录 B：不新增失败
```

**预期结果（已在本地实测）：** 执行完 2.2，再加上 Phase 1 的全部删除和一个满足 1.6 的 `TODO.md`，结果是：`git status` 显示 39 个 D、182 个 M；四项核验全是 0；`cargo fmt --check` 通过；`cargo test --workspace --no-run` 编译通过；`production_host_payload_ledger_is_complete_and_attributed` 和 `builtin_reference_is_in_sync` 都通过。只做 2.2 时的完整测试结果是 **4,312 passed / 21 failed / 65 ignored**（`-j6`、6 个测试线程，约 32 分钟）。失败的都是附录 B 里的项，这些项在 HEAD 上同样失败。**回退不会让测试变绿，也不该指望它变绿。**

### 2.3 进一步清理 `g15-cm` 测试层与官僚脚本（第二轮执行，等用户确认）

`e66e8531~1` 之前还有 3 笔 `g15-cm` 提交动过 `crates/`：CM1 [85fdf7cb](https://github.com/siqiliu-tsinghua/rum/commit/85fdf7cb)、CM2 [f02a214b](https://github.com/siqiliu-tsinghua/rum/commit/f02a214b)、CM3 [23d0e0d9](https://github.com/siqiliu-tsinghua/rum/commit/23d0e0d9)。三笔合计 3,049 个文件、+83,128 / −77 行。`crates/rum-stdlib/tests/suspension_oracle/` 在 HEAD 上有 3,229 个文件、233,288 行。

1. **剥离 CM1–CM3 义务清单与变异测试层**：用 `git diff --name-status 85fdf7cb~1 23d0e0d9 -- crates/` 列出改动。注意它们**不是纯测试改动**，还改了 3 个正式代码文件：`crates/rum-runtime/src/runtime/accounting_mode/bridge.rs`、`accounting_mode/retained.rs`、`model/session.rs`。这 3 个文件要逐个看 diff 再决定，不能整体回退。顺带清掉 `known_losses.rs` 和那几个 TSV 里钉住的 `docs/dev/codex/brief-622...` 路径。
2. **清理只服务于 brief/gate 流程的脚本**（`clean-temp.py` 已在 Phase 1 删除）：
   - 删除：`scripts/campaign-gate.py`、`scripts/director-gate.py`、`scripts/dispatch-brief.sh`、`scripts/report.py`、`scripts/probe-build.py`、`scripts/perf-panel.py`、`tools/perf-panel/`（2,149,312 字节）。这几个文件只互相调用，或者被旧 `CLAUDE.md` 引用，没有测试或构建依赖。
   - 依赖链说明：`report.py` 会调用 `memory-scope.sh`，`director-gate.py`、`dispatch-brief.sh`、`perf-panel.py` 也会调用它。反方向没有依赖，`memory-scope.sh` 不依赖任何被删脚本，所以删掉它的调用方后它照样能单独用。
   - 保留：`scripts/core-language-microbench.sh`、`scripts/core-memory-microbench.sh`、**`scripts/run-bounded.py`**、**`scripts/check-host-payload-destruction.py`**、`scripts/memory-scope.sh`（独立的 cgroup 内存上限工具）、`scripts/guarded-test-run.sh`、`scripts/check-suspension-oracle.sh`（只要 `suspension_oracle` 还在就保留）、`scripts/smoke-rum-jupyter.sh`、`scripts/rum-jupyter-*`、`scripts/write-rum-jupyter-kernelspec.sh`、`scripts/peak-rss.py`、`scripts/sample-*.py`。
   - 同步更新 `scripts/README.md`。
3. **回归**：`cargo fmt --check`，以及 `cargo test --workspace --no-fail-fast` 相对附录 B 不新增失败。另外报告编译时间和测试耗时的变化。

### 2.4 （以后单独做）去掉测试对 `.temp/` 本地产物的依赖

很多测试会读取或写入 git-ignored 的 `.temp/` 下的产物，比如 `.temp/g15-c2/...`、`.temp/brief-776/...`、`.temp/brief-546/...`、`.temp/typed-slot-census/...`；provenance TSV 里也有上千条 `.temp/g15-c2` 的 pin。换一台机器就复现不了，这是附录 B 里多数红项的根源。本轮**不做**，写进 `TODO.md` 的 `## Later`。做的时候按测试逐个处理：改成提交进仓库的小 fixture，改成运行时现场生成，或者标成 `#[ignore]` 的可选审计。

## Phase 3：收割真实成果，发布 `v0.3.0`

`v0.2.0` 之后已经落地的改进（内存上限采样间隙修复 brief 513–515、等待输入时超时被丢掉的修复 brief 510–511 / `40a429df`、原生栈基址 629、放弃请求时的清理 630 B1–B3、测试隔离 633–636、LP01–LP08 逻辑 profiler 等）直接收尾发版，不要继续压仓。

### 3.1 只修安全审计中仍然 open 的项（禁止再开嵌套子线）

来源：brief-413 审计，原文在 [`TODO.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md) 第 11849–11915 行，状态汇总在 [`security-hardening-progress.md:44`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/docs/dev/security-hardening-progress.md) 一带。审计 7 项里，“采样间隙”和“等输入时超时被丢掉”**已修，不要再列**；“进程级符号表”是部分处理，移到 v0.4（见 3.2）。剩下的 open 项：

| 序号 | 任务（审计级别） | 出处 | 范围与完成标准 |
| --- | --- | --- | --- |
| 1 | `rum-jupyter` 手写 JSON 解析没有深度限制（MEDIUM-HIGH） | [`TODO.md:11849`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md#L11849)；[`crates/rum-jupyter/src/json_support.rs:61`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/crates/rum-jupyter/src/json_support.rs#L61)（`parse_value` / `parse_object` / `parse_array` 互相递归） | 在 `json_support.rs` 的递归入口加深度上限，对齐 `crates/rum-stdlib/src/json.rs:11` 的 `MAX_JSON_DEPTH = 256`；补 1 个超深 payload 被拒绝的单测（不要真去打爆栈） |
| 2 | Jupyter 签名配置出错时直接不验签（LOW） | [`TODO.md:11898`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md#L11898)；[`crates/rum-jupyter/src/connection.rs:124-129`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/crates/rum-jupyter/src/connection.rs#L124-L129)（key 为空或签名方案不认识时返回 `KernelSignaturePolicy::Disabled`） | 签名方案不认识时拒绝启动，不再静默降级成不验签。key 为空在 Jupyter 协议里本来就表示不签名，可以保留，但启动时要明确打出警告。顺带把 [`transport/codec/validation.rs:45,51`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/crates/rum-jupyter/src/transport/codec/validation.rs#L45) 的 `found == &expected` 改成常数时间比较。附单测 |
| 3 | 被终止的请求会把 `$Context` 留给下一个请求（LOW） | [`TODO.md:11887`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md#L11887) | 先在文档里定下 `$Context` 是按请求还是按会话的状态，再实现并补回归测试（被终止的请求之后，下一个请求的 `$Context` 符合文档） |
| 4 | `restore_from_bytes` 本质上是执行任意代码，但文档没写后果（LOW） | [`TODO.md:11893`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md#L11893)；[`crates/rum-host/src/session.rs:234`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/crates/rum-host/src/session.rs#L234) | “哪些状态不进快照”[`docs/host-embedding-and-hardening.md:96`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/docs/host-embedding-and-hardening.md#L96) 已经写了，**不用重复**。要补的是后果：恢复不可信的字节等于在该会话的权限策略下执行它们；沙箱会话会拒绝受权限控制的部分，不受限的会话不会。rustdoc 和文档都要写 |
| 5 | 回应 3 条威胁模型批评 | [`TODO.md:11905`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md#L11905) | 在 `docs/host-embedding-and-hardening.md` 新增“威胁模型边界”一节：写清哪些状态按请求、哪些按会话；随附的 Jupyter 内核本身就是宿主，以完全权限运行，没有每个 cell 的超时和内存上限；模型化内存上限和宿主 RSS 看门狗之间有缺口，作为已知限制排进 v0.4 |

### 3.2 明确移出 `v0.3.0` 的项目

以下全部移入 `v0.4+` 候选池（写进 `TODO.md` 的 `## Later`），不阻塞 `v0.3.0`：
- G13 剩余 69 步（S10–S54、F1–F23、R）与 E2；
- 保留线剩余 13 个区域、195 处声明；
- 进程级符号表（审计 HIGH，部分处理，[`TODO.md:11782`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/TODO.md#L11782)）与二进制快照格式；
- Q1–Q5 中不影响 `v0.3.0` 稳定性的细节修复；
- Phase 2.4（去掉测试对 `.temp/` 的依赖）。

### 3.3 补齐 `CHANGELOG.md` 并打 `v0.3.0` Tag

1. 从 `v0.2.0` 起整理用户可见的修复与改进，更新 [`CHANGELOG.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/CHANGELOG.md) 的 `[Unreleased]` 一节。
2. 把 `Cargo.toml` 的 `[workspace.package] version` 改成 `0.3.0`；`cargo fmt --check` 通过，`cargo test --workspace --no-fail-fast` 相对附录 B 不新增失败。
3. 提交并打 tag `v0.3.0`。这一步推翻了旧 `CLAUDE.md` 的 `Do not tag` 裁定，执行前要用户确认。

## Phase 4：`v0.4` 架构决策——挂起续体帧怎么办（由用户决定）

**数字口径：** 仓库强制检查的具名挂起帧数量，现在是 **568**（`crates/rum-runtime/src/runtime/tests/frame_root_trace.rs:609` 的 `assert_eq!(frame_count, 568)`；回退到 `e66e8531~1` 后在同一文件第 588 行，值也是 568）。[`durable-suspension-design.md`](https://github.com/siqiliu-tsinghua/rum/blob/d676c334/docs/dev/durable-suspension-design.md) 写的 545 是 brief-402 时的值，统计方法见它的附录（用 grep 数 `SuspensionFrame for` 会少算约 30%）。原方案的“606”找不到出处，已弃用。

**先说清楚现在的挂起是干什么用的**（出自 `durable-suspension-design.md` §2–§4）：
- 唯一的触发点是 `InputString` / `Input` / `Dialog` 在计算中途向宿主要输入（生产代码里只有 `crates/rum-runtime/src/runtime/builtins_input.rs:254` → `begin_input_suspension` 这一处），恢复全在进程内完成，受 `Capability::Interactive` 控制。
- 跨进程的持久化挂起（Layer C）状态是 **“DEFERRED, by user ruling 2026-09-02”**，是推迟，不是放弃。文档明确说，手写的 frame 就是“去函数化的续体”，是以后序列化的前提；当初这么做是“to avoid holding `&mut Session` across a suspension point”。文档还设想过以后加别的挂起理由（例如按需暂停）。

| 对比维度 | 路线 A：交互线程 + Channel 阻塞（砍掉挂起帧） | 路线 B：显式栈字节码 VM（重构求值内核） |
| --- | --- | --- |
| **适用前提** | 只需要满足 REPL/Jupyter 等输入的需求，**并且用户明确放弃**持久化挂起（Layer C）和按需暂停 | 保留“可挂起、可限步、将来可跨进程休眠”作为核心能力 |
| **核心做法** | 交互式请求跑在独立的 worker 线程里，遇到 `InputRequired` 就通过 channel 阻塞等宿主输入；删掉大部分 `SuspensionFrame` 和 `suspension_oracle` | 用扁平 `loop` + `value_stack` + `call_frames` 替代递归树遍历；纯内置函数留在 Rust，控制流和高阶算子用少量通用 VM 帧实现 |
| **要重新对齐的现有契约** | `HostSession` 的同步 API（`resume_with_input`）、`Capability::Interactive`、放弃协议（`suspension_abandonment_contract`）、超时在挂起期间继续计时（`suspended_timeout_contract`）、按请求取消、`rum-jupyter` 的 worker 模型 | 基本都保留，由 VM 统一实现 |
| **与已记录裁定的关系** | **推翻两条用户裁定**：Layer C 的 DEFERRED（2026-09-02）和 “A line, once opened, is finished”（2026-09-21）。还会让 568 个已经去函数化的帧作废 | 跟 Layer C 方向一致；但同样意味着放弃当前 G13 逐帧修补的路线 |
| **风险与投入** | 删代码快，但要先改宿主 API 并重新验证上面那些契约；预计数周，不是“1–2 周大瘦身”就能完事 | 中高（数周到数月），需要现有行为测试做全量回归护栏 |

**决策方式：** 这是一个推翻已记录裁定的产品决定，**由用户拍板**，agent 只负责列出代价，不得自行选定。

**不论选哪条路线：** `cm740_probe` 和所有 `*_cm740_driven` 路径（例如 `suspension/core.rs:562`、`rum-jupyter/src/adapter/worker.rs:339`）都必须从正式代码里消失。Phase 2.2 已经做到这一点，以后任何路线都不得重新引入。

## 附 A：交给 Antigravity CLI 的首轮启动指令

打开 Antigravity CLI 后，第一轮只派发 **Phase 1（规则整改 + 无用文档清除）+ Phase 2.1–2.2（剥离 `cm740_probe`）**：

```text
请严格按以下范围执行本项目（rum）的第一轮整改。不要自作主张扩大范围，不要创建 brief 文档，不要跑 Callgrind 或微基准测试，不要 push，不要打 tag。

1. 创建备份分支兜底：
   git branch archive/g15-cm-2026-11-28 HEAD

2. 先回退 crates/（先做这一步，后面的文档编辑就不会被覆盖）：
   git restore --source=e66e8531~1 --staged --worktree crates/
   不要用 git checkout e66e8531~1 -- crates/，它会留下 39 个新增的孤儿文件。

3. 整改规则文档并清除无用过程文档（git 历史和备份分支已完整保留，不需要建 archive 目录）：
   - 用方案 1.2 的精简版替换 CLAUDE.md；
   - 按方案 1.4 修改 AGENTS.md；
   - 把 docs/dev/security-hardening-progress.md 中仍然 open 的审计项迁进新 TODO.md（内容按方案 3.1），然后再删它；
   - 按方案 1.6 重写 TODO.md（150 行以内）。必须保留标题 "## Standing engineering debt"，这一节里必须逐字包含 "Deep `Expr` trees" 和 "native stack on drop"（同一行内）；新增 "## Known environment-dependent test failures"（原样放入方案附录 B 的清单）、"## v0.3.0"、"## Later"；
   - 执行 git rm -r：
     docs/dev/codex/
     docs/dev/spike-brief-499-a1-symbol-non-copy.patch
     docs/dev/director-method.md
     docs/dev/director-log.md
     docs/dev/preserved-evidence.txt
     scripts/clean-temp.py
     docs/dev/residual-cost-decisions.md
     docs/dev/security-hardening-progress.md
     docs/dev/lease-delayed-option-rule.md
     tools/claude-mod/
   - 绝对不要删：TODO.md、docs/reference/builtins.md、scripts/run-bounded.py、scripts/check-host-payload-destruction.py、scripts/memory-scope.sh；
   - PROGRESS.md 可以精简或移除；
   - 按方案 1.5 修所有失效链接（docs/dev/README.md、docs/README.md、README.md、scripts/README.md、docs/dev/matcher-flat-optional-contract.md、docs/dev/retention-closure-design.md、docs/dev/usability-pass/kernel-c-findings.md、scripts/check-host-payload-destruction.py 的注释），改成 https://github.com/siqiliu-tsinghua/rum/blob/d676c334/<path> 形式的固定链接，或者删掉那句话；
   - 不要修改 crates/ 下的任何文件（包括注释）。

4. 验证：
   - grep -rn "cm740_probe" crates/ | wc -l                              → 必须是 0
   - git diff --name-only --diff-filter=A e66e8531~1 -- crates/ | wc -l  → 必须是 0
   - git ls-files --others --exclude-standard crates/ | wc -l            → 必须是 0
   - git diff --stat e66e8531~1 -- crates/ | wc -l                       → 必须是 0
   - cargo fmt --all -- --check 通过
   - cargo test -p rum-stdlib --lib -- production_host_payload_ledger builtin_reference 必须通过
   - RUST_TEST_THREADS 不超过 8，用 scripts/run-bounded.py --timeout 3600 包住
     cargo test --workspace --no-fail-fast。判定标准是相对方案附录 B 的基线不新增失败：
     附录 B 里的失败属于预期，本轮不要修，也不要去查原因；
     oracle::obligations::execution_tests::cm_receipts_exact 可能运行 20 分钟以上甚至卡住，超时按“基线项”记录即可。
     任何不在附录 B 里的新失败，先用 --test-threads=1 复现，再汇报。

5. 每一步单独提交，用英文写提交说明，但不要 push。完成后停下来向我汇报：diff 摘要、删除的文件统计、四项 crates 核验的输出、测试汇总（passed/failed/ignored，以及新失败清单，如果有）。等我确认后，再决定是否进入 Phase 2.3（清理 CM1–CM3 测试层与冗余脚本）和 Phase 3（v0.3.0 收尾）。
```

## 附 B：测试基线（只做 Phase 2.2 后实测，2026-11-29）

环境：Debian，`cargo 1.85.1`（`rust-toolchain.toml` 指定 1.85.0），8 核，15 GiB 内存，`cargo test --workspace -j6 --no-fail-fast -- --test-threads=6`，用时 31 分 40 秒。汇总：**4,312 passed / 21 failed / 65 ignored**（`cm_receipts_exact` 在输出里出现两次，不重复计是 20 个测试）。下面这些项在 `d676c334`（HEAD）上用同样方式单独复跑，**同样失败**。它们依赖本机环境：没提交进仓库的 `.temp/` 产物、profiler 环境变量、rustc oracle。

- `rum-host` · `tests/lp03_phase_rows.rs`：`lp03_adopted_phases_are_exact_in_completed_and_resumed_runs`、`lp658_host_eval_reset`、`lp658_host_resume_reset`
- `rum-host` · `tests/lp04_definition_rows.rs`：`lp04_adopted_definition_rows_are_exact_in_completed_and_resumed_runs`
- `rum-host` · `tests/lp05_assignment_rows.rs`：`lp05_adopted_assignment_rows_are_exact_in_completed_and_resumed_runs`
- `rum-runtime` · lib：`runtime::profiling::logical::control_tests::lp655_root_context_falsifier`、`runtime::profiling::logical::control_tests::lp656_public_root_context_falsifier`
- `rum-stdlib` · lib（`tests::retention_closure::` 下的 11 个）：
  - `census::tests::production_rejection_census_is_complete`
  - `compiler_oracle::compiler_oracle_agrees_with_resolution_claims`
  - `compiler_oracle::corpus::census_constructor_resolutions_are_compiler_observed`
  - `compiler_oracle::exact::exact_types_and_constructor_claims_match_rustc`
  - `compiler_oracle::methods::inherent_method_claims_match_rustc`
  - `local::oracle::local_probe_claims_match_stable_rustc`
  - `local::production::local_production_acceptance`
  - `local::promotion_tests::production_inventory_rejects_removed_redirected_stale_and_omitted_evidence`
  - `local::promotion_tests::production_promotion_cannot_launder_consumers_or_runtime_domain`
  - `local::reads::oracle::local_option_read_claims_match_stable_rustc`
  - `production_obligations_are_exact`
- `rum-stdlib` · `tests/suspension_oracle.rs`：`oracle::obligations::execution_tests::cm_p0543_receipts_exact`
- `rum-stdlib` · `tests/suspension_oracle.rs`：`oracle::obligations::execution_tests::cm_receipts_exact`。回退后跑了很久然后失败；在 HEAD 上跑了 20 分钟以上没有结果，被人工终止。它依赖 `.temp/g15-c2/...` 下的产物。按基线项处理，允许超时。

在作者自己的机器上（`.temp/` 产物齐全），失败数会更少（HEAD 记录是 16 个）。所以基线比较按**测试名**做，不按数量做。
