//! A forced gensym sweep must keep every live `Module` definition whose sole
//! owner is builtin state, and must reclaim it once that owner releases it.
use crate::install_core;
use rum_core::{Atom, Expr, Symbol};
use rum_runtime::kernel_api::BuiltinSpec;
use rum_runtime::{EvalTerminationReason, Session, SessionRequestError};

const SUBCASE_ENV: &str = "RUM_GENSYM_GC_WATERMARK_SUBCASE";

fn installed() -> Session {
    let mut session = Session::new();
    install_core(&mut session);
    session
}

fn register_saved(session: &mut Session, original: &'static str, saved: &'static str) {
    let spec = *session
        .registered_builtin_specs()
        .find(|spec| spec.name == original)
        .unwrap_or_else(|| panic!("{original} should be installed"));
    session.register_builtin(BuiltinSpec {
        name: saved,
        ..spec
    });
}

fn in_gensym_sweep_subprocess(subcase: &str) -> bool {
    let Ok(actual) = std::env::var(SUBCASE_ENV) else {
        return false;
    };
    assert_eq!(actual, subcase);
    true
}

fn run_gensym_sweep_subprocess(test_function: &str, subcase: &str) {
    let current_exe = std::env::current_exe().unwrap();
    let test_name = format!(
        "{}::{test_function}",
        module_path!()
            .strip_prefix("rum_stdlib::")
            .unwrap_or(module_path!())
    );
    let output = std::process::Command::new(current_exe)
        .arg("--exact")
        .arg(&test_name)
        .arg("--test-threads=1")
        .env(SUBCASE_ENV, subcase)
        .env("RUM_GENSYM_GC_THRESHOLD", "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "gensym sweep subcase {subcase} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn eval(session: &mut Session, source: &str) -> String {
    session
        .eval_request(source)
        .unwrap_or_else(|failure| panic!("{source} failed: {:?}", failure.error))
        .value
        .to_string()
}

fn held_history_symbol(history: &Expr, index: usize) -> Symbol {
    let Expr::Call { args, .. } = history else {
        panic!("expected a fold history list, got {history}");
    };
    let Expr::Call { args: held, .. } = &args[index] else {
        panic!("expected a held history item, got {}", args[index]);
    };
    match &held[0] {
        Expr::Atom(Atom::Symbol(symbol)) => *symbol,
        other => panic!("expected a held symbol, got {other}"),
    }
}

const SAVED_FOLD_BODY: &str = "SavedFold[Function[{a,i},If[i==1,Module[{x=711},Hold[x]],\
If[i==2,0,Module[{y=712},Hold[y]]]]],0,{1,2,3}]";

#[test]
fn saved_native_fold_list_keeps_history_only_gensym_across_sweep() {
    const SUBCASE: &str = "saved-fold-history";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "saved_native_fold_list_keeps_history_only_gensym_across_sweep",
            SUBCASE,
        );
        return;
    }
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    // The third callback's Module finish forces a sweep while the first
    // callback's held gensym is owned only by the saved cursor's history.
    assert_eq!(
        eval(
            &mut session,
            &format!("ReleaseHold[Part[{SAVED_FOLD_BODY}, 2]]")
        ),
        "711"
    );
    // Once the returned history is dropped, the same sweep must reclaim it.
    let history = session.eval_request(SAVED_FOLD_BODY).unwrap().value;
    let symbol = held_history_symbol(&history, 1);
    assert!(symbol.name().starts_with("x$"), "{symbol}");
    drop(history);
    eval(
        &mut session,
        "Module[{gcFoldTrigger}, gcFoldTrigger = 1; Hold[gcFoldTrigger]]",
    );
    assert_eq!(
        eval(&mut session, &symbol.to_string()),
        symbol.to_string(),
        "the released history item must be collected"
    );
}

