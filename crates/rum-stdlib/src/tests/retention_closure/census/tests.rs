mod dynamic_scope;
mod loops_and_lazy;
mod package_and_retirement;
mod prepared_targets;
mod reconstruction_and_comparison;
mod roots;

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::tests::retention_closure::source;

#[test]
fn production_rejection_census_is_complete() {
    let source = source::production();
    assert!(source.errors.is_empty(), "{:?}", source.errors);
    let mut census = all(&source);
    let expected = definitions(&source);
    assert_eq!(
        expected.len(),
        source.functions.values().map(Vec::len).sum::<usize>()
    );
    let roots: Vec<_> = expected
        .iter()
        .map(|f| Root {
            name: format!("{}@{}", f.id, f.site.display()),
            site: f.site.clone(),
            target: Ok(f.id.clone()),
            spelling: f.id.clone(),
        })
        .collect();
    validate(&census, &expected, &roots).unwrap();
    assert!(census.visited.values().all(|rs| rs.len() == 1));
    let dir = report::write(&census, &expected, &roots);
    report::independent_audit(&dir);

    let removed = census.visited.pop_first().unwrap();
    assert_eq!(
        validate(&census, &expected, &roots).unwrap_err(),
        "census omitted or invented a production definition"
    );
    census.visited.insert(removed.0, removed.1);
    validate(&census, &expected, &roots).unwrap();
    baseline(&source);
}

fn dump_frontier(rows: &BTreeSet<Diagnostic>, path: &std::path::Path) {
    let mut out = String::from("kind\tfile\tline\tcol\tend_line\tend_col\tcallee\treason\n");
    let mut kinds = BTreeMap::new();
    for row in rows {
        *kinds.entry(row.kind).or_insert(0) += 1;
        out.push_str(&format!(
            "{:?}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            row.kind,
            row.site.file,
            row.site.start.0,
            row.site.start.1,
            row.site.end.0,
            row.site.end.1,
            row.target.as_deref().unwrap_or("-"),
            row.reason.replace('\t', " ")
        ));
    }
    out.push_str(&format!("# counts {kinds:?} len {}\n", rows.len()));
    std::fs::write(path, out).unwrap();
}

