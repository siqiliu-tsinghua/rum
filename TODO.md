# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow (`docs/dev/overhaul-plan-2026-11-30.md`).
v0.3.0 was tagged 2026-12-01 at `72b3e5d3` and v0.4.0 on 2026-12-16 at `907c67e6`;
release notes are in `CHANGELOG.md`.

## Active line — post-VM performance line (ruled 2026-12-17, target v0.4.1)

- Attack the remaining walker-referenced regressions one at a time; start
  with `module-chain-escape` (canonical `Hold` fixed-point hosting), then the
  wide collection no-match, scalar MatchQ, downvalue, Block and rewrite/
  association/derivative clusters after their own profiles and designs.
- 2026-12-17: `module-chain-escape` landed at `e30198db` (10 files): canonical
  `Hold` calls are hosted as literal fixed points through the uncached
  `hold_literal_fixed_point` check, declining `Evaluate`/`Unevaluated`
  escapes, `Sequence` splices and changed attributes; tests, ownership
  inventories, retention census (+2 bodies, +8 rejected RET002) and LP01
  stamp refreshed. Gate PVM1 (1 h 16 min): format, workspace 4,694/0/67
  (74 targets, 9 native ZeroMQ, D3 name review clean), shape runtime 98/0,
  slots 11/0/1 and std 67/0 in both configs, post_oracle 532/532 in both
  hash configs with LP01 858/858 in all five modes, images green. Default
  CLI sha256
  `9f6c0302741309048a286907aad24ae4f44ab976eb182a0c7202c9f22d4ffab2`;
  `.text` `f7f5e6b42d19d21958326beaaf4119af3b89f6d1658afa6fc9cb6ab298d46a8b`
  9,585,232 B; `.rodata`
  `beb330e39ea7fa10da28e3e987ffd5f095141f2b132c739aea3c9ea6b27576b1`
  392,532 B. Callgrind `module-chain-escape-large` 22,218,658 -> 11,140,997
  Ir (-49.9% vs D2), small 5,508,582 Ir. Panel: three fresh 120-label
  rounds against the pinned walker medians -3.96/-4.34/-4.29%, zero labels
  >2x; module labels are faster than the walker (small persistent median
  -10.73%, large -6.82%). Records: `.temp/vm-perf/pvm-gate1/`,
  `.temp/vm-perf/panel/pvm1-r*`, `.temp/vm-perf/cg/pvm1-*`.
