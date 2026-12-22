//! A finite grammar for the helper leaves. For each resolved item, admit
//! exactly one complete syn tree (all branches) in one lexical scope, with
//! the reviewed set of monomorphizations. Never take roots from this list.
use super::source::{Project, digest, short};
use std::collections::BTreeMap;

pub(super) fn actual(project: &mut Project, bodies: &[&str]) -> BTreeMap<String, String> {
    let mut instances = BTreeMap::new();
    for row in bodies {
        let fields: Vec<_> = row.split('\t').collect();
        let ["body", class, path, line, target] = fields.as_slice() else {
            panic!("bad compiler source {row}");
        };
        let file = short(path);
        let unit = project.get(&file);
        let body = unit.at(line.parse().unwrap());
        let key = format!("{class}\t{file}\t{}", body.name);
        let bindings: &mut Vec<_> = instances.entry(key).or_default();
        bindings.push(format!("{target}\n{}\n{}", unit.scope, body.fingerprint()));
    }
    instances
        .into_iter()
        .map(|(k, mut v)| {
            v.sort();
            (k, digest(v.join("\n")))
        })
        .collect()
}

pub(super) fn compare(actual: &BTreeMap<String, String>, reviewed: &str) -> Result<(), String> {
    let mut expected = BTreeMap::new();
    for row in reviewed.lines() {
        if row.starts_with('#') {
            continue;
        }
        let (key, fingerprint) = row.rsplit_once('\t').unwrap();
        if expected.insert(key, fingerprint).is_some() {
            return Err(format!("duplicate proof {key}"));
        }
    }
    for (key, fingerprint) in actual {
        match expected.remove(key.as_str()) {
            Some(want) if want == fingerprint => (),
            Some(_) => return Err(format!("syntax, scope or target changed {key}")),
            None => return Err(format!("unreviewed body {key}")),
        }
    }
    if !expected.is_empty() {
        return Err(format!("unreached proofs {:?}", expected.keys()));
    }
    Ok(())
}

// Keep all source locations fixed. The compiler's discriminating evidence
// in these pairs is its original population, independent of the proof list.
pub(super) fn controls(project: &mut Project, bodies: &[&str], proofs: &str) {
    use super::source::{Unit, read};
    let folds = "S/functional_ops/feedback/folds.rs";
    for (file, old, new, class, owner) in [
        (
            folds,
            r#"return Err(unsupported("invalid Accumulate source"));"#,
            "return Err(EvalError::VmPaused);",
            "sync",
            "advance",
        ),
        (
            folds,
            "let mut secondary = None;",
            r#"let mut secondary = None; let _ = s.evaluate(system_expr("Null"))?;"#,
            "sync",
            "start",
        ),
        (
            folds,
            "use super::*;",
            "use super::*; use super::iteration as bypass;",
            "sync",
            "advance",
        ),
        (
            "S/functional_ops/feedback/prepared.rs",
            "matches!(self.fold.phase, Phase::Step)",
            "matches!(self.fold.phase, Phase::Project)",
            "sync",
            "Prepared::next",
        ),
        (
            "R/suspension/typed/adapter.rs",
            "decode::<F::Input>",
            "decode::<F::Output>",
            "bridge",
            "TypedAdapter<F>::resume",
        ),
    ] {
        let original = read(file);
        assert_eq!(original.matches(old).count(), 1, "{old}");
        project.replace(file, Unit::parse(&original.replace(old, new)));
        let red = compare(&actual(project, bodies), proofs).unwrap_err();
        assert_eq!(
            red,
            format!("syntax, scope or target changed {class}\t{file}\t{owner}")
        );
        println!("E2 helper rejected {red}");
        project.replace(file, Unit::parse(&original));
        compare(&actual(project, bodies), proofs).unwrap();
    }
}

// The compiler emits this extra row only from a modified control build.
// Prove the new leaf itself, independent of the unchanged production list.
pub(super) fn declared_helper(evidence: &str) {
    use super::source::Unit;
    use quote::quote;

    let (source, row) = evidence.split_once('\t').unwrap();
    let mut project = Project::default();
    let file = "S/functional_ops/feedback/reviewed.rs";
    let label = "rum_stdlib::functional_ops::feedback::reviewed::initial_width";
    let item = Unit::parse(source);
    let legal = quote! { pub(super) fn initial_width() -> usize { 1 } };
    item.exact("initial_width", legal.clone(), "sync leaf")
        .unwrap();
    project.replace(file, item);
    let proofs = actual(&mut project, &[row]);
    let body = digest(format!("\n{legal}"));
    let pin = digest(format!("{label}\n\n{body}"));
    let reviewed = format!("sync\t{file}\tinitial_width\t{pin}");
    compare(&proofs, &reviewed).unwrap();
    for (list, reason) in [
        ("".to_owned(), "unreviewed body"),
        (
            reviewed.replace(&pin, "changed"),
            "syntax, scope or target changed",
        ),
        (format!("{reviewed}\nother\tknown"), "unreached proofs"),
        (format!("{reviewed}\n{reviewed}"), "duplicate proof"),
    ] {
        let red = compare(&proofs, &list).unwrap_err();
        assert!(red.starts_with(reason), "{red}");
        println!("E2 helper census rejected {red}");
    }
    compare(&proofs, &reviewed).unwrap();
    println!("E2 declared synchronous helper {label} PASS");
}
