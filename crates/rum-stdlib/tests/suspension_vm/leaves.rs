//! Exercise real installed handlers, including their caller's return boundary.
use super::*;

#[path = "leaves/applications.rs"]
mod applications;
#[path = "leaves/effects.rs"]
mod effects;

fn residual(s: &mut Session, source: &str, symbol: &str, tag: &str) {
    let response = s.eval_request(source).unwrap();
    assert_eq!(response.value, s.lower_text(source).unwrap(), "{source}");
    assert_eq!(response.messages.len(), 1, "{source}");
    let m = &response.messages[0];
    assert_eq!(
        (m.symbol.as_str(), m.tag.as_str()),
        (symbol, tag),
        "{source}"
    );
    assert!(s.pending_input_request().is_none());
}

#[test]
fn math_arity_threading_and_preparation_are_not_scalar_shortcuts() {
    let mut s = session();
    for head in ["Factorial", "Expand", "Fibonacci", "PrimeNu", "ListQ"] {
        residual(&mut s, &format!("{head}[]"), head, "argx");
    }
    for call in [
        "PowerMod[{2,3},{4},5]",
        "IntegerReverse[{12,23},{10}]",
        "NextPrime[{2,3},{1}]",
    ] {
        residual(&mut s, call, "Thread", "tdlen");
    }
    for (source, expected) in [
        ("Factorial[Sequence[3]]", "6"),
        ("ListQ[Unevaluated[{InputString[]}]]", "True"),
        ("Xor[x,Xor[y,x]]", "y"),
        ("TagSetDelayed[tag,Factorial[tag],42]; Factorial[tag]", "42"),
    ] {
        let done = s.eval_request(source).unwrap();
        assert!(done.messages.is_empty(), "{source}: {:?}", done.messages);
        assert_eq!(done.value, s.lower_text(expected).unwrap(), "{source}");
        assert!(s.pending_input_request().is_none());
    }
}

// Check the queued and both real input boundaries (including the trace and
// unused-reply sentinel), then single-step the queued VM and abandon at wait 2.
fn two_reads(source: &str, expected: Expr) {
    two_reads_with_cancel(source, expected, |_, _, _| {});
}

fn two_reads_with_cancel(
    source: &str,
    expected: Expr,
    check: impl Fn(&mut [TraceEvent], &mut [TraceEvent], &mut [TraceEvent]),
) {
    let replies = [("first", "12"), ("second", "8")];
    let direct = compare(source, &replies, expected);
    let mut s = session();
    for (_, answer) in replies {
        s.queue_input_response(answer);
    }
    s.vm_pause_handle().unwrap().request_pause();
    let mut result = s.eval_request(source);
    let mut steps = 0;
    while matches!(&result, Err(wait) if wait.error == SessionRequestError::Paused) {
        steps += 1;
        assert!(steps < 500, "{source}");
        result = s.resume_paused_vm_request(true);
    }
    assert!(steps > 1, "{source}");
    let mut stepped = result.unwrap();
    align_trace(&mut stepped.trace);
    assert_eq!(stepped, direct, "{source}");

    let mut cancelled = Vec::new();
    for breakpoint in [false, true] {
        let mut s = delivery(breakpoint);
        let first = s.eval_request(&format!("{source}; suffix=1")).unwrap_err();
        assert_eq!(
            first.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("first")
            }
        );
        let second = s.resume_eval_request_with_input("12").unwrap_err();
        assert_eq!(
            second.error,
            SessionRequestError::InputRequired {
                request: RuntimeInputRequest::new("second")
            }
        );
        s.request_cancel_handle().cancel();
        let done = s.resume_eval_request_with_input("ignored").unwrap();
        assert_eq!(
            done.termination,
            Some(rum_runtime::EvalTerminationReason::Cancelled)
        );
        assert!(s.pending_input_request().is_none());
        assert_eq!(
            s.eval_request("suffix").unwrap().value,
            Expr::symbol("suffix")
        );
        let (mut first, mut second, mut done) = (first, second, done);
        check(&mut first.trace, &mut second.trace, &mut done.trace);
        cancelled.push((first, second, done));
    }
    assert_eq!(cancelled[0], cancelled[1], "{source}");
}

