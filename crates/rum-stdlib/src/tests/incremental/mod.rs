//! Construction is a separate question from cross-guest retention. See
//! docs/dev/incremental-declarations.md. No entry here grants coverage.

use rum_runtime::kernel_api::MemoryGrowthContract as Growth;
use rum_runtime::{BuiltinSpec, Session};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) mod abandonment;
mod balances;
mod catalog;
mod descriptors;
mod evidence;
mod extract;
mod falsifiers;
mod grants;
mod index;
mod reentry;
mod retention;
mod saved_fold_owner;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
}

fn installed() -> Session {
    let mut session = Session::new();
    crate::install_core(&mut session);
    session
}

type Specs = BTreeMap<&'static str, BuiltinSpec>;

fn unique<'a>(specs: impl Iterator<Item = &'a BuiltinSpec>) -> Specs {
    let mut by_name = BTreeMap::new();
    for &spec in specs {
        assert!(
            by_name.insert(spec.name, spec).is_none(),
            "duplicate definition for {}",
            spec.name
        );
    }
    by_name
}

fn check_delta(raw: &[(&str, Growth, &[&str])], compiled: &[(&str, Growth)]) {
    use Growth::{NonAmplifying, Preflight};
    let mut gated = vec![];
    let mut active = vec![];
    for &(name, growth, attrs) in raw {
        if !attrs.is_empty() {
            assert_eq!(
                attrs,
                [r#"cfg(feature = "hash")"#],
                "unexpected cfg for {name}"
            );
            gated.push((name, growth));
            if !cfg!(feature = "hash") {
                continue;
            }
        }
        active.push((name, growth));
    }
    assert_eq!(
        gated,
        [
            ("Crc32", Preflight),
            ("Hash", NonAmplifying),
            ("Md5", Preflight),
            ("Sha1", Preflight),
            ("Sha256", Preflight),
            ("Sha512", Preflight),
        ],
        "hash feature delta"
    );
    assert!(
        raw.windows(2).all(|pair| pair[0].0 < pair[1].0),
        "raw macro order or duplicate"
    );
    assert_eq!(active.len(), compiled.len(), "compiled inventory size");
    for (entry, compiled) in active.iter().zip(compiled) {
        assert_eq!(
            entry, compiled,
            "raw macro disagrees with compiled inventory at {}",
            entry.0
        );
    }
}

fn histogram(specs: &Specs) -> [usize; 4] {
    use Growth::{Delegated, Incremental, NonAmplifying, Preflight};
    [NonAmplifying, Preflight, Incremental, Delegated].map(|kind| {
        specs
            .values()
            .filter(|spec| spec.memory_growth == kind)
            .count()
    })
}

fn check_installation(compiled: &Specs, actual: &Specs) {
    assert_eq!(actual.len(), compiled.len(), "installed catalog size");
    for (name, spec) in compiled {
        assert_eq!(actual.get(name), Some(spec), "installed route for {name}");
    }
}

pub(crate) fn check_catalogs(raw: &[(&str, Growth, &[&str])], active: &[(&str, Growth)]) {
    check_delta(raw, active);
    let mut core = unique(rum_runtime::core_builtin_specs().iter());
    let stdlib = unique(crate::tests::stdlib_catalog_specs());
    let hash = usize::from(cfg!(feature = "hash"));
    assert_eq!(histogram(&core), [90, 3, 69, 23]);
    assert_eq!(histogram(&stdlib), [217 + hash, 125 + 5 * hash, 97, 31]);
    catalog::check_source(&core, &stdlib, raw);

    // The source check permits only the 18 paired NonAmplifying vocabulary
    // entries. Check the complete winning spec, including the installed handler.
    core.extend(stdlib);
    let actual = unique(installed().registered_builtin_specs());
    check_installation(&core, &actual);
    assert_eq!(histogram(&actual), [289 + hash, 128 + 5 * hash, 166, 54]);
    let inventory: Vec<_> = actual
        .iter()
        .map(|(&name, spec)| (name, spec.memory_growth))
        .collect();
    assert_eq!(inventory, active);
}