fn baseline(source: &Source) {
    let roots = [
        format!("{}::merged_option_exprs_for_symbol", regions::SESSION),
        format!("{}::evaluate_runtime_option_expr", regions::SESSION),
    ];
    let options = regions::option_routes(source, &roots);
    // The director's gate pairs this frontier with the base's through the
    // source diff. The rows are written before any assertion, so a moved
    // count still leaves them to pair.
    if let Some(path) = std::env::var_os("RUM_CENSUS_DUMP") {
        dump_frontier(&options.rejected, path.as_ref());
    }
    let vm = regions::option_routes(source::vm_production(), &roots);
    if let Some(path) = std::env::var_os("RUM_VM_CENSUS_DUMP") {
        dump_frontier(&vm.rejected, path.as_ref());
    }
    // The symbol constructors remain absent. The removed raw C01 vector is
    // protected by local_option_contract_controls; C02 clone-return rejection
    // remains in compiler_oracle::exact. This historical frontier still rejects
    // unmodeled adapter internals independently of the concrete local marks.
    for (suffix, line, start, end) in [("expr_helpers.rs", 22, 45, 57)] {
        assert!(
            !options
                .rejected
                .iter()
                .any(|r| r.site.file.ends_with(suffix)
                    && r.site.start == (line, start)
                    && r.site.end == (line, end)),
            "constructor row remains at {suffix}:{line}:{start}-{end}"
        );
    }
    for (suffix, line, reason) in [
        ("options/core.rs", 239, "method syntax"),
        ("accounting_mode/rule.rs", 20, "closure capture"),
        ("accounting_mode/rule.rs", 22, "closure capture"),
        ("accounting_mode/rule.rs", 111, "closure capture"),
        ("expr_runtime_helpers.rs", 23, "implicit Index/Deref/bounds"),
    ] {
        assert!(
            options
                .rejected
                .iter()
                .any(|r| r.site.file.ends_with(suffix)
                    && r.site.start.0 == line
                    && r.reason.starts_with(reason))
        );
    }
    // The retention-triage report fix adds the Report prefix variant and the
    // charged flag above scoped, shifting the RET001 Vec::new site from 84 to 86.
    // 2026-12-30: the Q3 prefix-root walk adds ActiveValues::for_each_root_expr
    // above the constructor, shifting the same Vec::new site from 86 to 109.
    for (suffix, line) in [("accounting_mode/retained.rs", 109)] {
        assert!(options.rejected.iter().any(|r| r.kind == Kind::RET001
            && r.site.file.ends_with(suffix)
            && r.site.start.0 == line));
    }
    let mut kinds = BTreeMap::new();
    for row in &options.rejected {
        *kinds.entry(row.kind).or_insert(0) += 1;
    }
    // The direct unarmed guest entry reaches the evaluator in this historical
    // frontier. Guest-form abandonment adds exactly three rejected method sites:
    // taking/installing the paused environment and capturing it for cleanup
    // in suspension/core/abandon.rs. The cold profiled trampoline moves the
    // capture from line 85 to line 92 without changing the operation or kind,
    // and brief-629 shifts the three sites from lines 41, 42 and 92 to 43, 44
    // and 94; brief-735's rewritten header shifts them to 50, 51 and 101.
    // 2026-12-21: the D-control debugger-epoch work inserts the drain's
    // debugger-stop mask/restore pair and the terminal close above the loop, so
    // the same three operations now sit at 59, 60 and 111. These remain
    // unresolved boundaries; the loader earns no retention mark.
    // 2026-12-30: the Q3 suffix-frame lending block and the drain-end
    // lent-slot release insert twenty-two lines above the guest-form capture,
    // moving the third site from 111 to 133; the take and install sites stay
    // at 59 and 60. Still unresolved; still no retention mark.
    for line in [59, 60, 133] {
        assert!(options.rejected.iter().any(|row| row.kind == Kind::RET002
            && row.site.file.ends_with("suspension/core/abandon.rs")
            && row.site.start.0 == line));
    }
    // brief-595: abandonment settles a frame's provisional capture output
    // before abandoning it (`frame.output_boundary()` in suspension/core.rs and
    // four receiver calls in suspension/output.rs). All five are unresolved
    // method-receiver boundaries; no retention mark is earned.
    // brief-608: discovery pairs all 20 changed sites: 19 identical operations
    // moved into core/abandon.rs and one receiver shifted within core.rs. No
    // unpaired additions/removals; totals stay 932 (10/895/27). The cleanup
    // capture's new lexical scope reports an opaque Arc import instead of an
    // unexpanded item; it remains RET002. All boundaries remain unresolved.
    // Redispatch 4: the one changed site is the same take_for_abandon receiver
    // shifted from core.rs:473 to :477; all other 931 diagnostics are identical.
    // Redispatch 5: the same receiver moves from :477 to :482; the other
    // 931 rows and every unresolved-boundary assertion remain unchanged.
    // brief-609 S3: 916 S2 records are unchanged and 15 identical operations
    // move (one witness gains the cold frame factory). M0561's legacy RET003
    // becomes five accounted typed-expansion RET002 rows, including the cold
    // helper's captures/moves, FnOnce call and drops. The interim Try boundary
    // disappears when success exits the labeled block directly. No unpaired
    // removal or newly revealed legacy-arm row; freeze remains visible.
    // Redispatch 6: all 936 rows pair with the same operations, including
    // the caller-place witness and the outlined cycle formatter. Restoring
    // M0561's trailing `?` adds one unresolved Try/FromResidual boundary.
    // brief-613 G14: retire the old abandon.rs:41 stack.len() rejection with
    // the deleted depth-from-length assignment; pair witness.suspend with
    // witness.suspend_evaluation_return at the ruled fixed-point macro arm.
    // Fourteen new cold rejections cover twelve maintained-stack operations,
    // the return event and the context assertion. All remain rejected; the
    // frontier is 950 (10/913/27), with no new retention mark or coverage.
    // LP02 (brief-626): finite modes traverse one abandonment body; 950 accepted
    // rows pair, ten duplicate-loop rows merge, and two mode-dispatch sites
    // remain rejected: 952 (10/915/27), no mark or coverage. The C13 cold
    // profiled trampoline adds eleven witnessed occurrences (ten RET002 and one
    // RET003) through the same shared body, with no removed operation: 963
    // (10/925/28), still no mark or coverage.
    // brief-629: the native stack base moves to the thread's entry record and
    // the depth gains its threshold type. Keyed by kind, file, callee and
    // reason, three RET002 rows retire (two primitive operands of the old
    // depth-0 rebase in resolution.rs, abandon.rs's mem::replace) and eleven
    // RET002 rows appear (method receivers of EvaluationDepth in resolution.rs,
    // abandon.rs and evaluation_context.rs; NativeStackEntry::enter's marker
    // cast and TLS closure), all in files the brief changed. The added `use`
    // shifts AccumulatorChain::default from line 35 to 36. 971 (10/933/28),
    // still no mark or coverage. Continuation A3 keeps Session::evaluate's
    // body as at the base and gives the cold root entry its own copy, so the
    // record_profile_evaluate_entry receiver is rejected in both: one key's
    // count goes from 1 to 2, nothing added or removed. 972 (10/934/28).
    // brief-630 B1: the drain checks for a host interrupt before each cleanup
    // and counts the cleanups it skips. Paired through the diff, all 34 of
    // abandon.rs's rows at the base keep their kind, callee and reason, and
    // no row retires anywhere. 31 rows appear, all on lines B1 added to
    // abandon.rs: 15 primitive operands, 8 method receivers, 4 calls of the
    // cold drain_host_interrupt_pending (opaque Arc candidate), the skipped
    // message's push_message (impl Into<String>), and 3 unexpanded macros
    // (the depth debug_assert and the message format!). The shared body's
    // rows count once per mode witness. 1003 (10/962/31), still no mark or
    // coverage.
    // brief-630 B2: the session output lists become stamped logs and every
    // stored cut becomes a mark. Paired through the diff, 986 rows keep their
    // kind, callee and reason, and none is base-only or candidate-only. All
    // 17 retired and 12 new rows are RET002 on lines B2 changed:
    // diagnostics.rs's per-list accounting (12 retire, 5 appear, among them
    // the removed trace-depth list's), rollback_capture_output's four
    // truncations becoming three in output.rs (4 and 3), the merged trace
    // push in definitions/application/mod.rs (1 and 1), next_output_stamp's
    // two checked_add receivers in model/session.rs, and OutputStamp's
    // `Self(clock)` in output_log.rs. 998 (10/957/31), still no mark or
    // coverage.
    // brief-630 B3: abandonment reports an error that escapes a cleanup.
    // Paired through the diff, 996 rows keep their kind, callee and reason,
    // and none is base-only. On abandon.rs's changed lines, 2 RET002 rows
    // retire and 6 appear: the moved drain_host_interrupt_pending witnesses,
    // output_mark's, Exit::abandoned's push_message, and its format! (RET003).
    // The arm calls emit_non_loader_eval_message and
    // emit_top_level_control_flow_messages, which the census walks (it stops
    // at push_message), so 38 rows on unchanged lines enter the frontier:
    // those two emitters and emit_uncaught_throw_message in session_helpers.rs
    // (12 RET002, 1 RET003), the message and handled-error pushes in
    // diagnostics.rs (18), and the message memory proxy in memory.rs (7).
    // 1040 (10/997/33), still no mark or coverage.
    // brief-635 amendment 1: the cold-load initializers publish over 0 only.
    // Paired through the diff, 1038 rows keep their kind, callee and reason,
    // and none is base-only. In config.rs the two production-reachable
    // initializers' `.store` rows retire, and `publish`'s compare_exchange
    // receiver and its `published == 1` operand appear (all RET002).
    // 1040 (10/997/33), still no mark or coverage.
    // brief-635 amendment 2: the evaluation-cache ACTIVE initializer
    // publishes through publish_cold_load. Its `.store` row (RET002, HEAD
    // profile/mod.rs 186:5-89) retires. The call resolves to
    // publish_cold_load, whose rows are already in the frontier, so none
    // appears; the file's other 12 rows move up one line. 1039 (10/996/33),
    // still no mark or coverage. LP03 (brief-637): the adopted evaluator
    // records add their rejected boundaries and replace seven fabricated macro
    // expansions with witnessed calls. Continuation 7 removes the adopted queue
    // pause machinery and cold enabled helpers; defer-pause consolidation adds one rejected boundary; the generated frontier is 1067 (10/1022/35).
    // Brief 638 (LP04) shape item A: `open_phase` takes the resolved
    // PhaseKey and `timing.rs` passes `key.site()` instead of the
    // `.map(PhaseKey::site)` chain, so the redundant `.expect` row retires
    // and the two call-form rows re-spell inside RET002 (mod.rs 615->713,
    // timing.rs 146->147). 1066 (10/1021/35). Ruled by the director
    // 2026-11-01 (gate-638a1): one redundant rejection retired; no semantic
    // row and no coverage claim moved.
    // Brief 638 (LP04) A2: the authorized `&Session` relaxation of the adopted
    // starters and `open_phase` moves this frontier one level deeper.
    // `session.logical_phase_start(..)` in `open_phase` was rejected as method
    // syntax needing an unexpanded receiver reborrow (`&mut Session` ->
    // `&Session`, mod.rs 713:22-74); with an exact `&Session` receiver it
    // resolves, and the walk enters `logical_phase_start` -- its only caller --
    // where it stops at the `!lexical_profile_enabled()` operand (mod.rs
    // 101:12-65) and at `Self::logical_phase_start_slow` (mod.rs 104:9-60),
    // both RET002. 1067 (10/1022/35): 1065 rows pair, one retires, two appear,
    // zero base-only and zero candidate-only, and definitions/roots stay
    // 7707/7707. The callee's body was previously wholly behind the boundary,
    // so the analysed surface grew while the row count rose by one. Ruled by
    // the director 2026-11-01 (R-638-2): no mark and no coverage claim moved.
    // The cycle index, its history write and the receiver's transfer cell
    // are opaque boundaries just as the former accumulator allocation was.
    for (file, start, reason) in [
        (
            "vm/cycles.rs",
            (157, 33),
            "path CycleIndex::default has 0 exact bindings",
        ),
        ("vm/cycles.rs", (166, 9), "method syntax:"),
        (
            "vm/machine/handoff.rs",
            (65, 24),
            "path Transfer::default has 0 exact bindings",
        ),
    ] {
        assert!(options.rejected.iter().any(|row| row.kind == Kind::RET002
            && row.site.file.ends_with(file)
            && row.site.start == start
            && row.reason.starts_with(reason)));
    }
    // Brief 668 ruling: replay equals brief 666 row for row: 1067 paired, 0 removed, 63 added.
    // Brief 705 (LP08 install): the entry split's new sources move the
    // frontier to 1162 (11/1114/37). Paired by kind, file, callee and reason
    // against the pre-install emission: 1124 rows keep their identity and
    // columns on the line shifted by exactly the inserted lines, and two
    // `Arc::new`/`Mutex::new` spans in epoch.rs keep their identity with only
    // the end line moved past the inserted line. 35 rows appear: 31 from the
    // new collector module (1 RET001, 30 RET002, all on its added lines), two
    // RET002 on epoch.rs's added `deferred_storage` line 64 and one on its
    // added `deferred: Index::new` line 75, and one RET002 (opaque Arc) on
    // mod.rs's added `call.pause()` line 982. Three RET002 retire from
    // mod.rs's method-receiver bucket (9 -> 6): the replaced
    // `call.finish_input_required()` sites remove its only resolved entry,
    // so its body row and the two body rows of its `Call::finish` callee
    // leave the frontier. One `method instance has unknown bounds` row
    // re-spells at resolution.rs's changed fixed-point arm
    // (543:5-551:6 -> 560:18-568:6). No other file's population changes;
    // still no mark and no coverage.
    // Brief 710 (LP08 schema-v2 stage A): the epoch-owned synchronous collector
    // moves this frontier to 1192 (11/1143/38). Paired by kind, file, callee and
    // reason against the accepted 1162-row frontier: 1162 rows keep their
    // identity, callee, reason and both columns (112 of them on a moved line),
    // none retires, and 30 appear. The additions are the collector's own
    // boundaries: eight in epoch.rs -- the new `events: Index::new` and
    // `event_birth: Instant::now` storage lines, and four rows inside the
    // unchanged `existing()` body that the new InputRequired hook makes
    // reachable through `logical::epoch::existing()` (timing.rs 861:13); five
    // in the new synchronous.rs (`EventValue::default`/`count`/`add` and
    // `EventKey::Cache` method-syntax and macro boundaries); seventeen in
    // timing.rs -- the non-adopted runtime event block, the dispatch delta
    // capture, and the InputRequired branch's `matches!` (the one RET003) with
    // `fault()`/`synchronous::add`. Ruled by the director 2026-11-08: a new
    // call edge into unchanged code grows the analysed surface; no coverage
    // mark, classification or promotion set moved. Still no mark or coverage.
    // Brief 713: the final canonical replay discovers 1219 rows (14/1167/38).
    // Keyed by kind/file/callee/reason: 1151 paired, 68 added, 41 removed.
    // Q3/Q6/Q15/Q17 authorize the converted cfg/parameter boundaries,
    // duplicate Vec origin pairing, cfg-owned constructor rejections,
    // and unchanged callers of the cfg-split ExecutionScope::enter.
    // The fresh rows equal the accepted C18 discovery; the final pin
    // changes no classification, coverage mark or promotion.
    // Brief 713 Q37: the final-source replay is 1220 (14/1168/38).
    // Its sole addition to the accepted C24 frontier is epoch.rs:101:31,
    // `lease_generation: _access.generation()`, from the accepted C26
    // provenance field. Every other kind/file/callee/reason multiplicity
    // stays unchanged; no rejection status, coverage or promotion moves.
    // Brief 735: the abandonment route's take_pending_report_owner /
    // finish_report_owner_ticket edge reaches the ticket machinery, adding
    // 9 RET002 boundaries across 6 keys; the rewritten header shifts
    // the three historical abandon.rs sites by 7 lines. Fresh paired
    // emissions contain 1229 rows (14/1177/38), with no removed
    // rejection, classification change, retention mark or promotion.
    // D1 makes the VM graph unconditional. Compare the full rejected
    // diagnostics, including witness chains, across the two module scans.
    assert!(
        options.rejected == vm.rejected,
        "VM scan changed rejection sites"
    );
    // Require the call itself and the new monitor delivery edge. Listing
    // either callee as a supplemental origin cannot prove a call.
    for (caller, target) in [
        (
            "evaluate",
            "rum_runtime::runtime::vm::machine::evaluate".into(),
        ),
        (
            "push_trace_with_depth",
            format!("{}::vm_monitor_event", regions::SESSION),
        ),
    ] {
        assert!(options.resolved.iter().any(|edge| edge.definition
            == format!("{}::{caller}", regions::SESSION)
            && edge.target == target));
    }
    // Resume restores the exact caller context before handing off a result.
    assert!(
        options
            .rejected
            .iter()
            .any(|r| r.site.file.ends_with("suspension/core/vm_resume.rs")
                && r.site.start == (59, 13)
                && r.kind == Kind::RET002
                && r.target.as_deref()
                    == Some(&format!("{}::restore_resume_context", regions::SESSION)))
    );
    // 2026-12-11: the Program delivery witnesses shift the compile body by
    // three lines; the anchor and every later line move with it.
    // 2026-12-11: the guarded-scalar headroom field adds two lines above the
    // profile-plan anchor in bytecode.rs.
    // 2026-12-12: P1's guards module, Traversal name and Block fields move
    // the profile-plan site from 122 to 141. The machine entry stays at 22;
    // all 1236 common and 1262 VM rejection rows pair through the diff.
    // P5's fresh-binder flag moves the five bytecode.rs sites by one.
    // P8 adds two machine modules and the Program source depth.
    // 2026-12-15: the depth_width field in vm/bytecode.rs shifts the
    // profile-plan anchor by two lines (143 -> 145).
    // 2026-12-17: PVM11's module_template import and Block/Program template
    // fields shift the profile-plan anchor by four lines (145 -> 149).
    // 2026-12-18: PVM13's LocalEval instruction variant and comment shift
    // the anchor by two lines (149 -> 151).
    // The settled module declaration shifts evaluate's interrupt poll by one line.
    // The selector flag moves the profile plan in Program::compile by three lines.
    for (file, line) in [("/vm/machine.rs", 25), ("/vm/bytecode.rs", 154)] {
        assert!(vm.rejected.iter().any(|r| r.site.file.ends_with(file)
            && r.site.start.0 == line
            && r.kind == Kind::RET002));
    }
    // 2026-12-15: D1 performance repairs (boxed VM payloads, fast hashing
    // and stack checks, literal stability fast paths) shift the option
    // frontier by +48 rows (1 RET001, 44 RET002, 3 RET003), including +4
    // under /runtime/vm/. The scanner dump carries the exact counts.
    // D2 keeps all live D1 dependencies and adds native and VM return
    // origins. option-receivers.tsv pins the resolved side independently.
    // list_items now exposes the slice conversion to the type oracle.
    // The method lookup stays outside the admitted resolution surface.
    // 2026-12-16: the stable-inert own-value fast path in vm/guest/callable.rs
    // adds two rejected RET002 edges in the per-phase loop/lazy inventory; the
    // dollar-name guard chain in evaluation_cache/mod.rs adds one RET002 row
    // here (method/closure chains remain unresolved; options resolves equal).
    // PVM8's plain atom-list stability shortcut in eval_core/stability.rs adds
    // five rejected RET002 rows on the `is_system_name`/`iter().all` guard;
    // options and VM frontiers both move 2092 -> 2097.
    // 2026-12-17: PVM9's canonical symbolic Times and Derivative stability
    // proofs in eval_core/stability.rs resolve direct calls into
    // compare_expr_canonical, default_system_attribute_set and the upvalue
    // helpers, walking the comparison and attribute bodies plus the new
    // proof bodies. Options and VM frontiers both move 2097 -> 2291
    // (RET002 1987 -> 2180, RET003 90 -> 91, RET001 20 unchanged).
    // 2026-12-17: PVM12's canonical Pattern/Blank stability proofs in
    // eval_core/stability.rs and vm/guest/mod.rs move options and VM frontiers
    // 2291 -> 2322 (RET002 2180 -> 2209, RET003 91 -> 93, RET001 20 unchanged).
    // 2026-12-18: PVM13's LocalEval instruction, held-instantiation fast path,
    // direct dynamic Set RHS, module reclaim fast path and dollar-name scan
    // move options and VM frontiers 2322 -> 2327 (RET002 +5, others unchanged).
    // 2026-12-19: PVM20's numeric usize conversion in expr_helpers.rs replaces
    // the string round trip with two TryFrom branches, adding two RET002 rows;
    // options and VM frontiers both move 2327 -> 2329 (RET002 +2).
    // 2026-12-19: PVM21's fast expression-keyed hash maps replace the two
    // HashSet/HashMap with_capacity calls with expression hashers/reserving
    // paths, moving options and VM frontiers 2329 -> 2331 (RET002 +2).
    // 2026-12-19: PVM27's direct bloom-tag iteration removes the three
    // collector/reordering helpers and UniqueSymbolCollector's three methods
    // from the option reachable set, moving options and VM frontiers
    // 2331 -> 2291 (RET001 20 -> 19, RET002 2218 -> 2181, RET003 93 -> 91).
    // 2026-12-21: the D-control debugger-epoch work adds five rejected rows,
    // every one on a line it introduced: abandon.rs's mask/restore
    // debugger-stop calls (46, 77), its terminal close_debugger_epoch call
    // (191) and the matches! gate above it (185), and session_helpers.rs's
    // seal_debugger_epoch call in finish_report_owner_ticket (127). Nothing
    // retires; the packed trigger rework and the wake conversion check add no
    // row here (their calls resolve, and checked_vm_reply stays behind the
    // handoff's closure boundary). Options and VM frontiers move
    // 2291 -> 2296 (RET002 2181 -> 2185, RET003 91 -> 92); the /runtime/vm/
    // population stays 238.
    // 2026-12-22: call-stability byte accounting and shared lookup move both
    // frontiers 2296 -> 2303. The new sizing and admission helpers and the
    // retired duplicate probes net +9 RET002. The owner check adds one
    // matches! and the shared probe removes three unreachable! sites (-2 RET003).
    assert!(options.rejected.iter().any(
        |r| r.site.file.ends_with("kernel_data/association_data.rs")
            && r.site.start == (191, 18)
            && r.site.end == (191, 31)
            && r.kind == Kind::RET002
    ));
    // VM retirement and completion accessors add nine unresolved RET002 sites to both frontiers.
    // Writer failures propagate from both monitor displays. Each ? adds one RET002.
    // 2026-12-30: the Q3 lending work moves both frontiers 2314 -> 2344. The
    // new pause.rs release body contributes its Vec::new (RET001) and four
    // RET002 receiver/operand sites; the suffix-frame lending block, the
    // prepared.rs Arc cursor, the handoff.rs lent-roots walk, the cleanup.rs
    // resume lending and the gensym_gc.rs/retained.rs root walks add the
    // remaining RET002 rows on lines this session changed. RET003 is
    // unchanged; no rejection retires and no retention mark is earned.
    // 2026-12-31: the saved FoldList retained-cursor owner moves both
    // frontiers 2344 -> 2405 (+61 RET002, RET001/RET003 unchanged). The
    // prepared driver owns the route split. The cursor ops, including the
    // history walk through vm_payload_bytes, and wake cleanup add sites.
    // The /runtime/vm/ population stays 252.
    // 2026-12-31. Get moves receive, map and the fault check to wake_vm_slots.
    // Taking both owners through one borrow removes one receiver site.
    // The displaced-byte call and callback add two unresolved RET002 sites.
    // Both dumps agree and all 447 receiver definitions remain.
    // Loader tags move the handoff walk from an enumerated slice to
    // indices (six RET002 sites replaced by four). Lone wake and
    // child retirement each add two. Both dumps agree on every row.
    assert_eq!(options.rejected.len(), 2408);
    assert_eq!(
        kinds,
        BTreeMap::from([(Kind::RET001, 20), (Kind::RET002, 2298), (Kind::RET003, 90)])
    );
    // 2026-12-12: the resident Replace domain and its checked turns add four
    // rejection rows under /runtime/vm/ (and two net in the VM frontier);
    // derived from the scanner output, no hand typing.
    // 2026-12-13: P2's extension/native-return sites add two more.
    // P5: Machine::new's zero pass-budget comparison adds one RET002.
    // 2026-12-15: D1 performance repairs add four more VM rejection rows.
    // 2026-12-30: the Q3 release body's five sites (one RET001 Vec::new,
    // four RET002) are the session's only new /runtime/vm/ rows: 247 -> 252.
    assert_eq!(
        vm.rejected
            .iter()
            .filter(|row| row.site.file.contains("/runtime/vm/"))
            .count(),
        254
    );
    // C3b puts lexical restoration on the frame stack. Machine.scopes is gone.
    assert_eq!(
        vm.rejected
            .iter()
            .filter(|r| r.kind == Kind::RET001
                && r.site.file.ends_with("/runtime/vm/machine.rs")
                && r.target.as_deref() == Some("std::vec::Vec::new"))
            .count(),
        3
    );
    // D1 follows vm_monitor_event through its former cfg boundary.
    // Its ten sites replace one rejected call. The root fixed-point call
    // also resolves. Three further method sites change rejection reason.
    // 2026-12-30: both scans stay identical (verified byte-for-byte through
    // the census dumps). The Get change above preserves this equality.
    assert_eq!(vm.rejected.len(), 2408);
    assert_eq!(vm.resolved, options.resolved);

    // D2 retains the same four sites at the VM handoff.
    // The input kind, parked machine ownership, depth restoration closure
    // and dispatch into that closure remain unresolved at the handoff.
    for start in [(69, 18), (74, 31), (80, 22), (85, 9)] {
        assert!(options.rejected.iter().any(|row| {
            row.site.file.ends_with("/runtime/vm/machine/handoff.rs")
                && row.site.start == start
                && row.kind == Kind::RET002
        }));
    }
    let wrapper = regions::frontier(
        source,
        &[format!(
            "{}::merged_option_exprs_for_system_symbol",
            regions::SESSION
        )],
    );
    // D1 resolves the P7 validation edge and visits option_plan. Keep
    // both other calls and pin all three rejections in the reached bodies.
    const CORE: &str = "/runtime/options/core.rs";
    const PLAN: &str = "/runtime/vm/reconstruct/library/options.rs";
    assert!(
        wrapper
            .resolved
            .iter()
            .any(|edge| edge.site.file.ends_with(CORE)
                && edge.site.start == (143, 12)
                && edge.site.end == (143, 61)
                && edge.target == format!("{}::vm_validating_options", regions::SESSION))
    );
    for (file, start, end, reason) in [
        (CORE, (143, 39), (143, 60), "method syntax:"),
        (CORE, (144, 20), (144, 75), "method syntax:"),
        (PLAN, (25, 9), (25, 53), "method syntax:"),
        (PLAN, (29, 9), (30, 90), "method syntax:"),
        (PLAN, (30, 26), (30, 89), "closure capture"),
    ] {
        assert!(wrapper.rejected.iter().any(|r| r.site.file.ends_with(file)
            && r.site.start == start
            && r.site.end == end
            && r.kind == Kind::RET002
            && r.reason.starts_with(reason)));
    }
    assert_eq!(
        wrapper.rejected.len(),
        16 + 2 + 3,
        "STOP: PUBLIC_WRAPPER moved"
    );
    assert!(
        wrapper.rejected.iter().any(|row| row.target.as_deref()
            == Some(&format!("{}::check_option_reentry", regions::SESSION)))
    );
    super::super::local::verify_promotions(source);
    println!(
        "ACCEPTANCE_BASELINE OPTION_FRONTIER={} RET001={} RET002={} RET003={} VM_FRONTIER={} PUBLIC_WRAPPER={} LOCAL_PRODUCTION_BODY_ROWS=2",
        options.rejected.len(),
        kinds[&Kind::RET001],
        kinds[&Kind::RET002],
        kinds[&Kind::RET003],
        vm.rejected.len(),
        wrapper.rejected.len()
    );
}
