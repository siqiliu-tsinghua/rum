//! Standard library for `rum` sessions.
//!
//! This crate owns builtin family implementations and catalog specs, and
//! installs the core builtin set into runtime sessions through [`install_core`].

use rum_core::Expr;
use rum_runtime::kernel_api::TrustedSystemDownValueLhs;
use rum_runtime::{Session, core_builtin_specs};

mod adaptive_set;
mod arithmetic;
mod associations;
mod bytes;
mod calculus;
mod catalog;
mod character_classes;
mod combinatorics;
mod control_flow;
mod csv;
mod datetime;
mod functional_ops;
mod ini;
mod integer_digits;
mod json;
mod lazy;
mod logic;
mod number_theory;
mod option_consumers;
mod option_domain;
mod polynomials;
mod predicates;
mod random;
mod rewrite_builtins;
mod schema;
mod strings;
mod structure_ops;
mod toml;
mod xml;
mod yaml;

#[doc(hidden)]
pub mod docgen;

#[inline(always)]
fn install_specs(session: &mut Session) {
    session.install_option_reentry_domain(option_domain::DECLARATION);
    for spec in core_builtin_specs() {
        session.register_builtin(*spec);
    }
    for spec in catalog::ARITHMETIC_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::LOGIC_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::PREDICATE_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::ASSOCIATION_CORE_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::ASSOCIATION_TRANSFORM_BUILTINS {
        session.register_builtin(*spec);
    }
    #[cfg(feature = "hash")]
    for spec in catalog::DIGEST_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::BYTE_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::CHARACTER_CLASS_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::COMBINATORICS_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::CONTROL_BUILTINS {
        if spec.name == "CompoundExpression" {
            session.register_accounting_builtin(
                *spec,
                control_flow::eval_accounted_compound_expression,
            );
        } else {
            session.register_builtin(*spec);
        }
    }
    for spec in catalog::CSV_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::DATETIME_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::FUNCTIONAL_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::INI_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::INTEGER_DIGITS_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::JSON_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::LAZY_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::NUMBER_THEORY_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::CALCULUS_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::POLYNOMIAL_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::RANDOM_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::REWRITE_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::SCHEMA_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::STRING_CORE_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::STRING_TEXT_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::STRING_MATCH_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::STRUCTURE_CORE_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::STRUCTURE_ORDERING_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::TOML_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::XML_BUILTINS {
        session.register_builtin(*spec);
    }
    for spec in catalog::YAML_BUILTINS {
        session.register_builtin(*spec);
    }
    character_classes::install(session);
}

pub fn install_core(session: &mut Session) {
    session.bind_core_vm_builtins(install_specs);
    #[cfg(any(test, feature = "suspension-vm"))]
    session.install_vm_feedback_driver(functional_ops::feedback::advance);
    #[cfg(not(any(test, feature = "suspension-vm")))]
    rum_runtime::with_vm_kernel! { session.install_vm_feedback_driver(functional_ops::feedback::advance); }

    session.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_plus(),
        Expr::small_integer(0),
    );
    session.install_system_down_value(
        TrustedSystemDownValueLhs::default_for_times(),
        Expr::small_integer(1),
    );
    #[cfg(any(test, feature = "suspension-vm"))]
    session.install_vm_association_driver(associations::vm_association_stage);
    #[cfg(any(test, feature = "suspension-vm"))]
    session.install_vm_array_plan(predicates::vm_array_plan);
    #[cfg(any(test, feature = "suspension-vm"))]
    session.install_vm_cursor_driver(vm_cursors::start);
    #[cfg(not(any(test, feature = "suspension-vm")))]
    rum_runtime::with_vm_kernel! {
        session.install_vm_cursor_driver(vm_cursors::start);
        session.install_vm_association_driver(associations::vm_association_stage);
        session.install_vm_iterator_preflight(control_flow::enforce_static_multi_iterator_product);
    }
    #[cfg(any(test, feature = "suspension-vm"))]
    session.install_vm_iterator_preflight(control_flow::enforce_static_multi_iterator_product);
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(any(test, feature = "suspension-vm"))]
mod vm_cursors;

#[cfg(any(test, feature = "suspension-vm"))]
mod vm_local;
#[cfg(not(any(test, feature = "suspension-vm")))]
rum_runtime::with_vm_kernel! { mod vm_local; }
#[cfg(not(any(test, feature = "suspension-vm")))]
rum_runtime::with_vm_kernel! { use vm_local as vm_cursors; }