#[test]
fn fold_list_positive_controls_keep_the_history_candidate() {
    const SUBCASE: &str = "fold-list-controls";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "fold_list_positive_controls_keep_the_history_candidate",
            SUBCASE,
        );
        return;
    }
    // Canonical VM route: the cursor lives on the traced machine.
    let mut session = installed();
    let vm_route = SAVED_FOLD_BODY.replacen("SavedFold", "FoldList", 1);
    assert_eq!(
        eval(&mut session, &format!("ReleaseHold[Part[{vm_route}, 2]]")),
        "711"
    );
    // A session definition anchor keeps the first item live on any route.
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    let anchored = SAVED_FOLD_BODY.replacen(
        "Module[{x=711},Hold[x]]",
        "Module[{x=711},gcAnchor=Hold[x];Hold[x]]",
        1,
    );
    assert_eq!(
        eval(&mut session, &format!("ReleaseHold[Part[{anchored}, 2]]")),
        "711"
    );
    assert_eq!(eval(&mut session, "ReleaseHold[gcAnchor]"), "711");
    // A real wait parks the cursor in a traced suspension frame instead.
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    let parked = SAVED_FOLD_BODY.replacen("If[i==2,0,", "If[i==2,InputString[\"wait\"],", 1);
    let failure = session
        .eval_request(&format!("ReleaseHold[Part[{parked}, 2]]"))
        .unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::InputRequired {
            request: rum_runtime::RuntimeInputRequest::new("wait")
        }
    );
    let resumed = session.resume_eval_request_with_input("go").unwrap();
    assert_eq!(resumed.value.to_string(), "711");
}

#[test]
fn saved_native_fold_list_survives_without_a_forced_sweep() {
    // Default watermark: no sweep runs, so the saved route stays correct.
    let mut session = installed();
    register_saved(&mut session, "FoldList", "SavedFold");
    assert_eq!(
        eval(
            &mut session,
            &format!("ReleaseHold[Part[{SAVED_FOLD_BODY}, 2]]")
        ),
        "711"
    );
}

#[test]
fn saved_native_with_cleanup_keeps_primary_outcome_across_cleanup_sweep() {
    const SUBCASE: &str = "with-cleanup-native";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "saved_native_with_cleanup_keeps_primary_outcome_across_cleanup_sweep",
            SUBCASE,
        );
        return;
    }
    let source = "ReleaseHold[SavedWithCleanup[Module[{x=711},Hold[x]],\
Module[{gcCleanupTrigger}, gcCleanupTrigger = 1; Hold[gcCleanupTrigger]]]]";
    let mut session = installed();
    register_saved(&mut session, "WithCleanup", "SavedWithCleanup");
    // The cleanup's Module finish forces a sweep while the primary value is
    // held only by the native handler's local across the cleanup evaluation.
    assert_eq!(eval(&mut session, source), "711");
}

#[test]
fn with_cleanup_default_guest_route_keeps_primary_outcome_across_cleanup_sweep() {
    const SUBCASE: &str = "with-cleanup-vm";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "with_cleanup_default_guest_route_keeps_primary_outcome_across_cleanup_sweep",
            SUBCASE,
        );
        return;
    }
    let mut session = installed();
    // The VM route parks the primary outcome on its machine before the
    // cleanup runs, so the same forced sweep must not collect the gensym.
    assert_eq!(
        eval(
            &mut session,
            "ReleaseHold[WithCleanup[Module[{x=711},Hold[x]],\
Module[{gcCleanupTrigger}, gcCleanupTrigger = 1; Hold[gcCleanupTrigger]]]]"
        ),
        "711"
    );
}

#[test]
fn cancelled_block_retirement_keeps_restored_definitions() {
    const SUBCASE: &str = "cancel-retirement";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "cancelled_block_retirement_keeps_restored_definitions",
            SUBCASE,
        );
        return;
    }
    let mut session = installed();
    assert_eq!(
        eval(
            &mut session,
            "Module[{x}, x = 42; gcCancelSaved = Hold[x]; 0]"
        ),
        "0"
    );
    let accepted = session.accept_cancellable_request().unwrap();
    let cancel = accepted.cancel_handle();
    let failure = session
        .eval_accepted_request(
            accepted,
            "Block[{gcCancelSaved}, Module[{y=1}, \
CompoundExpression[gcCancelOther = Hold[y], InputString[\"cancel: \"]]]]",
        )
        .unwrap_err();
    assert_eq!(
        failure.error,
        SessionRequestError::InputRequired {
            request: rum_runtime::RuntimeInputRequest::new("cancel: ")
        }
    );
    cancel.cancel();
    let response = session.resume_eval_request_with_input("ignored").unwrap();
    assert_eq!(response.termination, Some(EvalTerminationReason::Cancelled));
    // The inner Module's retirement forces a sweep while the Block restore
    // still owns gcCancelSaved's definition. Both must survive it.
    assert_eq!(eval(&mut session, "ReleaseHold[gcCancelSaved]"), "42");
    assert_eq!(eval(&mut session, "ReleaseHold[gcCancelOther]"), "1");
}

