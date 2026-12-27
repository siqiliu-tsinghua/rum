use super::{
    BTreeSet, Definition, Root, all, frontier, n_roots, regions, report, resolve, source, validate,
};

#[test]
fn n_frontier_keeps_unresolved_roots() {
    let source = source::production();
    assert!(source.errors.is_empty(), "{:?}", source.errors);
    let roots = n_roots(&source);
    assert_eq!(roots.iter().filter(|r| r.target.is_err()).count(), 9);
    assert_eq!(
        roots
            .iter()
            .map(|r| r.name.split('@').next().unwrap())
            .collect::<BTreeSet<_>>()
            .len(),
        78
    );
    let mut census = frontier(&source, roots.clone());
    // Independently traverse the existing walker for each resolved attachment;
    // the new census's visited set is not its own expected population.
    let mut expected = BTreeSet::new();
    for root in &roots {
        if let Ok(id) = &root.target {
            for id in regions::frontier(&source, &[id.clone()]).bodies {
                let f = resolve::function(&source, &id).unwrap();
                expected.insert(Definition {
                    id,
                    site: f.site.clone(),
                });
            }
        }
    }
    validate(&census, &expected, &roots).unwrap();
    let dir = report::write(&census, &expected, &roots);
    report::independent_audit(&dir);

    let unresolved = roots.iter().find(|r| r.target.is_err()).unwrap();
    let row = census
        .rows
        .iter()
        .position(|r| r.root == unresolved.name)
        .unwrap();
    let removed = census.rows.remove(row);
    assert!(
        validate(&census, &expected, &roots)
            .unwrap_err()
            .contains("root vanished")
    );
    census.rows.insert(row, removed);
    let removed = census.roots.remove(&unresolved.name).unwrap();
    assert_eq!(
        validate(&census, &expected, &roots).unwrap_err(),
        "census omitted or invented a root attachment"
    );
    census.roots.insert(removed.name.clone(), removed);
    validate(&census, &expected, &roots).unwrap();
}

#[test]
fn conditional_ambiguous_and_missing_roots_are_located() {
    let source = source::fixture(&[(
        "probe",
        "probe.rs",
        "#[cfg(feature=\"one\")] fn root() { missing(); } #[cfg(not(feature=\"one\"))] fn root() { other(); } fn unique() {}",
    )]);
    let all = all(&source);
    assert_eq!(all.visited.len(), 3);
    assert_eq!(
        all.rows
            .iter()
            .filter(|r| r.diagnostic.reason.starts_with("ambiguous or conditional"))
            .count(),
        2
    );
    let f = &source.functions["fixture::probe::root"][0];
    let roots = vec![
        Root {
            name: "N:Conditional".into(),
            site: f.site.clone(),
            target: Ok(f.id.clone()),
            spelling: f.id.clone(),
        },
        Root {
            name: "N:Missing".into(),
            site: f.site.clone(),
            target: Ok("fixture::probe::missing".into()),
            spelling: "missing".into(),
        },
    ];
    let census = frontier(&source, roots.clone());
    validate(&census, &BTreeSet::new(), &roots).unwrap();
    assert_eq!(census.rows.len(), 2);
    assert!(
        census
            .rows
            .iter()
            .all(|r| r.diagnostic.site.file == "probe.rs")
    );
}
