//! Lazy constructors prepare their ordinary operands before storing an inert
//! descriptor. Forcing and eager table bounds use the installed cursor driver.
pub const FAMILY: &[&str] = &[
    "First",
    "LazyDrop",
    "LazyFoldList",
    "LazyMap",
    "LazyNestList",
    "LazySelect",
    "LazyTable",
    "LazyTake",
    "Normal",
    "Take",
];

pub(super) const SUPPORT: &[&str] = &[
    "LazyList",
    "LazyPermutations",
    "LazyRange",
    "LazySubsets",
    "LazyTuples",
    "UpTo",
];

/// The one non-leaf Part shape. Issue the same First[LazyDrop[...]]
/// tail as eval_part, on the caller's machine. Every other selector,
/// including zero, negative and Span, stays with the Part handler.
#[inline]
pub(super) fn part_tail(args: &[rum_core::Expr]) -> Option<rum_core::Expr> {
    use crate::runtime::is_system_symbol_name;
    use rum_core::Expr;
    let [source @ Expr::Call { head, .. }, position] = args else {
        return None;
    };
    if !is_system_symbol_name(head, "LazyList") {
        return None;
    }
    lazy_index(source, position)
}

#[inline(never)]
fn lazy_index(source: &rum_core::Expr, position: &rum_core::Expr) -> Option<rum_core::Expr> {
    use crate::runtime::{expr_as_exact_integer, system_expr};
    use rum_core::Expr;
    let index = expr_as_exact_integer(position)?;
    if index <= 0.into() {
        return None;
    }
    let rest = Expr::call(
        system_expr("LazyDrop"),
        vec![source.clone(), Expr::integer(index - 1_u8)],
    );
    Some(Expr::call(system_expr("First"), vec![rest]))
}

pub(super) fn needs_cursor(name: &str) -> bool {
    matches!(name, "LazyTable" | "Normal" | "Take")
}