- 2026-12-17: scalar `MatchQ` landed at `a94c6af0` (9 files): unobserved
  self-evaluating atoms with a plain `Blank` answer synchronously in
  `dispatch_prepared` through `fast_match_q_blank_value`, leaving named
  patterns, non-atoms, bounds diagnostics and the general matcher on the
  ordinary Reconstruction turn; test, ownership inventories, retention
  census (+5 rejected RET002) and LP01 stamp refreshed. Gate PVM2 (1 h
  10 min): format, workspace 4,695/0/67 (74 targets, D3 name review
  clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both configs,
  post_oracle 532/532 with LP01 858/858 in all five modes, images green.
  Default CLI sha256
  `06c05472608054e93f91bc6267bf3896eaa553947a4b5f10929df41cac1a2f0a`;
  `.text` `838aacf2f8763e6b91a1e80c2fac348e724c5b177e56a6b36f325260c5808fdf`
  9,586,192 B; `.rodata`
  `58cf6dba4842898023df6c6099b0052ffd481057f30c70371f309a161c007771`
  392,532 B. Callgrind `matchq-integer-success` 119,392,094 ->
  67,715,066 Ir (-43.3%), `fail` 124,103,934 -> 69,127,707 (-44.3%).
  Panel: three fresh 120-label rounds against the pinned walker medians
  -1.08/-2.27/-3.05%, zero labels >2x; persistent MatchQ medians +0.50%
  and +1.58% (was +75.44/+77.46%). Records: `.temp/vm-perf/pvm-gate2/`,
  `.temp/vm-perf/panel/pvm2-gate-r*`, `.temp/vm-perf/cg/pvm2-*`.
- 2026-12-17: unary downvalue atoms landed at `67ffff52` (7 files):
  `unary_pattern` exposes literal/named-blank patterns with optional
  system-symbol constraints, and unobserved unary calls with a
  self-evaluating atom argument bypass `general_call` when the head has
  downvalues and no upvalues; literal, typed-blank and immediate rules
  resolve directly, while guards, non-atoms, downvalue-less or upvalue
  heads and observed paths keep the general scan. Test, ownership
  inventories and both VM retention census counts refreshed (dynamic
  scope RET002 5529->5548, RET003 179->183; loop/lazy RET002 1506->1524,
  RET003 58->62); first gate round caught the over-broad bypass on
  downvalue-less heads and missing C5 counts, fixed before PVM3B. Gate
  PVM3B (1 h 22 min): format, workspace 4,696/0/67 (74 targets, D3 name
  review clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both
  configs, post_oracle 532/532 in both hash configs with LP01 858/858
  in all five modes, images green. Default CLI sha256
  `1d687fdad8cff4024de3f359499ad52f279ba321fea22b009d0e659048a72058`;
  `.text` `2894a778610f9f0679fb5a270f1d1d4c5ad60b56d9e0051cccc749946fb26222`
  9,588,032 B; `.rodata`
  `81dab4ba4ffefa82ec465639c8bd27632530cc492988daf0d41c67c03e91a6e2`
  392,532 B. Callgrind vs PVM2: exact-hit -70.83%, exact-miss -40.43%,
  pattern-hit -52.67%, pattern-miss -49.52%, exact-miss-repeat -44.77%,
  pattern-miss-repeat -53.27%, guarded-hit +0.83%, guarded-decline
  +0.74%. Panel: three fresh 120-label rounds against the pinned walker
  medians -5.80/-4.31/-5.23%, zero labels >2x; persistent downvalue
  medians exact-hit -55.56%, pattern-hit -48.14%, exact-miss -28.70%,
  pattern-miss -29.94%, exact-miss-repeat -34.31%, pattern-miss-repeat
  -31.98%, guarded-hit -2.02%, guarded-decline +19.32%. Records:
  `.temp/vm-perf/pvm-gate3b/`, `.temp/vm-perf/panel/pvm3-r*`,
  `.temp/vm-perf/cg/pvm3-*`.
- 2026-12-17: atom-only `Block` shapes landed at `60d69714` (8 files):
  `scope::start` receives the bytecode program and, on an unobserved
  machine, `bindings::atom_block` answers `Block[{local}, body]` when the
  binding list is one user symbol with no initializer or a self-evaluating
  atom initializer and the body is the local symbol, a self-evaluating atom
  or stable system `Null`; general shapes keep the Binding frame. Test,
  ownership inventories, dynamic VM retention census (RET002 5548->5559,
  RET003 183->184, bodies 558) and both LP01 producer stamps refreshed.
  Gate PVM4 (1 h 17 min): format, workspace 4,697/0/67 (74 targets, D3
  name review clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in
  both configs, post_oracle 532/532 in both hash configs with LP01 858/858
  in all five modes, images green. Default CLI sha256
  `c321b3ad76827bd3f398388bcfd339ba766bf0e1f5e84cb101737043d919e49c`;
  `.text` `5afbd46cd3f3a6629c8e788276f14667420074f1be8fee4ebf2d656606f2d70e`
  9,589,088 B; `.rodata`
  `d2898a305c7136b1ae9656c1d704cada27e47bbd6d80254392fc6d9191a12d21`
  392,524 B. Callgrind vs PVM3: block-symbol-only-repeat -46.46%,
  block-init-null-repeat -56.53%, block-init-read-repeat -66.15%.
  Panel: three fresh 120-label rounds against the pinned walker medians
  -6.48/-6.52/-4.77%, zero labels >2x; persistent block medians
  -24.52%, -32.99%, -46.68% (block-local general path +9.58%). Records:
  `.temp/vm-perf/pvm-gate4/`, `.temp/vm-perf/panel/pvm4-r*`,
  `.temp/vm-perf/cg/pvm4-*`.
- 2026-12-17: atom rule-symbol `ReplaceAll` landed at `05b867cd` (7 files):
  `dispatch_prepared` answers unobserved `ReplaceAll[atom, rules]` directly
  through `fast_replace_all_atom` when `rules` names an admitted small-rule
  list; shared admission moves into `rules15_list_args`/`rules15_pair`;
  non-symbol rule arguments, delayed own values, guards, literal lists,
  non-atom targets, system keys and observed machines keep the ordinary
  Reconstruction turn. Test, ownership inventories (unknown_captures
  3,797->3,799, unknown_macros 3,614->3,615), retention census (dynamic
  scope RET002 5559->5563, RET003 184 unchanged, bodies 558; loop/lazy
  bodies 170->173, RET002 1524->1550, RET003 62->63) and LP01 stamp
  refreshed. Gate PVM5 (1 h 18 min): format, workspace 4,698/0/67 (74
  targets, D3 name review clean), shape runtime 98/0, slots 11/0/1 and
  std 67/0 in both configs, post_oracle 532/532 in both hash configs with
  LP01 858/858 in all five modes, images green. Default CLI sha256
  `b747225e1720de5da029cde00cfaff7cf71080b663d03863735556dbff805964`;
  `.text` `e079d110527a64dec3529533473bbb1e58aba263cff1bf314c44084845821537`
  9,590,752 B; `.rodata`
  `1c5767916ad0626ddd83234a7fc5ece5d3f7e851990476cfa696ff2b71f56025`
  392,524 B. Callgrind `replaceall-simple` 146,508,756 -> 41,517,968 Ir
  (-71.66% vs PVM4, -46.29% vs walker). Panel: three fresh 120-label
  rounds against the pinned walker medians -6.82/-8.02/-7.60%, zero labels
  >2x; persistent median -55.60% (was +75.52%). Records:
  `.temp/vm-perf/pvm-gate5/`, `.temp/vm-perf/panel/pvm5-r*`,
  `.temp/vm-perf/cg/pvm5-*`.
- 2026-12-17: wide atom-Blank collection fast paths landed at `1dcd8ac5`
  (12 files): `PreparedBlank` captures `Blank[atom]` constraints at scan
  setup; unobserved atom candidates in Cases/Count/Position/MemberQ/FreeQ
  scans and `DeleteCases` answer inline without a match turn while
  non-atoms and observed machines keep the general path; post-order path
  components use small integers and reserve wide child capacity. Tests,
  C4 census pin (bodies 225->228, RET002 3012->3029, RET003 82->83),
  ownership inventories and the isolated rules15 accounting pin refreshed.
  Gate PVM6 (1 h 35 min; third run): format, workspace 4,700/0/67 (74
  targets, D3 name review clean), shape runtime 98/0, slots 11/0/1 and
  std 67/0 in both configs, post_oracle 532/532 in both hash configs with
  LP01 858/858 in all five modes, images green. Default CLI sha256
  `56f892baeda13754cd40910a0f7248e408ced4e06ee4ce6eeb622cf54709a9e7`;
  `.text` `40e5c59a2a4878bef55d34d60eaf6c98bbc8afb5eb2434cde10b9b9169389c91`
  9,593,536 B; `.rodata`
  `fc7cf2a1f4d77c87cdb98c688e51e7dd0a2c53bf721c20e5ddf10c4766009d63`
  392,532 B. Callgrind vs PVM4: cases-wide -72.59%, count-wide -72.61%,
  position-wide -72.57%, deletecases-wide -56.16%,
  deletecases-association -27.14% (first four -38..-65% vs walker).
  Panel: clean rounds r1/r5/r6 medians -7.73/-6.83/-7.25%, zero labels
  >2x (r2-r4 rejected under external host load); persistent wide medians
  cases -57.46%, count -54.59%, deletecases-wide +14.24% (was +69.14%),
  deletecases-association +4.91% (was +24.93%), replaceall-simple
  -54.08%. Records: `.temp/vm-perf/pvm-gate6c/`,
  `.temp/vm-perf/panel/pvm6-r*`, `.temp/vm-perf/cg/pvm6-*`.
- 2026-12-17: canonical small association literals landed at `accf19f4`
  (7 files): up to sixteen flat immediate-rule entries with distinct keys
  and cache-stable parts host as `Frame::Literal` in `push_expression`
  through `stable_association_literal` (kept inside
  `cached_expr_is_evaluation_stable`: no `Key`, two-argument `Rule`/
  `RuleDelayed`, held-rule left side only, stable default-attribute heads);
  `Machine::association` returns shared evaluated args directly for flat
  canonical entries with stable keys. Tests, C3b census pin (bodies 558->560,
  RET002 5563->5636, RET003 184->186), ownership inventories (captures
  3804->3805, attributes/macros line shifts) and LP01 stamp
  `vm/guest/mod.rs:707@fnv1a64:0e49a4baa283d8e2` refreshed. First gate run
  caught the initial `Key` admission on the association mutation test and
  was fixed before PVM7B. Gate PVM7 (1 h 22 min; second run): format,
  workspace 4,702/0/67 (74 targets, D3 name review clean), shape runtime
  98/0, slots 11/0/1 and std 67/0 in both configs, post_oracle 532/532 in
  both hash configs with LP01 858/858 in all five modes, images green.
  Default CLI sha256
  `b8d03dad4add588ad01cfdddffb97ba35b6733280ae1f6ace8a7b80872b6f151`;
  `.text` `5bde617dea19be11949c6d8bc77115a36cf7b42ce7d5a7e544707b7f8e59629b`
  9,597,536 B; `.rodata`
  `11d1b4e558a08d27856aea7cae38e8ddfbac7d574cd9f4734016ee2bf05a891c`
  392,532 B. Callgrind vs PVM6: merge-nested-small 401,004,566 ->
  300,862,985 Ir (-24.97%; walker 237,458,837, +26.70%),
  association-small-literal-repeat 122,431,427 -> 104,967,336 Ir (-14.26%;
  walker 229,807,520, -54.32%). Panel: three fresh 120-label rounds against
  the pinned walker medians -6.83/-7.03/-7.19%, zero label medians >2x (r1
  has seven isolated pair spikes); persistent medians merge-nested-small
  +30.47% (PVM6 +75.76%), association-small-literal-repeat -34.83% (PVM6
  -20.62%). Records: `.temp/vm-perf/pvm-gate7b/`,
  `.temp/vm-perf/panel/pvm7-r*`, `.temp/vm-perf/cg/pvm7-*`.
- 2026-12-17: default `Sort`/`ReverseSort` landed at `6e21abd2` (7 files):
  keyless, ordering-less calls clone each element once into `Vec<Expr>` and
  sort directly with `compare_structural_order` (same-variant atom fast
  paths) instead of the double-cloned `Item` wrapper and `Normal` drop;
  `call_stability_uncached_with_bloom` fast-certifies system `List` of
  Integer/Rational/String atoms after the effect check while still inserting
  the cache entry, and the `Nothing` scan matches symbol atoms directly.
  Test, production census pin (options/VM 2092->2097, RET002 1982->1987),
  C4 pin (RET002 3029->3041) and ownership inventories (captures
  3805->3806, macros 3618->3620) refreshed. First gate run failed the
  production census pin and was fixed before PVM8B. Gate PVM8 (1 h 26 min;
  second run): format, workspace 4,703/0/67 (74 targets, D3 name review
  clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both configs,
  post_oracle 532/532 in both hash configs with LP01 858/858 in all five
  modes, images green. Default CLI sha256
  `e0840413f44161fee339117f0de2eff8416037def1dd3b8a5180768a8af4b5a9`;
  `.text` `f2a934011fad2ada4a8f4957efdd320db9bfcb2bd23a4d6277c8800d0fb06615`
  9,598,080 B; `.rodata`
  `d61d86d2ea71aa2b990a21a70afa3c9b8b4bec84be0b98784d0f7ab92630058b`
  392,532 B. Callgrind vs PVM7: sort-default-wide 6,378,410 -> 3,016,077 Ir
  (-52.71%), reversesort-default-wide 6,379,737 -> 3,019,146 (-52.68%),
  sort-symbol-default-width4000 35,601,133 -> 31,817,989 (-10.63%),
  sortby-default-wide -0.83%, keysort-default-wide +0.05% (flat). Panel:
  three fresh 120-label rounds against the pinned walker medians
  -8.50/-7.66/-8.02%, zero label medians >2x; persistent medians
  sort-default-wide -13.61% (was +56.11%), reversesort-default-wide -14.07%
  (was +52.81%), all-label median -8.03% (PVM7 -7.37%). Records:
  `.temp/vm-perf/pvm-gate8b/`, `.temp/vm-perf/panel/pvm8-r*`,
  `.temp/vm-perf/cg/pvm8-*`.
- 2026-12-17: `d-nested-sin-small` landed at `4cd94d52` (9 files): canonical
  comparison gains interned-id symbol, shared context pointer, equal
  call-head and ASCII-name byte fast paths, with the negative-power check
  gated behind a two-argument system `Power` call and a reference-order
  equivalence test. `call_stability_uncached_with_bloom` gains sound
  fixed-point proofs for strictly canonically ordered quotient-free
  symbolic `Times` products (catalog-attested builtin via new
  `vm_catalog_builtin_is_canonical`, default attributes ignoring Protected,
  no definitions or live upvalue tags, bloom over every checked argument)
  and compound `Derivative` applications, so `finish_call` stops
  recompiling and re-evaluating the canonical derivative product. Tests
  cover the D-shape product, evaluation equality, symbol-write and
  SubValue cache invalidation, and unordered/duplicate/numeric/Power/
  attribute/definition falsifiers. Derived pins refreshed: production
  options/VM frontier 2097->2291 (RET002 1987->2180, RET003 90->91),
  dynamic-scope bodies 560->561 and RET002 5636->5646, compiler oracle
  constructor contexts 275->294 (296 with clone returns), option receivers
  396->428, captures 3806->3811 and macros 3620->3621; C4 and LP01 stamps
  unchanged. First gate run failed those three derived pins and was fixed
  before PVM9B. Gate PVM9 (1 h 26 min; second run): format, workspace
  4,706/0/67 (74 targets, D3 name review clean), shape runtime 98/0, slots
  11/0/1 and std 67/0 in both configs, post_oracle 532/532 in both hash
  configs with LP01 858/858 in all five modes, images green. Default CLI
  sha256
  `ffeb8816c8c388e623e26efbae171d8637f726a7cebb1a5425b73e4fad615d6c`;
  `.text` `3b66179f0a35197737262129ae83af74afa6b520b915fbfb89f4160c9422d1b1`
  9,600,992 B; `.rodata`
  `1cd4c698c85d62d74b053e6ed4c459dbdc89d80b0b9ed4c96b89ae7002cc5db0`
  392,532 B. Callgrind d-nested-sin-small: PVM8 1,927,524,884 -> first
  candidate 1,617,626,234 (-16.1%) -> PVM9 596,650,871 Ir (-69.05%;
  pinned walker 1,266,556,106, -52.89%). Panel: three fresh 120-label
  rounds against the pinned walker medians -5.36/-9.01/-9.21%, zero label
  medians >2x; persistent d-nested-sin-small -44.58% (PVM8 +59.02%),
  all-label median -8.47% (PVM8 -8.03%). Records:
  `.temp/vm-perf/pvm-gate9b/`, `.temp/vm-perf/panel/pvm9-r*`,
  `.temp/vm-perf/cg/pvm9-*`.
- 2026-12-17: `symbol-ownvalue-guarded-read` landed at `83424ea1` (6 files):
  `own_guard` skips the guard Scope frame when the single guard is
  identity-free system `True`, the VM is unobserved, no test turn observer
  is active and `True` is atom-evaluation stable; self-evaluating atom
  bodies return directly, other bodies return the symbol or `OwnValue`,
  and observed/shadowed/unstable cases keep the existing guard path. New
  test covers fast path, dynamic and immediate ownvalue shadowing of
  `True`, and the False guard falsifier; test-only `probe::observing_turns`
  checks the turn observers. Derived pins refreshed: dynamic-scope bodies
  561 unchanged and rejected RET002 5646->5662, RET003 186->187; ownership
  captures 3811 rows unchanged (line shifts) and macros 3621->3622 rows;
  C4, compiler oracle, option receivers and LP01 stamps unchanged.
  Gate PVM10 (1 h 22 min, first run): format, workspace 4,707/0/67 (74
  targets, D3 name review clean), shape runtime 98/0, slots 11/0/1 and std
  67/0 in both configs, post_oracle 532/532 in both hash configs with LP01
  858/858 in all five modes, images green. Default CLI sha256
  `aacda0d3fcb138944741491e53f20d9a782d2e438702b0bc9dd8dfb78932afb2`;
  `.text` `cb72cdabf9c5bd8c2f64fd1a27d5372bb93aa948456a5957e3824baa83e668b9`
  9,601,312 B; `.rodata`
  `2af5d06572c135e713f6a888b2a64ce9558c8129beec9009d8ec7b6d974fae05`
  392,532 B. Callgrind symbol-ownvalue-guarded-read: PVM9 76,956,047 ->
  PVM10 43,122,523 Ir (-43.96%; pinned walker 49,569,684, -13.01%).
  Panel: three fresh 120-label rounds against the pinned walker medians
  -7.14/-10.30/-10.42%, zero label medians >2x; persistent
  symbol-ownvalue-guarded-read -16.16% (PVM9 +61.05%), all-label median
  -9.67% (PVM9 -8.47%). Records: `.temp/vm-perf/pvm-gate10/`,
  `.temp/vm-perf/panel/pvm10-r*`, `.temp/vm-perf/cg/pvm10-*`.
- 2026-12-17: `module-retained-gensym-gc-batch` landed at `dbec339d` (17
  files): reusable Module body templates cache up to eight held-only-local
  bodies compiled with `Named` parameters and move the block between the
  template slot and `Program.blocks` via `Block.template_tag` and
  `release_block`; active-slot reentry, direct-local bodies, non-reusable
  decisions and observed modes fall back to substituted compilation.
  `Held::instantiate` gains the all-Named atom structural fast path;
  template locals keep inline `Build`, `finish_call` uses canonical `Hold`
  fixed-point stability, `Sow` skips trivial `Blank[]` turns unobserved and
  self-evaluating binding initializers advance iteratively in `scope_step`.
  Tests cover distinct per-call gensyms, direct-local fallback and
  reentrant active-template release. Derived pins refreshed:
  dynamic-scope bodies 561->564, RET001 27->30, RET002 5662->5750, RET003
  187->190; loop/lazy RET002 1550->1555; package/retirement RET002
  487->492; production options/VM frontier 2291 unchanged (`bytecode.rs`
  anchor 145->149); ownership captures 3811->3819, macros 3622->3629,
  attributes 2367->2368, storage 206 and host_payloads 91 unchanged;
  LP01 producer stamps refreshed for `vm/scope/mod.rs` and
  `vm/guest/mod.rs`. First gate run failed workspace on those LP01 stamps
  and was fixed before PVM11B. Gate PVM11 (1 h 24 min, second run): format,
  workspace 4,710/0/67 (74 targets, D3 name review clean), shape runtime
  98/0, slots 11/0/1 and std 67/0 in both configs, post_oracle 532/532 in
  both hash configs with LP01 858/858 in all five modes, images green.
  Default CLI sha256
  `43e70a233cffcb4866c14f38d5ab4af7460a903fa82a21cd225cd40edf3465cb`;
  `.text` `516345c7304db01ac6d4280893cebe1f0d85713d623afec54fefbbaca4b83cf6`
  9,616,720 B; `.rodata`
  `cefaec1ec60d26583a944de206c0fe2d69c6b0034604186170cd2331f56d524d`
  393,028 B. Callgrind module-retained-gensym-gc-batch: PVM10 7,977,993 ->
  PVM11 6,306,875 Ir (-20.95%; pinned walker 4,869,739, +29.51%). Panel:
  three fresh 120-label rounds against the pinned walker medians
  -9.28/-7.30/-5.58%, zero label medians >2x; persistent
  module-retained-gensym-gc-batch +16.35% (PVM10 +44.48%), all-label
  median -7.54% (PVM10 -9.67%). Records: `.temp/vm-perf/pvm-gate11b/`,
  `.temp/vm-perf/panel/pvm11-r*`, `.temp/vm-perf/cg/pvm11-*`.
- 2026-12-18: `rule-rhs-deep-small` landed at `499e71b5` (9 files):
  canonical `Pattern[binding, body]` and `Blank[]` data calls prove stable
  on system identity, empty definitions and default `Protected` attributes
  in both the shallow VM path and the evaluation-call proof; `Pattern`
  requires a symbol binding and stable body, `Blank` requires no arguments.
  Test covers ownvalue, upvalue, redefined/re-protected Pattern/Blank and
  changed attributes. Derived pins refreshed: production options/VM frontier
  2291->2322 (RET001 20 unchanged, RET002 2180->2209, RET003 91->93;
  runtime/vm count 238 and public wrapper 21 unchanged); dynamic-scope
  bodies 564, RET001 30 and RET003 190 unchanged, RET002 5750->5769;
  compiler oracle constructor contexts 294->298 (296->300 with clone
  returns); option receivers 428->431; ownership captures 3819->3823,
  macros 3629->3631, attributes 2368 unchanged, storage 206 and
  host_payloads 91 unchanged; LP01 producer stamp refreshed for
  `vm/guest/mod.rs`. First gate run failed workspace on the compiler oracle
  constructor pin and was fixed before PVM12B. Gate PVM12 (1 h 17 min,
  second run): format, workspace 4,711/0/67 (74 targets, D3 name review
  clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both configs,
  post_oracle 532/532 in both hash configs with LP01 858/858 in all five
  modes, images green. Default CLI sha256
  `88be6d698622750e87827c3d50d4cbacb471e99527d7e9948bd8dfd1bae7da3b`;
  `.text` `76113056e6f9b4e3036df03b1c93ef3708271fa95011174bf41b012eefbe2aab`
  9,619,216 B; `.rodata`
  `3fcd4b020f2468ec9ebcaf22b58217fad58761241155cc1182fe76ddb2f3ffe5`
  393,100 B. Callgrind rule-rhs-deep-small: PVM11 807,042,290 -> PVM12
  477,644,696 Ir (-40.82%; pinned walker 608,472,568, -21.50%). Panel:
  three fresh 120-label rounds against the pinned walker medians
  -12.10/-9.05/-14.64%, zero label medians >2x; persistent
  rule-rhs-deep-small -20.97% (PVM11 +31.57%), all-label median -12.01%
  (PVM11 -7.54%). Records: `.temp/vm-perf/pvm-gate12b/`,
  `.temp/vm-perf/panel/pvm12-r*`, `.temp/vm-perf/cg/pvm12-*`.
- 2026-12-18: `do-small` landed at `171fee0a` (18 files): a template-only
  `evaluated_locals` compiler flag emits the new `Instruction::LocalEval`
  for direct Module local references so templates compile and evaluate
  fresh gensyms; unobserved symbol pushes evaluate unstable symbols
  through `push_unstable_symbol`; Held instantiation substitutes lazily
  and structurally for Set/Do/CompoundExpression; prepared `Set` resolves
  a direct dynamic own-value atom RHS without a frame; `literal_value`
  avoids per-call `Symbol::system("List")`, dollar-name scanning uses
  bytes, and Module reclaim skips work when all gensyms or scalar roots
  are reclaimed. Tests `module_direct_local_body_reuses_template` and
  `module_direct_local_body_assigns_and_captures_distinct_gensyms`
  replace the fallback test. Derived pins refreshed: profile anchor
  `vm/bytecode.rs:151`; production options/VM frontier 2322->2327 (RET001
  20 and RET003 93 unchanged, RET002 2209->2214; runtime/vm count 238 and
  public wrapper 21 unchanged); prepared bodies 73->74 (RET001 9, RET002
  1022->1053, RET003 58->59); dynamic-scope bodies 564 (RET001 30->29,
  RET002 5769->5799, RET003 190); loop/lazy bodies 173 (RET002
  1555->1556, RET001 22 and RET003 63); compiler oracle constructor
  contexts 298 unchanged (300 with clone returns); option receivers 431
  unchanged; ownership captures 3823->3829, macros 3631->3633, attributes
  2368 unchanged, storage 206 and host_payloads 91 unchanged; LP01 stamps
  `vm/guest/mod.rs:746@fnv1a64:c539b1039d97420b` (55 rows) and
  `vm/prepared/literal.rs:71@fnv1a64:e2e882aa20ce029e` (50 rows).
  Preliminary gate PVM13 was green before the guard reorder; final Gate
  PVM13B (1 h 22 min): format, workspace 4,712/0/67 (74 targets, D3 name
  review clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both
  configs, post_oracle 532/532 in both hash configs with LP01 858/858 in
  all five modes, images green. Default CLI sha256
  `9ae125532da4cedf32ecc2748ffffb693bd986aa8c8567e12e03107c0d844461`;
  `.text` `65f7e701f902c2d6b0018ff3fcbf1139745a6663c46fea8666d11840da02f826`
  9,621,632 B; `.rodata`
  `c89fb75503d05def6a1a597427557832b06f21073cf9a085fee42f1c37ce10ed`
  393,196 B. Callgrind do-small: PVM12 235,125,514 -> PVM13 147,001,812
  Ir (-37.48%; pinned walker 188,780,213, -22.13%). Panel: three fresh
  120-label rounds against the pinned walker medians
  -11.49/-8.84/-8.59%, zero label medians >2x; persistent do-small
  -22.69% (PVM12 +30.04%), module-local -29.62% (PVM12 +2.98%), all-label
  median -9.18% (PVM12 -12.01%). Records: `.temp/vm-perf/pvm-gate13b/`,
  `.temp/vm-perf/panel/pvm13-r*`, `.temp/vm-perf/cg/pvm13-*`.
- 2026-12-18: `merge-nested-small` landed at `17ad65a1` (8 files):
  `canonical_eager_handler` returns an ordinary builtin handler only when
  definitions, attribute drift, route replacement, capability refusal and
  ValueQ trial all leave it canonical; `literal_numeric_call` evaluates
  system `Plus` over numeric atoms and `Total` over one literal numeric
  `List` (proving canonical List attributes, stability, no definitions
  and no builtin dispatch) via the canonical Plus handler;
  `push_expression` pushes these values in unobserved modes with
  `evaluation_pass_limit > 1` without emitting temporary blocks. Tests
  cover canonical results, decline cases and zero emitted blocks. Derived
  pins refreshed: profile anchor `vm/bytecode.rs:151`; production
  options/VM frontier 2327 unchanged; prepared bodies 74 unchanged;
  dynamic-scope bodies 564->565 (RET001 29 unchanged, RET002 5799->5835,
  RET003 190->191); loop/lazy bodies 173->174 (RET001 22 and RET003 63
  unchanged, RET002 1556->1587); compiler oracle constructor contexts 298
  unchanged (300 with clone returns; fresh exact 413 agreements, 0
  disagreements); option receivers 431 unchanged; ownership captures
  3829->3832, macros 3633->3635, attributes 2368 unchanged, storage 206
  and host_payloads 91 unchanged; LP01 stamp
  `vm/guest/mod.rs:770@fnv1a64:5c7b031baf67896e` (55 rows), prepared
  literal stamp unchanged. Gate PVM14 (1 h 17 min): format, workspace
  4,715/0/67 (74 targets, D3 name review clean), shape runtime 98/0,
  slots 11/0/1 and std 67/0 in both configs, post_oracle 532/532 in both
  hash configs with LP01 858/858 in all five modes, images green. Default
  CLI sha256
  `3a0594a7917ba5036911d1c2d109c4ee1dee01d021bd65659c0f5a5ed375b8be`;
  `.text` `485e3ea9e3a4624dc02c655afcee54fa16e3bc44d2a28bcbc11ec1fbf56aba1c`
  9,624,448 B; `.rodata`
  `b077b3e7a1b417cc20bef0d4d768b133da86f1139569050f5f1bd87fcc5e86f9`
  393,196 B. Callgrind merge-nested-small: PVM13 301,857,356 -> PVM14
  203,064,239 Ir (-32.73%; pinned walker 237,506,339, -14.50%). Panel:
  three fresh 120-label rounds against the pinned walker medians
  -12.33/-10.92/-10.92%, zero label medians >2x; persistent
  merge-nested-small -15.41% (PVM13 +31.04%), all-label median -11.28%
  (PVM13 -9.18%). Records: `.temp/vm-perf/pvm-gate14/`,
  `.temp/vm-perf/panel/pvm14-r*`, `.temp/vm-perf/cg/pvm14-*`.
- 2026-12-18: `replace-wide-no-match` landed at `feaf7ef2` (6 files):
  the root `Task::Visit` shortcut in `reconstruct/rewrite.rs` calls
  `finish_resident_unchanged` and completes an unobserved qualified
  single-exact-symbol-rule Replace over a flat system small-integer List
  at exact level without staging Visit/Scan/Build turns. The guard
  revalidates target/rule/attribute/matcher state and live session
  observation, and the two new tests cover the shortcut and 15 decline
  settings. Derived pins refreshed: reconstruction/comparison bodies
  228->229 (RET001 44 unchanged, RET002 3041->3103, RET003 83->85); all
  other census frontiers, compiler oracle contexts 298 (fresh exact 413
  agreements, 0 disagreements), option receivers 431 and LP01 stamps
  unchanged; ownership captures 3832->3833, macros 3635->3637, attributes
  2368 unchanged, storage 206 and host_payloads 91 unchanged. Gate PVM15
  (1 h 14 min): format, workspace 4,717/0/67 (74 targets, D3 name review
  clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both configs,
  post_oracle 532/532 in both hash configs with LP01 858/858 in all five
  modes, images green. Default CLI sha256
  `808dfc27f821bdd98f07a2f8c196bc6fd9fa89a600ffc4f70bd6025f01f94602`;
  `.text` `dd2537251421bde9413d82fefd3363ff1b2de88d779aef25c16cec99036935ab`
  9,625,072 B; `.rodata`
  `d29b9a79365a88fb381ee939ef1e94f280841eee9df6e4de7d2955d95993752c`
  393,196 B. Callgrind replace-wide-no-match: PVM14 35,392,305 -> PVM15
  672,579 Ir (-98.10%; pinned walker 15,975,424, -95.79%). Panel: three
  fresh 120-label rounds against the pinned walker medians
  -12.13/-11.82/-8.72%, zero label medians >2x; persistent
  replace-wide-no-match -96.82% (PVM14 +33.83%), all-label median -11.25%
  (PVM14 -11.28%). Records: `.temp/vm-perf/pvm-gate15/`,
  `.temp/vm-perf/panel/pvm15-r*`, `.temp/vm-perf/cg/pvm15-*`.
- 2026-12-18: `stringreplace-single-literal-unguarded` landed at `25386b78`
  (4 files): `strings/patterns/vm.rs` adds single-exact-literal direct
  matching and `scan_after_all_rules_failed`, which finds the next match
  by first-character search, copies unmatched runs with one extend, and
  starts replacement output directly under the 1,024-char budget; tail
  matches finish directly for non-overlapping (or one-character
  Overlapping) literals while longer Overlapping literals keep trailing
  scan semantics. Four new tests cover Unicode/tail copy, false candidate
  chars, limit/end finish and Overlapping tail. Derived pins refreshed:
  reconstruction/comparison bodies 229->231 (RET001 44 and RET003 85
  unchanged, RET002 3103->3157); all other census frontiers, compiler
  oracle contexts 298 (exact 413 agreements), option receivers 431 and
  LP01 stamps unchanged; ownership captures 3833->3835, macros
  3637->3638, attributes 2368 unchanged, storage 206 and host_payloads 91
  unchanged. Gate PVM16 (1 h 08 min): format, workspace 4,721/0/67 (74
  targets, D3 name review clean), shape runtime 98/0, slots 11/0/1 and
  std 67/0 in both configs, post_oracle 532/532 in both hash configs with
  LP01 858/858 in all five modes, images green. Default CLI sha256
  `6c48b32f04f8c3829bdad3d64a6e9321f503734ad2df355e3d986a26553c0f42`;
  `.text` `254fe3e1694120fc80490b7833fad22dff29d4f926e1d710caf3a1fbb23b956a`
  9,626,288 B; `.rodata`
  `23168ea31844656842b95cd8c0e22bbadac02ecb26f95ed776655c7fc09ee745`
  393,196 B. Callgrind stringreplace-single-literal-unguarded: PVM15
  125,365,351 -> PVM16 91,358,365 Ir (-27.13%; pinned walker 105,040,301,
  -13.03%). Panel: final rounds -9.57/-10.59/-11.19%, zero label medians
  >2x, r1 pair 0 had 20 labels >+100% (incl. +284.43% set-part-fixed100-len100,
  round median +2.03%) and large untouched shifts (up to +39.75 pp),
  persistent stringreplace-single-literal-unguarded -10.83% (PVM15
  +25.49%), all-label -10.59% (PVM15 -11.25%); candidate1 panel cleaner
  (-11.57%, zero >2x). Records: `.temp/vm-perf/pvm-gate16/`,
  `.temp/vm-perf/panel/pvm16-r*`, `.temp/vm-perf/cg/pvm16-*`.
- 2026-12-18: direct own-value `Do` bodies landed at `d73a274b` (14 files):
  `guest/definitions.rs` `direct_own_value_atom` admits unobserved non-system
  symbols with immediate self-evaluating atom own values and no guards,
  delays, dynamic bindings, stubs or removals; `scope/mod.rs` hosts symbol
  iterator bodies; `iteration/vm.rs` adds `stored_symbol_body`,
  `hosts_symbol_body`, `counted_symbol_trip_due`, `named_symbol_trip_due`,
  `rearm_symbol_named` and `Binding::rebind_clean`; `eval_core/symbol.rs`
  adds `replace_dynamic_own_value_binding`; `machine/run.rs` delivers direct
  own values, revalidates each trip and adds `CountedOwn`/`NamedOwn` interior
  rearming. Four new tests (`iterator_body/own_value_body.rs`) cover counted/
  named in-place trips, mutation fallback, ordinary-path declines and named
  binding updates/restoration. Derived pins refreshed: dynamic-scope bodies
  565->566 (RET001 29 unchanged, RET002 5835->5890, RET003 191->194);
  loop/lazy bodies 174->180 (RET001 22 unchanged, RET002 1587->1636, RET003
  63->65); ownership captures 3835 unchanged (line shifts), macros
  3638->3642, attributes 2368 unchanged, storage 206 and host_payloads 91
  unchanged; LP01 stamps `vm/scope/mod.rs:938@fnv1a64:629eb8e5cdf3932f` (30
  rows) and `vm/guest/mod.rs:770@fnv1a64:d810bff7439022a9` (55 rows);
  typed-slot stage receipts `Machine::run` ordinals 228/256/233 ->
  241/269/246. Gate PVM17 (1 h 02 min; third run, first failed typed-slot
  ordinals, second a host thread-stack placement flake that passed 5/5
  serial reruns): format, workspace 4,725/0/67 (74 targets, D3 name review
  clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in both configs,
  post_oracle 532/532 in both hash configs with LP01 858/858 in all five
  modes, images green. Default CLI sha256
  `d6ea2675b45fcdfd9e483bd4e013358d49b7d8d37e0793ece8ad4ecd0fc12b81`;
  `.text` `a6be8902c3f90956d38e855739ba4f5c9f7bbe997c2d2b5bb5b983521652ca38`
  9,630,928 B; `.rodata`
  `d741028173d6a42d47bf6161e3d67acc80b3a92739eb4dfb36d713cc2a90cb92`
  393,228 B. Callgrind symbol-ownvalue-read: PVM16 82,278,129 -> PVM17
  28,893,291 Ir (-64.88%; pinned walker 61,781,954, -53.23%). Panel: final
  rounds -11.07/-11.39/-11.69%, zero label medians >2x, max pair +40.41%
  loop-empty r2; persistent symbol-ownvalue-read -55.35% (PVM16 +20.68%,
  shift -76.03 pp), all-label -11.15% (PVM16 -10.59%); untouched drifts up
  to -37.11 pp association positional read and +16.39 pp do-count-null.
  Records: `.temp/vm-perf/pvm-gate17c/` (failed attempts
  `pvm-gate17-failed/`, `pvm-gate17b-failed/`), `.temp/vm-perf/panel/pvm17-r*`,
  `.temp/vm-perf/cg/pvm17-*`.
- 2026-12-19: clean dynamic iterator binding updates landed at `c8c5b669`
  (4 files): `iteration/vm.rs` `rearm_known_named` replaces a clean
  `Binding::Dynamic` value in place through
  `Session::replace_dynamic_own_value_binding` and advances the trip; other
  bindings keep the leave/enter path. Candidate1's shared helper doubled a
  clone and regressed `symbol-ownvalue-read`, so the specialized PVM17
  `rearm_symbol_named` path is unchanged; the extra `#[inline]` was removed.
  Derived pins refreshed: loop/lazy bodies 180 unchanged (RET001 22
  unchanged, RET002 1636->1646, RET003 65 unchanged); ownership captures
  3835->3837 (+2 closures), macros 3642 unchanged (line shift), attributes
  2368 unchanged, storage 206 and host_payloads 91 unchanged; other census
  frontiers, typed-slot receipts and LP01 stamps unchanged. Gate PVM18
  (1 h 05 min): format, workspace 4,725/0/67 (74 targets, 9 native ZeroMQ,
  D3 name review clean), shape runtime 98/0, slots 11/0/1 and std 67/0 in
  both configs, post_oracle 532/532 in both hash configs with LP01 858/858
  in all five modes, images green. Default CLI sha256
  `ecbd86ba836ca63f761c367c52fe1c9a71add2939793360cf0fa14d583865b45`;
  `.text` `10343a07c79c087785ba719b0112f0087fb42faf99117723b82bb6933668de4b`
  9,631,280 B; `.rodata`
  `ca78bfa110ee70c33ae3d88dc62abcc030c2231ac59839197243c8b63a1e5be6`
  393,228 B. Callgrind literal-integer: PVM17 30,740,676 -> PVM18 22,420,428
  Ir (-27.07%; pinned walker 25,288,787, -11.34%); literal-string
  31,949,961 -> 23,480,530 (-26.51%; walker 28,566,382, -17.80%);
  symbol-ownvalue-read 28,893,291 -> 29,425,684 (+1.84%; walker 61,781,954,
  -52.37%). Panel: final rounds -13.83/-12.72/-17.74%, zero label medians
  >2x, max pair +178.24% stringtrim-literal-list-4000 r3; retained r2/r3 had
  4/10 label-pair entries >+100% in pairs 1/2 under intermittent external
  Lean builds (first attempt archived `panel/pvm18-disturbed/`, 4/7/1);
  persistent literal-integer -11.08% (PVM17 +21.59%), literal-string -15.96%
  (PVM17 +18.67%), symbol-ownvalue-read -56.12%, all-label -13.77% (PVM17
  -11.15%). Records: `.temp/vm-perf/pvm-gate18/`,
  `.temp/vm-perf/panel/pvm18-r*`, `.temp/vm-perf/cg/pvm18-*`.
- 2026-12-19: guarded unary literal comparison rules landed at `1803950c`
  (9 files): `guest/arithmetic.rs` extends the canonical literal numeric fast
  path from Plus/Total to the six system comparisons over exact numeric atoms;
  `vm/dispatch.rs` adds `literal_comparison_guard` and
  `try_guarded_unary_rules` (unobserved unary self-evaluating atom with a
  guarded first downvalue: match rules in order, capacity-one bindings,
  substitute and evaluate literal comparison guards directly, apply the first
  surviving rule; atom or identity parameter RHS pushes directly, other
  bodies compile to `Frame::Code`; declines untouched); `logic/comparison.rs`
  adds an all-exact-integer fast path to `eval_comparison_subset`. Two new
  `definitions_rhs_guards` tests and canonical comparison test fixture.
  Derived pins refreshed: dynamic-scope bodies 566->568 (RET001 29->30,
  RET002 5890->5953, RET003 194->196); loop/lazy bodies 180->181 (RET001 22
  unchanged, RET002 1646->1655, RET003 65->66); ownership captures
  3837->3845, macros 3642->3646, attributes 2368 unchanged (line shifts),
  storage 206 and host_payloads 91 unchanged; typed-slot receipts unchanged;
  LP01 stamp `vm/guest/mod.rs:770@fnv1a64:d810bff7439022a9` ->
  `@fnv1a64:231990a174d9a2fa` (55 rows). Gate PVM19 (1 h 07 min): format,
  workspace 4,727/0/67 (74 targets, 9 native ZeroMQ, D3 name review clean),
  shape runtime 98/0, slots 11/0/1 and std 67/0 both configs, post_oracle
  532/532 both hash configs with LP01 858/858 five modes, images green.
  Default CLI sha256
  `94b5834eec336afc01ab8e373dbfce3ffc644e363336223c329e3b9747ebb352`;
  `.text` `80693a140ca9d9759296458959d8da146e798eb982fb1420c1f7921ccbc3c3c3`
  9,640,736 B; `.rodata`
  `0a74fc1c637021e21127551d4a810252eae92d85f9b358a41ebadf03fb655fc2`
  393,372 B. Callgrind downvalue-guarded-decline-fallback: PVM18 360,170,725
  -> PVM19 76,420,796 Ir (-78.78%; walker 289,999,658, -73.65%);
  downvalue-guarded-hit 329,712,307 -> 144,014,592 (-56.32%; walker
  383,275,080, -62.43%); collateral matcher-single-tiny 189,504,455 ->
  187,484,939 (-1.07%), others within 0.11%. Panel: final rounds
  -17.97/-17.29/-17.78%, zero label medians >2x, max pair +24.57%
  matcher-single-tiny r3 (first attempt archived `panel/pvm19-disturbed/`
  with r1 pair0 cluster outliers to +243.06%); persistent
  downvalue-guarded-decline-fallback -76.43% (PVM18 +23.29%, shift
  -99.72 pp), downvalue-guarded-hit -64.67% (PVM18 -16.60%), all-label
  -17.41% (PVM18 -13.77%); integer comparison fast path also improved
  sort/keysort comparator callbacks (-54.66 to -78.05%); untouched controls
  drifted up to +25.06 pp association positional reads. Top regressions:
  matcher-single-tiny +21.40%, module-retained-gensym-gc-batch +18.57%,
  deletecases-wide-no-match +12.66%, set-part-fixed100-len800 +10.48%.
  Records: `.temp/vm-perf/pvm-gate19/`, `.temp/vm-perf/panel/pvm19-r*`,
  `.temp/vm-perf/cg/pvm19-*`.
- 2026-12-19: positional Part assignment direct path under active upvalues
  and numeric selector conversion landed at `ca5ed39b` (7 files).
  `definitions/incremental_mutation.rs` factors the shared observation guard
  and adds `direct_part_assignment_environment_is_unobservable` without the
  `!has_up_value_definitions` decline (AppendTo keeps it because its
  returned List must evaluate; positional Part stores unevaluated so later
  reads apply List upvalues and `args.make_mut` preserves aliases).
  `expr_helpers.rs` replaces `BigInt -> to_string -> parse` with direct
  `TryFrom` conversions in `expr_as_non_negative_usize` and
  `expr_as_signed_isize`. Three new `part_assignment` tests (active
  upvalues, later List upvalue application, aliases) and one `expr_helpers`
  boundary test. An initial PVM20 exact-MatchQ inert-operand skip candidate
  was rejected at gate `pvm-gate20-matchskip-failed` (two operand15
  observer tests and three operand_memory threshold tests) and reverted;
  patch saved in `.temp/vm-perf/attempts/pvm20-inert-match-skip.patch`.
  Derived pins refreshed: production rejection options/VM frontiers
  2327->2329 (RET002 2214->2216, RET001 20 / RET003 93 unchanged); C2
  prepared target bodies 74->76 (rejected 9/1053/59 unchanged); other
  census frontiers unchanged; ownership captures 3845 unchanged (line
  shifts), macros 3646 unchanged (line shift), attributes 2368, storage 206
  and host_payloads 91 unchanged; typed-slot receipts and LP01 stamps
  unchanged. Gate PVM20 (1 h 07 min): format, workspace 4,731/0/67 (74
  targets, 9 native ZeroMQ, D3 name review clean), shape runtime 98/0,
  slots 11/0/1 and std 67/0 both configs, post_oracle 532/532 both hash
  configs with LP01 858/858 five modes, images green. Default CLI sha256
  `697cec00a8ebb9b38d85192aa4133dd87a3bc65571a212219e14707da6c7e006`;
  `.text` `ee94e0ba8a618bd2b804d66fba5599d73c0d494491414e48537b134b862994b8`
  9,642,160 B; `.rodata`
  `bccadc1b479edc4fce0f275d77d7c320ac6662248c4e399bc84b2fb097b52922`
  393,372 B. Callgrind PVM19 -> PVM20: set-part-fixed100-len800
  47,161,510 -> 7,977,569 (-83.08%; walker 46,441,168, -82.82%);
  set-part-fill-large 113,644,861 -> 32,626,789 (-71.29%; walker
  113,166,106, -71.17%); set-part-fill-small 37,806,055 -> 16,372,328
  (-56.69%); set-part-fixed100-len100 13,843,031 -> 7,983,040 (-42.33%);
  association-part-positional-read-width4000 5,398,305 -> 4,858,265
  (-10.00%; walker -20.84%); replacepart-guarded-decline-fallback
  142,229,191 -> 130,259,320 (-8.42%; walker +2.08%); replacepart-hit
  114,981,851; controls within 0.34%. Panel: rounds -24.84/-23.39/-24.85%,
  zero label medians >2x, r1 pair 0 had four labels >+100% (matcher-single-tiny
  +148.65%, matchq-integer-fail +138.51%, matchq-integer-success +132.83%,
  with-deep-body-small +111.37%), persistent set-part-fixed100-len800 -86.50% (PVM19 +10.48%, shift
  -96.98 pp), set-part-fill-large -76.09% (PVM19 +8.62%), fill-small
  -62.48%, len100 -48.50%, association-positional-read-width4000 -30.53%
  (PVM19 +8.31%), replacepart-guarded-decline-fallback +0.29% (PVM19
  +8.34%), all-label -24.70% (PVM19 -17.41%). Top regressions:
  matcher-single-tiny +23.23%, module-retained-gensym-gc-batch +13.17%,
  deletecases-wide-no-match +11.61%. Records: `.temp/vm-perf/pvm-gate20/`,
  `.temp/vm-perf/panel/pvm20-r*`, `.temp/vm-perf/cg/pvm20-*`.
- 2026-12-19: expression-keyed association cache hashing landed at
  `e1785deb` (11 files). `model/cache.rs` adds the mixing Fx-style
  `ExprCacheHasher` (every word feeds the state) with `ExprIndexMap` and
  `ExprSet`; both association canonicalization maps in
  `kernel_data/association_data.rs` and the large-association duplicate-key
  set in `eval_core/stability.rs` switch off default SipHash. Derived pins
  refreshed: options/VM frontiers 2329->2331 (RET002 2216->2218; RET001 20 /
  RET003 93 unchanged), C2 prepared target bodies 76 unchanged; ownership
  attributes 2368->2369 (+1 row), captures 3845, macros 3646, storage 206,
  host_payloads 91 unchanged (line shifts), self_reaching
  `AssociationSelectorNode` 622->624; typed-slot receipts and LP01 stamps
  unchanged; no new tests. Gate PVM21 (1 h 07 min): format, workspace
  4,731/0/67 (74 targets, 9 native ZeroMQ, D3 name review clean), shape
  runtime 98/0, slots 11/0/1 and std 67/0 both configs, post_oracle 532/532
  both hash configs with LP01 858/858 five modes, images green. Default CLI
  sha256
  `0f500ec127d6d46297bc2be8ca147b1c4c0dfa5146d938e30adeae654090b9b5`;
  `.text` `2797924dfd14eb5c259b76a3eb241d10b94533348e643cddc78eea1c481556e6`
  9,645,392 B; `.rodata`
  `c18b9d865e6855423a798d9cd2e43ce7aa1de1eff380279ae242c2a9a2345699`
  393,372 B. Callgrind paired PVM20 -> PVM21: keysort-default-wide
  114,148,099 -> 77,703,033 (-31.93%), keysortby-default-wide 214,354,400
  -> 177,558,671 (-17.17%), keysort/keysortby callbacks -8.6%..-12.4%,
  sort/sortby/reversesort and association-key-read controls flat within
  0.01%. Panel: disturbed set archived at
  `.temp/vm-perf/panel/pvm21-disturbed/`; fresh rounds
  -27.72/-25.64/-27.46%, zero pairs_above_2x, max pair +23.88%
  matcher-single-tiny r3, persistent keysort-default-wide -21.04% (PVM20
  +7.40%, shift -28.44 pp), keysortby-default-wide -18.72%, association
  set-key incremental large/small -36.11/-34.57%, all-label -26.42% (PVM20
  -24.70%). Top regressions: matcher-single-tiny +20.21%,
  module-retained-gensym-gc-batch +12.65%, deletecases-wide-no-match
  +9.10%. Records: `.temp/vm-perf/pvm-gate21/`,
  `.temp/vm-perf/panel/pvm21-r*`, `.temp/vm-perf/cg/pvm21-*`.
- 2026-12-19: Apply level-zero direct head replacement landed at
  `25a291f2` (2 files). `functional_ops/apply_map/mod.rs` `eval_apply`
  returns `Expr::call(operator, args.to_vec())` directly for non-association
  calls when `include_heads` is false and the levelspec is exactly `{0}`;
  atoms and associations keep the general path; a new `apply_map` test
  covers plain/nested/explicit-0/`Heads -> False`/association/atom forms.
  Derived pins unchanged (ownership inventories, production census 2331 with
  RET001 20 / RET002 2218 / RET003 93, C2 bodies 76, typed-slot receipts and
  LP01 stamps). Gate PVM22 (1 h 06 min): format, workspace 4,732/0/67 (74
  targets, 9 native ZeroMQ, D3 name review clean; one new test passed),
  shape runtime 98/0, slots 11/0/1 and std 67/0 both configs, post_oracle
  532/532 both hash configs with LP01 858/858 five modes, images green.
  Default CLI sha256
  `e1b157c2bfc5ed57f933078ad7c21624ee67fb793680d43a890b55ba4702bcfe`;
  `.text` `13e4968aaa27279a461901d347d182b2bdea2af81252b8311c3c1adf2078b49a`
  9,646,080 B; `.rodata`
  `0a5eafccdda5309f75a9b187759f48e350dd020107f7d0cc20289495d3a9f145`
  393,372 B. Callgrind paired PVM21 -> PVM22: with-deep-body-small
  381,577,936 -> 319,004,172 (-16.40%), subvalue-unguarded-miss 173,870,185
  -> 170,598,432 (-1.88%), block-local -0.01%, module -0.00%, deletecases
  +0.00%, keysort +0.04%. Panel: rounds -26.96/-26.28/-27.18%, zero
  pairs_above_2x, max pair +24.50% matcher-single-tiny r3, persistent
  with-deep-body-small -15.28% (PVM21 +4.98%, shift -20.26 pp), all-label
  -27.19% (PVM21 -26.42%). Top regressions: matcher-single-tiny +19.65%,
  module-retained-gensym-gc-batch +14.98%, deletecases-wide-no-match
  +11.65%. Records: `.temp/vm-perf/pvm-gate22/`,
  `.temp/vm-perf/panel/pvm22-r*`, `.temp/vm-perf/cg/pvm22-*`.
- 2026-12-19: flat Block body template reuse landed at `a26bad51` (5 files).
  `module_template.rs` accepts zero-parameter templates and
  `vm/scope/bindings.rs` routes `Restore::Block` flat call bodies (symbol
  head, all-atomic arguments) through `ModuleTemplate`, rechecking decisions
  and guards per reuse; non-flat Block and `With` keep the substituted path;
  two new `module_template` tests cover reuse and changed dynamic bindings.
  Derived pins: unknown_captures 3845->3846, unknown_macros 3646->3647 (line
  shifts plus `flat_call_body`), dynamic scope retention census bodies
  568->569 and RET002 5953->5958 (first gate attempt failed on these pins,
  corrected before green); unknown_attributes 2369, unknown_storage 206,
  host_payloads 91, production census 2331 (RET001 20 / RET002 2218 /
  RET003 93), C2 bodies 76, typed-slot receipts and LP01 stamps unchanged.
  Gate PVM23 (1 h 07 min): format, workspace 4,734/0/67 (74 targets, 9
  native ZeroMQ, D3 name review clean; two new tests passed), shape runtime
  98/0, slots 11/0/1 and std 67/0 both configs, post_oracle 532/532 both
  hash configs with LP01 858/858 five modes, images green. Default CLI
  sha256
  `58e7cfb5e85edb8957781dc6f9278718a881f890357cac40d6f81eb8bf689f45`;
  `.text` `bbe3097d431e758630a7de0e4529afc47bd9e4f7f91edcc0c652fb935e8c5ea6`
  9,646,112 B; `.rodata`
  `2288fd660a6c5c1174be47ebd03b9ffcae9cb5afac3b865037140b14db376975`
  393,372 B. Callgrind paired PVM22 -> PVM23: block-local 111,982,820 ->
  103,108,144 (-7.93%), controls within +0.16%; low-runtime controls
  association positional reads -0.01%, loop-empty +0.00%, character-range
  +0.76%. Panel: disturbed set archived at
  `.temp/vm-perf/panel/pvm23-disturbed/`; fresh rounds -24.64/-23.52/-26.48%,
  zero pairs_above_2x, max pair +35.33% module-retained r2, persistent
  block-local -6.20% (PVM22 +5.38%, shift -11.58 pp), all-label -24.89%
  (PVM22 -27.19%); largest control drift association positional read
  +20.87 pp with flat Callgrind. Top regressions: matcher-single-tiny
  +20.49%, deletecases-wide-no-match +12.33%, module-retained-gensym-gc-batch
  +10.89%. Records: `.temp/vm-perf/pvm-gate23/`,
  `.temp/vm-perf/panel/pvm23-r*`, `.temp/vm-perf/cg/pvm23-7-*`,
  `.temp/vm-perf/logs/pvm23-*`.
- 2026-12-19: iterative DeleteCases traversal landed at `0ecea081` (8 files).
  Preallocates rebuilt argument vectors, moves the next child instead of
  cloning it, folds atomic-blank verdicts into the traversal loop with inline
  leaf handling, and returns a flat call with atomic arguments unchanged when
  no level-one child matches under an atomic Blank; new
  `deletecases_flat_atomic_blank_keeps_unchanged_and_falls_back` test.
  Derived pins: unknown_captures 3846->3848, unknown_macros 3647->3651 (line
  shifts plus the new traversal bodies); C4 reconstruction retention census
  bodies 231->236, RET002 3157->3212, RET003 85->88; unknown_attributes 2369,
  unknown_storage 206, host_payloads 91, production census 2331 (RET001 20 /
  RET002 2218 / RET003 93), C2 bodies 76, typed-slot receipts and LP01 stamps
  unchanged. Gate PVM24 (1 h 05 min 47 s): format, workspace 4,735/0/67 (74
  targets, 9 native ZeroMQ, D3 name review clean; one new test passed), shape
  runtime 98/0, slots 11/0/1 and std 67/0 both configs, post_oracle 532/532
  both hash configs with LP01 858/858 five modes, images green. Default CLI
  sha256
  `7346991fe301eee302844ee6f945c615121e9bb9a5c34fe9e097b01baa4810c6`;
  `.text` `0164574b67dfb5adecac47575d17551f707dc05e1de28e65cd9ac3847d5a13c4`
  9,648,128 B; `.rodata`
  `79828cd731a3ea0d30557942cd2c5b4c851f7f1412b9df95c4c220e0f8281fd7`
  393,404 B. Callgrind paired PVM23 -> PVM24: deletecases-wide-no-match
  22,210,681 -> 868,097 (-96.09%), association 73,201,407 -> 62,872,043
  (-14.11%), leaf-delete 334,265,118 -> 335,228,241 (+0.29%), other controls
  -0.23%..+0.04%. Panel: clean set, rounds -25.14/-25.09/-25.40%, zero
  pairs_above_2x, max pair +29.58% module-retained r3, persistent
  deletecases-wide-no-match -98.55% (PVM23 +12.33%, shift -110.88 pp),
  association -25.03%, leaf-delete -17.40%, all-label -25.09% (PVM23
  -24.89%). Top regressions: matcher-single-tiny +21.05%,
  module-retained-gensym-gc-batch +15.63%, subvalue-unguarded-miss +5.56%.
  Records: `.temp/vm-perf/pvm-gate24/`, `.temp/vm-perf/panel/pvm24-r*`,
  `.temp/vm-perf/cg/pvm23-del7-*`, `.temp/vm-perf/cg/pvm24-del7-*`,
  `.temp/vm-perf/logs/pvm24-*`.

- 2026-12-19: direct exact MatchQ path landed at `ad96d185` (8 files). A raw
  plain exact call pattern (`exact::raw`, revalidated by `exact::prepared`)
  schedules Eval/Prepare/MatchPrepared directly, compares head and arguments
  inline with `exact::checked_equal`/`exact_atom_equal` under per-child
  polling, and skips subject normalization for flat atom calls and pattern
  scanning for flat atom heads in `prepare`; observed, debugger-attached,
  attribute/definition, unequal-arity and non-atomic shapes keep the ordinary
  matcher. pi added the audit-F5 falsifier
  `nested_subjects_preserve_exact_polls_and_require_equal_arity`. Derived
  pins: unknown_captures 3848->3849, unknown_macros 3651->3653
  (unknown_attributes 2369 unchanged); C4 reconstruction retention census
  bodies 236->238, RET001 44->45, RET002 3212->3246, RET003 88->89;
  unknown_storage 206, host_payloads 91, production census 2331, C2 bodies
  76, typed-slot receipts and LP01 stamps unchanged. Gate PVM25b (1 h 05 min
  46 s): format, workspace 4,736/0/67 (74 targets, 9 native ZeroMQ, D3 name
  review clean; new test passed), shape runtime 98/0, slots 11/0/1 and std
  67/0 both configs, post_oracle 532/532 both hash configs with LP01 858/858
  five modes, images green. Default CLI sha256
  `dd9e87c505594ea61f1499bf847f069222346f6684344bbca87aeba7fc158839`;
  `.text` `5f82394dbec04f08008c2e7d32288a4519451a43f729eba017643848aed04ea5`
  9,650,704 B; `.rodata`
  `a4b63678bb68ac93ed334d4b7688002845a3097632f73dadddbba2c9c27f6a54`
  393,452 B. Callgrind paired PVM24 -> PVM25: matcher-single-tiny
  187,534,780 -> 168,669,903 (-10.06%), deletecases-leaf -0.77%,
  rule-rhs -0.42%, other controls -0.18%..+0.08%. Panel (walker-referenced
  method caveat in report): clean set, rounds -26.11/-27.45/-26.11%, zero
  pairs_above_2x, max pair +81.13% table-iterator-symbol r1 pair0, persistent
  matcher-single-tiny +2.86% (PVM24 +21.05%, shift -18.19 pp), wide-small
  -80.86%, wide-large -82.17%, all-label -26.40% (PVM24 -25.09%). Top
  regressions: module-retained-gensym-gc-batch +12.43%,
  subvalue-unguarded-miss +5.23%, matcher-single-tiny +2.86%. Records:
  `.temp/vm-perf/pvm-gate25b/`, `.temp/vm-perf/panel/pvm25-r*`,
  `.temp/vm-perf/cg/pvm24-final-*`, `.temp/vm-perf/cg/pvm25-final-*`,
  `.temp/vm-perf/logs/pvm25-*`.
- 2026-12-19 audit remediation: the independent GLM-5.3 audit of D3, OPT3 and
  PVM1-PVM25 returned READY WITH FIXES with no semantic defect. F1 fixed
  `tools/lab.py` capture isolation and added `ledger-status.tsv`; 19 material
  targets remeasured fresh (609 rows: 577 intact, 32 historical overwritten,
  0 missing, 0 mismatch). F2 walker-referenced method caveat and OPT3
  neighbor shifts are in the report; same-path parent-vs-child harness is
  still unwalked. F3/F4 metrics corrected above and in the report; F5 PVM25
  test added; F6 hygiene snapshot refreshed, TODO archival still pending.
  An independent Mistral 5 Flash comparison audit reproduced the numeric and
  panel record and returned the same verdict (`.temp/vm-perf/review/`).
- 2026-12-19: borrowed subvalue admission landed at `0a0f112e` (6 files).
  `Scan::next` in `vm/reconstruct/definitions.rs` now loops to an admitted
  survivor and returns the owned pair directly; the shared `admit` gate takes
  borrowed rule/target references and reports `candidate`/`skipped` around the
  unchanged shape and nested-miss checks. `Table::Sub` tests the live rule
  against `&scan.normalized` before `candidate!` or target cloning, while
  Down/prior keep their direct owned returns. Seven tests include a
  clone-count falsifier calibrated against the old scan (1 vs 0) and an eager
  mutant (1 vs 0, 3 vs 1); a first-draft `Entry` enum was replaced after its
  hit-path window showed extra moves. Derived pins: 7 UnknownConstruct
  coordinate replacements (row counts 2369/3849/3653 unchanged); C4 census
  bodies 241, RET001 45, RET002 3254, RET003 89. Gate PVM26b (1 h 04 min
  51 s): workspace 4,743/0/67 (74 targets, 9 native ZeroMQ, 7 new tests,
  D3 name review clean), shape 98/0 + slots 11/0/1 + std 67/0 both configs,
  post_oracle 532/532 both hash configs with LP01 858/858 five modes, image
  sha `2128f45abb4e5c46da655b2574bd4a4dd8e4c7945ee8111fd8e8a9abbbe68839`,
  `.text` `6ffe4982cfbdf2d77b903b8113f1bdffa171f91fe86d842ad033e21a8472a84d`
  9,650,784 B, `.rodata`
  `776328d5c1a34eac1869cf0457f1b7a7e8122f6f919cb2d8c61393679433c4e4`
  393,452 B. Paired Callgrind PVM25 -> PVM26b: subvalue-unguarded-miss
  170,785,961 -> 151,608,587 (-11.23%); subvalue-unguarded-hit +0.26%,
  other controls -0.09%..+0.08%. Panel (walker-referenced): rounds
  -28.91/-27.23/-28.20%, persistent subvalue-unguarded-miss -10.81% (PVM25
  +5.23%, shift -16.04 pp), hit neighbor +0.57%, all-label -27.87%; only
  five positive persistent labels remain (module-retained +11.66% largest).
  Ledger audit: 655 rows, 623 intact, 32 historical overwritten, 0 missing,
  0 mismatch. Three-way diagnosis comparison report:
  `.temp/vm-perf/compare/comparison-report.md`. Records:
  `.temp/vm-perf/pvm-gate26b/`, `.temp/vm-perf/panel/pvm26b-r*`,
  `.temp/vm-perf/cg/pvm26b-final-*`, `.temp/vm-perf/pvm26/`.

- 2026-12-20: PVM27 borrowed template-call completion and direct bloom tags
  landed (pi draft; 7 source files + 3 new test modules). Part A unions the
  held stability bloom directly from `upvalue_tag_symbol_at_position`; Part
  B compares a unary Held/structural chain to the sole Module gensym via
  `CallComparison`/`compare_symbol_chain` and shares `finish_compared_call`,
  guarded by `Program::compare_template_call` (sole activation/gensym,
  parameters, guards, no native segment/suspension/abandonment/observers/
  repr profile) with `held.instantiate` fallback. 11 new tests incl.
  collector/render falsifiers and six observer/reentrancy/suspension
  boundary cases; existing template test pins `(0 rebuilds, 4 equal, 4
  changed)`. Derived pins: unknown_attributes 2369->2370 (captures 3849,
  macros 3653 unchanged rows); option-receivers 431->425; retention census
  2331->2291 kinds (19,2181,91), C3b bodies 569->574 RET002 5958->5983;
  typed-slot method ordinals 245/273/250; LP01 producer stamp. Gate PVM27
  (1 h 05 min 35 s): format, workspace 4,754/0/67 (74 targets, 9 native
  ZeroMQ, 11 new tests, D3 name review clean), shape 98/0 + slots 11/0/1 +
  std 67/0 both configs, post_oracle 532/532 both hash configs with LP01
  858/858 five modes, warnings empty. Image sha
  `f1084c1fabd34f97572b4d9abead9887525dae207942a651868459da8c5ef108`,
  `.text` `829b63dbfd2053fb5998703c0bd189baf7a45b4a29785e3230f332a80e525f71`
  9,652,480 B, `.rodata`
  `a97af3e99ffbd9b0dc99642ffd0810494cfc41e1806628b2014c75e319ac7251`
  393,452 B. Paired Callgrind PVM26b->PVM27: module-retained-gensym-gc-batch
  6,362,436 -> 5,754,208 (-9.56%); controls +0.013%..-0.512%. Panel
  (walker-referenced): rounds -27.74/-26.40/-27.52%, persistent target
  -5.63% (rounds +4.88/-5.63/-9.32, 10/12 pairs negative; previously
  +11.66%), all-label -27.27%; 8 positive persistent labels remain, largest
  matcher-single-tiny +4.71%, none >5%. Same-path parent-vs-child (F2
  harness, pvm26b-final vs pvm27-final): all-label medians
  -0.41/+0.12/+0.02%, target persistent -12.78% (12/12 pairs negative,
  range -3.64%..-24.62%); 11 short labels shifted >+2% (max +10.13%) but
  paired Callgrind shows their Ir within +0.0012% (layout shifts). Ledger
  audit: 692 rows, 660 raw paths, 660 intact, 32 historical overwritten, 0
  missing, 0 mismatch. Records: `.temp/vm-perf/pvm-gate27/`,
  `.temp/vm-perf/panel/pvm27-r*`, `.temp/vm-perf/panel/pvm27-parent-r*`,
  `.temp/vm-perf/cg/pvm27-final-*`, `.temp/vm-perf/pvm27/`,
  `.temp/vm-perf/logs/pvm27-*`.

- 2026-12-20: PVM28 completion parity and exact-MatchQ residual landed (pi
  draft; 9 source/test files incl. 6 new tests). Part A specializes
  `finish_call` on `CallSource` (actual source or comparison proof),
  removing the PVM27 wrapper and the empty-local source clone; Part B borrows
  the plain Blank pattern when head attributes lack Flat/Orderless, replaces
  the discarded `call_preparation_metadata` with
  `cached_attribute_set_for_symbol` in `issue_operand15`, and compares
  prepared symbol heads by identity. Derived pins: ownership 77
  coordinate-only rows (attributes 2370, captures 3849, macros 3653 counts
  unchanged); C2 bodies 76 RET002 1053->1054; C3b bodies 574 RET002
  5983->5993; EDGE_ALL resolved 19179->19176 / rejected 63880->63903
  disclosed; typed-slot method ordinals 245/273/250->247/275/252; LP01
  55/875 producer stamp `guest/mod.rs:770` fnv1a64. Gate PVM28 (1 h 04 min
  38 s): format, workspace 4,760/0/67 (74 targets, 9 native ZeroMQ, 6 new
  tests, D3 name review clean), shape 98/0 + slots 11/0/1 + std 67/0 both
  configs, post_oracle 532/532 both hash configs with LP01 858/858 five
  modes, warnings empty. Image sha
  `f85730aa036799da7765699e54dba7a9eadc6420a58d3ce0d08f5865eb6d16c3`
  14,823,096 B, `.text`
  `42a60762a12e6c52410674189b944b9b0e30dc174cffab3dcbb45bb0c05ed3bb`
  9,654,464 B, `.rodata`
  `47828a87e051ddf4ae0ed4f9e0f10c6fb89d462d01c44d167b7a640d9386d942`
  393,452 B. Paired Callgrind PVM27->PVM28 (official gate image):
  matchq-integer-success 68,931,842->65,236,460 (-5.36%; now -1.46% vs
  walkerbase), matchq-integer-fail 70,483,647->66,781,489 (-5.25%; -1.66%
  vs walkerbase), matcher-single-tiny 168,732,366->165,444,553 (-1.95%;
  still +4.04% vs walkerbase); other labels and controls neutral within
  +0.09%; module-retained first +0.35% within 0.66% capture noise (repeat
  -0.40%, candidate -0.42%). Walker panel all-label medians
  -28.48/-28.04/-28.23%; persistent exact-MatchQ -8.84%/-8.79%/+0.47%.
  Same-path parent panel (pvm27-final vs pvm28-final): all-label medians
  +0.08/-0.37/+0.03%, exact-MatchQ persistent -6.91%/-8.33%/-2.97%
  (12/12, 12/12, 10/12 pairs negative); 5 labels >=+2% wall have Ir
  -0.35%..-0.001% (layout). Ledger audit: 753 rows, 721 raw paths, 721
  intact, 32 historical overwritten, 0 missing, 0 mismatch. Records:
  `.temp/vm-perf/pvm-gate28/`, `.temp/vm-perf/panel/pvm28-r*`,
  `.temp/vm-perf/panel/pvm28-parent-r*`, `.temp/vm-perf/cg/pvm28-final-*`,
  `.temp/vm-perf/pvm28/`, `.temp/vm-perf/logs/pvm28-*`.

- 2026-12-20: PVM29 guarded StringReplace landed (pi draft; 5 source/test
  files incl. 5 new tests): shared rule-list and rule-shape helpers; preflight
  validates only list/rule shape and LHS pattern before options without
  splitting RHS, finish_options builds owned rules once; per-rule and
  lookahead exact literal matching uses starts_with when case-sensitive;
  guards, rule order, suspension, IgnoreCase/captures/anchors unchanged.
  Pins: ownership 37 coordinate-only rows (captures 20, macros 17;
  attributes/storage/host payloads unchanged); C4 bodies 241->243, RET002
  3254->3265 (RET001 45, RET003 89 unchanged); typed-slot and LP01 unchanged.
  Gate PVM29 (1 h 06 min 01 s): format, workspace 4,765/0/67 (74 targets, 9
  native ZeroMQ, 5 new tests, D3 name review clean), shape 98/0 + slots
  11/0/1 + std 67/0 both configs, post_oracle 532/532 both hash configs with
  LP01 858/858 five modes, warnings empty. Image sha
  `9ea33ec49495b5d0413163363c53907655eed9f85eac5d4afeaeb057b3cc9f21`
  14,823,096 B, `.text`
  `9097085dd8c2167592f75bda456603741a2b07526dd0f1a928863902792d7aae`
  9,655,008 B, `.rodata`
  `87b4c13e7fc4f9a8b5a5ccb0c5475dc730ce7a0ee15fdf8b1acff9746cb4c1bf`
  393,452 B. Paired Callgrind PVM28->PVM29 (matched 17-label selection):
  stringreplace-guarded-hit 154,833,530->137,659,090 Ir (-11.09%; now -9.68%
  vs walkerbase), decline-fallback 188,024,056->158,495,482 (-15.71%; -12.85%
  vs walkerbase), single-literal-unguarded -1.22%, pattern-unguarded -1.50%;
  controls within +0.1% except literal-string +0.31..0.61% (memcmp path);
  matched-label recapture key for module-retained. Walker panel all-label
  medians -27.80/-28.21/-26.47%; persistent guarded-hit -9.98%, decline
  -11.88% (12/12 negative), single-literal -14.20%, pattern -23.18%;
  remaining positive persistent 4 (module-retained +3.65,
  table-iterator-pair-list +2.29, matcher-single-tiny +0.79,
  subvalue-unguarded-hit +0.34). Parent panel (pvm28-final vs pvm29-final):
  persistent guarded-hit -11.89% (repeat -11.72%), decline -15.59% (repeat
  -15.93%); 16 labels >=+2% wall (max loop-empty +9.27, repeat +10.18) all
  paired Ir neutral within 0.1% except literal-string +0.31..0.61%
  (layout/microarchitectural from +544 B .text shift); all remain faster
  than walkerbase. Ledger audit: 850 rows, 818 raw paths, 818 intact, 32
  historical overwritten, 0 missing, 0 mismatch. Records:
  `.temp/vm-perf/pvm-gate29/`, `.temp/vm-perf/panel/pvm29-r*`,
  `.temp/vm-perf/panel/pvm29-parent-r*`,
  `.temp/vm-perf/panel/pvm29-parent2-r*`,
  `.temp/vm-perf/cg/pvm29-final-*`, `.temp/vm-perf/pvm29/`,
  `.temp/vm-perf/logs/pvm29-*`.

- 2026-12-20: PVM30 immediate single-held-atom Build landed (pi draft; 3
  source/test files incl. 7 new tests): Op::Build after issue/take completes a
  canonical System Hold with one raw Atom operand directly when slots are
  exactly [(Hold,true)], attrs live-equal HoldAll|Protected, unobserved,
  repr-profile off and no upvalue/downvalue scan; shared complete_build tail
  and build_needs_scan helper; finish_build live metadata/capability/handler
  unchanged; observed, scanned, wrapped, spliced, non-atom or multi-operand
  Builds keep the full path. Pins: ownership UnknownConstruct 10,078->10,080
  (macros +2 matches! rows; captures 25 and attributes 1 coordinate shifts;
  storage 206, host payloads 91 unchanged); C3b bodies 574->577, RET002
  5993->6022, RET003 196->198 (RET001 30; C2/C4/C5/C6 and rejection census
  unchanged); typed-slot D2Dispatch method275->279 only; LP01 unchanged.
  Gate PVM30 (1 h 06 min 00 s): format, workspace 4,772/0/67 (74 targets, 9
  native ZeroMQ, 7 new tests, D3 name review clean, oracle 532/0/0), shape
  98/0 + slots 11/0/1 + std 67/0 both configs, post_oracle 532/532 both hash
  configs with LP01 858/858 five modes, warnings empty. Image sha
  `19d5f0dc2e4d1d3c269055b0d81d2f04b15559f4a684e266f983c2ff12df3363`
  14,823,632 B, `.text`
  `b8876f394b68feea3300233645dfac7fca6d28895b820f74c277104aa14ec4b1`
  9,656,384 B (+1,376 B), `.rodata`
  `46841d3f673a76ace8e716ee8426ad780eef878881332c220f886c618c03e709`
  393,452 B. Paired Callgrind PVM29->PVM30 (matched 17-label selection):
  module-retained-gensym-gc-batch 5,730,029->5,520,970 Ir (-3.65%; repeat
  5,738,188->5,550,627, -3.27%; allocator purge spread); controls within
  -0.21..+0.15%; remaining Ir gap vs walkerbase +13.37% (was +17.67%).
  Walker panel all-label medians -26.87/-27.88/-26.48%; target persistent
  -1.02% (rounds -1.02/-2.86/+2.71), leaving persistent positives 3:
  table-iterator-pair-list +2.64%, subvalue-unguarded-hit +2.01%,
  matcher-single-tiny +0.39%. Parent panel target -2.26% (repeat -4.64%);
  17 labels >=+1.5% union wall (stringreplace family +1.5..2.3%, max
  literal-string +4.34) all paired Ir neutral except literal-string +0.28%
  memcmp path; symbol shifts +0x420/+0x560 from +1,376 B .text; all remain
  faster than walkerbase. Ledger audit: 935 rows, 903 raw paths, 903 intact,
  32 historical overwritten, 0 missing, 0 mismatch. Records:
  `.temp/vm-perf/pvm-gate30/`, `.temp/vm-perf/panel/pvm30-r*`,
  `.temp/vm-perf/panel/pvm30-parent-r*`,
  `.temp/vm-perf/panel/pvm30-parent2-r*`,
  `.temp/vm-perf/cg/pvm30-final-*`, `.temp/vm-perf/pvm30/`,
  `.temp/vm-perf/logs/pvm30-*`.

- 2026-12-20: PVM31 current-subvalue binding reuse landed (pi draft; 6
  source/test files incl. 9 new tests): `fast_match.rs` exposes
  `vm_nested_definition_match`; `definitions.rs` adds `Admission::{Reject,
  Check, Current}` and transient `Next::{Check, Bound}`; only the live
  indexed `Table::Sub` reuses a current compiled success for two Call nodes
  on the head spine ending in an exact symbol with Single Exact/Blank leaves
  (Named once), <=5 args total, no profile turn, `unobserved`, repr-profile
  off, no observers, empty previous bindings, reserving 3+n work slots and
  polling 3+n+2k times before the ordinary Matched/Boolean pair. Guards,
  optional/sequence/attributed/nested shapes, stale revisions and observed
  paths keep the owned matcher. Tests: 9 new hits tests, pi's six mutants,
  director's independent 72 targeted + full runtime (1,756/0/7 + 22 doc) and
  three mutants (unobserved, poll count, reserve) red then restored.
  Pins: ownership UnknownConstruct 10,080->10,084 (attributes +1, macros +3,
  captures 20 coordinate-only shifts; storage 206, host payloads 91
  unchanged); C4 bodies 243->245, RET001 45, RET002 3265->3305, RET003
  89->92 (C2/C3b/C5/C6 and rejection census unchanged); typed-slot and
  LP01 unchanged.
  Gate PVM31 (1 h 05 min 32 s): format, workspace 4,781/0/67 (74 targets, 9
  native ZeroMQ, 9 new tests, D3 name review clean, oracle 532/0/0), shape
  98/0 + slots 11/0/1 + std 67/0 both configs, post_oracle 532/532 both hash
  configs with LP01 858/858 five modes, warnings empty. Image sha
  `37229c865a32076b3f70dba652d327937a74487ad9a35068f66816c23d9b8f52`
  14,827,576 B (+3,944 B), `.text`
  `d0b4dd1345a03edb6db7d6a836e2ec96f700e126d6a297d2165ea93b780472e0`
  9,660,352 B (+3,968 B), `.rodata`
  `f0eebf003851ee2c0727472335c2f003d0d97e9f6fa2a1f573f2683f747bb234`
  393,516 B (+64 B). Paired Callgrind PVM30->PVM31: subvalue-unguarded-hit
  official 295,991,935->227,844,575 Ir (-23.02%); matched repeat
  296,576,370->227,573,075 (-23.27%; second repeat -23.14%); matched
  walkerbase 277,721,356 -> -18.06% (PVM30 +6.79%). 22-label controls neutral
  within allocator spread; deterministic code cost upvalue-guarded-hit +154k
  (+0.05%), subvalue-unguarded-miss +280k (+0.14..0.18%); parent-positive
  28-label union paired Ir code-neutral except literal-string -0.31% layout
  and the +280k miss overhead (+37.7k/+21.1k two tiny labels); +3,968 B
  .text symbol shifts +0x70/+0xf80. Walker panel all-label medians
  -27.56/-25.72/-26.25%; target persistent -23.59% (0/12 slower), remaining
  positive persistent 2: table-iterator-pair-list +2.95% (Ir -4.72% vs
  walker, layout), matcher-single-tiny +1.58% (paired Ir neutral, +3.85% Ir
  vs walker). Parent panel target -24.78% (repeat -24.82%; all-label
  +0.44%/+0.04% from layout); 28-label union >=+1.5% wall is paired-Ir
  layout/microarch. Ledger audit: 1,119 rows, 1,087 raw paths, 1,087 intact,
  32 historical overwritten, 0 missing, 0 mismatch. Records:
  `.temp/vm-perf/pvm-gate31/`, `.temp/vm-perf/panel/pvm31-r*`,
  `.temp/vm-perf/panel/pvm31-parent-r*`,
  `.temp/vm-perf/panel/pvm31-parent2-r*`,
  `.temp/vm-perf/cg/pvm31-final-*`, `.temp/vm-perf/pvm31/`,
  `.temp/vm-perf/logs/pvm31-*`.

- 2026-12-20: PVM32 exact-MatchQ cursor-turn joins landed (pi draft; 4
  source/test files incl. 8 new tests): `exact.rs` adds `stack_limits`,
  `join_next` and `issue_operand`; Start/Prepare issue subject/pattern after
  one shared guest poll (plain-head revocation moved to Prepare, `unobserved`
  rechecked); MatchPrepared returns the Boolean directly only with empty
  work, exact base slot and unchanged recursion/native stack limits;
  monitors, repr profile, test turns/observers and changed limits keep
  ordinary turns; pending work or answer restored before stop. Tests: 5
  `exact/turns.rs` + 3 integration tests, pi's 9 mutants, director's
  independent 120 focused + runtime 1,764/0/7 + 22 doc and 3 mutants (poll,
  stack limits, unobserved) red then restored. Pins: ownership
  UnknownConstruct 10,084->10,085 (attributes +1, captures 10 coordinate
  shifts, macros 8); C4 bodies 245->248, RET002 3305->3323; typed-slot/LP01
  unchanged.
  Gate PVM32 (1 h 05 min 38 s): format, workspace 4,789/0/67 (74 targets, 9
  native ZeroMQ, 8 new tests, D3 name review clean, oracle 532/0/0), shape
  98/0 + slots 11/0/1 + std 67/0 both configs, post_oracle 532/532 both hash
  configs with LP01 858/858 five modes, warnings empty. Image sha
  `e63f8ea068c0258129494ab86c4d7738d765025868a235229ec16b4d1a341e36`
  14,827,832 B (+256 B), `.text`
  `a765481e7c4cd90f14700557184af541f73f15515edd6a1984bb890c5c43f018`
  9,661,456 B (+1,104 B), `.rodata`
  `ced1f91af1e82840ebd6c2c99d228b0aba100c30d1a43359165ee234823bf7f7`
  393,572 B (+56 B). Paired Callgrind PVM31->PVM32: matcher-single-tiny
  official 165,683,720->155,857,935 Ir (-5.930%; code -9.688M); matched
  repeat -5.894% (second -5.566%; code -9.688M both); vs fresh matched
  walkerbase 159,050,994: -2.041%/-1.749% (PVM31 +4.09%/+4.04%). All 21
  matched controls code-neutral/negative (largest deterministic savings in
  Machine::run self: subvalue-guarded -494k, upvalue -452k, default -392k;
  positive totals allocator-only, max official module-retained +1.323% all
  alloc). Parent-positive 16-label union paired Ir code <=0 except
  table-iterator +1,294 (+0.006%); every positive total allocator-only;
  +1,104 B .text shifts +0x450/+0x210/+0x530. Walker panel all-label medians
  -26.42/-24.59/-27.20%; target persistent -4.447% (0/12 slower), leaving
  positive persistent 2: table-iterator-pair-list +3.56% (Ir -4.74% vs
  walker, layout), module-retained +0.12% (GC/allocator noise). Parent panel
  target -7.03% (repeat -6.56%; all-label -0.24%/+0.01%). Ledger audit:
  1,335 rows, 1,303 raw paths, 1,303 intact, 32 historical overwritten, 0
  missing, 0 mismatch. Records: `.temp/vm-perf/pvm-gate32/`,
  `.temp/vm-perf/panel/pvm32-r*`, `.temp/vm-perf/panel/pvm32-parent-r*`,
  `.temp/vm-perf/panel/pvm32-parent2-r*`, `.temp/vm-perf/cg/pvm32-final-*`,
  `.temp/vm-perf/pvm32/`, `.temp/vm-perf/logs/pvm32-*`.

## Active line — suspension VM, route B (ruled 2026-12-01)

- Staged plan `docs/dev/suspension-vm-staged-plan-2026-12-02.md`; Layer C and
  on-demand pause are required features, so route A is ruled out.
- Done: A `01d97ae0`, B1 `25fff031`, B2 `4e5f1e8d`, C1 `3f65526e`,
  C2 `b6b0451c`, C3b `76ea1d7f`, C4 `744d9075`, C5 `85460589`,
  C6 `683544c0`, C7 `187e767f`, C7a `c10612ce`, C7b+C7c `fd9879d3`,
  C8 `b7c8221f`, C9 `7301967b`; stage 0 skipped (the interim fail-closed gap
  stays until D).
- Coverage: 235/235 catalog rows, 2,771/2,771 local variants; forced oracle
  507/507 in both hash configurations; profiler 858/858 on both axes in all
  five flag modes; cross-engine 2,771 local + 24 shared + 209 historical.
  The default CLI stayed byte-identical throughout (no default-path cost).
- A-measurement 2026-12-04 (`70eb34bd` coverage fixes): the VM-default CLI
  runs the full 120-label panel (Clear/ClearAll, typed SetDelayed patterns,
  11 native builtins, inert Derivative admitted). 8-pair VM vs walker,
  control ±2-3%: median of per-label medians **+24.4%**; 85 labels >1%
  slower, 72 >10%, 33 >100% (worst ~8x list-literal); association key reads
  **−96%/−99%** (faster than walker). Perf: `48e204e3` (association
  completion walk + per-read own-value rebuild fixed), `2520c78f` (string
  cursor copies non-matching runs in one step). Two block-cache designs were
  measured and rejected (panel wash).
- Perf `bb400b5c` (stable atom symbols): `push_expression` returns a stable
  atom symbol from a literal frame, rechecked at execution against the
  symbol-cache generation; the falsifier test fails without the recheck.
  Isolated 4-pair old-VM vs new-VM A/B: median −0.39%, 36 labels >1% faster
  / 10 slower, none >10% slower; do-count-null −33.6%, loop-empty −36.0%,
  do-iterator-null −31.6%, block-symbol-only −7.5%, guarded own-value read
  −8.4%. The walker-referenced panel is noise-bound across runs (+26.9% →
  +27.8% this run; 21–23% earlier), so the isolated A/B is the claim. The
  census and ownership inventories record the two new call edges and macro
  rows.
- Perf `fd6514e2` (stable inert data): a `List`/`Rule`/`Key`/`RuleDelayed`
  call the stability cache proves a fixed point returns through the literal
  frame, rechecked at execution against the same cache; Association is
  excluded so a wide literal cannot thrash the call-cache cap. Isolated
  4-pair old-VM vs new-VM A/B: median +0.22%, 37 labels >1% faster / 38
  slower, none >10% slower. Walker-referenced +27.8% → +26.2% (base drift
  +0.7%), labels >100% slower 33 → 27: list-literal +713% → +111%,
  table-small +151% → +38%, appendto-list-large +177% → +36%,
  replace-leaf +147% → +28%. The falsifier fails without the recheck.
- Perf `a1a03e9a` (default-attribute memo): the VM stability walk and list
  compilation asked for a symbol's default attribute set once per data node
  (2.24M lookups in a 20k-iteration rule-RHS probe, 53% of its
  instructions). The default set is now memoized by interned symbol id in
  test/`--features` builds only, so the walker CLI stays byte-identical; a
  constant-key mutation of the cache fails the per-symbol falsifier.
  Callgrind: rule-rhs-deep 2,777M → 1,447M Ir (−47.9%), with-deep 3,555M →
  1,932M (−45.6%), replaceall-simple −11.5%; matchq/matcher unchanged.
  Isolated 4-pair old-VM vs new-VM panel: rule-rhs −49.5% (4/4 pairs),
  with-deep −47.6% (4/4), replace-leaf −27.7%, deletecases-leaf −23.7%,
  take-multispec −15.2%, replaceall-simple −13.2%; 37 labels >1% faster,
  21 slower. The slower set is sub-millisecond label noise: association
  reads and sort-default-wide alternate sign with pair order and their
  instruction counts fall or hold (association −3.0%, sort +0.14%).
- D-bar status after `a1a03e9a` (4-pair walker-referenced panel, fresh
  binaries, base = default walker CLI): overall median **+18.0%**; 76 labels
  >1% slower / 39 >1% faster, 65 >10%, 26 >100% (2x), all 4/4 pairs. Worst:
  replaceall-simple +296%, do-count-null +251%, matcher-single-tiny +212%,
  matcher wide +181..198%, matchq +174..190%. Since the A-measurement
  (+24.4%, 33 >2x, worst ~8x) and `fd6514e2` (27 >2x), the count fell to 26
  and the worst to ~3x. The aggregate drifts a few points between runs; the
  isolated A/B remains the causal claim. Remaining clusters: loop-body and
  rule-RHS compile cost (literals +93..98%, block repeat +129..155%,
  do-count-null +251%, replaceall +296%), matcher/matchq (compile +
  dispatch), wide no-match scans, downvalue lookup, module chain escape.
- Perf `3e673f5f` (scope-hosted literals): a scope's literal child no longer
  takes a separate Literal frame; the scope keeps the pending expression,
  rechecks the stability verdict at delivery (a host API can flip it while
  the machine is parked; the falsifier test fails without the recheck) and
  delivers it on its own turn. The compiled path compiles directly instead
  of repeating push_expression's checks. Callgrind: Do[Null] 31,816,368 →
  26,003,911 Ir (−18.3%), integer literal −11.9%, list literal −9.9%;
  costs: own-value symbol body +1.35% Ir, matchq control +0.55% Ir (the
  scope frame grew 32 bytes). Isolated 4-pair old-VM vs new-VM panel:
  do-count-null −20.2%, literal-integer −17.5%, literal-string −17.1%,
  list-literal-small −16.4%, loop-empty −17.2%, do-iterator −16.2% (0/4
  pairs slower); median +1.05%, 65 labels >1% slower / 20 faster; the two
  Table labels move +9..11% with identical instruction counts (the layout
  noise floor).
- D-bar status after `3e673f5f` (walker-referenced panel): labels above 2x
  26 → 25; list-literal-small +112% → +82% and loop-empty +104% → +48%
  crossed below 2x; with-deep-body-small crossed above (direct panel +0.6%,
  drift). Worst: replaceall +295%, matcher-single-tiny +226%, matcher wide
  +194..205%, matchq +193..197%, do-count-null +162%. Remaining clusters:
  matcher/matchq compile + dispatch, replaceall and rule-RHS compile, block
  repeat, wide no-match scans, downvalue lookup, module chain escape.
- Perf `d36b0be2` (nested-body iterator compile, the confirmed design): each
  Do/Table/Sum/Product invocation compiles its body once into a nested block
  and re-enters it while the recorded compile-time decisions still match
  (effective attributes, dispatch kind, feedback/library availability, up to
  four distinct heads, nested blocks; any unclassified read, failed
  speculation, stack-deferred emission or reduced native-stack headroom
  falls back to fresh temporaries). Dynamic reads stay in the instruction
  stream; literal hosting is unchanged. Isolated 4-pair old-VM vs new-VM
  panel: median **−5.88%**; matchq −24%, block-init-null-repeat −20%,
  matcher-single-tiny −10%, replaceall-simple −5.8%, rule-rhs −1.9%; 96
  labels >1% faster, 12 >1% slower. Callgrind: mq-small −13.7% total Ir
  (per-iteration compile 173M inclusive → `iterator_code` 26M),
  rule-rhs-deep −2.1% (`Program::block` 177M → 145M; per-replacement RHS
  builds counted separately), Do[Null] +2.9% Ir. The trivial-body timing
  cluster (+5..8%, 3/4) is that per-entry dispatch cost; do-count-null
  misses the note's ±3% target but the D bar is unaffected. Recovery
  candidate to measure separately (the dispatch lever does not cover it:
  do-count-null is scope-resume-bound): the per-entry validation
  (native-stack headroom sample + decision compare) for tiny bodies, e.g.
  skip it when a body records no decisions and no nested blocks, or
  amortize it by depth/generation.
  upvalue-candidates-wide-small +10.6% (4/4) is layout (Ir +0.1%). Gates:
  workspace 4,323/0/67 (26 new tests), forced oracle 507/507 both hashes,
  default CLI `.text`/`.rodata` byte-identical to C8.
- D-bar status after `d36b0be2` (walker-referenced 4-pair panel, fresh
  binaries): overall median **+9.86%**; **17 labels still >2x** (down from
  25), all 4/4; worst replaceall-simple +281%, matcher-single-tiny +201%,
  matcher wide +179..195%, do-count-null +178%, matchq +130..132%. D remains
  blocked on the 2x bar.
- Dispatch loop (ruled 2026-12-10,
  `docs/dev/suspension-vm-dispatch-loop-design-2026-12-10.md`): implemented
  and measured, then **reverted** under the note's own rule (no aggregate
  gain). Callgrind old→new: mq-small total Ir −3.08%, rule-rhs-deep +1.40%,
  Do +0.74%; issued bytecodes equal (400,009 / 300,018 / 9; bare
  `Push, Discard, Push` calibrates 3 issues, old 4 / new 2 original turns);
  run self (helper inlined) +5.58% / +17.1% / +4.89%. Isolated 4-pair
  old/new VM panel: median −0.05% (39 labels >1% slower, 37 >1% faster; 20
  slower 4/4 at +3.0..4.9% on list/symbol/association helpers, 25 faster
  4/4 at up to −8.7%); matchq −5.9..6.2%, matcher-single −4.2..4.7%,
  block-init −5.6..6.2%. D recheck: median +9.67%, 18 labels >2x (from 17;
  `sort-default-wide` crossed on an unstable label). Implementation archived
  at `.temp/vm-c9/reverted/`; the trivial-body per-entry validation, the
  scope-resume path and the wide scans remain the post-VM-round seeds.
- Post-VM round (plan confirmed 2026-12-10; details in
  `.temp/vm-c10/round-plan.md` + review): order is StringReplace
  lookahead, typed-blank collections, counted-Do scope reuse, Replace/MatchQ
  cursor, single-dispatch cold path. Validation amortization is parked:
  the six hosted fixtures never reach `iterator_code`/stack-headroom
  (presence check calibrated on MatchQ/guarded), so their +5..8% cluster
  is scope-resume cost.
- Perf rank 1 (single-literal StringReplace lookahead, VM-gated): the
  miss-run test for one unguarded exact case-sensitive literal is a suffix
  comparison; bindings/replacement/1024 budget/pause points unchanged.
  Callgrind total Ir 108,994,354 -> 52,631,605 (-51.71%),
  `best_pattern_match_state` inclusive 56,981,382 -> 863,482; isolated
  4-pair VM panel -42.01% (0/4) on stringreplace-single-literal-unguarded,
  median -0.61%; D recheck +126.44% -> +31.85% but block-init-null-repeat
  crossed above (98.88 -> 100.25, layout), so 17 >2x and +9.66% remain;
  D blocked. Gates: 4 new tests (2 mutants red), oracle 507/507 both
  hashes, CLI `.text`/`.rodata` == C8, workspace 4,327/0/67.
- Perf rank 2 (typed-blank matcher construction, VM-gated): a `Blank[atom]`
  whose Blank head has no Flat/Orderless attributes is compiled to its node
  directly (normalization there is the identity), at the Cases scan site and
  `begin_match`; every other pattern keeps the general compiler. Callgrind
  on count/cases/delete/position: `compile_matcher_for_expr` 102,402 calls /
  71.7M Ir inclusive -> 2 / 0.23M; totals -11.9/-11.9/-12.7/-12.0%; probe
  results byte-identical. Isolated 4-pair VM panel:
  count/cases/position/deletecases-wide-no-match -10.7..-13.7% (0/4),
  median +0.27%, trivial labels +4.0..+8.6% (layout). D: per-label median
  +9.66% -> +8.53% (first time under 10%), >2x 17 -> 15 (`replaceall-simple`
  +279%, matcher-single 188..201%, `do-count-null` +170%, wide-collection
  cluster 103..134%); D blocked. Gates: 3 new tests (3 mutants red), oracle
  507/507 both hashes, CLI `.text`/`.rodata` == C8, workspace 4,330/0/67.
- Perf rank 3 (counted-Do literal scope re-arm, VM-gated): an interior trip
  of a count-only `Do` whose body is the same hosted atom re-arms the popped
  scope in place (same box and frame slot), skipping the second stability
  lookup and the scope round trip; the next delivery still pauses and
  rechecks live stability, and tracing/profile/memory-limit changes while
  parked are re-evaluated. Callgrind on `Do[Null,20000]`: total Ir
  26,411,488 -> 23,388,344 (-11.45%), `symbol_is_atom_evaluation_stable`
  calls 40,001 -> 20,002, `__rust_alloc` 21,576 -> 1,577, `scope_step`
  20,002 -> 3; probe results byte-identical. Isolated 4-pair VM panel:
  do-count-null -17.83% (0/4 slower), wide sort/reverse/set-part labels
  -7.5..-8.1%, median +0.33%; trivial labels +4.0..+7.9% (layout). D:
  per-label median +8.53% -> +10.14% (trivial-label layout shift; per-label
  diff median +0.70%; `do-count-null` +170% -> +134%), >2x stays 15
  (`cases-wide-no-match` out, `block-init-null-repeat` in, threshold
  churn); D blocked. Gates: 5 new tests (4 mutants red), oracle 507/507
  both hashes, CLI `.text`/`.rodata` == C8, workspace 4,335/0/67.
- Perf rank 4 (wide Replace rebuild + in-place exact leaf, VM-gated): an
  all-unchanged rebuild suffix is truncated and the original expression
  pushed without splitting and re-cloning it (`Rewrite::build`); a top
  `Match(Node(Exact, value))` compares by borrowing and drops that work
  item where it sits (`Reconstruction::advance`). Callgrind on the wide
  Replace probe: total Ir 380,564,137 -> 366,720,299 (-3.64%), `split_off`
  100 -> 0 calls, `with_capacity_in` 102 -> 2, `__rust_alloc` 3,739 ->
  3,539, probe byte-identical; on the wide matcher probe: 257,216,190 ->
  244,424,364 (-4.97%), `test` 80,200 -> 100 calls, probe byte-identical.
  Isolated 4-pair VM panel: replace-wide-no-match -9.00% (0/4),
  matcher-single-wide -5.9/-5.1% (0/4), median +0.53%;
  upvalue-candidates-wide-small +12.4% (4/4, layout). D: per-label median
  +10.14% -> +14.41% (panel-to-panel layout noise; per-label diff median
  +0.23pp); targeted labels improve (replace-wide 140.9 -> 119.5,
  matcher-single-wide 181 -> 167 / 193 -> 179), >2x 15 -> 16
  (`cases-wide-no-match` re-entered); D blocked. Gates: 7 new tests
  (3 mutants red), oracle 507/507 both hashes, CLI `.text`/`.rodata` ==
  C8, workspace 4,342/0/67.
- Perf rank 5 (single-dispatch cold path, VM-gated): a bounded inner loop
  inside `Machine::run` keeps the borrowed `Code` frame across simple
  successors; a cold opcode is selected once, polls before its effect when
  reached from inside a run, executes inline and returns to the checked
  turn. Full checks, nonconsuming debugger readiness, the 1,024 cap,
  cold-edge and operand-fault polls, completion/block returns and lexical
  issue order are preserved; a test-only probe counts fetches and issues
  at distinct sites, and the mutation recipe ships beside the tests.
  Callgrind: `mq-small` 1,038,681,494 -> 937,458,433 Ir (-9.74%),
  `rule-rhs-deep` 1,428,957,882 -> 1,405,032,256 (-1.68%), do -0.90%; the
  release binary loads the opcode tag 400,009 times for 400,009 issues,
  and the archived re-index mutant reports 2 selections per issue.
  Isolated 4-pair VM panel: median -3.15%, 99/120 labels faster, 0
  labels >10% slower (two table labels 4/4 at +9.6/+7.4% have unchanged
  callgrind Ir, layout). D: per-label median +14.41% -> +7.73%, >2x
  16 -> 12 (`replaceall-simple` 259%, matcher-single 158-174%,
  `symbol-ownvalue-guarded-read` 131%, `do-count-null` 125%,
  replace/count/delete/cases wide 100-123%); D blocked. Gates: 21 new
  tests (23 mutant/test pairs red then restored), oracle 507/507 both
  hashes, CLI `.text`/`.rodata` == C8, workspace 4,363/0/67.
- Post-rank-5 round (c11; plan `.temp/vm-c11/round-plan.md`), all
  VM-gated with the default CLI byte-identical to C8:
  - rank 1 `c4326fd3` Boolean-symbol cache at match delivery: the
    `finish_match -> Symbol::system` edge (102,400 calls / 27.24M Ir on
    Count) is gone; Count Ir -6.75%; causal Cases -6.60%, Count -2.23%.
    D 12 -> 7 >2x, but the five crossings were threshold noise.
  - rank 2 `b11250a6` rewrite work-buffer reservation: wide Replace Ir
    -20.58%, the 50.24M growth edge gone; causal -11.66% (0/4);
    replace-wide +128.44% -> +99.34%.
  - rank 3 `ce62319d` counted-Do interior advance: 20k-trip Do Ir
    -52.71%, `Phase::resume` 6.90M -> 2,659; causal do-count-null
    -80.82% (0/4), loop-empty -19.50%; do-count-null +127.82% ->
    -46.48%.
  - ranks 4-5 re-priced and **not staged**: removing the whole
    frame-depth check saves 2.13% on Merge against the 2.25% needed
    (the witness cache recovers ~half), and wide ordered MatchQ needs
    88% of its 28.67% two budgets; evidence
    `.temp/vm-c11/rank-4-5-repricing.md`.
  - D after rank 3 (three 4-pair rounds): labels >2x **8/10/9**,
    overall medians **+7.44/+8.91/+7.03%**. Persistently >2x:
    replaceall-simple ~+260% (needs 44.5%), matcher-single
    tiny/wide-small/wide-large +167-180% (25-29%), guarded own-value
    ~+127-130% (12%); threshold churn: Cases/DeleteCases/Merge/
    Module-small/loop-empty +102-110%. D stays blocked.
- Resident-work round (c12; plan `.temp/vm-c12/round-plan.md`), all
  VM-gated with the default CLI byte-identical to C8:
  - rank 1 `3a66f120` canonical System-head reuse at call preparation and
    association admission: Module-small Ir -5.49%, Module-large -5.70%,
    Merge -3.28%; causal -7.28/-6.25/-2.67%, overall median -0.88%. D
    median +3.97%, >2x 6.
  - rank 2 `d978cb31` resident collection walk: Cases/Count/Position Ir
    -34.06%, DeleteCases -9.79%; causal -44.64/-43.77/-43.16/-10.03%
    (0/4 slower). D Cases +104.83% -> +11.27%, Count +87.99% -> +9.25%,
    Position +52.25% -> -12.98%; median +2.43%, >2x 5.
  - rank 3 `4f28fdc0` hosted named-Do re-arm after the real rebinding:
    loop-empty/do-named-control Ir -30.75%, literal-integer -21.56%,
    literal-string -23.53%, do-iterator-null -16.20%; causal
    -38.74/-37.79/-32.39/-37.38%, median +0.64%. D loop-empty +57.35% ->
    -13.83%, literal-integer +80.32% -> +6.87%, do-iterator-null +58.64%
    -> +23.83%, literal-string +76.63% -> +22.34%; median +3.32%, >2x 6
    (merge-nested-small at +100.82% with its Ir unchanged at -0.03%).
  - D stays blocked: the per-label >2x bar fails, and the plan's modeled
    B median (+11.88%) with it. Remaining >2x: scalar ReplaceAll (~43%
    cut needed), the three structural MatchQs (27-30%) and guarded
    own-value (11%), plus merge-nested-small at the boundary; no measured
    design remains for the five structural labels.
- Structural-label round (c13; plan `.temp/vm-c13/round-plan.md`),
  VM-gated, default CLI byte-identical to C8:
  - rank 1 (reuse compiled operand programs and the matcher at a repeated
    MatchQ site in a retained iterator body) implemented, gated green on
    the `Do` probes (wide-small 79.17M -> 51.20M, wide-large 154.30M ->
    97.48M) and **reverted**: the panel's matcher labels run the MatchQ
    inside `rumMicroOnce`'s `While` loop, not a `Do` iterator body, so the
    site never opens; the causal wide labels read only -1.9/-2.7% and the D
    panels left them at +159.7/+159.8%, with list-literal-small pushed to
    +113.1% at the boundary. Attempt kept at `.temp/vm-c13/rank1-attempt/`;
    a probe's shape must be checked against the generated panel body
    before a crossing is priced.
  - rank 2 `a447cfcf` compact guarded scalar RHS: the guard stays at its
    ordinary turn, the one-instruction RHS becomes a three-phase frame
    (Push, completion, return) over a reserved block ordinal, and it
    materializes at the current phase before any observer. True-guard Ir
    62,508,084 -> 51,403,645 (-17.76%; cut 11.10M against the 7.509M
    gate), false -5.28%, plain delayed +0.70%, ordinary read +0.34%;
    causal guarded label -23.24% (0/4), overall median -0.67%. Three
    4-pair D rounds: guarded +92.49/+86.60/+93.15% (under 2x in all),
    overall medians +5.93/+8.20/+3.08%, >2x **4/6/4**. Scalar ReplaceAll
    (+248-258%) and matcher-single tiny/wide-small/wide-large (+171-184%)
    stay above in every round; the near band churns at +90-105%.
  - D stays blocked: four structural labels remain >2x, with no measured
    design for them; rank 1's family does not apply to the panel workload,
    and the tiny MatchQ and scalar ReplaceAll designs were priced out.
- Private-path round (c14; plan `.temp/vm-c14/round-plan.md`), VM-gated,
  default CLI byte-identical to C8:
  - rank 1 (H2) stable user-headed operand delivery: implemented, the
    three instruction targets met (tiny/800/1600), and **retired at the
    memory-accounting gate**: the cold stability-cache lookup inserted
    charged session-cache entries; a later public `MemoryConstrained`
    threshold moved (86,498 -> 80,862). Repairs read zero admissions,
    lost 9.46M of the tiny cut, or added 10.76M Ir. Two regression tests
    committed `9d3a4815`.
  - rank 2 (H1) compact immediate rule-list own value: ReplaceAll windows
    148.25M against the 159.39M ceiling (margin 11.14M), isolated read
    56.59M vs 194.29M, inline flat; **retired at the same gate**: the
    shared compound identity changed the address-keyed call-stability
    cache (21 vs 5 entries) and the caller operand capacity (384 bytes);
    exact materialization cost the whole margin (163.61M/160.37M against
    the ceiling). Three regression tests committed `74ff7e1a`.
  - boundary decision: required cuts 4.40/2.87/0.40% for wide Replace
    miss / small List / typed-Blank fail; zero admissions; no priced
    lever this round; the rows carry as documented flip risk
    (`.temp/vm-c14/boundary-decision.md`).
  - rank 3 (H3) `92912e9d` exact prepared MatchQ collapse: tiny
    404.65M -> 333.64M Ir; wide-small 15.61M -> 7.34M (cut 8.28M
    against the 7.5M gate); wide-large 31.30M -> 14.58M (cut 16.72M
    against 15M); zero-admission controls within calibration noise;
    memory thresholds equal in four configurations; the 24-case harness
    matches the general matcher in eight observation modes; mutants red;
    default CLI byte-identical.
  - Three 4-pair D rounds: ReplaceAll +259.6/+260.0/+257.4%, tiny
    +124.6/+127.1/+129.6%, list-literal-small +107.4/+105.8/+100.2%,
    wide-small +32.7/+35.8/+37.2%, wide-large +30.6/+32.7/+34.3%,
    wide Replace miss +83.9/+96.9/+98.7%, typed-Blank fail
    +89.3/+93.7/+92.4%; medians +2.66/+3.69/+1.76%, >2x **3/3/3**.
  - D stays blocked: the wides crossed; scalar ReplaceAll and tiny
    MatchQ remain >2x in every round (their H1/H2 representations were
    retired at the memory gate), and the boundary small List stays at
    the bar. H1/H2 reopen only as new designs with their own measured
    replacement cost and exact memory accounting; the small-List lever
    is unpriced.
- Private-path round (c15; plan `.temp/vm-c15/round-plan.md`), VM-gated,
  default CLI byte-identical to C8:
  - rank 1 `abff8c75` fresh cache-neutral user operand: a read-only push
    screen admits a bare non-System head with small-integer arguments;
    the checked literal turn rechecks the live head and observers, copies
    fresh integer storage while replaying the caller growth at each
    batch, warms the ordinary stable-symbol cache (plus the preparation
    metadata and two scan turns with unrelated upvalues), and delivers a
    fresh call; an occupied cycle key takes the ordinary call, a stale or
    observed verdict the compiled path. Windows tiny 333.88M -> 209.79M
    (cut 124.09M against 120.67M; director re-acquisition 207.35M),
    wide-small 7.34M -> 1.35M (5.98M against 4.36M), wide-large 14.58M
    -> 2.55M (12.03M against 8.79M); 28,000/14/14 admissions, zero
    elsewhere; operand/rule-list memory thresholds equal in both hash
    configurations, 148-stop owner/capacity parity, six mutants red;
    focused causal tiny -16.0/-19.3%, wides -75/-77%. The ownership
    inventory and the two VM retention census pins were regenerated
    (stale since H3, whose workspace gate had been blocked); workspace
    4,430 passed / 1 failed (documented environment-dependent) / 67
    ignored.
  - rank 2 `7e108ed9` selected immediate rule-list read: after the atom
    and closed-value-cache returns, a flat List of 1-16 immediate
    Rule[key, small-int] pairs is rebuilt fresh instead of compiled;
    admission checks the live binding, List/Rule attributes and
    dispatch, capability, observers, the 24-frame / inline-8 /
    recursion-512 / 512 KiB domain and the projected depth; delivery
    enters the ordinary cycle key, reserves the Code frame before poll
    one and Prepared after it, warms each key at its ordinary turn,
    replays caller value growth and returns fresh Rule/List storage;
    12/28/132 checked turns, declines fall back to the source value.
    Window replaceall-simple 285.96M -> 156.17M (cut 129.79M; 2.71M
    under the 158.89M ceiling, 1.57M above the walker x2 instruction
    bar; director re-acquisition 156.23M); same-image off->on 290.24M ->
    156.87M, isolated read 198.27M -> 63.48M, inline +400 Ir with zero
    reads, 7x1,000 admissions and zero on the other 119 labels. The six
    committed memory tests plus the literal control agree in both hash
    configurations (83,093/88,650/88,388 and 82,537/88,094/87,832;
    literal 75,204/80,238 and 74,648/79,682); CLI 86,484/85,807/78,458;
    324 caller schedules; 21/28/7,514 owner parity; seven falsifiers
    red; default CLI byte-identical; workspace 4,449/1/67 (documented
    failure only). Focused target -17.93/-31.51% vs rank 1 and
    +77.61/+98.51% vs walker; wide Replace miss is the open elapsed
    risk (candidate +99.68%, rank 1 +109.07%, zero helper entries), for
    the D rounds. Landed from the pi worker's first production run.
  - rank 3 `d0ce6fec` named-Do small-List re-arm: on the hosted
    scope-pending delivery, after the stability verdict and before the
    interior transitions, a named Do whose next body is the same
    ordinary System List of 1-4 small integers re-enters its binding
    for the next trip in place and keeps the literal pending for the
    next checked turn; the last trip, a counted Do, nonliteral bodies
    and every observed, profiled or paused session keep the ordinary
    path, and the named-atom interior path now shares the rebinding.
    Window list-literal-small 24.77M -> 17.18M (cut 7.59M against a
    required 1.24M; director re-acquisition 17,184,612; 6.35M under
    the 23.53M ceiling); counting image 7x1,999 advances and zero on
    the other 119 labels; same-image off->on 25.06M -> 17.27M.
    Memory edges equal (75,204/80,238; CLI 78,458; owners
    812/7,890); focused target -49.67/-48.34% vs rank 2 and causal
    -48.08/-52.28%; neighbours neutral (named/null -4.52/-2.39%
    elapsed with +0.85% Ir, pair Table at noise); suppression mutant
    red; default CLI byte-identical; workspace 4,454/1/67 (documented
    failure only). Landed from the pi worker's second production run
    (42m47s, exit 0, zero git attempts).
  - rank 4 `76d2b0b8` resident rejected Replace leaf: after the ordinary
    target/rule/options evaluation, a canonical Replace of a flat List
    of 1-4,096 small integers under one immediate inert non-System
    symbol->small-integer rule at exact level 1 completes each rejected
    leaf's Visit/Scan turns in its cursor slot; the normalizer and shape
    prefilter still run, a could-match declines, and observers, bindings,
    attributes, dispatch, capabilities and cancellation keep their
    checks; no frame, cached result or cycle key is added. Window
    replace-wide-no-match 42.70M -> 33.53M (cut 9.16M, 21.5%; ceiling
    38.43M, margin 4.89M; director re-acquisition 33.53M, cut 21.48%);
    counting 7x(1,3200,3200,3200) and zero on the other 119 labels;
    focused clocks -35.5/-36.1% vs R3 and +30.0% vs walker; memory edges
    equal in both hash configurations; default CLI/.text/.rodata
    byte-identical; workspace 4,468/0/67; oracle 507; 13 new witnesses
    with the select-off red observed; the frame-root and VM census pins
    regenerated. Landed from the pi worker's fourth production run
    (30m07s, exit 0, zero git attempts; its same-tier clock stop was not
    confirmed by the director's A/A controls or the D panel).
  - D rounds on the rank-4 image (director, 2026-12-12): three
    independent four-pair 120-label rounds on `a5231c38` against the
    pinned walker: medians **+1.134 / +1.923 / +1.599%**, labels >2x
    **0 / 0 / 0**; `replace-wide-no-match` **+34.22 / +29.61 / +28.29%**
    (from +102.81%); the wide MatchQ labels stay at -74…-76%.
    merge-nested-small **96.1 / 94.7 / 96.9** and matchq-integer-fail
    94.6/98.3/97.1 are the near-bar watch. **D bar crossed** (each
    round: no label >2x and median of the 120 medians <=+10%).
  - D rounds (director, 2026-12-12): three independent four-pair
    120-label rounds on the R3 image (`d3294eee`) against the pinned
    walker: medians **+1.058 / +0.840 / +1.629%**, labels >2x **0 / 0 /
    1**; round 3 crosses on `replace-wide-no-match` **+102.81%**
    (isolated median +93.54%, pairs 85.0/90.6/102.6/96.5), a
    zero-admission boundary label whose Ir is unchanged by c15;
    merge-nested-small stays at +97.1/+98.2/+99.8%. The other 119
    labels are inside the bar in every round (named Do −8.6…−15.6%,
    counted Do −49.6…−51.2%, pair Table −1.0…−1.5%, counted Table
    −13.1…−17.5%, literals −5.3…+5.2%, GC batch +58.0…+65.0%). **D not
    crossed**: the bar requires every round. That timer needs its own
    measured replacement price before a further rank.
- D (cutover + walker/568-frame deletion): the performance bar (user,
  2026-12-05: no panel label >2x, median of per-label medians ≤10%) is
  crossed on the rank-4 image. User ruling 2026-12-12: start D1 and take
  the one-step split — D1 and D2 in one cycle, no release between them;
  the v0.4.0 tag is deferred. D0: pi drafts the D design note
  (`.temp/vm-d/`); the director reviews and the user confirms before D1.
  D1 step 0 (compatibility census, 2026-12-12): on the D1 end state
  (feature on plus the scratch default flip) the workspace suite is
  3,152 passed / 1,348 failed / 67 ignored against the 4,468/0 walker
  baseline. 156 documented builtins (Abs, Expand, Factorial, Join,
  Span, ...) have no VM implementation; 177 of the 179 rejected symbols
  are absent from every VM table. 543 failures are the runtime test
  harness shadowing core handlers after the flip (`Binding::Replaced`);
  ~280 more are semantic gaps (computed head, delayed definition, Set/
  Power/listable/Function/upvalue, association read, matcher
  preparation). Verdict: a semantic port is required. User ruling
  2026-12-12: option A — port the missing language surface first, then
  flip. The user confirmed the P1-P10 plan, its budget (318/59; 3x
  954/177; through D1 493/64; through D2 1,033/72) and the override
  contract on 2026-12-12; P1 landed 2026-12-13 at 63 files (57 modified,
  6 new; nominal 22/5, stop 66/15). P1 ported route exclusivity (owner /
  issue / opcode / state, per-block revalidation guards), typed observers
  and fixture-only bindings; the four ordinary Cases/DeleteCases/Replace
  reds closed, the 65 canaries stayed green on real VM paths, and the four
  observer falsifiers fired red. Gate-found repairs in the same commit:
  Prepared compile/issue attribute split; grant slots 72->16 B; replaced
  Feedback refusal moved to issue; `Protected` normalization in the stale
  attribute guard; host-input deadline before conversion while the generic
  typed resume keeps slot validation first. Default CLI stayed
  `dab750bb...`. Four `restore_boundary` rehearsal names are a pinned
  walker / census-flip construction deviation reproduced identically on
  pristine HEAD plus the same glue; accepted as a D1 adaptation obligation
  (`.temp/vm-d/port/director/P1-adjudication.md`; user confirmed option A
  on 2026-12-13). Open residual: the guard's non-`Protected`
  attribute-change branch has no direct falsifier. P2 landed 2026-12-13 at
  33 files (32 modified, 1 new; nominal 26/5, stop 78/15). Session bindings
  classify canonical / installed / absent: a fresh valid downstream override
  (ordinary or explicit native-return) runs by its own contract, and
  replacing a canonical instruction never runs the replacement as that
  instruction. `Catalog/Extension/Withdrawn/Inherited` grants with an
  interned-id sparse suffix; catalog attestation covers only the installer
  passed to `bind_core_vm_builtins`; a `NativeReturn` frame lends the one
  machine through the handler ABI with operand-base, binding, input-
  generation and queue checks; stale bindings are refused at issue with no
  input or store. No-core sessions keep Plus / Association /
  RightComposition symbolic; installer order/reset/restore and the
  accounting-companion removal keep their contracts. The approved feedback
  pin became positive + stale negatives; by user ruling 2026-12-13 the two
  fresh-call refusals (Scan and six held rows) moved to 41/42 positives plus
  paused-then-replaced stale-binding negatives with the queue empty; pins
  1-3 remain genuine rejections and the Factorial pin waits for its package.
  Ledgers replayed from the tests' own diffs (frame-root, typed-slot, four
  ownership partitions, retention counts, companion scan). Gate P2-g4:
  plain 4,487/0/67, feature 4,520/0/67, four oracle arms, default CLI
  byte-identical, census rehearsal 518 closed / 4 pinned-rehearsal names /
  66 closed and 0 new vs P1, 74 due names, 4 parser-loss names proved by
  independent serial receipts. g2's one feature failure was a pre-existing
  stack-layout flake (serial 3/3 green). P3 landed 2026-12-13 at 34 files
  (31 modified, 3 new; nominal 18/4, stop 54/12). Structural forms now have
  one owner: a live `ResolveBuild` under the effective hold attributes
  before any operand keeps raw/evaluated/splice bits on the machine until a
  single `Build`; the miss reaches `finish_build`, which rechecks the
  binding, applies capability/memory-growth checks and either invokes the
  attested ordinary owner or returns guest data restoring only unconsumed
  `Unevaluated`. No dummy handler satisfies a structural form; `Span` and
  `Optional` stay absent; `HoldAll`/`DiffObject` stay outside the 540
  catalog; a handlerless installer declaration gets a `Metadata` sparse
  grant with an epoch (no ABI) while an unreviewed handler-bearing leaf
  outside the index gets no extension. Existing inline List keeps its
  instruction/completion and held or wrapped List uses Build;
  `CompoundExpression` hold escapes prepare before the first held
  statement; the matcher inlet separates an outer `HoldPattern` from
  nested raw syntax; unary Evaluate issues as a child. Live VM hold lookup
  deliberately declines the walker's literal stability shortcut (the
  approved fresh-binding contract; four direct and five returned
  transcript differences disclosed; walker untouched until D1/D2). The
  known P5 `Length[Unevaluated[1+1]]` census red is unchanged and out of
  scope. Gate P3-g2: plain 4,515/0/67, feature 4,548/0/67, four oracle
  arms, default CLI byte-identical, census rehearsal 577 closed / 4
  pinned-rehearsal names / 59 closed and 0 new vs P2, 110 due names, 5
  parser-loss names proved by independent serial receipts; g1's one
  feature failure was the same pre-existing stack-layout flake (serial
  3/3 green). Design note
  `docs/dev/suspension-vm-stage-d-port-2026-12-12.md`; P3 evidence in
  `.temp/vm-d/port/director/P3-boundary-adjudication.md`. P4 landed 2026-12-13 at 13 files plus this TODO
  (nominal 32/6, stop 96/18):
  a new handlerless `Owner::Leaf` route class admits 238 canonical ordinary
  leaves through the existing live Build plan, grouped by catalog owner
  (arithmetic, combinatorics, digits, number theory, polynomials, logic,
  predicates, threading, structure, associations, codecs, bytes/digests,
  strings, dates, random, debug, contexts, symbols, scoping, control); Leaf
  means Build only and requires the canonical ordinary spec, never a new
  primitive opcode or handler; `ParentDirectory` stays outside the 540
  catalog. `DeleteMissing` is admitted with its finite-target delayed-RHS
  continuation carried by the existing C7a stdlib typed-frame bridge: all
  eight due pause/resume/cancel/error/no-replay names are green in both
  configurations (the inventory's false `NoLocalGuestEffect` row and the
  P7 VM-owned cursor with effects/descriptor/root-phase evidence are
  recorded P7 obligations; director rulings, confirmed by the user 2026-12-13).
  The four R4 pins transfer at Factorial admission: the two-argument Table
  iterator already runs, so the patterns pin becomes
  `Table[System`Factorial[x],{x,3}] == {1,2,6}` plus independent
  syntax/Map/Scan/Plus/distinct-identity negatives; the iterator and scope
  pins keep their watermark/budget/binding/trip and cleanup assertions; the
  kept pin asserts `Factorial[3]==6` on both engines with a real VM
  pause/step/rearm control; the P2 feedback pin is unchanged. Five names
  whose remaining site is P6 (system `Set` on `$Path`) or P9
  (`RumProfileSnapshot`) move from P4 to those packages in the due ledger
  (P4's production work closes their P4-side blockers; they stay red
  exactly as at P3); the feature-off census's ten schema depth names need
  the stdlib reconstruction driver that only the feature build installs
  (D1 compiles both engines in both builds). New leaves/effects suites
  exercise real handlers: arity/list mismatch/Sequence/Unevaluated/upvalue,
  held and stale Factorial bindings, delayed `DeleteMissing` with two
  prompts, threaded digits/theory with real input inside produced lists,
  codec/option errors, digest absence with hash on and off, capability
  denials before provider access, resource limits before entropy, ValueQ
  suppression and PRNG rollback, produced-syntax revisits. Gate P4-g2:
  plain 4,529/0/67, feature 4,562/0/67, four oracle arms, identity
  bin/.text/.rodata byte-identical, rehearsal 1,018 closed / 4 adjudicated
  pinned-rehearsal names vs R3 and 441 closed / 0 new vs P3-g2, 546 due
  cases, three parser-loss names proved by an independent 165.73 s serial
  receipt (g1's one red was the gate's own due/receipt ordering, now fixed).
  Both P4 rulings and the gate chronology are in
  `.temp/vm-d/port/director/P4-boundary-adjudication.md`; the five deferred
  names are due at P6/P9. P5 landed 2026-12-14 at 40 files plus this TODO
  (nominal 40/7, stop 120/21; 16 review steps): computed heads,
  attributed/Function calls, primitive/listable/relational operands and
  fixed point. A prepared application cursor captures the resolved head
  before operand effects, carries the live Hold/Evaluate/Sequence plan,
  owns the unconsumed-call restoration alternative and transfers the
  displaced operand profile range; Build and Prepared share
  `plan_argument`/`pack_arguments`; attribute and binding rechecks gate
  issue, wake and lookup; `Function` is a real constructor with lexical
  capture, fresh rule binders and fresh-value semantics; the eager
  `Plus`/`Print`/comparison opcodes keep compact schedules and hand off to
  the canonical handler on a shape miss; the pass budget charges changed
  answers, compact returns and reheaded scalar calls. The four refusal
  pins transferred at first new validity with independent mutation
  negatives; 34 fault-off controls / 47 fault kinds / 53 predicted named
  failures were calibrated in a disposable copy. Gate P5-g1 (68 min):
  plain 4,558/0/67, feature 4,591/0/67, four oracle arms 527/527 each with
  profile 858/858, identity bin/.text/.rodata byte-identical, rehearsal
  1,092 closed / 4 adjudicated exemptions vs R3 and 74 closed / 0 new vs
  P4-g2, 624 due cases, six parser-loss names proved by an independent
  175.24 s serial receipt, focus
  `function_accepts_explicit_attributes_for_application`. Two boundary
  stops moved three names P5→P6 (sequence-pattern definition, OneIdentity
  matcher, schema-capture matcher; P5 due 78; the first two confirmed by
  the user 2026-12-13, the schema one pending); the plain-census host name
  stays P5 with a D1 configuration obligation (stdlib feedback driver).
  The opt-in census timing shows 54/120 labels higher (largest both-order
  1.21×, one single-order 1.53×); the default path is byte-identical, and
  D1 must re-run the D panel on the ported VM and meet the confirmed bar
  before cutover. Released-hold Function differences follow the P3
  live-hold contract; nested TagSetDelayed Function tags remain P6.
  Records: `.temp/vm-d/port/director/P5-boundary-adjudication.md`.
  P6 landed 2026-12-14 at 41 files plus this TODO (nominal 48/8, stop
  144/24; pi ran out of credits after seven progress markers, so the
  director verified the patch and receipts and gated from source).
  Assignment targets: prepared RHS/lhs/selector/commit for
  `Set`/`SetDelayed`/`TagSet`/`TagSetDelayed`/`UpSet`/`TagUnset` with
  exact result-slot accounting before any write; system/special targets
  (`$Path` et al.) commit once at the end; selectors, associations
  (`AssociateTo`/`KeyDropFrom`) and compound stores re-validate
  protection and removal at commit; definitions compile complete delayed
  patterns (sequences, guards, Optional, OptionsPattern) and keep the RHS
  held; the reconstruct scan resumes prepared calls (`PreparedResult`),
  materializes orderless partitions lazily under a match-depth guard,
  promotes OneIdentity atoms, scopes option values across guard and RHS
  with pop on decline/throw/cancel, and captures Default lookups before
  guards can mutate them. The pin ledger was re-audited at first new
  validity: the Factorial trip and the patterns pin gained their
  positives with independent negatives (stale override, atomic
  no-store); 58 faults / 51 observers / 69 predicted named reds were
  calibrated in disposable copies. Gate P6-g1 (71 min): plain
  4,582/0/67, feature 4,619/0/67, four oracle arms 527/527 each with
  profile 858/858, identity bin/.text/.rodata byte-identical, rehearsal
  1,172 closed / 4 adjudicated exemptions vs R3 and 80 closed / 0 new vs
  P5-g1, 904 due cases, four parser-loss names proved by an independent
  serial receipt, focus
  `downvalue_splices_named_blanksequence_into_rhs_calls`. Boundary
  adjudications: three names move P6→P7 (Do iterator preflight,
  ReplaceAllUnheld replaced-constructor binding, ReplaceAll non-rule
  specification; P6 due 280); the plain-census lifecycle name stays P6
  with a D1 configuration obligation (stdlib cursor driver); the P5
  nested `TagSetDelayed[t, Function[t], 7]` item is closed (stored as one
  `UpValues[t]` entry, the literal constructor not intercepted).
  Records: `.temp/vm-d/port/director/P6-boundary-adjudication.md`.
  Checklist: `.temp/director/stage-d-checklist.md`.

  P7 landed 2026-12-14 at 82 files plus this TODO (nominal 42/7, stop
  126/21; cdx, 5 h 0 min, exit 0, no deferrals). Specialized drivers and
  local suffixes: installed terminal option consumers (`Depth`/`Level`
  Heads, `Names`, `DumpSave` compression with a commit-time `FileWrite`
  recheck, `String*`/`Url*` readers) resume through a typed `Plan` cursor;
  `Comap`/`ComapApply`/`DeleteMissing`/`Mean`/`Median`/`Operate`/`Through`
  become Library-driven builds that transfer prepared operands after a
  definition miss, with the finite-target DeleteMissing cursor owning
  prefixes, pending delayed entries and siblings; `Scan` compiles inline
  at level one and otherwise runs the installed postorder cursor, catching
  each applied Function's Return per element; input arguments and parsed
  replies suspend independently; ReplacePart guard candidates carry their
  own option scope; unreleased ValueQ trials refuse capability-denied
  effects; rewrite rule diagnostics keep the issuing head; Part stores
  recheck a removed owner after the last selector; a doc-hidden
  `with_vm_kernel!` macro compiles the local suffixes when another
  dependency enabled the runtime VM, closing the mixed-build
  missing-driver boundary. Seven pin audits (positives with discriminating
  faults and independent negatives), 55 faults / 38 witnesses / 68 named
  reds, 54 omission proofs, and the 130-case, 235-arity and 70-exit
  matrices were calibrated in disposable copies. Gate P7-g1 (68 min):
  plain 4,599/0/67, feature 4,639/0/67, four oracle arms 529/529 with
  profile 858/858, identity byte-identical, rehearsal 1,193 closed / 4
  adjudicated exemptions vs R3 and 21 closed / 0 new vs P6-g1, 1,025 due
  cases, six parser-loss names proved serially, both focus tests, 9
  native ZeroMQ. Boundary: no moves; the P7-vs-P6 census timing check
  (matched median peak 1.0569x `replacepart-guarded-decline-fallback`, no
  median >1.10x, no pair >2x) is not a P7 input and binds the D1 panel
  re-measure under the confirmed P5 ruling; the complete stdlib cursor
  install in the plain non-test build stays a D1 obligation; P4's
  DeleteMissing item is closed. Records:
  `.temp/vm-d/port/director/P7-boundary-adjudication.md`; checklist
  `.temp/director/stage-d-checklist.md`.

  P8 landed 2026-12-14 at 60 files plus this TODO (nominal 38/7, stop
  114/21; cdx dispatched 12:16 and cut by its cybersecurity filter at
  the final delivery stage 13:39 before writing a report or patch; the
  director generated the patch from the worker's solution tree, read
  the full diff, and repaired and gated from source). Resources, request
  boundaries, retirement and adapters: machine payload/active byte
  accounting and parked-machine roots, the level accounting shadow and
  guest stack budget; `Boundary::Machine`/`Scope` requests with receiver
  transfers, queue/park/deliver, displaced machines and lone-VM wake;
  scope retirement on input stops and cancellation, panic unwinding, and
  the input/request adapters; a resumed closing pass records the awaited
  call at the caller's prefix from its retained mark; the VM completion
  skips closed-data stability walks except `Set` completions, keeping
  the definition-store proof for incremental list updates. Director
  repairs: insertion-context prefix clamp, hygiene module move, compact
  charge assertion, ownership and census pins, and the default-identity-
  safe placement of the gated trace entry. Gate P8-g10 (70 min; g1–g9
  records in `.temp/vm-d/port/director/`): plain 4,615/0/67, feature
  4,656/0/67, four oracle arms 530/530 with profile 858/858, identity
  byte-identical, rehearsal 1,226 closed / 4 adjudicated exemptions vs
  R3 and 33 closed / 0 new vs P7-g1, 1,243 due cases (1,025 + 218),
  five parser-loss names proved serially, focus green, 9 native ZeroMQ.
  Boundary: no moves; full nested reply depth remains P9's
  depth-correct trace; the seven `capability_profiles` rehearsal reds
  stay P9; the D panel re-measure and opt-in census timing remain D1.
  Records: `.temp/vm-d/port/director/P8-boundary-adjudication.md`;
  checklist `.temp/director/stage-d-checklist.md`.

  P9 landed 2026-12-15 at 73 files plus this TODO (nominal 36/6, stop
  108/18; cdx dispatched 22:08 and finished 02:22, no filter event;
  the director applied the patch, read the full 8,423-line diff and
  gated from source). Profiler, depth-correct trace, inventories and
  calibrated observers: VM logical ranges for evaluation, arguments,
  assignments, definitions, scans and control (`V/profile/plan.rs`,
  `ranges.rs`, `definitions.rs`, `live.rs`, `R/profiling/logical/vm.rs`,
  `R/profiling/vm_timing.rs`), installed `RumProfileSnapshot`/`Reset`
  through the DEBUG route, clocks and source guards local to the thread,
  profiled wake/park transfers with accounted capacity, nested-reply
  trace depth over the P8 closing mark, the plain-graph association
  driver via the kernel macro, refreshed ownership/retention/frame-root
  inventories, seven pin audits with 575 classified controls and
  comparator identity checks. Gate P9-g1 (73 min): plain 4,628/0/67,
  feature 4,669/0/67, four oracle arms 531/531 with LP01 858/858,
  identity byte-identical, rehearsal 1,347 closed / 4 adjudicated
  exemptions vs R3 and 121 closed / 0 new vs P8-g10, 1,410 due cases,
  five parser-loss names proved serially, focus green, 9 native ZeroMQ.
  Boundary: no moves. The opt-in census timing screen failed (112/120
  labels slower both ways, max matched median 1.142x, no pair >2x;
  disabled counters zero) and binds D1 with the D panel re-measure;
  the shipping CLI is byte-identical. Records:
  `.temp/vm-d/port/director/P9-boundary-adjudication.md`; checklist
  `.temp/director/stage-d-checklist.md`.

  P10 landed 2026-12-15 at 9 files plus this TODO (nominal 16/4, stop
  48/12; cdx dispatched 03:39 and finished 08:16, no filter event,
  exit 0; the director applied the patch, read the full diff and gated
  from source). Unlocalized failures and readiness on the fresh
  selector rehearsal: all seven P10 names localized and closed. The VM
  keyed-sort invalid-arity text now uses the canonical counted
  formatters through an `associations/vm.rs` helper in
  `structure_ops/ordering_sets/vm.rs`, with a two-wake suspended,
  stepped and cancelled oracle witness; the public restore fixture
  pairs its inner host session with the caller's engine
  (`session::walker()/forced()`, clearing the outer seeds); the P4
  wide-symbol rendering pin keeps its guest input and SHA-256 digest
  when hash is absent by digesting the rendered bytes in the test
  (`sha2` dev-dependency only, no registered Hash); ownership and
  retention census refreshed (bodies 221->224, RET002 3043->3044). All
  four P1-adjudicated restore names are green in the selector rehearsal
  and P10's `name_gate` requires zero failures by name, no exemption.
  Gate P10-g1 (3 h 10 min): plain 4,628/0/67, feature 4,670/0/67, four
  oracle arms 532/532 with LP01 858/858, plain-hashless and
  sim-hashless 4,670/0/67, identity byte-identical, selector rehearsal
  4,670/0/67 (1,348 closed / 0 new vs R3, 5 closed / 0 new vs P9-g1,
  four pinned-rehearsal names green, eight parser-loss names proved
  serially, 1,417 due cases), D-card adapters and stack debug/release
  green, shape four modes, rehearsal copy discarded, untouched shipping
  selector and identity re-certified, 9 native ZeroMQ, warnings none.
  The worker's sandbox denied loopback (nine native EPERM), certified
  by the director host gate. Boundary: no moves; D1 is next with the P9
  timing obligations, and the P6 boundary confirmation remains pending
  with the user. Records:
  `.temp/vm-d/port/director/P10-boundary-adjudication.md`; checklist
  `.temp/director/stage-d-checklist.md`.

  D1 landed 2026-12-16 at `59d70f18` (225 files plus this TODO; nominal
  175/5, stop 525/15; the worker patch plus director performance repairs
  and refreshed inventories). The default selector now constructs the
  suspension VM; both engines compile in default and no-default builds,
  the explicit legacy-walker constructor remains for the D1/D2 window,
  and the suspension-vm feature spelling is inert until D2. Gate1
  failed the panel (median +54%, 33 labels >2x); performance repairs
  boxed large VM payloads, added fast symbol/cycle hashing, maintained
  incremental frame stack bounds, poll and stability fast paths and
  shallow/flat stable-data checks. Gate2 failed four runtime tests in
  workspace (direct test frame-vector assignments bypassed the new
  weights; layout expectations matched the old sizes); fixed with
  `push_frame`/`replace_frames`, updated layout assertions, refreshed
  ownership inventory and oracle/retention expectations. Gate
  D1-gate3 (1 h 39 min): format, workspace 4,674/0/67, shape green in
  both feature configurations (slots 10/0/1 each; std 67/0 each;
  runtime 98/0), both-engine oracles 532/532 each in both hash
  configurations with LP01 858/858 in all five modes, profiles,
  adapters, stack debug/release, spike and images/sections green;
  three fresh 120-label panel rounds against pinned walker `dab750bb...`
  had medians -2.00/-1.70/-1.34% and zero labels >2x (watch labels
  merge-nested-small 79.4/80.1/75.6, matchq-integer-fail
  82.3/83.2/81.2, sort-default-wide 55.3/59.2/59.7). Default CLI
  sha256 `0a813939e75795ba2fbf080181d6df9f161e7d861280185a4b9cb2445c67f81e`;
  `.text` `9260f81d6bb3fbd555e8f0b93d4bfbec065678016fa5e90768ef44d579e6a6d5`
  10,002,496 B; `.rodata`
  `d9d70d38fcd1a671d121c181fd0d7f08b9479efc365fa4d8ca6a8f2363e92f9f`
  395,556 B. The P6 boundary confirmation remains pending with the
  user. D2 is next (540/8, stop 1,620/24) with `GREEN_D1=D1-gate3` and
  the green gate directory immutable; historical `impl-p*` and old
  P8/P9/P10 gate build trees were cleaned (home free 285G -> 575G;
  stage briefs/logs and director adjudication notes remain under
  `.temp/vm-d/port/`). Records:
  `.temp/vm-d/D1-gate3/`, `.temp/vm-d/port/director/D1-performance-repair.md`,
  `.temp/director/stage-d-checklist.md`.

  D2 landed 2026-12-16 at `e924ea18` (194 paths: 166 modified, 16 added,
  12 deleted; nominal 540/8, stop 1,620/24; worker patch
  `12e0c2a82df6e9fb80c2064e77c07a30570db09a4142cb0be30f5f11894a1a96`
  applied cleanly, repo and worker final sources compared path by path).
  The walker, its evaluation-return/feedback dispatch, the legacy
  constructor and `suspension-vm` feature wiring are removed; the 12
  Fold/Nest catalog bindings use the prepared ABI, mixed VM owners share
  one parked boundary, rooting and nested-cleanup assertions transferred
  with calibrated omissions, and the post-deletion oracle pins frozen D1
  semantic transcripts and direct-vs-paused checks while keeping all 532
  names, LP01 profile children and producer/binding checks. Gate1 failed
  in post_oracle when a host wall-clock stall (3.35 s inside `Catch`
  against the harness's 2 s eval timeout) aborted fixture
  `E1.1205.consumer_routes.route-original`; the same binary/child env
  passed twice directly (858/858). Gate2 passed every semantic stage and
  panel but the director's verdict printer raised `KeyError: 'base'`
  after its assertions had passed. Gate D2-gate3 (1 h 41 min): format,
  workspace 4,690/0/67 (74 targets, 9 native ZeroMQ on host, D1 name
  review clean), shape green in both feature configurations (slots
  11/0/1 each; std 67/0 each; runtime 98/0), post_oracle 532/532 in both
  hash configurations with LP01 858/858 in all five modes and five
  producer lines each, adapters, stack debug/release, spike and
  images/sections green; three fresh 120-label panel rounds against
  pinned walker `dab750bb...` had medians -1.75/-3.42/-0.59% and zero
  labels >2x; three D2-vs-green-D1 rounds (control `0a813939...`) had
  medians -2.45/+2.76/-2.21%, combined 12-pair median -1.49%, max
  +3.01% (`count-wide-no-match`) and min -7.92%. Default CLI sha256
  `7dc4b20252ea7e300e755ca19f83659d2d4de9e042c2fe1ed296501a947187a5`;
  `.text` `adbb3504feb46b203aff9b36155052748c9ece32a3e5a14244095df657bf19b9`
  9,580,512 B; `.rodata`
  `a15f131b6cd99ffa1684d241430f06de226f98fe09c10efae096ff31555d8c22`
  392,468 B. The P6 boundary confirmation remains pending with the
  user. D3 archive is outside the confirmed D2 budget. Failed
  `D2-gate1`/`D2-gate2` directories and the worker build tree were
  cleaned (home free 457G -> 563G; green `D1-gate3`/`D2-gate3`, worker
  patch/report/log and director notes remain under `.temp/vm-d/`).
  Records: `.temp/vm-d/D2-gate3/`,
  `.temp/vm-d/port/director/D2-gate-notes.md`,
  `.temp/vm-d/port/impl-d2/report.md`.

  D3 landed 2026-12-16 at `4805b09a` (11 files: 1 modified, 10 deleted;
  nominal 13/3, stop 39/9). The user confirmed the P6 boundary
  adjudication (three names P6→P7; P6 280 / P7 121) on 2026-12-16, and
  the recorded status is updated under `.temp/vm-d/port/director/`.
  Spike retirement gate: `spikes/vm-stage-a` at the last runnable
  revision `ea192f7aee4b9204852343f17a55bb7448801004` passed the
  director rerun 19/19 (12 behavior cases + 7 census sizing tests);
  every behavior case maps to production VM tests (ten same-name stdlib
  regressions including the binder calibration in
  `rum-stdlib/tests/suspension_vm.rs:181`, two same-name runtime
  regressions, plus the runtime nested-bytecode and deep-guest checks
  and the stdlib stack-budget test). Now-admitted typed blanks, Table
  and symbolic `Plus[1,x]` have positive coverage
  (`control::typed_definition_patterns_match_the_walker`; runtime
  `unsupported_patterns_heads_and_operands_are_rejected` and iterator
  tests; `empty_traversals_skip_callback_and_integer_plus_is_exact`).
  `spikes/vm-stage-a` is deleted; the historical `01d97ae0` permalink
  stays and the executable census link is repointed to the last runnable
  revision. Gate D3-gate1 (39 min): format, workspace 4,690/0/67 with D2
  name review clean and 9 native ZeroMQ, post_oracle 532/532 in both
  hash configurations with LP01 858/858 in all five modes and five
  producer lines each; oracle names identical to D2-gate3. Stage D is
  complete; Stage E stays out of scope and the v0.4.0 tag remains
  deferred. Records: `.temp/vm-d/D3-gate1/`,
  `.temp/vm-d/port/director/run_gate_d3.sh`, `.temp/vm-d/d3/mapping.md`,
  `.temp/vm-d/d3/retirement-evidence.txt`.

  Stage D optimization pass landed 2026-12-16 at `05725d7d` (10 files:
  4 runtime source/test, 1 stdlib test, 1 census test and 4 inventory
  files). User ruling 2026-12-16: probe Stage D optimization, land the
  easy wins, then tag v0.4.0; Stage E, snapshot format and incremental
  compilation stay for the next tag. Changes:
  `symbol_has_generated_dollar_name` rejects non-digit endings before
  `rsplit_once('$')`; `push_own_value` returns stable plain nested
  `List` own values only while `unobserved` (Rule/Key/held-rule own
  values keep selected-read/owner-accounting and profiling paths);
  `finish_call` skips `stable_data` for `Set` completions. Tests added:
  `runtime::evaluation_cache::tests::generated_dollar_name_requires_a_trailing_digit_suffix`
  and `suspension_vm::stable_inert_own_value_observes_later_symbol_bindings`;
  ownership/retention inventories and the LP01 producer stamp refreshed.
  Gate OPT3 (1 h 17 min): format, workspace 4,692/0/67 (74 targets, 9
  native ZeroMQ, D3 name review clean), shape green in both configs
  (slots 11/0/1 each, std 67/0 each, runtime 98/0), post_oracle 532/532
  in both hash configs with LP01 858/858 in all five modes and five
  producer lines each, images green. Default CLI sha256
  `02e165b55fcb1457baa00c8a3eccc8fa3c74e8fe24b33651d856614cae8d2e26`;
  `.text` `ed33fc208f178d1a0943ef75ce783384129a128203ccaf20d33f024de25f0fee`
  9,584,944 B; `.rodata`
  `bd398033069dbc177054c23319bc15a751ece9609e303f537bd054a3a6ae3663`
  392,532 B. Callgrind (D2 vs final, 16 labels): table-count-null
  35,544,970 -> 20,505,688 (-42.3%), table-iterator-null 7,465,860 ->
  4,383,512 (-41.3%), with-deep-body-small 591,590,321 -> 382,997,605
  (-35.3%), rule-rhs-deep-small 1,018,410,713 -> 802,512,046 (-21.2%);
  other measured labels within -5.4%..+0.9%. Panel: three fresh
  120-label rounds against D2 medians -1.15/-0.43/-0.09%, zero labels
  >2x; persistent wins on sort-symbol widths (~-42/-39%),
  table-count-null (~-42%), table-iterator-null (~-36%),
  with-deep-body-small (~-35%) and rule-rhs-deep-small (~-20%).
  Records: `.temp/vm-perf/opt-gate3/`, `.temp/vm-perf/report.md`.

  v0.4.0 was tagged (annotated, pushed) at `907c67e6` on 2026-12-16.
  Release prep: workspace version 0.4.0 (`Cargo.toml`, `Cargo.lock`),
  `CHANGELOG.md` v0.4.0 entry, and refreshed
  `retention_closure/inventory/leaves.tsv` (`fnv1a64:6310f2a19c15de82`).
  Release gate (23 min): format and all-targets check green; workspace
  4,692/0/67 with opt-gate3 name review clean (oracle 532/0/0, 9 native
  ZeroMQ, leaves obligation test green). The name-review helper initially
  pointed at the failed opt-gate2 log and exited after the suite passed;
  its rerun against opt-gate3 was clean. Stage E, snapshot format and
  incremental compilation remain next-tag work; the LP/typed-slot
  meta-layer trim follows v0.4.0 per the 2026-12-01 ruling.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the
  native stack on drop. Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured 2026-12-04 (this host, `RUST_TEST_THREADS=8`, `-j8`):
**4,297 passed / 0 failed / 67 ignored**. The six `retention_closure` entries
depend on uncommitted `.temp/` artifacts, profiler environment variables, or a
rustc oracle; do not chase them unless the task is about them. Compare by test
name, not by count.

- `rum-stdlib` lib: `tests::retention_closure::census::tests::production_rejection_census_is_complete`, `tests::retention_closure::compiler_oracle::compiler_oracle_agrees_with_resolution_claims`, `tests::retention_closure::compiler_oracle::corpus::census_constructor_resolutions_are_compiler_observed`, `tests::retention_closure::compiler_oracle::exact::exact_types_and_constructor_claims_match_rustc`, `tests::retention_closure::compiler_oracle::methods::inherent_method_claims_match_rustc`, `tests::retention_closure::production_obligations_are_exact`

## Later (v0.4+)

- G13's remaining per-frame steps (S10–S54, F1–F23, R) are superseded by the
  route-B VM port (user ruling 2026-12-01); E2 remains open.
- Retention line: resume at E0, then Q3, Q1/Q2/Q4/Q5; 13 regions / 195
  declarations. The fingerprint certification layer was removed on
  2026-11-30; rebuild it from git when the line resumes.
- Process-level symbol table and the binary snapshot format.
- Phase 2.4: remove the tests' dependency on untracked `.temp/` artifacts
  (the reproducibility debt behind most baseline reds).
- Remaining audit-adjacent details: the 165 `Incremental` declarations, the
  call-cache count-vs-bytes bound, the 1,668 unattributed bytes, and the
  doc/code inconsistencies.
- LP655/LP656: the direct test entries do not start a root logical call; the
  production host path is covered by lp03–lp05. Re-enable after the profiler
  root-context fix.
- LP/typed-slot meta-layer (~7 MiB): user ruling 2026-12-01 — keep until after
  v0.4.0, because the losses data is the Phase 4 decision evidence; trim the
  frozen line's apparatus then, keeping the E1 oracle core.
- The trusted-leaf fingerprint in `retention_closure/inventory/leaves.tsv`
  includes `Cargo.lock`; a workspace version bump refreshes five rows.
- Code hygiene (working tree measured 2026-12-19; cleanup after the VM line):
  1,764 tracked `.rs` / 451,019 lines; 545 files ≥10k, 147 ≥20k, 12 >35k
  (7 non-test >35k: `vm/machine/run.rs` 65.1k, `vm/guest/mod.rs` 58.3k,
  `profiling/logical/mod.rs` 50.4k, `profiling/logical/epoch.rs` 42.2k,
  `session/session_requests.rs` 36.5k, `vm/scope/mod.rs` 36.2k,
  `structure_ops/ordering_sets.rs` 36.0k; the remaining 5 are test files);
  test-like files 817: 99 ≥15k, 17 ≥25k, 3 >45k.
  Policy `docs/code-organization-guidelines.md`; order: test side, the 7
  non-test >35k (split plans pending; splits move bodies verbatim), then
  assess-on-touch the 20–35k. `session_requests.rs` split at the
  ticket/checkpoint boundary remains pending. TODO remains over the 150-line
  convention (PVM history and older route-B line) pending archival to docs/dev.