#[test]
fn selected_thread_operands_resume_inside_the_produced_list() {
    // The outer call receives raw List data, not an already evaluated list.
    // Only evaluation of the threaded elements can reach these two prompts.
    for (head, extra, values) in [
        ("IntegerReverse", "", [21, 8]),
        ("DigitCount", ",10,1", [1, 0]),
        ("PrimeNu", "", [2, 1]),
        ("PrimeOmega", "", [3, 3]),
        ("NextPrime", "", [13, 11]),
        ("Abs", "", [12, 8]),
    ] {
        let items = r#"{If[InputString["first"]==="12",12,0],If[InputString["second"]==="8",8,0]}"#;
        let source = format!("{{0,{head}[Unevaluated[{items}]{extra}],9}}");
        two_reads(
            &source,
            list(vec![int(0), list(values.map(int).to_vec()), int(9)]),
        );
    }
}

#[test]
fn structural_diagnostics_and_key_projection_do_not_force_delayed_values() {
    let mut s = session();
    for (call, symbol, tag) in [
        ("ConstantArray[]", "ConstantArray", "argx"),
        ("MapApply[]", "MapApply", "argtu"),
        ("Thread[]", "Thread", "argx"),
        ("AssociationQ[]", "AssociationQ", "argx"),
        ("JoinAcross[]", "JoinAcross", "argb"),
        (
            "DeleteMissing[Association[a:>InputString[]],0,1]",
            "DeleteMissing",
            "arg2",
        ),
    ] {
        residual(&mut s, call, symbol, tag);
    }
    let done = s
        .eval_request("KeyTake[Association[a:>InputString[],b->2],{a}]")
        .unwrap();
    assert_eq!(
        done.value,
        s.lower_text("Association[a:>InputString[]]").unwrap()
    );
    assert!(done.messages.is_empty());
    assert!(s.pending_input_request().is_none());
}

#[test]
fn reheaded_and_threaded_syntax_revisits_the_guest_fixed_point() {
    // Neither source contains a direct input call on an evaluated operand.
    for source in [
        r#"MapApply[InputString,{{"first"},{"second"}}]"#,
        r#"Thread[Unevaluated[InputString[{"first","second"}]]]"#,
    ] {
        two_reads(source, list(vec![text("12"), text("8")]));
    }
}

#[test]
fn delayed_missing_predicates_return_to_the_association_then_the_caller() {
    let entries = r#"Association[a:>InputString["first"],b:>InputString["second"]]"#;
    let expected = session().lower_text(entries).unwrap();
    two_reads(
        &format!("{{0,DeleteMissing[{entries},1,0],9}}"),
        list(vec![int(0), expected, int(9)]),
    );
}

#[test]
fn factorial_requires_an_installed_live_binding_even_after_an_operand_wait() {
    use rum_runtime::{BuiltinSpec, kernel_api::MemoryGrowthContract};
    let mut s = Session::new_suspension_vm();
    let call = "System`Factorial[3]";
    assert_eq!(
        s.eval_request(call).unwrap().value,
        s.lower_text(call).unwrap()
    );
    rum_stdlib::install_core(&mut s);
    assert_eq!(s.eval_request(call).unwrap().value, int(6));
    let wait = s
        .eval_request(r#"Factorial[(InputString["arg"];3)]"#)
        .unwrap_err();
    assert_eq!(
        wait.error,
        SessionRequestError::InputRequired {
            request: RuntimeInputRequest::new("arg")
        }
    );
    s.register_builtin(BuiltinSpec::ordinary(
        "Factorial",
        "fresh override",
        |_, _, _| Ok(int(41)),
        MemoryGrowthContract::NonAmplifying,
    ));
    let stale = s.resume_eval_request_with_input("answer").unwrap_err();
    assert!(
        matches!(stale.error, SessionRequestError::Other { ref message }
        if message.contains("stale VM binding for Factorial")),
        "{:?}",
        stale.error
    );
    assert!(s.pending_input_request().is_none());
    assert_eq!(s.eval_request(call).unwrap().value, int(41));
}
