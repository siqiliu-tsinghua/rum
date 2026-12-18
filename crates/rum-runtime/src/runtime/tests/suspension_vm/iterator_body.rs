use super::*;

mod guards;
mod lifetime;
mod list_rearm;
mod own_value_body;
mod rearm;

fn session() -> Session {
    let mut s = vm_session();
    test_builtins::register_test_control_builtins(&mut s);
    test_builtins::register_test_arithmetic_builtins(&mut s);
    s.register_vm_fixture(BuiltinSpec::ordinary(
        "Fold",
        "",
        |s, h, _| s.vm_forbidden_native(h, "entered native Fold"),
        MemoryGrowthContract::Incremental,
    ));
    s.install_vm_iterator_preflight(|_, _, _, _| Ok(()));
    s
}

fn machine(s: &mut Session, source: &str, body: &str) -> Machine {
    let expr = s.lower_text(source).unwrap();
    let mut machine = Machine::new(s, expr).unwrap();
    machine.program.observed_body = Some((s.lower_text(body).unwrap(), 0, 0));
    machine
}

fn counts(m: &Machine) -> (usize, usize) {
    let (_, builds, entries) = m.program.observed_body.as_ref().unwrap();
    (*builds, *entries)
}

fn run(s: &mut Session, source: &str, body: &str, expected: &str, visits: (usize, usize)) {
    let _entry = NativeStackEntry::enter();
    let mut m = machine(s, source, body);
    let mark = m.program.watermark();
    let value = m.run_until_input(s).unwrap();
    let expected = s.lower_text(expected).unwrap();
    assert_eq!(
        value, expected,
        "{source} returned {value}, expected {expected}"
    );
    assert_eq!(counts(&m), visits, "{body} (emissions, entries)");
    assert_eq!(m.program.watermark(), mark, "{source}");
}

#[test]
fn downvalue_reader_builds_once_and_enters_three_times() {
    let body = "If[i===2,(f[0]:=9;0),f[0]]";
    run(
        &mut session(),
        &format!("f[0]:=1; Table[{body},{{i,3}}]"),
        body,
        "{1,0,9}",
        (1, 3),
    );
}

#[test]
fn hold_change_is_checked_before_the_list_operand_effect() {
    let body = "If[i===2,SetAttributes[List,HoldAll],{n=n+1}]";
    run(
        &mut session(),
        &format!("Unprotect[List]; n=0; Do[{body},{{i,3}}]; n"),
        body,
        "1",
        (2, 3),
    );
}

#[test]
fn own_value_reader_stays_dynamic() {
    let body = "If[i===2,(v=9;0),v]";
    run(
        &mut session(),
        &format!("v=1; Table[{body},{{i,3}}]"),
        body,
        "{1,0,9}",
        (1, 3),
    );
}

#[test]
fn default_reader_stays_dynamic() {
    let body = "If[i===2,(Default[f]=9;0),Default[f]]";
    run(
        &mut session(),
        &format!("Default[f]=1; Table[{body},{{i,3}}]"),
        body,
        "{1,0,9}",
        (1, 3),
    );
}

#[test]
fn option_reader_stays_dynamic() {
    let body = "If[i===2,(SetOptions[f,a->9];0),OptionValue[f,a]]";
    run(
        &mut session(),
        &format!("Options[f]={{a->1}}; Table[{body},{{i,3}}]"),
        body,
        "{1,0,9}",
        (1, 3),
    );
}

#[test]
fn arithmetic_upvalues_stay_dynamic() {
    let body = "If[i===2,(tag /: Plus[tag,1]:=9;0),tag+1]";
    run(
        &mut session(),
        &format!("tag /: Plus[tag,1]:=1; Table[{body},{{i,3}}]"),
        body,
        "{1,0,9}",
        (1, 3),
    );
}

#[test]
fn only_actual_body_trips_acquire_code() {
    let mut s = session();
    run(&mut s, "Table[f[0],{0}]", "f[0]", "{}", (0, 0));
    run(&mut s, "Table[i,{i,3}]", "i", "{1,2,3}", (0, 0));
    run(&mut s, "Do[Null,{3}]", "Null", "Null", (0, 0));
    let nested = "Table[Plus[i,j],{i,2},{j,2}]";
    run(
        &mut s,
        nested,
        "Table[Plus[i,j],{j,2}]",
        "{{2,3},{3,4}}",
        (1, 2),
    );
    run(&mut s, nested, "Plus[i,j]", "{{2,3},{3,4}}", (2, 4));
    for (name, expected) in [("Sum", "9"), ("Product", "24")] {
        run(
            &mut s,
            &format!("{name}[Plus[i,1],{{i,3}}]"),
            "Plus[i,1]",
            expected,
            (1, 3),
        );
    }
}

