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

#[test]
fn n_frontier_keeps_unresolved_roots() {
    let source = source::production();
    assert!(source.errors.is_empty(), "{:?}", source.errors);
    let roots = n_roots(&source);
    assert_eq!(roots.iter().filter(|r| r.target.is_err()).count(), 9);
    assert_eq!(
        roots
            .iter()
            .map(|r| r.name.split('@').next().unwrap())
            .collect::<BTreeSet<_>>()
            .len(),
        78
    );
    let mut census = frontier(&source, roots.clone());
    // Independently traverse the existing walker for each resolved attachment;
    // the new census's visited set is not its own expected population.
    let mut expected = BTreeSet::new();
    for root in &roots {
        if let Ok(id) = &root.target {
            for id in regions::frontier(&source, &[id.clone()]).bodies {
                let f = resolve::function(&source, &id).unwrap();
                expected.insert(Definition {
                    id,
                    site: f.site.clone(),
                });
            }
        }
    }
    validate(&census, &expected, &roots).unwrap();
    let dir = report::write(&census, &expected, &roots);
    report::independent_audit(&dir);

    let unresolved = roots.iter().find(|r| r.target.is_err()).unwrap();
    let row = census
        .rows
        .iter()
        .position(|r| r.root == unresolved.name)
        .unwrap();
    let removed = census.rows.remove(row);
    assert!(
        validate(&census, &expected, &roots)
            .unwrap_err()
            .contains("root vanished")
    );
    census.rows.insert(row, removed);
    let removed = census.roots.remove(&unresolved.name).unwrap();
    assert_eq!(
        validate(&census, &expected, &roots).unwrap_err(),
        "census omitted or invented a root attachment"
    );
    census.roots.insert(removed.name.clone(), removed);
    validate(&census, &expected, &roots).unwrap();
}

