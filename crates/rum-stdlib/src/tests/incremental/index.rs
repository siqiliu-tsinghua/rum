//! One administrative home per Incremental. Partition by the routing plan,
//! never by a retention classification, so overlaps remain visible.
use super::catalog::{Site, Sites};
use super::descriptors::Routes;
use super::evidence::Sources;
use super::{Growth, catalog, descriptors, installed, root, unique};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

#[derive(Clone)]
pub(super) struct Row {
    pub name: &'static str,
    pub finding: &'static str,
    pub state: &'static str,
    pub dispatch: &'static str,
    pub handler: &'static str,
    pub declaration: &'static str,
    pub route: String,
    pub witness: &'static str,
    pub function: &'static str,
    pub anchor: &'static str,
    pub pin: &'static str,
    pub observation: &'static str,
}

fn parse(line: &'static str) -> Row {
    let fields: [&str; 19] = line.split('\t').collect::<Vec<_>>().try_into().unwrap();
    let [
        name,
        finding,
        state,
        dispatch,
        handler,
        declaration,
        owner,
        group,
        plan,
        opcode,
        primitive,
        scoped,
        ignores,
        drivers,
        witness,
        function,
        anchor,
        pin,
        observation,
    ] = fields;
    Row {
        name,
        finding,
        state,
        dispatch,
        handler,
        declaration,
        route: [
            owner, group, plan, opcode, primitive, scoped, ignores, drivers,
        ]
        .join("\t"),
        witness,
        function,
        anchor,
        pin,
        observation,
    }
}

pub(super) fn rows() -> Vec<Row> {
    macro_rules! partitions {
        ($($key:literal),*) => {
            [$( (concat!($key, ".tsv"), include_str!(concat!("inventory/", $key, ".tsv"))) ),*]
        };
    }
    let tables = partitions!(
        "build",
        "feedback",
        "issue",
        "leaf",
        "prepared",
        "reconstruct",
        "scope",
        "specialized",
        "unowned"
    );
    let dir = root().join("crates/rum-stdlib/src/tests/incremental/inventory");
    let files = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(files, tables.map(|(name, _)| name.to_owned()).into());
    let mut rows = vec![];
    for (file, data) in tables {
        let start = rows.len();
        let mut lines = data.lines();
        assert_eq!(
            lines.next(),
            Some(concat!(
                "# name\tfinding\tstate\tdispatch\thandler\tdeclaration\towner\tgroup\tplan\t",
                "opcode\tprimitive\tscoped\tignores_protection\tdrivers\twitness\tfunction\t",
                "anchor\tpin\tobservation"
            )),
            "inventory header in {file}"
        );
        rows.extend(lines.map(parse));
        assert!(
            rows.len() > start && rows[start..].windows(2).all(|w| w[0].name < w[1].name),
            "empty, unsorted or duplicate construction rows in {file}"
        );
    }
    rows
}

pub(super) fn sites() -> Sites {
    let (core, stdlib) = catalog::sources();
    catalog::merge(core, stdlib)
}

pub(super) fn incremental_names(sites: &Sites) -> impl Iterator<Item = &str> {
    sites
        .iter()
        .filter_map(|(name, site)| (site.growth == Growth::Incremental).then_some(name.as_str()))
}

fn descriptor<'a>(name: &str, site: &Site, routes: &'a Routes) -> &'a str {
    match (name, site.handler.as_str(), routes.get(name)) {
        ("$ContextPath" | "$MessageList" | "$Packages" | "$Path", "-", None) => {
            "Symbol\t-\t-\t-\t-\t-\t-\t-"
        }
        ("Public" | "PackageScope", _, None) if site.handler != "-" => {
            "PackageMarker\t-\t-\t-\t-\t-\t-\t-"
        }
        (_, _, Some(d)) if site.handler != "-" => d,
        _ => panic!("unresolved VM owner for {name}"),
    }
}

pub(super) fn verify(rows: &[Row], sites: &Sites, routes: &Routes) {
    let mut names = BTreeSet::new();
    let mut counts = BTreeMap::new();
    for row in rows {
        let name = row.name;
        assert!(names.insert(name), "duplicate construction row for {name}");
        let site = sites
            .get(name)
            .unwrap_or_else(|| panic!("removed Incremental {name}"));
        assert_eq!(
            site.growth,
            Growth::Incremental,
            "changed strategy for {name}"
        );
        assert!(!site.hash, "feature-gated Incremental {name}");
        assert_eq!(
            row.declaration, site.location,
            "declaration site for {name}"
        );
        assert_eq!(row.handler, site.handler, "catalog handler for {name}");
        assert_eq!(row.dispatch, site.dispatch, "dispatch for {name}");
        assert_eq!(
            row.route,
            descriptor(name, site, routes),
            "VM descriptor for {name}"
        );
        assert_eq!(
            row.state, "Pending",
            "no construction certificate for {name}"
        );
        *counts.entry(row.finding).or_insert(0) += 1;
    }
    for name in incremental_names(sites) {
        assert!(names.contains(name), "unindexed Incremental {name}");
    }
    assert_eq!(rows.len(), 166);
    assert_eq!(
        counts,
        BTreeMap::from([
            ("G", 64),
            ("V?", 57),
            ("T?", 14),
            ("B?", 26),
            ("D?", 2),
            ("Q?", 3),
        ])
    );
}

pub(super) fn check_witness(row: &Row, sources: &mut Sources) {
    let label = format!("{} {}", row.name, row.finding);
    assert!(
        !row.observation.trim().is_empty() && !row.witness.trim().is_empty(),
        "empty evidence for {label}"
    );
    let pin = sources.pin(&label, row.witness, row.function, Some(row.anchor));
    assert_eq!(
        pin, row.pin,
        "review construction witness for {label} at {}",
        row.witness
    );
}

pub(super) fn check_branches(sources: &mut Sources) {
    let mut seen = BTreeSet::new();
    let mut lines = include_str!("branches.tsv").lines();
    assert_eq!(lines.next(), Some("# dispatch site\tfunction\tpin"));
    for line in lines {
        let [site, function, pin]: [&str; 3] =
            line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        assert!(seen.insert(site), "duplicate dispatch site {site}");
        assert_eq!(
            sources.pin("route", site, function, None),
            pin,
            "review dispatch branch at {site} {function}"
        );
    }
    assert_eq!(seen.len(), 83);
}

#[test]
fn construction_index_matches_both_catalog_origins_and_vm_plans() {
    let rows = rows();
    let sites = sites();
    let routes = descriptors::live();
    verify(&rows, &sites, routes);
    let active: Vec<_> = unique(installed().registered_builtin_specs())
        .into_iter()
        .filter_map(|(name, spec)| (spec.memory_growth == Growth::Incremental).then_some(name))
        .collect();
    assert_eq!(incremental_names(&sites).collect::<Vec<_>>(), active);
    assert_eq!(routes.len(), 620);
    assert_eq!(
        active
            .iter()
            .filter(|&&name| routes.contains_key(name))
            .count(),
        160
    );
}

#[test]
fn construction_witnesses_are_current() {
    let mut sources = Sources::default();
    for row in rows() {
        check_witness(&row, &mut sources);
    }
    check_branches(&mut sources);
}
