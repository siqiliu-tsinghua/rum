# Post-VM performance line (ruled 2026-12-17, target v0.4.1)

Archived line record. The live roadmap is [`TODO.md`](../../TODO.md).
The original plan is followed by entries in landing order.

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

- 2026-12-20: v0.4.1 was tagged (annotated, pushed) at `93bad890`.
  Release prep: workspace version 0.4.1 (`Cargo.toml`, ten workspace crate
  version lines in `Cargo.lock`), `CHANGELOG.md` 0.4.1 entry, and five updated
  substrate fingerprint cells in `retention_closure/inventory/leaves.tsv`
  (`fnv1a64:6310f2a19c15de82` -> `fnv1a64:56725a5cf03cedae`).
  Release gate REL041 (20 min 16 s): `cargo fmt --check` and
  `cargo check --locked --offline --workspace --all-targets` green with no
  warnings; workspace 4,789/0/67 (74 targets, 9 native ZeroMQ tests) with
  name review clean against gate32. Full oracle 532/0/0; pinned obligations,
  leaves and inventory tests green. No OOM or signal. Stage E, snapshot
  format and incremental compilation remain next-tag work; the LP/typed-slot
  meta-layer trim follows v0.4.0 per the 2026-12-01 ruling.