#[test]
fn option_driver_reply_keeps_its_gensym_across_consumer_sweep() {
    const SUBCASE: &str = "option-reply";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "option_driver_reply_keeps_its_gensym_across_consumer_sweep",
            SUBCASE,
        );
        return;
    }
    // The resolved SameTest reply is the sole owner of its Module gensym
    // while the consumer runs its comparisons; a comparison-local Module
    // finish forces the sweep. ContainsExactly reads the reply afterwards.
    let source = r#"ContainsExactly[{1}, {1}, SameTest :> Module[{x=711},
Function[{a, b}, Module[{t}, t = 1; Hold[t]]; If[x == 711, True, False]]]]"#;
    let mut session = installed();
    assert_eq!(eval(&mut session, source), "True");
    let mut session = installed();
    assert_eq!(
        eval(
            &mut session,
            &format!("MemoryConstrained[{source}, 1000000000, blocked]")
        ),
        "True"
    );
    // A saved handler borrows the resolved comparator from the active
    // prefix. A real pair wait must transfer that root into the receiver.
    for armed in [false, true] {
        for wait in [false, true] {
            let mut session = installed();
            register_saved(&mut session, "ContainsExactly", "SavedExactly");
            let mut saved = source.replace("ContainsExactly", "SavedExactly");
            if wait {
                saved = saved.replace("Module[{t}", r#"InputString["pair"];Module[{t}"#);
            }
            if armed {
                saved = format!("MemoryConstrained[{saved},1000000000,blocked]");
            }
            if wait {
                let pending = session.eval_request(&saved).unwrap_err();
                assert!(matches!(
                    pending.error,
                    SessionRequestError::InputRequired { .. }
                ));
                let resumed = session.resume_eval_request_with_input("go").unwrap();
                assert_eq!(resumed.value.to_string(), "True");
            } else {
                assert_eq!(eval(&mut session, &saved), "True");
            }
        }
    }
}

const ALIAS_HOLD: &str = "Module[{x=711},Hold[x]]";
const ALIAS_SWEEP: &str = "Module[{y},y=1;gcEscape=1;0]";

fn alias_fn_i() -> String {
    format!("Function[{{i}},If[i==1,{ALIAS_HOLD},{ALIAS_SWEEP}]]")
}

fn alias_fn_b() -> String {
    format!("Function[{{b}},If[First[b]==1,{ALIAS_HOLD},{ALIAS_SWEEP}]]")
}

fn alias_held_symbol(expr: &Expr) -> Symbol {
    fn walk(expr: &Expr) -> Option<Symbol> {
        let Expr::Call { head, args } = expr else {
            return None;
        };
        if matches!(head.as_ref(), Expr::Atom(Atom::Symbol(symbol)) if symbol.name() == "Hold") {
            if let Some(Expr::Atom(Atom::Symbol(symbol))) = args.first() {
                return Some(*symbol);
            }
        }
        for arg in args.iter() {
            if let Some(symbol) = walk(arg) {
                return Some(symbol);
            }
        }
        walk(head)
    }
    walk(expr).unwrap_or_else(|| panic!("expected a held symbol in {expr}"))
}

