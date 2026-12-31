//! Change one property in the live source. Each mutant must parse, reach
//! the named rule and fail for its predicted reason. Recheck the control.
use super::{
    Rule, prepared, sequence,
    source::{Unit, read},
};

mod successors;

type Change<'a> = (&'a str, &'a str, &'a str, &'a str);

fn paired(path: &str, rule: Rule, changes: &[Change]) {
    let source = read(path);
    let legal = Unit::parse(&source);
    rule(&legal).unwrap();
    for &(label, old, new, why) in changes {
        assert_eq!(source.matches(old).count(), 1, "mutation site {label}");
        let mutant = Unit::parse(&source.replace(old, new));
        let error = rule(&mutant).expect_err(label);
        assert!(error.starts_with(why), "{label}: {error}");
        println!("E2 rejected {label} -> {error}");
    }
    rule(&legal).unwrap();
}

#[test]
fn results_cannot_escape_or_disappear() {
    // The lending shape now exists in two drivers. Each window runs to its
    // drive's distinguishing park - the VM drive parks with no turn, the
    // saved drive freezes the runtime-owned entry first - so every mutation
    // site stays unique and the rule, which pins both drivers, sees the
    // mutated body.
    let lend = "let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));";
    let witness = "let witness = rum_runtime::kernel_api::slot_witness(&produced);";
    let fallback = "Err(error) => return Err(error),";
    let park = "return witness.suspend(s, request, FeedbackAnswer::new(cursor));";
    let vm_window = concat!(
        "                    let produced = s.with_lent_frame_roots(&cursor, |s| s.",
        "evaluate(expr));\n",
        "                    let witness = rum_runtime::kernel_api::slot_witness(&produced);",
        "\n",
        "                    match produced {\n",
        "                        Ok(value) => answer = Some(value),\n",
        "                        Err(EvalError::InputRequired { request }) => {\n",
        "                            return witness.suspend(s, request, FeedbackAnswer::new(",
        "cursor));\n",
        "                        }\n",
        "                        Err(error) => return Err(error),\n",
        "                    }",
    );
    let saved_freeze = "s.freeze_retained_cursor::<Prepared, FeedbackAnswer>(turn, &cursor)?;";
    let saved_window = vm_window.replace(
        park,
        &format!(
            "// Refusal drains the recorded child. Success\n\
             {indent}// releases the entry before the infallible park,\n\
             {indent}// with no guest work between the two owners.\n\
             {indent}{saved_freeze}\n{indent}{park}",
            indent = " ".repeat(28),
        ),
    );
    let saved_window = saved_window.as_str();
    let raw_child = "unproved ? in Prepared::drive";
    let raw_child_saved = "unproved ? in Prepared::drive_saved_fold_list";
    let recheck = |produced: &str| vm_window.replace(lend, produced);
    let recheck_saved = |produced: &str| saved_window.replace(lend, produced);
    paired(
        prepared::FILE,
        prepared::drive,
        &[
            ("raw child ?", vm_window, &recheck("let produced = Ok(s.evaluate(expr)?);"), raw_child),
            (
                "ignored",
                vm_window,
                &recheck(
                    "s.evaluate(expr.clone()); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "unused wait",
            ),
            (
                "let underscore",
                vm_window,
                &recheck(
                    "let _ = s.evaluate(expr.clone()); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "discard",
            ),
            (
                "explicit drop",
                vm_window,
                &recheck(
                    "drop(s.evaluate(expr.clone())); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "discard",
            ),
            (
                "forget",
                vm_window,
                &recheck(
                    "std::mem::forget(s.evaluate(expr.clone())); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "discard",
            ),
            (
                "wildcard",
                vm_window,
                &vm_window.replace(fallback, "Err(_) => return Ok(system_expr(\"Null\")),"),
                "wildcard error",
            ),
            (
                "catch all",
                vm_window,
                &vm_window.replace(fallback, "_ => return Ok(system_expr(\"Null\")),"),
                "catch-all arm",
            ),
            (
                "ok",
                vm_window,
                &recheck(
                    "let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr)).ok().ok_or(EvalError::Abort);",
                ),
                "result conversion",
            ),
            (
                "map_err",
                vm_window,
                &recheck(
                    "let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr)).map_err(|_| EvalError::Abort);",
                ),
                "result conversion",
            ),
            (
                "into",
                vm_window,
                &recheck(
                    "let produced: Result<Expr, EvalError> = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr)).into();",
                ),
                "result conversion",
            ),
            (
                "alias",
                vm_window,
                &recheck("use rum_runtime::Session as Other; let produced = Other::evaluate(s,expr);"),
                "local item",
            ),
            ("helper", vm_window, &recheck("let produced = other::launder(s,expr);"), "Continue produced"),
            (
                "pointer",
                vm_window,
                &recheck("let produced = spec.handler.unwrap()(s,&expr,&self.args);"),
                "indirect call",
            ),
            (
                "raw callback",
                vm_window,
                &recheck(
                    "let f = spec.handler; let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "saved pointer",
            ),
            ("opaque", vm_window, &recheck("let produced = hidden!(s, expr);"), "opaque macro"),
            (
                "closure",
                vm_window,
                &recheck(
                    "let f = || s.evaluate(expr); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "closure",
            ),
            (
                "conditional",
                vm_window,
                &recheck(
                    "#[cfg(feature=\"hash\")] let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                ),
                "conditional owner",
            ),
            (
                "catch unwind",
                vm_window,
                &recheck("let produced = std::panic::catch_unwind(|| s.evaluate(expr));"),
                "panic boundary",
            ),
            ("store", vm_window, &recheck("let produced = vec![s.evaluate(expr)];"), "opaque macro"),
            (
                "wrong witness",
                vm_window,
                &vm_window.replace(
                    witness,
                    "let witness = rum_runtime::kernel_api::slot_witness(&Ok(system_expr(\"Null\")));",
                ),
                "Continue produced",
            ),
            (
                "fabricated pause",
                vm_window,
                &vm_window.replace(fallback, "Err(error) => return Err(EvalError::VmPaused),"),
                "Continue produced",
            ),
            (
                "skip save",
                vm_window,
                &vm_window.replace(park, "return Err(EvalError::InputRequired { request });"),
                "Continue produced",
            ),
            // The saved route owns the same result discipline and adds the
            // freeze-before-park order: a raw child or a skipped freeze must
            // both be refused by the saved driver.
            (
                "saved raw child",
                saved_window,
                &recheck_saved("let produced = Ok(s.evaluate(expr)?);"),
                raw_child_saved,
            ),
            (
                "saved skip freeze",
                saved_freeze,
                "",
                "Continue saved produced Expr",
            ),
        ],
    );
}

#[test]
fn only_the_complete_terminal_chain_is_a_tail() {
    paired(
        prepared::FILE,
        prepared::entry,
        &[
            (
                "wrong operation",
                "invoke(s, \"Fold\", head, args)",
                "invoke(s, \"Nest\", head, args)",
                "Tail saved registration",
            ),
            (
                "mapped tail",
                "prepared.drive(s)",
                "prepared.drive(s).map_err(|_| EvalError::Abort)",
                "result conversion",
            ),
            (
                "late cleanup",
                "prepared.drive(s)",
                "prepared.drive(s).and_then(|v| cleanup(s,v))",
                "closure",
            ),
            (
                "false tail",
                "prepared.drive(s)",
                "prepared.drive(s).and(Ok(system_expr(\"Null\")))",
                "Tail saved enclosure",
            ),
            (
                "drop guard",
                "let name = Symbol::system(operation);",
                "let guard = cleanup(); let name = Symbol::system(operation);",
                "Tail saved enclosure",
            ),
            (
                "saved detour",
                "if operation == \"FoldList\" {",
                "if false {",
                "Tail saved enclosure",
            ),
            (
                "saved tail mapped",
                "s.with_retained_cursor(Arc::new(prepared), Prepared::drive_saved_fold_list)",
                "s.with_retained_cursor(Arc::new(prepared), Prepared::drive_saved_fold_list).map_err(|_| EvalError::Abort)",
                "result conversion",
            ),
        ],
    );
    let eval = "match self.evaluate(args[index].clone()) {";
    paired(
        sequence::STATE,
        sequence::owner,
        &[
            (
                "raw index ?",
                eval,
                "match Ok(self.evaluate(args[index].clone())?) {",
                "unproved ?",
            ),
            (
                "loop tail",
                eval,
                "return self.evaluate(args[index].clone()); match Ok(value) {",
                "Continue sequence",
            ),
            (
                "stale index",
                "&self.args, self.index + 1);",
                "&self.args, self.index);",
                "Continue next index",
            ),
            (
                "missing shadow",
                "shadow: AccountingShadow,",
                "",
                "sequence payload",
            ),
            (
                "wrong argument",
                "args: args.clone(),",
                "args: SharedArgs::default(),",
                "Continue sequence",
            ),
            (
                "changed macro input",
                "insert self.session,",
                "insert another,",
                "Continue sequence",
            ),
        ],
    );
    paired(
        sequence::CONTEXT,
        sequence::context,
        &[
            (
                "shadow not armed",
                "Some(self.shadow.clone());",
                "None;",
                "Boundary arm",
            ),
            (
                "wrong initial PC",
                "self.compound_from(args, 0)",
                "self.compound_from(args, 1)",
                "Tail initial",
            ),
        ],
    );
}
