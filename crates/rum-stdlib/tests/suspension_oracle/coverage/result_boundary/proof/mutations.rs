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
    let child = "let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));";
    let fallback = "Err(error) => return Err(error),";
    paired(
        prepared::FILE,
        prepared::drive,
        &[
            (
                "raw child ?",
                child,
                "let produced = Ok(s.evaluate(expr)?);",
                "unproved ?",
            ),
            (
                "ignored",
                child,
                "s.evaluate(expr.clone()); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "unused wait",
            ),
            (
                "let underscore",
                child,
                "let _ = s.evaluate(expr.clone()); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "discard",
            ),
            (
                "explicit drop",
                child,
                "drop(s.evaluate(expr.clone())); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "discard",
            ),
            (
                "forget",
                child,
                "std::mem::forget(s.evaluate(expr.clone())); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "discard",
            ),
            (
                "wildcard",
                fallback,
                "Err(_) => return Ok(system_expr(\"Null\")),",
                "wildcard error",
            ),
            (
                "catch all",
                fallback,
                "_ => return Ok(system_expr(\"Null\")),",
                "catch-all arm",
            ),
            (
                "ok",
                child,
                "let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr)).ok().ok_or(EvalError::Abort);",
                "result conversion",
            ),
            (
                "map_err",
                child,
                "let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr)).map_err(|_| EvalError::Abort);",
                "result conversion",
            ),
            (
                "into",
                child,
                "let produced: Result<Expr, EvalError> = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr)).into();",
                "result conversion",
            ),
            (
                "alias",
                child,
                "use rum_runtime::Session as Other; let produced = Other::evaluate(s,expr);",
                "local item",
            ),
            (
                "helper",
                child,
                "let produced = other::launder(s,expr);",
                "Continue produced",
            ),
            (
                "pointer",
                child,
                "let produced = spec.handler.unwrap()(s,&expr,&self.args);",
                "indirect call",
            ),
            (
                "raw callback",
                child,
                "let f = spec.handler; let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "saved pointer",
            ),
            (
                "opaque",
                child,
                "let produced = hidden!(s, expr);",
                "opaque macro",
            ),
            (
                "closure",
                child,
                "let f = || s.evaluate(expr); let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "closure",
            ),
            (
                "conditional",
                child,
                "#[cfg(feature=\"hash\")] let produced = s.with_lent_frame_roots(&cursor, |s| s.evaluate(expr));",
                "conditional owner",
            ),
            (
                "catch unwind",
                child,
                "let produced = std::panic::catch_unwind(|| s.evaluate(expr));",
                "panic boundary",
            ),
            (
                "store",
                child,
                "let produced = vec![s.evaluate(expr)];",
                "opaque macro",
            ),
            (
                "wrong witness",
                "slot_witness(&produced)",
                "slot_witness(&Ok(system_expr(\"Null\")))",
                "Continue produced",
            ),
            (
                "fabricated pause",
                fallback,
                "Err(error) => return Err(EvalError::VmPaused),",
                "Continue produced",
            ),
            (
                "skip save",
                "return witness.suspend(s, request, FeedbackAnswer::new(cursor));",
                "return Err(EvalError::InputRequired { request });",
                "Continue produced",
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
                ".drive(s),",
                ".drive(s).map_err(|_| EvalError::Abort),",
                "result conversion",
            ),
            (
                "late cleanup",
                ".drive(s),",
                ".drive(s).and_then(|v| cleanup(s,v)),",
                "closure",
            ),
            (
                "false tail",
                ".drive(s),",
                ".drive(s).and(Ok(system_expr(\"Null\"))),",
                "Tail saved enclosure",
            ),
            (
                "drop guard",
                "let name = Symbol::system(operation);",
                "let guard = cleanup(); let name = Symbol::system(operation);",
                "Tail saved enclosure",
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