#[test]
fn conditional_ambiguous_and_missing_roots_are_located() {
    let source = source::fixture(&[(
        "probe",
        "probe.rs",
        "#[cfg(feature=\"one\")] fn root() { missing(); } #[cfg(not(feature=\"one\"))] fn root() { other(); } fn unique() {}",
    )]);
    let all = all(&source);
    assert_eq!(all.visited.len(), 3);
    assert_eq!(
        all.rows
            .iter()
            .filter(|r| r.diagnostic.reason.starts_with("ambiguous or conditional"))
            .count(),
        2
    );
    let f = &source.functions["fixture::probe::root"][0];
    let roots = vec![
        Root {
            name: "N:Conditional".into(),
            site: f.site.clone(),
            target: Ok(f.id.clone()),
            spelling: f.id.clone(),
        },
        Root {
            name: "N:Missing".into(),
            site: f.site.clone(),
            target: Ok("fixture::probe::missing".into()),
            spelling: "missing".into(),
        },
    ];
    let census = frontier(&source, roots.clone());
    validate(&census, &BTreeSet::new(), &roots).unwrap();
    assert_eq!(census.rows.len(), 2);
    assert!(
        census
            .rows
            .iter()
            .all(|r| r.diagnostic.site.file == "probe.rs")
    );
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
    for (suffix, line) in [("accounting_mode/retained.rs", 84)] {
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
    for line in [59, 60, 111] {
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
            (51, 24),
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
                && r.site.start == (52, 13)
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
    assert_eq!(options.rejected.len(), 2314);
    assert_eq!(
        kinds,
        BTreeMap::from([(Kind::RET001, 19), (Kind::RET002, 2205), (Kind::RET003, 90)])
    );
    // 2026-12-12: the resident Replace domain and its checked turns add four
    // rejection rows under /runtime/vm/ (and two net in the VM frontier);
    // derived from the scanner output, no hand typing.
    // 2026-12-13: P2's extension/native-return sites add two more.
    // P5: Machine::new's zero pass-budget comparison adds one RET002.
    // 2026-12-15: D1 performance repairs add four more VM rejection rows.
    assert_eq!(
        vm.rejected
            .iter()
            .filter(|row| row.site.file.contains("/runtime/vm/"))
            .count(),
        247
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
    assert_eq!(vm.rejected.len(), 2314);
    assert_eq!(vm.resolved, options.resolved);

    // D2 retains the same four sites at the VM handoff.
    // The input kind, parked machine ownership, depth restoration closure
    // and dispatch into that closure remain unresolved at the handoff.
    for start in [(55, 18), (60, 31), (66, 22), (71, 9)] {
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

#[test]
fn vm_prepared_target_retention_edges_are_inventoried() {
    // The options frontier stops at dynamic dispatch. Enumerate the local
    // instructions, target operations, and installed association driver too.
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    let mut part_targets = BTreeSet::from([
        "::admit_association_part",
        "::finish_part_assignment",
        "::part_assignment::plan::resolve",
        "::part_assignment::plan::selector_key",
        "::part_assignment::plan::Entry::visit",
        "::part_assignment::plan::Entry::valid",
        "::part_assignment::plan::Entry::entries",
        "::part_assignment::plan::Plan::apply",
        "::part_assignment::plan::Plan::replace",
        "::part_assignment::plan::Plan::copy_sibling",
        "::current_part_held_update_value",
        "::prepare_held_association",
        "::part_assignment::held::direct::read",
        "::part_assignment::held::HeldPart::direct_key",
        "::rebuild_structural_target",
        "::association_lvalue_has_valid_direct_proof",
        "::build_held_update",
        "::part_assignment::held::groups::select",
        "::part_assignment::held::groups::rebuild",
        "::part_assignment::held::HeldPart::store",
        "::part_assignment::held::HeldPart::evaluated_target",
        "::held_span",
        "::span_bounds",
        "::part_assignment::association::canonical_association_rules",
        "::part_assignment::association::flat_distinct",
        "::rebuild_budget::Budget::key_set",
        "::AssociationWriteIndex::try_build",
        "::try_direct_positional_part_assignment",
        "::try_direct_association_rule_update",
    ]);
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.contains("/runtime/vm/prepared/")
            || path.ends_with("/vm/guest/build.rs")
                && [
                    "::plan_argument",
                    "::append_argument",
                    "::generated_call",
                    "::pack_arguments",
                ]
                .iter()
                .any(|suffix| f.id.ends_with(suffix))
            || path.ends_with("/definition_lhs_preparation/vm.rs")
            || path.ends_with("/definitions/definition_updates.rs")
            || path.contains("/definitions/definition_updates/")
            || path.ends_with("/definitions/value_table_assignment.rs")
            || f.id.ends_with("::vm_recheck_upvalue")
            || path.ends_with("/definitions/incremental_append.rs")
            || path.ends_with("/definitions/incremental_mutation.rs")
            || f.id.ends_with("::resume_set_with_rhs")
            || f.id.ends_with("::finish_definition_assignment")
            || path.ends_with("/definitions/part_assignment.rs")
            || path.contains("/definitions/part_assignment/")
            || path.contains("/kernel_data/structure_data/selectors/")
                && [
                    "::held_span",
                    "::span_bounds",
                    "::parse_scalar_part_selector",
                    "::parse_atomic_part_spec",
                    "::parse_key_part_selector",
                    "::parse_span_part_spec",
                    "::single_endpoint_span_spec",
                    "::parse_span_endpoint",
                    "::parse_upto_span_endpoint",
                    "::resolve_positive_span_start",
                    "::resolve_positive_span_end",
                    "::resolve_negative_span_start",
                    "::resolve_negative_span_end",
                    "::resolve_upto_start_boundary",
                    "::resolve_upto_end_boundary",
                ]
                .iter()
                .any(|suffix| f.id.ends_with(suffix))
            || path.ends_with("/kernel_data/rebuild_budget.rs")
            || path.ends_with("/kernel_data/association_lvalue.rs")
            || path.ends_with("/kernel_data/association_data.rs")
            || path.contains("/kernel_data/association_data/")
            || path.ends_with("/model/cache.rs") && f.id.contains("::cache::Association")
            || f.id
                .ends_with("::exact_paths::normalize_structural_arg_position")
            || f.id.ends_with("::push_part_bounds_failure")
            || f.id.ends_with("::push_part_assignment_depth_failure")
            || path.ends_with("/associations/mutation/vm.rs")
            || f.id.ends_with("::vm_rule_children")
    }) {
        part_targets.retain(|suffix| !f.id.ends_with(suffix));
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C2 prepared target retention bodies={bodies} rejected={rejected:?}");
    assert!(
        part_targets.is_empty(),
        "untracked Part targets {part_targets:?}"
    );
    // 2026-12-12: P1's listener capture and child issue add seven RET002
    // sites on edited lines. In prepared_call, new and start, the cfg sites
    // also leave fifteen formerly resolved method calls rejected.
    // 2026-12-13: P3 checks structural targets at assignment admission
    // and shares three argument/identity helpers with Build. Include those
    // callees here too (net +10 RET002, +1 RET003).
    // P5: resolved applications, including the shared Build packer and
    // data-only guard. The restoration alternative survives argument waits.
    // P6: include the table owner, special Set and positional Part finishers,
    // incremental append and rollback helpers, and the prepared read plan.
    // P7: Recheck the installed special-form constructor before wrapper application.
    // P9: Track assignment ranges through target preparation and the typed answer.
    // D1 exposes VmValueTable::{start,resume,visit_capacity}. Removing
    // conditional module boundaries also resolves method calls in C2-C6.
    // 2026-12-15: D1 performance repairs change prepared assignment
    // rejection edges: boxed update/literal payloads and the literal commit
    // fast path net +11 RET002.
    // 2026-12-18: PVM13's direct dynamic Set RHS helper in prepared/literal.rs
    // adds one counted body and nets +31 RET002 and +1 RET003.
    // 2026-12-19: PVM20 splits the incremental mutation environment predicate
    // and adds a Part-only direct predicate (+2 bodies, rejected unchanged).
    // 2026-12-20: PVM28's generic CallSource completion parameter leaves the
    // prepared/literal.rs finish_call edge rejected (bodies stays 76, +1 RET002).
    // 2026-12-22: charging the stored item in incremental_append.rs adds two
    // RET002 sites, updated_args.last() and proof.update_arg(...).
    // Settled prepared returns add one body, 20 RET002 sites and one RET003.
    // Q5 replaces the old positional finisher and inventories the shared
    // Part plan, association drivers, budget, index and diagnostics.
    // One old body retired, 124 added. Net +14 RET001, +938 RET002, +14 RET003.
    // Held Part updates cover the complete operation and resume paths, value
    // groups, indexed reads and writes, and held_span. Net +88 bodies,
    // +8 RET001, +752 RET002 and +21 RET003.
    // Reconstructing the evaluated Part for append/prepend refusals adds
    // HeldPart::evaluated_target and seven RET002 sites.
    // The Part and budget modules gained three ReplacePart helpers.
    // Follow held_span into span_bounds to retain all its checks.
    // Net +4 bodies, +52 RET002.
    assert_eq!(bodies, 293);
    assert_eq!(
        rejected,
        // Literal updates retain the resolved operation head through dispatch.
        BTreeMap::from([(Kind::RET001, 31), (Kind::RET002, 2825), (Kind::RET003, 95)])
    );
}

#[test]
fn vm_dynamic_scope_retention_edges_are_inventoried() {
    let source = source::vm_production();
    let mut rejected = BTreeMap::new();
    let mut bodies = 0;
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.contains("/runtime/vm/scope/")
            || path.ends_with("/suspension/core/vm_wake.rs")
            || path.ends_with("/suspension/core/vm_resume.rs")
            || path.ends_with("/suspension/core/storage.rs")
            || path.ends_with("/suspension/core/queue.rs")
            || path.ends_with("/suspension/typed/entry.rs")
            || path.ends_with("/functional_ops/feedback/prepared.rs")
            || path.ends_with("/vm/boundary.rs")
            || path.ends_with("/vm/resources.rs")
            || path.contains("/runtime/vm/resources/")
            || path.ends_with("/vm/cycles.rs")
            || path.ends_with("/vm/stack.rs")
            || path.ends_with("/vm/frames.rs")
            || path.ends_with("/vm/control.rs")
            || path.ends_with("/vm/guest/definitions.rs")
            || f.id.ends_with("::eval_rewrite_data_builtin")
            || f.id.ends_with("::eval_catch_exceptions")
            || path.ends_with("/vm/dispatch.rs")
            || path.ends_with("/vm/pause.rs")
            || path.ends_with("/vm/profile.rs")
            || path.contains("/runtime/vm/profile/")
            || path.ends_with("/vm/trace.rs")
            || path.ends_with("/profiling/logical/vm.rs")
            || path.ends_with("/profiling/vm_timing.rs")
            || f.id.ends_with("::vm_epoch")
            || f.id.ends_with("::vm_park")
            || f.id.ends_with("::vm_retain")
            || f.id.ends_with("::vm_resume_segment")
            || path.ends_with("/vm/machine.rs")
            || path.contains("/runtime/vm/machine/")
            || path.ends_with("/vm/bytecode/feedback.rs")
            || path.ends_with("/vm/bytecode/guards.rs")
            || path.ends_with("/vm/feedback.rs")
            || path.ends_with("/vm/routes.rs")
            || path.ends_with("/vm/guest/build.rs")
            || path.ends_with("/vm/guest/mod.rs")
            || f.id.ends_with("::literal_data_eligible")
            || f.id.ends_with("::hold_literal_fixed_point")
            || path.ends_with("/test_report/vm.rs")
            || path.ends_with("/trace/vm.rs")
            || path.ends_with("/trace/filter/vm.rs")
            || path.ends_with("/confirmation/vm.rs")
            || path.ends_with("/control_data/status/vm.rs")
            || f.id.ends_with("::vm_finish_function_application")
            || f.id.ends_with("::vm_invalid_key_application")
            || f.id.ends_with("::invalid_callable_key_application")
            || f.id.ends_with("::vm_finish_render_message_text")
            || f.id.ends_with("::vm_assert_test")
            || f.id.ends_with("::vm_assert_finish")
            || f.id.ends_with("::vm_message")
            || path.ends_with("/exceptions/vm.rs")
            || (path.ends_with("/options/vm.rs") && !f.id.contains("::vm_option_snapshot"))
            || [
                "::eval_define_package",
                "::vm_define_package",
                "::vm_fault",
                "::call_unary",
                "::general_call",
                "::scoped_options_call",
                "::options_definition",
                "::vm_package_form",
                "::vm_once",
                "::vm_dialog_body",
                "::vm_names",
                "::vm_message",
                "::vm_finish_data",
                "::vm_set_options",
                "::vm_check_abort",
                "::vm_check_abort_body",
                "::vm_check_abort_explicit",
                "::vm_update_attributes",
                "::vm_finish_update_attributes",
                "::trace_active_vm_roots",
                "::wait_for_pause",
                "::resume_vm_slots",
                "::unwind_vm_worklist",
                "::insert_suspension_frame",
                "::insert_typed_erased_frame",
                "::begin_vm_pause",
                "::checkpoint_memory_proxy_bytes",
                "::append_value_slot",
                "::insert_vm_boundary",
                "::resume_context",
                "::evaluate_vm_request",
                "::assert_terminal_request_owners",
                "::resume_lone_vm",
                "::park_vm_caller_suffix",
                "::consume_receiver",
                "::vm_park",
                "::vm_resume_segment",
                "::vm_definition_timing_enabled",
                "::vm_builtin_timing_enabled",
                "::argument_range",
                "::record_range",
            ]
            .iter()
            .any(|suffix| f.id.ends_with(suffix))
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C3b dynamic scope retention bodies={bodies} rejected={rejected:?}");
    // 2026-12-04: the literal fast path added counted VM bodies and edges:
    // the stability predicate guarding push_expression plus inert_data_head
    // in vm/guest/mod.rs, and the parked-verdict re-entry (symbol and inert
    // data) in vm/machine.rs.
    // 2026-12-05: scope-hosted literals added two bodies (hostable_literal
    // and push_expression_compiled in vm/guest/mod.rs) and their edges.
    // 2026-12-10: the counted-Do in-place literal re-arm adds
    // literal_rearm_hostable in vm/machine.rs and its rejected edges.
    // Iterator scope entry and owner transfer, with temporary emission in bytecode/iterator.rs.
    // Bounded dispatch and the operand-specific guest handlers are part of this frontier.
    // 2026-12-11: the canonical System-head reuse adds three helpers in
    // vm/guest/mod.rs (is_plain_system_symbol, normalized_call_head and
    // admit_system_name) and their rejected edges.
    // 2026-12-11: the resident named-Do re-arm calls the iterator binding
    // leave/enter from iteration/vm.rs: RET002 +3, RET003 +2.
    // 2026-12-12: rank 1's empty cycle-key check (vm/cycles.rs) and the
    // test-visible run boundary (vm/machine/probe.rs) add two bodies; the
    // checked literal turn and guest entry add edges: RET002 +8, RET003 +1.
    // Guarded integer entry, expansion, checked turns, shared return and live decline.
    // The checked List re-arm adds eight RET002 and one RET003 at delivery;
    // its selection, rebinding and observer predicate are inventoried in C5.
    // 2026-12-12: P1 replaces scope::admits with eight counted bodies:
    // admit_route, attributes_match, invoke_vm_handler, after_advance,
    // recheck_callers, check_waiting, literal_stable and test_observer_bytes.
    // drive_segment's listener Vec adds RET001; routed compilation/issue,
    // scope retirement and changed method resolution net +98 RET002, -1 RET003.
    // 2026-12-13: P2's native-return boundary, extension dispatch and
    // bindings witness add thirteen bodies and net +152 RET002, +4 RET003.
    // 2026-12-13: P3's structural dispatch, operand planning and scans,
    // including the Build, guard, binding and feedback callback modules:
    // Include literal_data_eligible at the stability boundary, for +50
    // bodies net. Their unresolved sites remain rejections.
    // P5: include Code and Held (frames and control), the callable key
    // diagnostic and its VM entry, application and primitive turns, inline
    // range guards, callback issue and transfer of displaced operand profiles
    // (including the proof that compact arguments have already run).
    // P6: after_stored and vm_check_upvalue replace four obsolete helpers
    // (require_stable_symbol, unguarded_target, supported_definition, user_rule).
    // P7: Cover the data entry points, borrowed machine, input preparation and Build.
    // P8 includes VM resources, stack and parked receiver transfers, native
    // insertion and request boundaries. Keep all their unresolved sites.
    // 2026-12-14: the resumed-pass depth fix adds Return::closing_prefix in
    // vm/machine/levels.rs, one counted body, +14 rejected RET002.
    // finish_call skips closed-data stability walks except Set completions,
    // which keep the proof for later incremental updates: +3 RET002, +1 RET003.
    // P9: Include all VM profiler modules and trace depth projection with the caller.
    // 2026-12-15: D1 performance repairs add sixteen counted bodies:
    // CycleHasher and its hasher methods (8), poll_guest_slow (1), and the
    // depth-check fast paths, enclosing_guest, native_frames_limit,
    // check_stack_at, check_stack_with_outer, check_stack_run,
    // check_stack_slow and publish_output_caller (7). Their rejected sites
    // net +154 RET002 and +3 RET003.
    // D2 counts the VM wake, mixed delivery, value-slot and typed entry
    // paths above. The two prepared-argument profile storage helpers and
    // their three unresolved calls retired with the argument producer.
    // 2026-12-16: the guarded plain-list own-value fast path adds two
    // counted bodies (plain_list_data/plain_list_argument) and three rejected
    // RET002 calls in callable; the helper and finish_call additions are +2.
    // 2026-12-17: canonical Hold hosting adds hostable_call_is_stable in
    // vm/guest/mod.rs and hold_literal_fixed_point at the stability boundary:
    // +2 counted bodies and +8 rejected RET002 edges.
    // 2026-12-17: the simple-blank MatchQ fast path in dispatch_prepared adds
    // five rejected RET002 edges in vm/guest/mod.rs.
    // 2026-12-17: the unary downvalue fast path for immediate literals and
    // typed blanks in vm/dispatch.rs nets +19 RET002 and +4 RET003 edges.
    // 2026-12-17: atom_block in vm/scope/bindings.rs adds one counted body,
    // +11 rejected RET002 edges and +1 RET003 edge.
    // 2026-12-17: the atom rule-symbol ReplaceAll fast path adds +4 rejected
    // RET002 edges; bodies stays 558.
    // 2026-12-17: canonical association literals and association argument fast
    // paths add stable_association_literal and flat_canonical_association_args
    // in vm/guest/mod.rs: bodies 560, RET002 +56, RET003 +2. Keeping the
    // literal proof inside the cache predicate adds +17 rejected RET002 edges.
    // 2026-12-17: PVM9's catalog builtin check in vm/routes.rs adds one
    // counted body and +10 rejected RET002 edges.
    // 2026-12-17: PVM10's literal-True own-guard fast path in
    // vm/guest/definitions.rs adds +16 rejected RET002 edges and +1 RET003
    // edge; bodies stays 561.
    // 2026-12-17: PVM11's Module body templates, trivial-blank Sow path and
    // atomic initializer scope skip add three counted bodies and net +88
    // rejected RET002, +3 RET001 and +3 RET003 edges.
    // 2026-12-17: PVM12's canonical Pattern/Blank stability proofs add +19
    // rejected RET002 edges; bodies stays 564.
    // 2026-12-18: PVM13's unstable-symbol push, module reclaim fast paths and
    // dollar-name byte scan net +30 RET002 and -1 RET001; bodies stays 564.
    // 2026-12-18: PVM14's literal numeric Plus/Total fast path adds one body
    // and net +36 RET002, +1 RET003 edges; bodies 564 -> 565.
    // 2026-12-18: PVM17's direct own-value body shortcut adds
    // direct_own_value_atom in vm/guest/definitions.rs and its delivery/entry
    // checks: bodies 565 -> 566, +55 RET002, +3 RET003 edges.
    // 2026-12-19: PVM19's guarded unary literal comparison path adds two
    // counted bodies in vm/dispatch.rs: bodies 566 -> 568, +63 RET002,
    // +1 RET001 and +2 RET003 edges.
    // 2026-12-19: PVM23's flat Block body template check adds flat_call_body
    // in vm/scope/bindings.rs: bodies 568 -> 569, +5 RET002 edges.
    // 2026-12-19: PVM27's borrowed completion comparison adds five bodies
    // (changed, compare_symbol_chain, atom_substitution_head,
    // finish_compared_call, in_native_segment): bodies 569 -> 574, +25 RET002.
    // 2026-12-20: PVM28 replaces finish_compared_call with a specialized
    // finish_call body, adds CallComparison::compare and a test-only
    // instantiation counter in Held::instantiate: bodies stays 574, +10 RET002.
    // 2026-12-20: PVM30's immediate single-held-atom Build adds build_needs_scan,
    // can_finish_held_atom and complete_build plus the run dispatch branch, and
    // moves the scanner's vm_build_spec resolution into complete_build:
    // bodies 574 -> 577, +29 RET002 and +2 RET003 edges.
    // 2026-12-21: the D-control debugger-epoch rework adds four counted
    // bodies in vm/pause.rs — close_debugger_epoch, seal_debugger_epoch,
    // mask_debugger_stops and restore_debugger_stops — and their rejected
    // sites plus the packed single-word trigger's CAS re-checks:
    // bodies 577 -> 581, +29 RET002 edges; RET001 and RET003 are unchanged.
    // The split VM turns and settled operands add 142 bodies, 16 RET001, 1846 RET002 and 50 RET003.
    // VM changes add 14 bodies, 1 RET001 and 38 RET002, and remove 1 RET003.
    // Two shared bytecode emitters remove six duplicate RET002 sites.
    // Returning the operand interval adds one length read in argument_range.
    // ReleaseHold adds finish_release, release_arity and the six VM helpers
    // stage, project, prepare, complete, resume and redirect.
    // Including their callers, the net change is +1 RET001, +79 RET002 and +3 RET003.
    // Q5 moves the identity comparison into stable_identity_attributes.
    // Its RET002 site moves with it. The number of rejected edges is unchanged.
    // Projecting settled operands through a held update adds three methods
    // on settled::application::HeldUpdate and 31 RET002 sites.
    // 2026-12-26: slice 1 moves the sealed private loop out of counted
    // eval_define_package into assign_sealed_private_symbols. C3b does not
    // inventory that helper, so its rejected sites leave this frontier.
    // The loop had 13 RET002 sites: the for-iterator, the `||` export test,
    // four method calls inside that test, source.name() at the mint,
    // rewrites.insert, Expr::Atom, Atom::Symbol, private_index.insert, and
    // name()/to_string(). allocate_sealed_symbol was a resolved inherent
    // call and was not counted. The counted body replaces the loop with one
    // resolved call and one `?` Try rejection. Net RET002 8040 -> 8028.
    // Bodies stay 751.
    assert_eq!(bodies, 751);
    assert_eq!(
        rejected,
        BTreeMap::from([
            (Kind::RET001, 48),
            (Kind::RET002, 8028),
            (Kind::RET003, 250)
        ])
    );
}

#[test]
fn vm_reconstruction_and_comparison_retention_edges_are_inventoried() {
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.contains("/vm/reconstruct/")
            || path.ends_with("/vm/comparison.rs")
            || f.id.ends_with("::vm_orderless_choices")
            || f.id.ends_with("::vm_orderless_partition")
            || f.id.ends_with("::build_orderless_partition")
            || path.ends_with("/definitions/application/fast_match.rs")
            || path.contains("/vm_cursors")
            || path.ends_with("/vm_local.rs")
            || path.ends_with("/associations/vm.rs")
            || (path.ends_with("/associations/resumable.rs")
                && (f.id.ends_with("::one_or_two_argument_count_message")
                    || f.id.ends_with("::one_to_three_argument_count_message")))
            || path.ends_with("/associations/missing/vm.rs")
            || path.ends_with("/functional_ops/apply_map/vm.rs")
            || path.ends_with("/accounting_mode/options/terminal.rs")
            || path.ends_with("/namespace_tools/names/options.rs")
            || path.ends_with("/package_tools/persist_options.rs")
            || f.id.ends_with("::vm_average")
            || f.id.ends_with("::vm_head_call")
            || f.id.ends_with("::system_option_bool")
            || f.id.ends_with("::merged_option_exprs_for_system_symbol")
            || f.id.ends_with("::eval_persist_package_state")
            || path.ends_with("/aggregate/vm.rs")
            || path.ends_with("/key_collections/vm.rs")
            || path.ends_with("/collection_stats/vm.rs")
            || path.ends_with("/arrays/vm.rs")
            || path.ends_with("/generators/vm.rs")
            || path.ends_with("/strings/vm.rs")
            || f.id.ends_with("::vm_key_group_by_groups")
            || f.id.ends_with("::vm_report_invalid_association_map_value")
            || f.id.ends_with("::vm_positive_usize")
            || f.id.ends_with("::batch_step")
            || f.id.ends_with("::vm_uncompress")
            || f.id.ends_with("::vm_uncompress_options")
            || path.ends_with("/iterative/vm.rs")
            || path.ends_with("/replace/vm.rs")
            || path.ends_with("/lookup/vm.rs")
            || path.ends_with("/grouping/vm.rs")
            || path.ends_with("/targeted_map/vm.rs")
            || path.ends_with("/collections/vm.rs")
            || path.ends_with("/ordering/vm.rs")
            || path.ends_with("/schema/vm.rs")
            || path.ends_with("/patterns/vm.rs")
            || path.ends_with("/ordering_sets/vm.rs")
            || path.ends_with("/ordering_sets/vm_set.rs")
            || path.ends_with("/structure_ops/vm_count.rs")
            || (path.ends_with("/resumable_merge_sort.rs") && f.id.contains("::vm::"))
            || f.id.contains("::vm_option_snapshot")
            || f.id.contains("::vm_replace_")
            || f.id.contains("::vm_repeated_")
            || f.id.contains("::vm_confirm_match_")
            || [
                "::install_vm_array_plan",
                "::install_vm_cursor_driver",
                "::prepared_control",
                "::if_branches",
                "::compound_items",
                "::vm_visit_capacity",
                "::vm_capacity",
            ]
            .iter()
            .any(|suffix| f.id.ends_with(suffix))
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C4 cursor retention bodies={bodies} rejected={rejected:?}");
    // 2026-12-10: the typed-blank matcher constructor added two bodies in
    // vm/reconstruct/matching.rs (compile_prepared_pattern and
    // prepared_blank_matcher) and their edges: RET002 +8, RET003 +2.
    // 2026-12-10: the unchanged-suffix rebuild (vm/reconstruct/rewrite.rs)
    // and the in-place exact leaf (vm/reconstruct/mod.rs) add RET002 +13.
    // 2026-12-11: the cached Boolean symbol closure in vm/reconstruct/mod.rs
    // adds its capture edges: RET002 +7.
    // 2026-12-11: the reserved rewrite expansion (vm/reconstruct/rewrite.rs)
    // adds its selected-mask filter body and the capacity check: body +1,
    // RET002 +30.
    // 2026-12-11: the resident collection walk (vm/reconstruct/collect.rs)
    // folds the three moving phases into walk_collect: body +1, RET002 +25.
    // 2026-12-12: the c14 H3 exact matcher (vm/reconstruct/exact.rs) adds
    // six bodies and their edges: RET002 +46, RET003 +2 (its c14 workspace
    // run was blocked).
    // The resident Replace domain and its checked turn add seven bodies in
    // rewrite/resident.rs. Include their rejections and the dispatch and
    // qualification callers (RET002 +107, RET003 +4); unobserved stays in C5.
    // 2026-12-12: P1's driver installation, cursor issue hooks and resident
    // route check add 16 and retire seven RET002 sites on edited spans.
    // Six retained calls in Reconstruction::start also stop resolving.
    // 2026-12-13: P3's definition miss continuation, pattern child
    // preparation, string bounds diagnostic and prepared_control (formerly
    // prepared_if) with compound_items add one body and 53 RET002.
    // P5: transfer the parked application on a definition miss, consume it
    // on a hit and charge its allocation in Reconstruction (+3 RET002).
    // P6: include the lazy partition constructor and structural definition
    // decisions alongside the scoped guards, checked answers, defaults and retry cursors.
    // P7: Include the installed tail builders, target traversal and option readers.
    // P8 includes the memory observation on a definition miss.
    // P9: Keep candidate identities across matcher and selected RHS cursors.
    // P10 includes the keyed sort diagnostic and both count formatters.
    // 2026-12-15: D1 performance repairs change reconstruction edges:
    // boxed work/delete payloads net +10 RET002 and +1 RET003.
    // 2026-12-17: PVM6's prepared atom-Blank scan adds PreparedBlank::new and
    // PreparedBlank::matches, and splits prepared_blank_constraint out of
    // prepared_blank_matcher: body +3, RET002 +17, RET003 +1.
    // 2026-12-17: PVM8's plain atom-list stability shortcut and direct
    // Nothing scan in eval_core/stability.rs add RET002 +12.
    // 2026-12-18: PVM15's resident unchanged-root shortcut adds one body in
    // rewrite/resident.rs and one checked call in rewrite.rs: body +1,
    // RET002 +62, RET003 +2.
    // 2026-12-18: PVM16's exact-literal string scan adds single_exact_literal
    // and scan_after_all_rules_failed in strings/patterns/vm.rs: body +2,
    // RET002 +54.
    // 2026-12-19: PVM24's DeleteCases traversal adds pattern, step_blank,
    // step_inner, leaf_step and unchanged_flat_call in delete/iterative/vm.rs:
    // body +5, RET002 +55, RET003 +3.
    // 2026-12-19: PVM25's direct exact MatchQ path adds plain_call_atom_args
    // and exact_atom_equal in exact.rs plus capture sites in start/prepare/
    // MatchPrepared: body +2, RET001 +1, RET002 +34, RET003 +1.
    // 2026-12-19: PVM26's borrowed subvalue admission adds Scan::enter,
    // Candidate::admit and free admit and moves the scan rejection gate:
    // body +3, RET002 +8.
    // 2026-12-20: PVM29's guarded StringReplace validates rule shapes before
    // option reads and matches exact literals per rule in strings/patterns/
    // vm.rs: validate_replacement_rules and match_rule add body +2, RET002 +11.
    // 2026-12-20: PVM31's current-subvalue binding reuse adds
    // definitions/hit.rs Subvalue::new and deliver plus the Admission/Next
    // scan plumbing in definitions.rs: body +2, RET002 +40, RET003 +3.
    // 2026-12-20: PVM32's exact-match cursor joins add exact.rs stack_limits,
    // join_next and issue_operand and rework advance_turn/start/prepare:
    // body +3, RET002 +18.
    // 2026-12-20: Wave 2's ordered matcher adds arguments.rs::suffix and
    // matching.rs::visit_arg_storage in vm/reconstruct/ (body +2, RET001 +1,
    // RET002 +15).
    // 2026-12-20: Wave 3's KeyValuePattern cursor adds nine bodies in
    // vm/reconstruct/keys.rs and two collection helpers in all_matches.rs.
    // The trail and bitmap replace the eager choices vector and its per-rule
    // vec! (body +11, RET001 +1, RET002 +96, RET003 -1).
    // 2026-12-20 Wave 4 adds seven bodies in vm/reconstruct/rewrite/scan.rs
    // (RET002 +65, RET003 +2). Plan::Linear replaces a Vec constructor
    // (RET001 -1). The rewrite step, capacity walk and vm_replace_depth
    // counter contribute +10, -6 and +3 RET002 respectively.
    // Selection cursors and binding positions add 17 bodies, 2 RET001, 191 RET002 and 9 RET003.
    // Building the optional pattern list in one pass adds two RET002 and removes one RET003.
    // Matching the borrowed name bytes in vm_cursors::start adds one RET002 for as_bytes.
    // Shared ReplacePart planning removes 21 RET002 sites in Part::advance
    // and adds six (four uses of ?, Positions::Exact and Result::map).
    // ReplaceAt adds three uses of ? in rewrite_step for planning, reading
    // and storing a value through the budgeted path helpers.
    assert_eq!(bodies, 285);
    assert_eq!(
        rejected,
        BTreeMap::from([
            (Kind::RET001, 48),
            (Kind::RET002, 3688),
            (Kind::RET003, 101)
        ])
    );
    // The inherent-method census stops at trait dispatch. Discover the
    // implementations that a saved cursor and its ordered batch plan can call.
    let mut cursors = BTreeSet::new();
    let mut plans = BTreeSet::new();
    for (_, text, _, _) in source.trait_impls.iter() {
        let block: syn::ItemImpl = syn::parse_str(text).unwrap();
        let Some((_, path, _)) = &block.trait_ else {
            continue;
        };
        let Some(segment) = path.segments.last() else {
            continue;
        };
        let is_plan = segment.ident == "Plan" && path.segments.len() == 1;
        if !is_plan && segment.ident != "Cursor" {
            continue;
        }
        let syn::Type::Path(owner) = *block.self_ty else {
            panic!("non-nominal VM cursor")
        };
        let name = owner.path.segments.last().unwrap().ident.to_string();
        let methods: BTreeSet<_> = block
            .items
            .iter()
            .filter_map(|i| match i {
                syn::ImplItem::Fn(f) => Some(f.sig.ident.to_string()),
                _ => None,
            })
            .collect();
        if is_plan {
            assert_eq!(
                methods,
                BTreeSet::from(["call".into(), "finish".into(), "visit_capacity".into()]),
                "{name}"
            );
            assert!(plans.insert(name));
            continue;
        }
        assert_eq!(
            methods,
            BTreeSet::from(["advance".to_owned(), "visit_capacity".to_owned()]),
            "{name}"
        );
        assert!(cursors.insert(name));
    }
    assert_eq!(
        plans.into_iter().collect::<Vec<_>>(),
        [
            "ArrayEvalState",
            "Fill",
            "Keys",
            "OuterEvalState",
            "StringApplyEvalState",
            "TensorCallbackEvalState",
            "Windows"
        ]
    );
    assert_eq!(
        cursors.into_iter().collect::<Vec<_>>(),
        [
            "Batch",
            "Bounds",
            "Compression",
            "Counts",
            "DuplicateFreeSameTestState",
            "Heads",
            "Keys",
            "Lex",
            "Lookup",
            "Map",
            "MergeSortState",
            "NamesOptionRead",
            "Options",
            "OrderedQComparatorState",
            "Padding",
            "Realize",
            "SameTestMatrixState",
            "Scan",
            "Schema",
            "SetSameTestState",
            "Strings",
            "Target",
            "Terminal",
            "Transform",
            "Tree",
            "Values",
            "Wrap",
        ]
    );
}

#[test]
fn vm_loop_and_lazy_retention_edges_are_inventoried() {
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.ends_with("/vm/loops.rs")
            || path.ends_with("/vm/lazy.rs")
            || path.ends_with("/iteration/vm.rs")
            || path.ends_with("/vm/bytecode/iterator.rs")
            || path.ends_with("/vm/bytecode/reads.rs")
            || path.ends_with("/vm/bytecode/callbacks.rs")
            || path.ends_with("/vm/bytecode/branches.rs")
            || path.ends_with("/vm/bytecode.rs")
            || f.id.ends_with("::native_stack_headroom")
            || f.id.ends_with("::stack_bytes_remaining")
            || path.ends_with("/lazy/vm.rs")
            || path.contains("/lazy/vm/")
            || path.ends_with("/vm/guest/arithmetic.rs")
            || path.ends_with("/vm/guest/callable.rs")
            || path.ends_with("/kernel_data/functional_data.rs")
            || path.ends_with("/kernel_data/control_data/failsafe.rs")
            || path.ends_with("/vm/guest/rules15.rs")
            || path.ends_with("/vm/guest/operand15.rs")
                && (f.id.ends_with("::reserve_pushes") || f.id.ends_with("::unobserved"))
            || f.id.ends_with("::call_resolved_unary")
            || f.id.ends_with("::upvalue_tag_symbol_at_position")
            || f.id.ends_with("::vm_lazy_take_limit")
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C5 loop/lazy retention bodies={bodies} rejected={rejected:?}");
    // Include the recorded compiler queries, nested emission, and Program watermarks.
    // 2026-12-10: rearmable_literal in iteration/vm.rs adds one body and
    // its rejected edges.
    // 2026-12-11: the interior counted-Do transition adds interior_trip_due
    // and advance_interior in iteration/vm.rs: bodies +2, RET002 +5.
    // 2026-12-11: the resident named-Do re-arm adds named_trip_due and
    // rearm_named in iteration/vm.rs: bodies +2, RET002 +23, RET003 +1.
    // Ordinary and compact own-value constructors share the live catch lookup.
    // The selected rule-list read is reachable from the C5 own-value caller.
    // Its selection adds two RET002 (operator, Try) and one RET003 (matches!).
    // Include the new body (1/93/1) and the observer and growth helpers it
    // shares with operand delivery (9 + 10 RET002). All remain rejections.
    // named_list_due and the shared rearm_known_named add two bodies. The
    // List proof and factored call add 19 RET002 and one RET003 rejection.
    // 2026-12-12: P1 adds Traversal::name and removes lazy::admits. Route
    // selection, guarded block/iterator emission and callback issue add 57
    // and retire 24 RET002 on edited spans; eleven calls in emit_traversal,
    // loop start and apply_head change from resolved to rejected (+44 net).
    // 2026-12-13: P2's native-return and extension edges add four RET002.
    // 2026-12-13: P3's lazy Part tail, compound_items and other
    // callable/bytecode changes add two bodies, 40 RET002 and one RET003.
    // P5: include the syntax producers in functional_data and failsafe
    // reached from the callable tail, the literal operand, rule-binder and
    // nested call guards, and the shared tag position predicate. All
    // unresolved edges stay rejected.
    // P6: the named Slot and lexical binder decisions add one net RET002.
    // P7: Account for Scan selection and the installed iterator preflight.
    // P8 records the maximum source nesting during guest compilation.
    // P9: Include compiler ranges, compound items and their argument boundaries.
    // 2026-12-15: D1 performance repairs change loop/lazy edges:
    // the literal stability and frame-bound fast paths net +4 RET002.
    // 2026-12-16: the guarded stable-inert own-value fast path in
    // vm/guest/callable.rs adds three rejected RET002 calls; the callable body
    // count is unchanged.
    // 2026-12-17: the unary downvalue fast path in vm/dispatch.rs adds 18
    // rejected RET002 edges and 4 RET003 edges; bodies stays 170.
    // 2026-12-17: the atom rule-symbol ReplaceAll fast path adds three counted
    // bodies (rules15_list_args, rules15_pair, fast_replace_all_atom), 26
    // rejected RET002 edges and one RET003 edge.
    // 2026-12-17: PVM11's Module template compilation and fast instantiation
    // add +5 rejected RET002 edges; bodies stays 173.
    // 2026-12-18: PVM13's LocalEval opcode and held-instantiation fast head
    // set add +1 rejected RET002 edge; bodies stays 173.
    // 2026-12-18: PVM14's literal numeric Plus/Total fast path adds one body
    // and +31 rejected RET002 edges; bodies 173 -> 174.
    // 2026-12-18: PVM17's direct own-value body shortcut adds stored_symbol_body,
    // hosts_symbol_body, counted/named_symbol_trip_due, rearm_symbol_named and
    // Binding::rebind_clean in iteration/vm.rs: bodies 174 -> 180, +49 RET002
    // and +2 RET003 edges.
    // 2026-12-19: PVM18 shares the clean dynamic binding update in
    // rearm_known_named: +10 rejected RET002 edges; bodies stays 180.
    // 2026-12-19: PVM19 adds literal comparison completion in
    // vm/guest/arithmetic.rs and logic/comparison.rs: bodies 180 -> 181,
    // +9 RET002 and +1 RET003 edges; RET001 stays 22.
    // Iteration positions and lazy selection add three bodies. RET002 drops by two and RET003 gains one.
    // Shared iterator reentry removes three helpers. The loop and compiler edits remove 15 RET002 overall.
    // The operand interval removes an addition and moves one length read.
    // Explicit error propagation in argument removes one implicit Try site.
    // The native stack marker now lives in a shared helper. Keep its
    // six unresolved operations in this inventory with the caller.
    assert_eq!(bodies, 182);
    assert_eq!(
        rejected,
        BTreeMap::from([(Kind::RET001, 22), (Kind::RET002, 1636), (Kind::RET003, 67)])
    );
}

#[test]
fn vm_package_and_retirement_edges_are_inventoried() {
    let source = source::vm_production();
    let mut bodies = 0;
    let mut rejected = BTreeMap::new();
    for f in source.functions.values().flatten().filter(|f| {
        let path = &f.site.file;
        path.ends_with("/builtins_context_loader/vm.rs")
            || path.ends_with("/builtins_context_loader/resume.rs")
            || path.ends_with("/session/guest_loading/vm.rs")
            || path.ends_with("/session/session_helpers/vm_capacity.rs")
            || f.id.ends_with("::visit_vm_capacity")
            || f.id.ends_with("::restore_vm_form")
            || path.ends_with("/debug_tools/monitor/vm.rs")
            || path.ends_with("/vm/retirement.rs")
            || [
                "::start_vm",
                "::finish_vm",
                "::vm_restore_references",
                "::restore_vm_trial",
                "::enable_vm_monitor_callbacks",
                "::dispatch_monitor_event",
                "::clear_vm_monitor_events",
                "::canonical_call_args",
                "::emit_list",
                "::start_load",
                "::vm_monitor_event",
                "::push_trace_with_depth",
                "::vm_trace_passes",
                "::vm_context_symbol",
                "::release_block",
                "::vm_witness_admitted",
            ]
            .iter()
            .any(|suffix| f.id.ends_with(suffix))
    }) {
        bodies += 1;
        for edge in regions::definition_edges(source, f).rejected {
            *rejected.entry(edge.kind).or_insert(0) += 1;
        }
    }
    println!("C6 package/retirement retention bodies={bodies} rejected={rejected:?}");
    // 2026-12-12: P1 moves input notification out of retire_child's frame
    // search. Its listener walk and direct-input marker net two RET002 and
    // one RET003 (the insert); the emit_list changes have zero net effect.
    // 2026-12-13: P2 extracts detach_above and adds the native return slot:
    // one body, two RET002 and one RET003.
    // 2026-12-13: P3 factors held List operands into emit_build (C3b).
    // The remaining emit_list has two fewer RET002 and one fewer RET003.
    // P7: Account for the ValueQ trial and suppression probes.
    // P8 includes guest form restoration and snapshot capacity walks
    // alongside the caller prefix and trial retirement edges.
    // P9: Retire live records and propagate the original abandonment reason.
    // D1 exposes EvaluationRollbackSnapshot::visit_vm_capacity.
    // 2026-12-15: D1 performance repairs change retirement edges:
    // the frame-bound and literal stability fast paths net -2 RET002.
    // 2026-12-17: PVM11's release_block template return and template capacity
    // walk add +5 rejected RET002 edges; bodies stays 63.
    // Retiring completed operands and frame positions adds four RET002 sites.
    // Swapping a borrowed module block back into its slot removes one RET002.
    // Ordered report capacity adds nine RET002 in the rollback visitor.
    // The two VM monitor paths now propagate writer errors (+2 RET002).
    assert_eq!(bodies, 63);
    assert_eq!(
        rejected,
        BTreeMap::from([(Kind::RET002, 506), (Kind::RET003, 9)])
    );
}
