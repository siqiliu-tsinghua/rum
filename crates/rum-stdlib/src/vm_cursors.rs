//! Dispatch for stdlib-owned VM traversal and ordering state.
use rum_core::{SharedArgs, Symbol};
use rum_runtime::kernel_api::{EvalError, Session, vm_reconstruct::library};

pub(crate) mod options;

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    use crate::option_consumers::OptionConsumer;
    match name.name() {
        "First" | "Normal" | "Take" | "LazyTable" => crate::lazy::vm::start(s, name, args),
        "DeleteDuplicates" | "Tally" => crate::structure_ops::vm_count::start(s, name, args),
        "Union" => {
            crate::structure_ops::ordering_sets::vm_set::start(s, OptionConsumer::Union, args)
        }
        "Intersection" => crate::structure_ops::ordering_sets::vm_set::start(
            s,
            OptionConsumer::Intersection,
            args,
        ),
        "Complement" => {
            crate::structure_ops::ordering_sets::vm_set::start(s, OptionConsumer::Complement, args)
        }
        "LexicographicOrder" | "OrderedQ" => crate::predicates::ordering::vm::start(s, name, args),
        "ContainsAll" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsAll, args)
        }
        "ContainsAny" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsAny, args)
        }
        "ContainsExactly" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsExactly, args)
        }
        "ContainsNone" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsNone, args)
        }
        "ContainsOnly" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsOnly, args)
        }
        "DisjointQ" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::DisjointQ, args)
        }
        "DuplicateFreeQ" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::DuplicateFreeQ, args)
        }
        "IntersectingQ" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::IntersectingQ, args)
        }
        "SubsetQ" => crate::predicates::collections::vm::start(s, OptionConsumer::SubsetQ, args),
        "ConformSchema" | "SchemaErrors" => crate::schema::vm::start(s, name, args),
        "KeySort" | "KeySortBy" | "Sort" | "SortBy" | "ReverseSort" => {
            crate::structure_ops::ordering_sets::vm::start(s, name, args)
        }
        "GroupBy" | "MergeNested" => crate::associations::grouping::vm::start(s, name, args),
        "StringCases" | "StringReplace" => crate::strings::patterns::vm::start(s, name, args),
        "Lookup" => crate::associations::basic::lookup::vm::start(s, args),
        "MapAt" | "SubsetMap" => crate::functional_ops::targeted_map::vm::start(s, name, args),
        _ => Err(EvalError::VmError(format!(
            "unsupported stdlib cursor for {name}"
        ))),
    }
}
