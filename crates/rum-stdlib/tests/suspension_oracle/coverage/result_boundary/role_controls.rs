use super::roles::check;
use crate::oracle::{fixtures::primary, manifest};

#[test]
fn bind_roles_in_both_directions() {
    let mut registry = primary::descriptors();
    let mut catalog = manifest::catalog_rows();
    let mut entries = manifest::entries();
    let validate = |registry: &[primary::Descriptor], catalog: &[Vec<&str>], rows: &[Vec<&str>]| {
        check(catalog, &rows.iter().collect::<Vec<_>>(), registry)
    };
    let legal = validate(&registry, &catalog, &entries).unwrap();
    let fold = catalog.iter().position(|r| r[0] == "System`Fold").unwrap();
    let row = catalog.remove(fold);
    assert_eq!(
        validate(&registry, &catalog, &entries).unwrap_err(),
        "missing System`Fold"
    );
    catalog.insert(fold, row);
    let input = catalog.iter().position(|r| r[0] == "System`Input").unwrap();
    let old = std::mem::replace(&mut catalog[input][7], "builtin_input_string");
    assert_eq!(
        validate(&registry, &catalog, &entries).unwrap_err(),
        "shared binding System`Input"
    );
    catalog[input][7] = old;
    let shared = entries
        .iter()
        .position(|r| r[0] == "Input.parsedAnswer")
        .unwrap();
    let old = std::mem::replace(&mut entries[shared][5], "Tail");
    assert_eq!(
        validate(&registry, &catalog, &entries).unwrap_err(),
        "shared Input.parsedAnswer"
    );
    entries[shared][5] = old;
    let predicate = entries
        .iter()
        .position(|r| r[0] == "NestWhileList.predicate")
        .unwrap();
    for (field, mutant) in [
        (4, "nest_while"),
        (5, "Tail"),
        (6, "NestWhile.callback"),
        (7, "Twice"),
        (8, "unrelated"),
        (10, "hash"),
    ] {
        let old = std::mem::replace(&mut entries[predicate][field], mutant);
        assert_eq!(
            validate(&registry, &catalog, &entries).unwrap_err(),
            "owner/phase NestWhileList.predicate"
        );
        entries[predicate][field] = old;
    }
    let mut extra = entries[predicate].clone();
    extra[0] = "NestWhileList.extra";
    entries.push(extra);
    assert_eq!(
        validate(&registry, &catalog, &entries).unwrap_err(),
        "orphan role NestWhileList.extra"
    );
    entries.pop();
    let i = registry
        .iter()
        .position(|d| d.id == "FoldPair.callback/projector-after-resume")
        .unwrap();
    let mut d = registry.remove(i);
    assert!(
        validate(&registry, &catalog, &entries)
            .unwrap_err()
            .starts_with("missing descriptors")
    );
    let id = d.id;
    d.id = "FoldPair.callback/extra";
    registry.insert(i, d);
    assert_eq!(
        validate(&registry, &catalog, &entries).unwrap_err(),
        "orphan descriptor FoldPair.callback/extra"
    );
    let mut d = registry.remove(i);
    d.id = id;
    let saved = d.factory;
    d.factory = registry
        .iter()
        .find(|d| d.id == "FoldPair.callback")
        .unwrap()
        .factory;
    registry.insert(i, d);
    assert!(
        validate(&registry, &catalog, &entries)
            .unwrap_err()
            .starts_with("fixture/phase binding")
    );
    registry[i].factory = saved;
    let prior = registry[i].variants;
    registry[i].variants = &prior[..4];
    assert_eq!(
        validate(&registry, &catalog, &entries).unwrap_err(),
        "descriptor FoldPair.callback/projector-after-resume"
    );
    registry[i].variants = prior;
    assert_eq!(validate(&registry, &catalog, &entries).unwrap(), legal);
    println!(
        "E2 orphan, missing, policy, feature, lifecycle, swapped factory and variant controls PASS"
    );
}