fn host_alias_loss_cases() -> Vec<(&'static str, &'static str, String)> {
    let f = alias_fn_i();
    let b = alias_fn_b();
    let pair = format!("Function[{{i,j}},If[i==1,{ALIAS_HOLD},{ALIAS_SWEEP}]]");
    let values = format!("Function[{{b}},If[First[Values[b]]==1,{ALIAS_HOLD},{ALIAS_SWEEP}]]");
    let keys = format!("Function[{{b}},If[First[Keys[b]]==1,{ALIAS_HOLD},{ALIAS_SWEEP}]]");
    let after = "ToExpression[\"x$1\"]";
    vec![
        (
            "BlockMap",
            "BlockMap",
            format!("ReleaseHold[First[SavedOp[{b},{{1,2,3,4}},2]]]"),
        ),
        (
            "Array",
            "Array",
            format!("ReleaseHold[First[SavedOp[{f},2]]]"),
        ),
        (
            "Outer",
            "Outer",
            format!("ReleaseHold[Part[SavedOp[{pair},{{1,2}},{{5}}],1,1]]"),
        ),
        (
            "MapAt",
            "MapAt",
            format!("ReleaseHold[First[SavedOp[{f},{{1,2}},{{{{1}},{{2}}}}]]]"),
        ),
        ("SortBy", "SortBy", format!("SavedOp[{{1,2}},{f}];{after}")),
        (
            "SortBy-order",
            "SortBy",
            format!(
                "ReleaseHold[Part[Catch[SavedOp[{{1,2}},{f},Function[{{p,q}},Throw[{{p,q}}]]]],2]]"
            ),
        ),
        (
            "KeySortBy",
            "KeySortBy",
            format!("SavedOp[<|1->a,2->b|>,{f}];{after}"),
        ),
        (
            "KeySortBy-order",
            "KeySortBy",
            format!(
                "ReleaseHold[Part[Catch[SavedOp[<|1->a,2->b|>,{f},Function[{{p,q}},Throw[{{p,q}}]]]],2]]"
            ),
        ),
        (
            "GroupBy-list",
            "GroupBy",
            format!("ReleaseHold[First[Keys[SavedOp[{{1,2}},{f}]]]]"),
        ),
        (
            "GroupBy-list-reduce",
            "GroupBy",
            format!("ReleaseHold[First[Values[SavedOp[{{1,2}},Identity,{b}]]]]"),
        ),
        (
            "GroupBy-assoc",
            "GroupBy",
            format!("ReleaseHold[First[Keys[SavedOp[<|a->1,b->2|>,{f}]]]]"),
        ),
        (
            "KeyGroupBy",
            "KeyGroupBy",
            format!("ReleaseHold[First[Keys[SavedOp[<|1->a,2->b|>,{f}]]]]"),
        ),
        (
            "KeyGroupBy-reduce",
            "KeyGroupBy",
            format!("ReleaseHold[First[Values[SavedOp[<|1->a,2->b|>,Identity,{keys}]]]]"),
        ),
        (
            "AssociationMap",
            "AssociationMap",
            format!("ReleaseHold[First[Values[SavedOp[{f},{{1,2}}]]]]"),
        ),
        (
            "CountsBy",
            "CountsBy",
            format!("ReleaseHold[First[Keys[SavedOp[{{1,2}},{f}]]]]"),
        ),
        (
            "Counts",
            "Counts",
            format!("ReleaseHold[First[Keys[SavedOp[<|a:>{ALIAS_HOLD},b:>{ALIAS_SWEEP}|>]]]]"),
        ),
        (
            "Catenate",
            "Catenate",
            format!("ReleaseHold[First[SavedOp[<|a:>{ALIAS_HOLD},b:>{ALIAS_SWEEP}|>]]]"),
        ),
        (
            "Merge",
            "Merge",
            format!("ReleaseHold[First[Values[SavedOp[{{<|a->1,b->2|>}},{b}]]]]"),
        ),
        (
            "MergeNested",
            "MergeNested",
            format!("ReleaseHold[First[Values[SavedOp[{{<|a->1,b->2|>}},{b}]]]]"),
        ),
        (
            "KeyUnion",
            "KeyUnion",
            format!("ReleaseHold[First[Values[Last[SavedOp[{{<|1->a,2->b|>,<||>}},{f}]]]]]"),
        ),
        (
            "ArrayReduce",
            "ArrayReduce",
            format!("ReleaseHold[First[SavedOp[{f},{{1,2}},{{}}]]]"),
        ),
        (
            "ArrayFilter",
            "ArrayFilter",
            format!("ReleaseHold[First[SavedOp[{b},{{1,2}},0]]]"),
        ),
        (
            "Inner",
            "Inner",
            format!("ReleaseHold[First[SavedOp[{pair},{{1,2}},{{1,2}},List]]]"),
        ),
        (
            "And",
            "And",
            format!("ReleaseHold[SavedOp[{ALIAS_HOLD},({ALIAS_SWEEP};True)]]"),
        ),
        (
            "Nand",
            "Nand",
            format!("ReleaseHold[First[SavedOp[{ALIAS_HOLD},({ALIAS_SWEEP};True)]]]"),
        ),
        (
            "Or",
            "Or",
            format!("ReleaseHold[SavedOp[{ALIAS_HOLD},({ALIAS_SWEEP};False)]]"),
        ),
        (
            "Nor",
            "Nor",
            format!("ReleaseHold[First[SavedOp[{ALIAS_HOLD},({ALIAS_SWEEP};False)]]]"),
        ),
        (
            "Lookup",
            "Lookup",
            format!("ReleaseHold[SavedOp[<|a->{ALIAS_HOLD}|>,({ALIAS_SWEEP};a)]]"),
        ),
        ("MaxBy", "MaxBy", format!("SavedOp[{{1,2}},{f}];{after}")),
        ("MinBy", "MinBy", format!("SavedOp[{{1,2}},{f}];{after}")),
        (
            "MaximalBy",
            "MaximalBy",
            format!("SavedOp[{{1,2}},{f}];{after}"),
        ),
        (
            "MinimalBy",
            "MinimalBy",
            format!("SavedOp[{{1,2}},{f}];{after}"),
        ),
        (
            "TakeLargestBy",
            "TakeLargestBy",
            format!("SavedOp[{{1,2}},{f},1];{after}"),
        ),
        (
            "TakeSmallestBy",
            "TakeSmallestBy",
            format!("SavedOp[{{1,2}},{f},1];{after}"),
        ),
        (
            "ReverseSortBy",
            "ReverseSortBy",
            format!("SavedOp[{{1,2}},{f}];{after}"),
        ),
        (
            "GatherBy",
            "GatherBy",
            format!("SavedOp[{{1,2}},{f}];{after}"),
        ),
        (
            "DeleteDuplicatesBy",
            "DeleteDuplicatesBy",
            format!("SavedOp[{{1,2}},{f}];{after}"),
        ),
        (
            "Normal",
            "Normal",
            format!(
                "ReleaseHold[First[SavedOp[LazyTable[If[i==1,{ALIAS_HOLD},{ALIAS_SWEEP}],{{i,2}}]]]]"
            ),
        ),
        (
            "Take",
            "Take",
            format!(
                "ReleaseHold[First[SavedOp[LazyTable[If[i==1,{ALIAS_HOLD},{ALIAS_SWEEP}],{{i,2}}],2]]]"
            ),
        ),
        (
            "StringCases",
            "StringCases",
            format!(
                "ReleaseHold[First[SavedOp[\"ab\",{{\"a\":>({ALIAS_HOLD}),\"b\":>({ALIAS_SWEEP})}}]]]"
            ),
        ),
        (
            "ConformSchema",
            "ConformSchema",
            format!(
                "ReleaseHold[First[Values[SavedOp[<||>,<|\"a\"->Optional[_,{ALIAS_HOLD}],\"b\"->Optional[_,{ALIAS_SWEEP}]|>]]]]"
            ),
        ),
        (
            "SchemaErrors",
            "SchemaErrors",
            format!(
                "SavedOp[<||>,<|\"a\"->Optional[_,{ALIAS_HOLD}],\"b\"->Optional[_,{ALIAS_SWEEP}]|>];{after}"
            ),
        ),
        (
            "GroupBy-assoc-reduce",
            "GroupBy",
            format!("ReleaseHold[First[Values[SavedOp[<|a->1,b->2|>,Identity,{values}]]]]"),
        ),
        (
            "SortBy-compare",
            "SortBy",
            format!(
                "ReleaseHold[Catch[SavedOp[{{2,3,1}},Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{p,q}},If[IntegerQ[p],{ALIAS_SWEEP};False,Throw[p]]]]]]"
            ),
        ),
        (
            "KeySortBy-compare",
            "KeySortBy",
            format!(
                "ReleaseHold[Catch[SavedOp[<|2->b,3->c,1->a|>,Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{p,q}},If[IntegerQ[p],{ALIAS_SWEEP};False,Throw[p]]]]]]"
            ),
        ),
        (
            "GroupBy-list-nested",
            "GroupBy",
            format!("ReleaseHold[First[Keys[First[Values[SavedOp[{{1,2}},{{Identity,{f}}}]]]]]]"),
        ),
        (
            "GroupBy-list-value",
            "GroupBy",
            format!("ReleaseHold[First[First[Values[SavedOp[{{1,2}},Rule[Identity,{f}]]]]]]"),
        ),
        (
            "GroupBy-list-pending",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[{{1,2}},Rule[Function[{{i}},If[i==1,{ALIAS_HOLD},3]],Function[{{j}},{ALIAS_SWEEP}]]]]]]"
            ),
        ),
        (
            "GroupBy-list-key-reduce",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[{{1,2}},Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{b}},{ALIAS_SWEEP}]]]]]"
            ),
        ),
        (
            "GroupBy-assoc-nested",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[First[Values[SavedOp[<|a->1,b->2|>,{{Identity,{f}}}]]]]]]"
            ),
        ),
        (
            "GroupBy-assoc-value",
            "GroupBy",
            format!(
                "ReleaseHold[First[Values[First[Values[SavedOp[<|a->1,b->2|>,Rule[Identity,{f}]]]]]]]"
            ),
        ),
        (
            "GroupBy-assoc-pending",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[<|a->1,b->2|>,Rule[Function[{{i}},If[i==1,{ALIAS_HOLD},3]],Function[{{j}},{ALIAS_SWEEP}]]]]]]"
            ),
        ),
        (
            "GroupBy-assoc-key-reduce",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[<|a->1,b->2|>,Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{b}},{ALIAS_SWEEP}]]]]]"
            ),
        ),
        (
            "KeyGroupBy-key-reduce",
            "KeyGroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[<|1->a,2->b|>,Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{b}},{ALIAS_SWEEP}]]]]]"
            ),
        ),
        (
            "AssociationMap-assoc",
            "AssociationMap",
            format!(
                "ReleaseHold[First[Values[SavedOp[Function[{{r}},Rule[First[r],If[First[r]==1,{ALIAS_HOLD},{ALIAS_SWEEP}]]],<|1->a,2->b|>]]]]"
            ),
        ),
        (
            "Catenate-steps",
            "Catenate",
            format!("ReleaseHold[First[SavedOp[{{<|a:>{ALIAS_HOLD},b:>{ALIAS_SWEEP}|>}}]]]"),
        ),
        (
            "MergeNested-depth",
            "MergeNested",
            format!(
                "ReleaseHold[First[Values[First[Values[SavedOp[{{<|a-><|c->1|>,b-><|d->2|>|>}},{b}]]]]]]"
            ),
        ),
        (
            "Inner-outputs",
            "Inner",
            format!("ReleaseHold[First[SavedOp[{pair},{{{{1}},{{2}}}},{{1}},Identity]]]"),
        ),
        (
            "Inner-reduce",
            "Inner",
            format!("ReleaseHold[First[SavedOp[Function[{{i,j}},i],{{{{1}},{{2}}}},{{1}},{f}]]]"),
        ),
        (
            "Lookup-default",
            "Lookup",
            format!("ReleaseHold[First[SavedOp[<|a->{ALIAS_HOLD}|>,{{a,b}},{ALIAS_SWEEP}]]]"),
        ),
        (
            "Lookup-wrapper",
            "Lookup",
            format!(
                "ReleaseHold[First[SavedOp[<|a->5|>,{{b,a}},{ALIAS_HOLD},({ALIAS_SWEEP};Identity)]]]"
            ),
        ),
        (
            "GatherBy-list",
            "GatherBy",
            format!("SavedOp[{{1,2}},{{{f},Identity}}];{after}"),
        ),
        (
            "Normal-map",
            "Normal",
            format!("ReleaseHold[First[SavedOp[LazyMap[{f},LazyTake[LazyRange[1,1],2]]]]]"),
        ),
        (
            "Normal-select",
            "Normal",
            format!(
                "ReleaseHold[First[SavedOp[LazySelect[Function[{{i}},True],LazyMap[{f},LazyTake[LazyRange[1,1],2]]]]]]"
            ),
        ),
        (
            "StringCases-list",
            "StringCases",
            format!(
                "ReleaseHold[Part[SavedOp[{{\"a\",\"b\"}},{{\"a\":>({ALIAS_HOLD}),\"b\":>({ALIAS_SWEEP})}}],1,1]]"
            ),
        ),
        (
            "GroupBy-list-key-nested",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[{{1,2}},{{Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{b}},{ALIAS_SWEEP}]}}]]]]"
            ),
        ),
        (
            "GroupBy-assoc-key-nested",
            "GroupBy",
            format!(
                "ReleaseHold[First[Keys[SavedOp[<|a->1,b->2|>,{{Function[{{i}},If[i==1,{ALIAS_HOLD},i]],Function[{{b}},{ALIAS_SWEEP}]}}]]]]"
            ),
        ),
    ]
}

