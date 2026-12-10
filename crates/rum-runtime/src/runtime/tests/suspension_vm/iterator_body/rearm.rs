use super::*;

#[test]
fn interior_counted_do_rearms_the_hosted_atom_in_place() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut m = machine(&mut s, "Do[v,3]", "v");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(m.program.interior_advances, 2);
    assert!(m.frames.is_empty());
}

#[test]
fn the_allocating_path_keeps_iterator_bindings_and_compound_bodies() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut m = machine(&mut s, "Do[v,{i,3}]", "v");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(m.program.interior_advances, 0);

    let mut m = machine(&mut s, "Do[{v},3]", "{v}");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(m.program.interior_advances, 0);
}

#[test]
fn a_single_trip_and_break_keep_the_ordinary_paths() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut m = machine(&mut s, "Do[v,1]", "v");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(
        m.program.interior_advances, 0,
        "the last trip leaves no interior transition"
    );

    let mut m = machine(&mut s, "Do[Break[],3]", "Break[]");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(m.program.interior_advances, 0);

    let mut m = machine(&mut s, "Do[Continue[],3]", "Continue[]");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(m.program.interior_advances, 0);
    assert!(m.frames.is_empty());
}

#[test]
fn a_rearmed_literal_rechecks_live_stability_at_delivery() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut m = machine(&mut s, "Do[System`v,3]", "System`v");
    let mut installed = false;
    let mut prompts = Vec::new();
    let mut done = None;
    for _ in 0..2000 {
        s.engine.resume_step(true);
        match m.run_until_input(&mut s) {
            Ok(value) => {
                done = Some(value);
                break;
            }
            Err(EvalError::VmPaused) => {
                let interior = m.program.interior_advances == 1
                    && matches!(m.frames.last(), Some(Frame::Scope(scope))
                        if scope.parked_literal_delivery());
                if !installed && interior {
                    s.install_system_own_value(
                        "v",
                        Expr::call(system_expr("InputString"), vec![Expr::string("v?")]),
                    );
                    installed = true;
                }
            }
            Err(EvalError::InputRequired { request }) => {
                prompts.push(request.prompt);
                m.values.push(s.resume_suspended_evaluation("z").unwrap());
            }
            Err(err) => panic!("unexpected {err:?}"),
        }
    }
    assert!(installed, "the machine parked at an interior delivery");
    assert_eq!(done, Some(system_expr("Null")));
    assert_eq!(prompts, ["v?", "v?"], "each later read sees the own value");
}

#[test]
fn a_limit_installed_while_parked_declines_the_rearm() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut m = machine(&mut s, "Do[v,3]", "v");
    let mut installed = false;
    let mut done = None;
    for _ in 0..2000 {
        s.engine.resume_step(true);
        match m.run_until_input(&mut s) {
            Ok(value) => {
                done = Some(value);
                break;
            }
            Err(EvalError::VmPaused) => {
                let interior = m.program.interior_advances == 1
                    && matches!(m.frames.last(), Some(Frame::Scope(scope))
                        if scope.parked_literal_delivery());
                if !installed && interior {
                    s.current_memory_limit = Some(usize::MAX);
                    s.note_accounting_arm();
                    installed = true;
                }
            }
            Err(err) => panic!("unexpected {err:?}"),
        }
    }
    assert!(installed);
    assert_eq!(done, Some(system_expr("Null")));
    assert_eq!(
        m.program.interior_advances, 1,
        "the parked turn declines the re-arm"
    );
}

#[test]
fn every_interior_trip_advances_without_leaving_the_scope() {
    let _entry = NativeStackEntry::enter();
    let mut s = session();
    let mut m = machine(&mut s, "Do[v,20000]", "v");
    assert_eq!(m.run_until_input(&mut s).unwrap(), system_expr("Null"));
    assert_eq!(
        m.program.interior_advances, 19_999,
        "every trip but the last advances in place"
    );
    assert_eq!(
        m.program.body_deliveries, 20_000,
        "every trip still delivers through the checked scope turn"
    );
    assert!(m.frames.is_empty());
}
