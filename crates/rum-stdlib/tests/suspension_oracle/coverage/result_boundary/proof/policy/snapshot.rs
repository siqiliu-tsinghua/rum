//! The downstream bridge consumes the configured grants. The image
//! cannot add a grant, and the validated store is the only user-rule
//! installation path. Include all private codec modules and the runtime
//! helpers that cross the compilation boundary or arm stage accounting.
use super::Group;

pub(super) const GROUPS: &[Group] = &[
    ("Grant", "B/lib.rs", "*"),
    (
        "Grant",
        "R/session/binary_snapshot/attachments/capture.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/attachments/install.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/attachments/mod.rs",
        "*",
    ),
    ("Arm", "R/session/binary_snapshot/budget.rs", "*"),
    ("Arm", "R/session/binary_snapshot/budget/deadline.rs", "*"),
    ("Arm", "R/session/binary_snapshot/budget/rebuild.rs", "*"),
    ("Grant", "R/session/binary_snapshot/capture.rs", "*"),
    (
        "Grant",
        "R/session/binary_snapshot/capture/dispatch.rs",
        "*",
    ),
    ("Install", "R/session/binary_snapshot/install.rs", "*"),
    ("Install", "R/session/binary_snapshot/matcher.rs", "*"),
    (
        "Install",
        "R/session/binary_snapshot/matcher/arguments.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/matcher/inspect.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/matcher/sequence.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/matcher/syntax.rs",
        "*",
    ),
    ("Install", "R/session/binary_snapshot/materialize.rs", "*"),
    ("Grant", "R/session/binary_snapshot/mod.rs", "*"),
    ("Install", "R/session/binary_snapshot/namespace.rs", "*"),
    (
        "Install",
        "R/session/binary_snapshot/namespace/validation.rs",
        "*",
    ),
    ("Install", "R/session/binary_snapshot/normalize.rs", "*"),
    (
        "Install",
        "R/session/binary_snapshot/normalize/order.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/normalize/sort.rs",
        "*",
    ),
    ("Install", "R/session/binary_snapshot/rows.rs", "*"),
    ("Install", "R/session/binary_snapshot/symbols.rs", "*"),
    (
        "Install",
        "R/session/binary_snapshot/symbols/intern.rs",
        "*",
    ),
    ("Arm", "R/session/binary_snapshot/teardown.rs", "*"),
    ("Grant", "R/session/binary_snapshot/units/capture.rs", "*"),
    ("Install", "R/session/binary_snapshot/units/install.rs", "*"),
    ("Install", "R/session/binary_snapshot/units/mod.rs", "*"),
    ("Install", "R/session/binary_snapshot/units/wrapper.rs", "*"),
    (
        "Install",
        "R/session/binary_snapshot/units/wrapper/defaults.rs",
        "*",
    ),
    (
        "Install",
        "R/session/binary_snapshot/units/wrapper/grammar.rs",
        "*",
    ),
    ("Install", "R/session/binary_snapshot/validate.rs", "*"),
    (
        "Install",
        "R/session/binary_snapshot/validate/targets.rs",
        "*",
    ),
    ("Install", "R/session/binary_snapshot/validate/term.rs", "*"),
    ("Install", "R/session/binary_snapshot/values.rs", "*"),
    ("Install", "R/session/binary_snapshot/wire.rs", "*"),
    (
        "Install",
        "R/definitions/definition_lhs_preparation/prepared_store.rs",
        "Session::store_frozen_definition",
    ),
    (
        "Install",
        "R/model/definitions/down_value_dispatch/snapshot.rs",
        "*",
    ),
    ("Install", "R/options.rs", "SymbolOptions::from_snapshot"),
    ("Install", "R/scoping/identity.rs", "*"),
    (
        "Install",
        "R/scoping/gensym_gc.rs",
        "Session::install_gc_candidate_gensyms",
    ),
    (
        "Install",
        "R/expr_runtime_helpers.rs",
        "compare_symbol_names_unicode",
    ),
    (
        "Arm",
        "R/native_stack_guard.rs",
        "snapshot_stack_headroom stack_bytes_remaining",
    ),
    (
        "Arm",
        "R/debug_tools/resources/maintained.rs",
        "Session::checkpoint_memory_proxy_bytes",
    ),
];