fn eval_saved(original: &'static str, source: &str) -> String {
    let mut session = installed();
    register_saved(&mut session, original, "SavedOp");
    eval(&mut session, source)
}

#[test]
fn host_alias_native_loops_keep_callback_gensym_across_sweep() {
    const SUBCASE: &str = "host-alias-loops";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "host_alias_native_loops_keep_callback_gensym_across_sweep",
            SUBCASE,
        );
        return;
    }
    // Calibration: these routes already keep the Hold on the base tree.
    let mut session = installed();
    let guest = format!(
        "ReleaseHold[First[BlockMap[{},{{1,2,3,4}},2]]]",
        alias_fn_b()
    );
    assert_eq!(eval(&mut session, &guest), "711", "guest BlockMap cursor");
    assert_eq!(
        eval_saved(
            "Map",
            &format!("ReleaseHold[First[SavedOp[{},{{1,2}}]]]", alias_fn_i())
        ),
        "711",
        "Map alias control"
    );
    let mut losses = Vec::new();
    for (name, original, source) in host_alias_loss_cases() {
        let actual = eval_saved(original, &source);
        if actual != "711" {
            losses.push(format!("{name} value={actual}"));
        }
    }
    assert!(
        losses.is_empty(),
        "host-alias native loops lost held gensyms:\n{}",
        losses.join("\n")
    );
}

