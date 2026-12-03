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

pub(super) fn admits(name: &str) -> bool {
    FAMILY.contains(&name) || SUPPORT.contains(&name)
}

pub(super) fn needs_cursor(name: &str) -> bool {
    matches!(name, "First" | "LazyTable" | "Normal" | "Take")
}
