use std::collections::HashMap;
use std::sync::OnceLock;

#[cfg(any(test, feature = "suspension-vm"))]
use std::sync::Mutex;

use super::*;

#[path = "builtin_catalog/associations.rs"]
mod association_symbols;
mod debug;
mod functional;
mod inert_heads;
mod message_templates;
mod namespace;
mod rules;
mod scoping;
mod stdlib_attributes;
#[path = "builtin_catalog/strings.rs"]
mod string_symbols;
mod structure;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinAttributeSpec {
    pub name: &'static str,
    pub attributes: AttributeSet,
}

impl BuiltinAttributeSpec {
    pub const fn new(name: &'static str, attributes: AttributeSet) -> Self {
        Self { name, attributes }
    }
}

pub fn core_builtin_specs() -> &'static [BuiltinSpec] {
    static CORE_BUILTINS: OnceLock<Vec<BuiltinSpec>> = OnceLock::new();

    CORE_BUILTINS
        .get_or_init(|| {
            let mut specs = Vec::with_capacity(
                string_symbols::STRING_BUILTINS.len()
                    + structure::STRUCTURE_BUILTINS.len()
                    + association_symbols::ASSOCIATION_BUILTINS.len()
                    + debug::DEBUG_BUILTINS.len()
                    + functional::FUNCTIONAL_BUILTINS.len()
                    + inert_heads::INERT_HEAD_BUILTINS.len()
                    + scoping::SCOPING_BUILTINS.len()
                    + rules::RULE_BUILTINS.len()
                    + namespace::NAMESPACE_VARIABLE_BUILTINS.len()
                    + namespace::NAMESPACE_CONTEXT_BUILTINS.len()
                    + namespace::NAMESPACE_SYMBOL_BUILTINS.len(),
            );
            specs.extend_from_slice(string_symbols::STRING_BUILTINS);
            specs.extend_from_slice(structure::STRUCTURE_BUILTINS);
            specs.extend_from_slice(association_symbols::ASSOCIATION_BUILTINS);
            specs.extend_from_slice(debug::DEBUG_BUILTINS);
            specs.extend_from_slice(functional::FUNCTIONAL_BUILTINS);
            specs.extend_from_slice(inert_heads::INERT_HEAD_BUILTINS);
            specs.extend_from_slice(scoping::SCOPING_BUILTINS);
            specs.extend_from_slice(rules::RULE_BUILTINS);
            specs.extend_from_slice(namespace::NAMESPACE_VARIABLE_BUILTINS);
            specs.extend_from_slice(namespace::NAMESPACE_CONTEXT_BUILTINS);
            specs.extend_from_slice(namespace::NAMESPACE_SYMBOL_BUILTINS);
            specs
        })
        .as_slice()
}

pub(super) fn default_builtin_dispatch_spec(name: &str) -> Option<BuiltinSpec> {
    static CORE_BUILTINS_BY_NAME: OnceLock<HashMap<&'static str, BuiltinSpec>> = OnceLock::new();

    CORE_BUILTINS_BY_NAME
        .get_or_init(|| {
            core_builtin_specs()
                .iter()
                .map(|spec| (spec.name, *spec))
                .collect()
        })
        .get(name)
        .copied()
}

pub(super) fn default_builtin_dispatch_spec_for_symbol(symbol: &Symbol) -> Option<BuiltinSpec> {
    if !symbol.is_system() {
        return None;
    }

    static CORE_BUILTINS_BY_SYMBOL: OnceLock<HashMap<Symbol, BuiltinSpec>> = OnceLock::new();

    CORE_BUILTINS_BY_SYMBOL
        .get_or_init(|| {
            core_builtin_specs()
                .iter()
                .map(|spec| (Symbol::system(spec.name), *spec))
                .collect()
        })
        .get(symbol)
        .copied()
}

pub(super) fn default_system_attribute_set(symbol: &Symbol) -> AttributeSet {
    // rum's private Information display wrapper holds symbols that would
    // otherwise evaluate while an InformationData expression reaches a fixed point.
    if symbol.context() == "Information`" && symbol.name() == "InformationValueForm" {
        return AttributeSet::from_hold(HoldAttribute::HoldAll);
    }

    if !symbol.is_system() {
        return AttributeSet::empty();
    }

    #[cfg(any(test, feature = "suspension-vm"))]
    {
        cached_system_attribute_set(symbol)
    }
    #[cfg(not(any(test, feature = "suspension-vm")))]
    {
        catalog_system_attribute_set(symbol)
    }
}