#[test]
fn nonlocal_exits_release_the_body_and_restore_iteration_state() {
    let _entry = NativeStackEntry::enter();
    for (name, exit, expected, seen) in [
        ("Do", "Continue[]", Ok("Null"), 0),
        ("Do", "Break[]", Ok("Null"), 0),
        ("Table", "Break[]", Err(EvalError::Break), 0),
        ("Sum", "Continue[]", Err(EvalError::Continue), 0),
        (
            "Product",
            "Return[7]",
            Err(EvalError::Return {
                value: Expr::small_integer(7),
            }),
            0,
        ),
        (
            "Table",
            "Throw[8,9]",
            Err(EvalError::Thrown {
                value: Expr::small_integer(8),
                tag: Expr::small_integer(9),
                explicit_tag: true,
            }),
            0,
        ),
        ("Table", "Abort[]", Err(EvalError::Abort), 0),
        ("Table", "System`Factorial[1]", Ok("1"), 0),
        ("Table", "System`Factorial[3]", Ok("6"), 0),
        ("Table", "Scan[Function[y,y],{i},{1}]", Ok("Null"), 0),
        (
            "Table",
            "Scan[Function[y,seen=10*seen+y],{i,3},{1}]",
            Ok("Null"),
            13,
        ),
        (
            "Table",
            "Scan[Function[y,(seen=10*seen+y; Slot[17])],{i,3},{1}]",
            Err(EvalError::VmError("unbound function slot".into())),
            1,
        ),
    ] {
        let mut s = session();
        s.eval_request("i=73; n=0; seen=0; f[0]:=11").unwrap();
        s.iteration_product_budget.set((7, 99));
        let body = format!("(f[0]; n=n+1; {exit})");
        // Project the sole result of the successful Table. Keep the original
        // one-trip state check, also on the failing three-trip plan below.
        let source = if name == "Table" && expected.is_ok() {
            format!("Part[Table[{body},{{i,1}}],1]")
        } else {
            format!("{name}[{body},{{i,3}}]")
        };
        let mut m = machine(&mut s, &source, &body);
        let mark = m.program.watermark();
        let got = m.run_until_input(&mut s);
        match expected {
            Ok(text) => assert_eq!(got.unwrap(), s.lower_text(text).unwrap()),
            Err(EvalError::VmError(reason)) => assert!(
                matches!(&got, Err(EvalError::VmError(message)) if message.contains(&reason)),
                "{exit}: {got:?}"
            ),
            Err(EvalError::Return { value }) => {
                assert!(matches!(got, Err(EvalError::Return { value: v }) if v == value))
            }
            Err(EvalError::Thrown {
                value,
                tag,
                explicit_tag,
            }) => assert!(matches!(got,
                Err(EvalError::Thrown {value: v, tag: t, explicit_tag: e}) if v == value && t == tag && e == explicit_tag)),
            Err(error) => assert_eq!(discriminant(&got.unwrap_err()), discriminant(&error)),
        }
        assert_eq!(m.program.watermark(), mark, "{exit}");
        assert_eq!(s.iteration_product_budget.get(), (7, 99), "{exit}");
        assert_eq!(s.eval_request("i").unwrap().value, Expr::small_integer(73));
        assert_eq!(
            s.eval_request("seen").unwrap().value,
            Expr::small_integer(seen)
        );
        let trips = if name == "Do" && exit == "Continue[]" {
            3
        } else {
            1
        };
        assert_eq!(
            s.eval_request("n").unwrap().value,
            Expr::small_integer(trips)
        );
    }
}

#[test]
fn each_call_opens_its_option_scope_and_prepares_arguments_for_the_current_head() {
    let mut s = session();
    let body = "f[a->i]";
    run(
        &mut s,
        &format!("Options[f]={{a->0}}; f[OptionsPattern[]]:=OptionValue[a]; Table[{body},{{i,3}}]"),
        body,
        "{1,2,3}",
        (1, 3),
    );
    let body = "If[i===2,(SetAttributes[g,HoldAll];0),g[n=n+1]]";
    run(
        &mut s,
        &format!("n=0; g[x_]:=0; Do[{body},{{i,3}}];n"),
        body,
        "1",
        (1, 3),
    );
}

#[test]
fn return_and_abort_reach_their_enclosing_handlers_after_restoration() {
    let mut s = session();
    s.eval_request("i=73; f[0]:=Table[Return[i],{i,3}]")
        .unwrap();
    s.iteration_product_budget.set((7, 99));
    let value = s
        .eval_request("{f[0],CheckAbort[Product[Abort[],{i,2}],i]}")
        .unwrap()
        .value;
    assert_eq!(value, s.lower_text("{1,73}").unwrap());
    assert_eq!(s.iteration_product_budget.get(), (7, 99));
}