#[test]
fn host_alias_block_map_releases_held_gensym_after_the_loop() {
    const SUBCASE: &str = "host-alias-blockmap-release";
    if !in_gensym_sweep_subprocess(SUBCASE) {
        run_gensym_sweep_subprocess(
            "host_alias_block_map_releases_held_gensym_after_the_loop",
            SUBCASE,
        );
        return;
    }
    let source = format!("SavedOp[{},{{1,2,3,4}},2]", alias_fn_b());
    let mut session = installed();
    register_saved(&mut session, "BlockMap", "SavedOp");
    let value = session
        .eval_request(&source)
        .unwrap_or_else(|failure| panic!("{source} failed: {:?}", failure.error))
        .value;
    let symbol = alias_held_symbol(&value);
    assert!(symbol.name().starts_with("x$"), "{symbol}");
    assert_eq!(
        eval(&mut session, &format!("ReleaseHold[Hold[{symbol}]]")),
        "711",
        "the loop result must still own the callback gensym"
    );
    drop(value);
    eval(
        &mut session,
        "Module[{gcAliasTrigger}, gcAliasTrigger = 1; Hold[gcAliasTrigger]]",
    );
    assert_eq!(
        eval(&mut session, &symbol.to_string()),
        symbol.to_string(),
        "dropping the loop result must release its lent root"
    );
}
