//! Compiler facts are reconstructed in an isolated, bounded production
//! build. These signatures cover the *other* edges too, including glue
//! between project instances. They are never used to seed the traversal.
use super::{COMPOUND, OPERATIONS, items, policy, source::Project, workspace};
use std::{
    collections::BTreeMap,
    process::{Command, Stdio},
};

const BODIES: &str = concat!(
    include_str!("frames.tsv"),
    include_str!("cursor.tsv"),
    include_str!("values.tsv"),
    include_str!("trace.tsv"),
);

const HASH: &[&str] = &[
    "catalog\tcdbd4c2f304958e50e5c9b2c948bdb5a62150324fe8a57677aa266db512581b0",
    "inlets\t46\t622be57dc9be7851ee4bf57b44329c60085b8aba4319e5d758fc502a6c033ab3",
    "library\t137\t1074\t34fc4b224030a485d0941edd18f952fb20e511bf1b63c016831c3d671afb684f",
    "lowered\t348\t13a5359f825eccc1f2780dc21b14bac4c780e277389d13a4c66ba1e94650478b",
    "graph\t1843\t1501\t2908\t134bd007d5512add62a7b0b37f66430223a9f7ab9c7eab888146e73eaaaf9d43",
    "initializers\t74\t7a2d3cb2f30b3e5e3e55d88218461330182e1c4978d976c840174cb809758235",
    "expanded\t43\t28aca4a37fed5617bc1ca442d1a1db25252fff769e1cc370940e2f8ee53541c7",
    "callbacks\t128\t8f173a8fb1725d7739da4e0e46fd05fc72175d9851f8c7bd78496664a8a6f538",
    "neighbors\t160\t4516\t727776af5294ef138ee4a749fd32bea0c3056cb3cc81802ff2e32a1154606e97",
];

const NO_HASH: &[&str] = &[
    "catalog\t22f2732a55e28d0a831e419f0661796b6f0e2b75ca91f33555602290dba5e69d",
    "inlets\t46\t622be57dc9be7851ee4bf57b44329c60085b8aba4319e5d758fc502a6c033ab3",
    "library\t134\t1071\t52f0d9ecaf3c3b5b75aa989280849c27e8fafed0ffb8d70e1deee4331d33976b",
    "lowered\t348\t13a5359f825eccc1f2780dc21b14bac4c780e277389d13a4c66ba1e94650478b",
    "graph\t1843\t1501\t2911\tfe739b0ff3ebc46c8ce1ebb2351eca82883d4f734224ba4c4fc0c59632b65cb6",
    "initializers\t72\t00b3d51049b5da8b0c881b514b6948eedb8fe005e2cac516d4b4ba06e5603a45",
    "expanded\t43\tb1154fac32f08993473180204aba68c0442c7d7344cbc9bdc12a58a6f867514b",
    "callbacks\t128\td46754243056f505275cd543eec793e4a03afc73432bbdb3fb14bc5856576b35",
    "neighbors\t160\t4516\t32465fb1d3ec87d7fbb5a714ae3b4ebe39397ca7c5872b44d6b9561d23fee006",
];

fn production() -> String {
    let base = workspace();
    let script = base
        .join("crates/rum-stdlib/tests/suspension_oracle/coverage/result_boundary/compiler/run.py");
    let output = Command::new("python3")
        .arg(base.join("scripts/run-bounded.py"))
        .args(["--timeout", "650", "--", "python3", "-B"])
        .arg(script)
        .arg(base)
        .arg(env!("CARGO_TARGET_TMPDIR"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "E2 compiler failed {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout[output.stdout.len().saturating_sub(3000)..]),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn check(project: &mut Project, lines: &str, expected: &[&str]) {
    let mut specs = BTreeMap::new();
    let mut bodies = vec![];
    let mut neighbors = vec![];
    let mut facts = vec![];
    for line in lines.lines() {
        if let Some(binding) = line.strip_prefix("binding\t") {
            let (name, target) = binding.split_once('\t').unwrap();
            assert!(specs.insert(name, target).is_none(), "duplicate {name}");
        } else if line.starts_with("body\t") {
            bodies.push(line);
        } else if line.starts_with("policy\t") {
            neighbors.push(line);
        } else if !line.is_empty() {
            println!("E2 {line}");
            facts.push(line);
        }
    }
    for &(name, handler) in OPERATIONS {
        let path = if name == COMPOUND {
            "control_flow"
        } else {
            "functional_ops::feedback::prepared"
        };
        let target = format!("rum_stdlib::{path}::{handler}");
        assert_eq!(
            specs.remove(name),
            Some(target.as_str()),
            "wrong entry {name}"
        );
    }
    assert!(specs.is_empty(), "orphan bindings {specs:?}");
    let actual = items::actual(project, &bodies);
    items::compare(&actual, BODIES).unwrap();
    assert_eq!((bodies.len(), actual.len()), (348, 244));
    if expected == HASH {
        items::controls(project, &bodies, BODIES);
    }
    let policy = policy::neighbors(project, &neighbors, expected == HASH);
    println!("E2 {policy}");
    facts.push(&policy);
    assert_eq!(facts, expected);
}

#[test]
fn installed_targets_and_reachable_bodies_are_exact() {
    let transcript = production();
    let main = transcript.strip_prefix("feature\thash\n").unwrap();
    let (main, other) = main.split_once("feature\tno-hash\n").unwrap();
    let (other, controls) = other.split_once("rejected\tswap\t").unwrap();
    let mut project = Project::default();
    check(&mut project, main, HASH);
    check(&mut project, other, NO_HASH);
    println!("E2 compiled mutant {controls}");
    let (rejected, results) = controls
        .split_once("\nrestored\tswap\talias\thidden\tescape\tstored\texpansion\n")
        .unwrap();
    let declared = rejected
        .lines()
        .filter_map(|l| l.strip_prefix("declared\t"))
        .collect::<Vec<_>>();
    assert_eq!(declared.len(), 1);
    items::declared_helper(declared[0]);
    for label in ["alias", "hidden", "escape", "stored", "expansion"] {
        assert_eq!(
            rejected
                .lines()
                .filter(|line| line.starts_with(&format!("rejected\t{label}\t")))
                .count(),
            1
        );
    }
    for label in ["control", "sequence", "feedback", "restored"] {
        assert_eq!(
            results
                .lines()
                .filter(|line| line.starts_with(&format!("semantic\t{label}\t")))
                .count(),
            1
        );
    }
    assert_eq!(
        results
            .lines()
            .filter(|line| line.starts_with("witness\t"))
            .count(),
        5
    );
}
