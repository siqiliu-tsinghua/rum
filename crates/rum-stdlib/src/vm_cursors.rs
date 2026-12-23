//! Dispatch for stdlib-owned VM traversal and ordering state.
use rum_core::{SharedArgs, Symbol};
use rum_runtime::kernel_api::{Session, vm_reconstruct::library};

pub(crate) mod batch;
mod block_map;
pub(crate) mod options;

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    use crate::option_consumers::OptionConsumer;
    // Byte patterns dispatch on length first. This keeps late names from
    // paying for a chain of string comparisons across codegen units.
    match name.name().as_bytes() {
        b"Array" | b"Outer" | b"ArrayReduce" | b"ArrayFilter" => {
            crate::functional_ops::vm_array(s, name, args)
        }
        b"StringApply" | b"ToExpression" | b"Uncompress" => {
            crate::strings::vm::start(s, name, args)
        }
        b"BlockMap" => block_map::start(s, args),
        b"Association" | b"AssociationMap" | b"Counts" | b"CountsBy" | b"Catenate" | b"Merge"
        | b"KeyGroupBy" | b"KeySelect" | b"KeyUnion" => {
            crate::associations::vm::start(s, name, args)
        }
        b"MaxBy"
        | b"MinBy"
        | b"MaximalBy"
        | b"MinimalBy"
        | b"TakeLargestBy"
        | b"TakeSmallestBy"
        | b"ReverseSortBy"
        | b"GatherBy"
        | b"DeleteDuplicatesBy" => crate::structure_ops::vm_keys(s, name, args),
        b"First" | b"Normal" | b"Take" | b"LazyTable" => crate::lazy::vm::start(s, name, args),
        b"DeleteDuplicates" | b"Tally" => crate::structure_ops::vm_count::start(s, name, args),
        b"Union" => {
            crate::structure_ops::ordering_sets::vm_set::start(s, OptionConsumer::Union, args)
        }
        b"Intersection" => crate::structure_ops::ordering_sets::vm_set::start(
            s,
            OptionConsumer::Intersection,
            args,
        ),
        b"Complement" => {
            crate::structure_ops::ordering_sets::vm_set::start(s, OptionConsumer::Complement, args)
        }
        b"LexicographicOrder" | b"OrderedQ" => {
            crate::predicates::ordering::vm::start(s, name, args)
        }
        b"ContainsAll" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsAll, args)
        }
        b"ContainsAny" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsAny, args)
        }
        b"ContainsExactly" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsExactly, args)
        }
        b"ContainsNone" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsNone, args)
        }
        b"ContainsOnly" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::ContainsOnly, args)
        }
        b"DisjointQ" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::DisjointQ, args)
        }
        b"DuplicateFreeQ" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::DuplicateFreeQ, args)
        }
        b"IntersectingQ" => {
            crate::predicates::collections::vm::start(s, OptionConsumer::IntersectingQ, args)
        }
        b"SubsetQ" => crate::predicates::collections::vm::start(s, OptionConsumer::SubsetQ, args),
        b"ConformSchema" | b"SchemaErrors" => crate::schema::vm::start(s, name, args),
        b"KeySort" | b"KeySortBy" | b"Sort" | b"SortBy" | b"ReverseSort" => {
            crate::structure_ops::ordering_sets::vm::start(s, name, args)
        }
        b"GroupBy" | b"MergeNested" => crate::associations::grouping::vm::start(s, name, args),
        b"StringCases" | b"StringReplace" => crate::strings::patterns::vm::start(s, name, args),
        b"MapAt" | b"SubsetMap" => crate::functional_ops::targeted_map::vm::start(s, name, args),
        _ => crate::vm_local::start(s, name, args),
    }
}

#[cfg(test)]
mod tests;
