//! One deliberately fallible fixture. Change only the real projection, keep
//! the reserve, shared pushes, handoff and final guest result identical.
use super::{calibration::fixture, check::coverage, *};
use crate::runtime::{EvalError, expr_as_string, system_expr};
use rum_core::SharedArgs;

const SLOT: usize = size_of::<Expr>();
const SLOTS: usize = 8 * SLOT;
// Each shared call contributes its head, three child slots (two spare),
// symbol text and a one-byte string with a large capacity. The outer slot
// is already in SLOTS.
const CHILD: usize = 4 * SLOT + "System`f".len() + 4096;

fn build(s: &mut Session, _: &Expr, args: &SharedArgs) -> Result<Expr, EvalError> {
    let fault = expr_as_string(&args[0]).unwrap();
    let _owner = owner(s, Place::Fixture);
    let mut values = vec![];
    {
        let _op = begin(s, Phase::Reserve);
        match fault {
            "skipped" | "late" => (),
            "child" | "stale" => {
                if fault == "stale" {
                    s.enforce_active_memory_limit_for_projected_bytes(SLOTS)?;
                }
                let child = s.lower_text(r#"GrowthFixture["only-project"]"#)?;
                s.evaluate(child)?;
            }
            "only-project" => {
                s.enforce_active_memory_limit_for_projected_bytes(SLOTS)?;
                return Ok(Expr::small_integer(0));
            }
            "other" => {
                let _other = owner(s, Place::Fixture);
                let _op = begin(s, Phase::Reserve);
                s.enforce_active_memory_limit_for_projected_bytes(SLOTS)?;
            }
            "rejected" => {
                let limit = s.active_memory_limit().unwrap();
                assert!(matches!(
                    s.enforce_active_memory_limit_for_projected_bytes(limit),
                    Err(EvalError::MemoryConstraintExceeded { .. })
                ));
            }
            "zero" => s.enforce_active_memory_limit_for_projected_bytes(0)?,
            "short" => s.enforce_active_memory_limit_for_projected_bytes(SLOTS - 1)?,
            "capacity" => s.enforce_active_memory_limit_for_projected_bytes(SLOTS - SLOT)?,
            _ => s.enforce_active_memory_limit_for_projected_bytes(SLOTS)?,
        }
        attempt(s, &values, 8, || None);
        values.reserve_exact(8);
        changed(s, &values);
        if fault == "late" {
            s.enforce_active_memory_limit_for_projected_bytes(SLOTS)?;
        }
    }
    let mut text = String::with_capacity(4096);
    text.push('x');
    let mut children = Vec::with_capacity(3);
    children.push(Expr::string(text));
    let shared = Expr::call(system_expr("f"), children);
    for count in 1..=2 {
        let _op = begin(s, Phase::Push);
        let copies = if fault == "occurrence" { 1 } else { count };
        s.enforce_active_memory_limit_for_projected_bytes(SLOTS + copies * CHILD)?;
        attempt(s, &values, 1, || None);
        values.push(shared.clone());
        changed(s, &values);
    }
    transfer(s, &values);
    Ok(Expr::call(system_expr("List"), values))
}

fn verify(fault: &str) {
    let mut s = fixture(build);
    let body = format!(r#"GrowthFixture["{fault}"]"#);
    let input = if fault == "unarmed" {
        body
    } else {
        format!("MemoryConstrained[{body},4194304,blocked]")
    };
    let (out, log) = observe(&mut s, &input);
    let out = out.unwrap();
    assert!(out.messages.is_empty());
    let Expr::Call { args, .. } = out.value else {
        panic!("missing fixture output")
    };
    assert_eq!(args.len(), 2);
    assert_eq!(args[0], args[1]);
    assert_eq!(weight(&args[1]), SLOT + CHILD);
    let states: Vec<_> = log
        .events
        .iter()
        .filter_map(|e| match e.action {
            Action::Changed(state) => Some(state.bytes()),
            _ => None,
        })
        .collect();
    assert_eq!(states, [SLOTS, SLOTS + CHILD, SLOTS + 2 * CHILD]);
    if let Err(gap) = coverage(&log.events, Place::Fixture) {
        panic!("growth tripwire {fault} {gap:?}");
    }
}

#[test]
fn exact_reserve_and_repeated_shared_children_pass() {
    verify("exact");
    println!(
        "covered reserve={SLOTS} repeated-child={CHILD} total={}",
        SLOTS + 2 * CHILD
    );
}

#[test]
#[should_panic(expected = "growth tripwire skipped Skipped")]
fn skipped_reserve_check() {
    verify("skipped");
}

#[test]
#[should_panic(expected = "growth tripwire late Late")]
fn check_after_reserve() {
    verify("late");
}

#[test]
#[should_panic(expected = "growth tripwire child Foreign")]
fn recursive_child_projection() {
    verify("child");
}

#[test]
#[should_panic(expected = "growth tripwire stale Stale")]
fn admission_before_child_call() {
    verify("stale");
}

#[test]
#[should_panic(expected = "growth tripwire other Foreign")]
fn different_owner_in_same_invocation() {
    verify("other");
}

#[test]
#[should_panic(expected = "growth tripwire rejected NoSuccess")]
fn rejected_projection() {
    verify("rejected");
}

#[test]
#[should_panic(expected = "growth tripwire unarmed NoSuccess")]
fn unarmed_ok() {
    verify("unarmed");
}

#[test]
#[should_panic(expected = "growth tripwire zero Short")]
fn zero_projection() {
    verify("zero");
}

#[test]
#[should_panic(expected = "growth tripwire short Short")]
fn one_byte_short() {
    verify("short");
}

#[test]
#[should_panic(expected = "growth tripwire capacity Short")]
fn missing_slot() {
    verify("capacity");
}

#[test]
#[should_panic(expected = "growth tripwire occurrence Short")]
fn deduplicated_shared_occurrence() {
    verify("occurrence");
}
