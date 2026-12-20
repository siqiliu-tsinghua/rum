use super::*;
use crate::runtime::vm::bytecode::Program;

pub(super) fn cursor(target: &Expr, count: usize) -> Reconstruction {
    let rules = (1..=count)
        .map(|i| {
            Expr::call(
                system_expr("Rule"),
                vec![
                    Expr::small_integer((count + i) as i64),
                    Expr::small_integer(0),
                ],
            )
        })
        .collect();
    Reconstruction::new(
        Symbol::system("ReplaceAll"),
        vec![target.clone(), Expr::call(system_expr("List"), rules)].into(),
        0,
    )
}

// Isolate reconstruction from the bytecode evaluating the already literal
// operands and result. A turn observer would itself force ordinary scans.
fn misses(target: &Expr, count: usize, observed: bool) -> (usize, usize) {
    let mut s = Session::new_suspension_vm();
    let mut p = Program::default();
    p.tracing = observed;
    let mut c = cursor(target, count);
    let mut values = Vec::new();
    let mut scans = 0;
    Session::take_normalized_match_calls();
    loop {
        if matches!(c.work.last(), Some(Work::Rewrite(Task::Scan(..)))) {
            scans += 1;
        }
        match c.advance(&mut s, &mut values, &p).unwrap() {
            Step::Continue => (),
            Step::Evaluate(e) => values.push(e),
            Step::Return(e) => {
                assert_eq!(&e, target);
                return (scans, Session::take_normalized_match_calls());
            }
        }
    }
}

#[test]
fn wide_exact_misses_have_bounded_scan_work_per_candidate() {
    let n = 512;
    let list = Expr::call(
        system_expr("List"),
        (1..=n as i64).map(Expr::small_integer).collect(),
    );
    // The root and List head are candidates too. An observed scan includes
    // one turn per rejected rule and one for the end of the list.
    assert_eq!(misses(&list, n, true), ((n + 2) * (n + 1), n));
    assert_eq!(misses(&list, n, false), (n + 2, 0));
}

fn deep_misses(count: usize) {
    let depth = 128;
    let target = (0..depth).fold(Expr::small_integer(1), |value, _| {
        Expr::call(system_expr("List"), vec![value])
    });
    // Each normalization of a suffix of length i visits i list calls.
    assert_eq!(
        misses(&target, count, true).1,
        count * depth * (depth + 1) / 2
    );
    assert_eq!(misses(&target, count, false).1, 0);
}

#[test]
fn deep_exact_misses_skip_all_subtree_normalizations() {
    deep_misses(128);
}

#[test]
fn one_exact_atom_also_rejects_a_call_without_normalizing_it() {
    deep_misses(1);
}
