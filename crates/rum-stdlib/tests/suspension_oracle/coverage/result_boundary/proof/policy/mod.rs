//! Exact enabled Rust policies at the five machine/storage ports and the
//! independent callback/admission entrances. A group either names complete
//! items (including lexical scope) or a complete module (*). The pins do
//! not select which items we check. An overlap is an error.
use super::source::{Project, Unit, digest, short};
use std::collections::{BTreeMap, BTreeSet};

mod admission;
#[cfg(test)]
mod controls;
mod snapshot;
mod transfer;

type Group = (&'static str, &'static str, &'static str);

fn groups() -> impl Iterator<Item = Group> {
    admission::GROUPS
        .iter()
        .chain(transfer::GROUPS)
        .chain(snapshot::GROUPS)
        .copied()
}

fn signature(unit: &Unit, names: &str) -> Result<String, String> {
    if names == "*" {
        return Ok(unit.complete.clone());
    }
    let mut input = unit.scope.clone();
    for name in names.split_whitespace() {
        input.push('\n');
        input.push_str(&unit.named(name)?.fingerprint());
    }
    Ok(digest(input))
}

pub(super) fn source_policies(project: &mut Project) -> BTreeMap<String, String> {
    let mut seen = BTreeSet::new();
    let mut result = BTreeMap::new();
    for (policy, file, names) in groups() {
        let unit = project.get(file);
        let key = format!("{policy}\t{file}");
        let value = signature(unit, names).unwrap_or_else(|e| panic!("{key} {e}"));
        assert!(result.insert(key, value).is_none());
        for body in &unit.bodies {
            if names == "*" || names.split_whitespace().any(|n| n == body.name) {
                assert!(
                    seen.insert((file, body.name.clone())),
                    "two policies for {file} {}",
                    body.name
                );
            }
        }
    }
    result
}

#[test]
fn boundary_policies_are_complete() {
    let policies = source_policies(&mut Project::default());
    super::items::compare(&policies, include_str!("policies.tsv")).unwrap();
    println!("E2 policy groups {}", policies.len());
}

// Link each policy back to its active instances. Include calls INTO the
// policy (also from outside the two owners), references to function data,
// and the lowered control flow for each method, closure and derive.
pub(super) fn neighbors(project: &mut Project, evidence: &[&str], hashed: bool) -> String {
    let mut by_file = BTreeMap::new();
    for (policy, file, names) in groups() {
        by_file
            .entry(file)
            .or_insert_with(Vec::new)
            .push((policy, names));
    }
    let mut resolved = BTreeMap::new();
    let mut count = 0;
    for line in evidence {
        let mut fields = line.splitn(4, '\t');
        assert_eq!(fields.next(), Some("policy"));
        let file = short(fields.next().unwrap());
        let location = fields.next().unwrap().parse::<usize>().unwrap();
        let item = fields.next().unwrap();
        let unit = project.get(&file);
        let mut found = false;
        for &(policy, names) in &by_file[file.as_str()] {
            if names == "*"
                || names
                    .split_whitespace()
                    .any(|name| unit.named(name).unwrap().covers(location))
            {
                assert!(!found, "multiple policies for {item}");
                found = true;
                count += 1;
                resolved
                    .entry(format!("{policy}\t{file}"))
                    .or_insert_with(Vec::new)
                    .push(item);
            }
        }
    }
    let mut edges = BTreeMap::new();
    for (key, mut instances) in resolved {
        instances.sort();
        edges.insert(
            format!("{key}\t{}", instances.len()),
            digest(instances.join("\n")),
        );
    }
    let actual = edges
        .iter()
        .map(|(key, pin)| format!("{key}\t{pin}"))
        .collect::<Vec<_>>();
    check_neighbors(&edges, hashed).unwrap();
    let red = check_neighbors(&edges, !hashed).unwrap_err();
    assert_eq!(red, "syntax, scope or target changed Install\tS/lib.rs\t2");
    println!("E2 rejected opposite feature -> {red}");
    format!(
        "neighbors\t{}\t{count}\t{}",
        edges.len(),
        digest(actual.join("\n"))
    )
}

fn check_neighbors(edges: &BTreeMap<String, String>, hashed: bool) -> Result<(), String> {
    let mut expected = String::new();
    for line in include_str!("resolved.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
    {
        let (key, pin) = line.rsplit_once('\t').unwrap();
        let value = match pin.split_once('/') {
            Some((default, _)) if hashed => default,
            Some((_, no_hash)) => no_hash,
            None => pin,
        };
        expected.push_str(&format!("{key}\t{value}\n"));
    }
    super::items::compare(edges, &expected)
}