/// The VM stability and list-compilation paths ask for the default set once per
/// data node per evaluation. The catalog search hashes the symbol and then
/// binary-searches a name chunk, so memoize the result. It is a pure function
/// of the interned `(context, name)` pair: the interner gives that pair one id
/// for the life of the process and the catalogs are static, so entries never
/// go stale. Only System symbols reach the cache; the interner's leaked texts
/// already bound how many keys can exist. The default walker build keeps the
/// direct lookup so its binary stays byte-identical.
#[cfg(any(test, feature = "suspension-vm"))]
fn cached_system_attribute_set(symbol: &Symbol) -> AttributeSet {
    // Generated identities share the text id, not the kernel spec. Never
    // let such a lookup either borrow or populate the canonical slot.
    if symbol.identity().is_some() {
        return catalog_system_attribute_set(symbol);
    }
    static CACHE: OnceLock<Mutex<Vec<Option<AttributeSet>>>> = OnceLock::new();

    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let id = symbol.interned_id() as usize;
    if let Some(attributes) = cache
        .lock()
        .expect("default attribute cache lock should not be poisoned")
        .get(id)
        .copied()
        .flatten()
    {
        return attributes;
    }

    let attributes = catalog_system_attribute_set(symbol);
    let mut cache = cache
        .lock()
        .expect("default attribute cache lock should not be poisoned");
    if cache.len() <= id {
        cache.resize(id + 1, None);
    }
    cache[id] = Some(attributes);
    attributes
}

fn catalog_system_attribute_set(symbol: &Symbol) -> AttributeSet {
    default_builtin_dispatch_spec_for_symbol(symbol)
        .map(|spec| spec.attributes)
        .or_else(|| stdlib_attributes::default_stdlib_attribute_set_for_symbol(symbol))
        .unwrap_or_else(AttributeSet::empty)
}

pub fn stdlib_builtin_attribute_specs() -> &'static [BuiltinAttributeSpec] {
    stdlib_attributes::stdlib_builtin_attribute_specs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_catalog_drives_both_dispatch_and_default_attributes() {
        let module = Symbol::new(SYSTEM_CONTEXT, "Module");
        let spec = default_builtin_dispatch_spec("Module").expect("Module should be cataloged");

        assert_eq!(spec.dispatch, BuiltinDispatch::SpecialForm);
        assert_eq!(
            spec.attributes,
            AttributeSet::from_hold(HoldAttribute::HoldAll).with(Attribute::Protected)
        );
        assert_eq!(default_system_attribute_set(&module), spec.attributes);
    }

    #[test]
    fn moved_stdlib_system_attributes_remain_kernel_known_without_registration() {
        let plus = Symbol::new(SYSTEM_CONTEXT, "Plus");
        let attributes = default_system_attribute_set(&plus);

        assert!(attributes.contains(Attribute::Listable));
        assert!(attributes.contains(Attribute::Orderless));
        assert!(attributes.contains(Attribute::Flat));
        assert!(attributes.contains(Attribute::OneIdentity));
    }

    #[test]
    fn cached_default_attribute_sets_are_per_symbol() {
        // The memo is keyed by the interned id, so a collision would hand one
        // symbol another symbol's default. Compare each cached answer with the
        // direct catalog answer, then twice more through the memo.
        let system = [
            Symbol::new(SYSTEM_CONTEXT, "Module"),
            Symbol::new(SYSTEM_CONTEXT, "Plus"),
            Symbol::new(SYSTEM_CONTEXT, "gMicroNoSuchSystemHead"),
        ];
        let expected: Vec<AttributeSet> = system.iter().map(catalog_system_attribute_set).collect();
        assert_ne!(expected[0], expected[1]);
        assert_ne!(expected[1], expected[2]);
        for (symbol, want) in system.iter().zip(expected) {
            assert_eq!(default_system_attribute_set(symbol), want);
            assert_eq!(default_system_attribute_set(symbol), want);
        }

        // The Information` wrapper and non-System symbols return before the memo.
        let information = Symbol::new("Information`", "InformationValueForm");
        assert_eq!(
            default_system_attribute_set(&information),
            AttributeSet::from_hold(HoldAttribute::HoldAll)
        );
        let user = Symbol::new(GLOBAL_CONTEXT, "gMicroNotCachedHead");
        assert_eq!(default_system_attribute_set(&user), AttributeSet::empty());
    }
}
