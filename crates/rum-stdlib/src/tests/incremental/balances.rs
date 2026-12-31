//! Observe the VM between callbacks, before a final result check can mask
//! missing history. Compare equal shapes with just the retained text changed.
use super::{BuiltinSpec, Growth, Session, installed, unique};
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{EvalError, expr_as_non_negative_usize, system_expr};
use std::cell::Cell;

const LARGE: usize = 16384;
const HIGH: i64 = 4194304;

thread_local! {
    // One final callback per fresh request, including a subsequently refused
    // result. Never used to select a route or to grant admission.
    static READ: Cell<Option<usize>> = const { Cell::new(None) };
}

fn probe(s: &mut Session, _: &Expr, _: &SharedArgs) -> Result<Expr, EvalError> {
    let limit = s.active_memory_limit().unwrap();
    let before = s.retention_snapshot();
    // A saved native FoldList drive keeps its cursor state in the runtime's
    // retained-cursor entry: armed, the entry's lease is the ledger's only
    // holder here, so the probe observes its exact bytes on the R side while
    // MemoryInUse (S) stays free of the history. The canonical VM route has
    // no entry and no lease.
    let (drive, _) = s.retained_cursor_live_entries();
    let retained = if drive == 1 {
        let bytes = s.retained_cursor_charged_bytes();
        assert_eq!(
            before.map(|snapshot| (snapshot.live, snapshot.bytes)),
            Some((1, Some(bytes)))
        );
        assert_eq!(s.retained_cursor_walk_admission_bytes(), 0);
        assert!(s.retained_cursor_discipline().is_ok());
        bytes
    } else {
        assert_eq!(drive, 0);
        assert_eq!(before, None);
        0
    };
    // Invoke the installed reader at this checkpoint, without adding a frame.
    let read = unique(s.registered_builtin_specs())["MemoryInUse"]
        .handler
        .unwrap();
    let value = read(s, &system_expr("MemoryInUse"), &SharedArgs::new(vec![]))?;
    let used = expr_as_non_negative_usize(&value).unwrap();
    let exact = limit.checked_sub(used + retained).unwrap();
    s.enforce_active_memory_limit_for_projected_bytes(exact)?;
    assert!(matches!(
        s.enforce_active_memory_limit_for_projected_bytes(exact + 1),
        Err(EvalError::MemoryConstraintExceeded { limit: rejected }) if rejected == limit
    ));
    assert_eq!(s.retention_snapshot(), before);
    assert_eq!(READ.replace(Some(used)), None);
    Ok(value)
}

fn step<const BYTES: usize, const INNER: i64>(
    s: &mut Session,
    head: &Expr,
    args: &SharedArgs,
) -> Result<Expr, EvalError> {
    match expr_as_non_negative_usize(&args[1]).unwrap() {
        24 if s.active_memory_limit().is_some() => probe(s, head, args),
        24 => s.evaluate(Expr::call(
            system_expr("MemoryConstrained"),
            vec![
                Expr::call(system_expr("BudgetProbe"), vec![]),
                Expr::small_integer(INNER),
                s.lower_text("blocked")?,
            ],
        )),
        i if i % 2 == 1 => Ok(Expr::small_integer(0)),
        _ => Ok(Expr::string("x".repeat(BYTES))),
    }
}

fn run<const BYTES: usize, const INNER: i64>(input: &str, blocked: bool) -> Option<usize> {
    let mut s = installed();
    let fold = unique(s.registered_builtin_specs())["FoldList"];
    s.register_builtin(BuiltinSpec::ordinary(
        "SavedFold",
        "native history comparison",
        fold.handler.unwrap(),
        fold.memory_growth,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "HistoryStep",
        "retained text",
        step::<BYTES, INNER>,
        Growth::Delegated,
    ));
    s.register_builtin(BuiltinSpec::ordinary(
        "BudgetProbe",
        "admission threshold",
        probe,
        Growth::Delegated,
    ));

    READ.set(None);
    let out = s.eval_request(input).unwrap();
    assert!(out.messages.is_empty());
    assert_eq!(s.active_memory_limit(), None);
    let sample = READ.take();
    if blocked {
        assert_eq!(out.value, s.lower_text("blocked").unwrap());
    } else {
        assert_eq!(
            expr_as_non_negative_usize(&out.value).unwrap(),
            sample.unwrap()
        );
    }
    sample
}

#[test]
fn fold_list_vm_history_counts_in_s_even_when_only_the_last_callback_arms() {
    for (name, delta) in [("FoldList", 11 * (LARGE - 1)), ("SavedFold", 0)] {
        // At step 24 the accumulator is zero. The 11 variable-size values
        // survive only in the history. SavedFold runs the registered native
        // handler, whereas FoldList uses the VM cursor.
        let fold = format!("Last[{name}[HistoryStep,0,Range[24]]]");
        let armed = |extra| format!("MemoryConstrained[{fold},MemoryInUse[]+{extra},blocked]");
        for input in [&fold, &armed(HIGH)] {
            let tiny = run::<1, HIGH>(input, false).unwrap();
            let large = run::<LARGE, HIGH>(input, false).unwrap();
            assert_eq!(large - tiny, delta, "{input}");
        }
        let tight = armed(131072);
        assert!(run::<1, HIGH>(&tight, false).is_some());
        // Both full results refuse. The saved native route's history now has
        // a real admission owner, so the tight limit rejects its growing
        // adoptions exactly as it rejects the VM route's in-S history; only
        // the tiny drive still reaches the reader.
        assert!(!run::<LARGE, HIGH>(&tight, true).is_some());
        // A late arm sees the retained history immediately: the tiny drive's
        // entry fits the 200000 budget and reaches the reader, while the
        // large drive's entry does not — for the saved route through its
        // retained-cursor entry, for the VM route through its in-S history.
        assert!(run::<1, 200000>(&fold, false).is_some());
        assert!(run::<LARGE, 200000>(&fold, true).is_none());
    }
}

#[test]
fn table_cursor_charges_four_completed_occurrences_to_s() {
    let table = |bytes, extra| {
        format!(
            r#"MemoryConstrained[Last[Table[If[i==5,BudgetProbe[],StringRepeat["x",{bytes}]],{{i,5}}]],MemoryInUse[]+{extra},blocked]"#
        )
    };
    let tiny = run::<1, HIGH>(&table(1, HIGH), false).unwrap();
    let large = run::<1, HIGH>(&table(LARGE, HIGH), false).unwrap();
    assert_eq!(large - tiny, 4 * (LARGE - 1));
    assert!(run::<1, HIGH>(&table(1, 65536), false).is_some());
    assert_eq!(run::<1, HIGH>(&table(LARGE, 65536), true), None);
}
