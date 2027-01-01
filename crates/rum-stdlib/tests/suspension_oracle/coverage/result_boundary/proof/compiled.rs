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
    "inlets\t55\t1e5e6cee6edefef9fdf04cc4829ceb9c307b1209f663e7c5971283195b07ebba",
    "library\t146\t1651\tb3f1cdd145912cbcc66d9d93c13876fa3087631af4b222df52f600b8a93ea21d",
    "lowered\t1214\t505fd0044d4cb67cd13845b6103fb4315983164106ac81d3966478af1ea4b313",
    "graph\t4289\t1505\t7291\ta7c5b319ea9d3dbf3e0912ab2fdc9ee8fad62185b216482b5a707930c4a26c19",
    "initializers\t74\t7a2d3cb2f30b3e5e3e55d88218461330182e1c4978d976c840174cb809758235",
    "expanded\t47\ta2b6bb07df59a69ab12d42e37428a4b4134703d927b63385941c58b89c98db5c",
    "callbacks\t139\tff51a7a497ee8ac7cefa46f8e89b28981755724ec17c9c5a29af3f4d1663ae2d",
    "neighbors\t214\t5532\t6d00348c88f7c328e33d3d34ed44c404aace3b8f3a91d8bc6d39cc35756a755c",
];

const NO_HASH: &[&str] = &[
    "catalog\t22f2732a55e28d0a831e419f0661796b6f0e2b75ca91f33555602290dba5e69d",
    "inlets\t55\t1e5e6cee6edefef9fdf04cc4829ceb9c307b1209f663e7c5971283195b07ebba",
    "library\t143\t1648\t6c64891d2e1f29e603b2787c7c5eae023d243fa479f7d199676f558043d33fe4",
    "lowered\t1214\t505fd0044d4cb67cd13845b6103fb4315983164106ac81d3966478af1ea4b313",
    "graph\t4289\t1505\t7294\t0d8c83a1396d1bcd38d5d2187475f6f068a356ddd459830cffb1da3ca05e7726",
    "initializers\t72\t00b3d51049b5da8b0c881b514b6948eedb8fe005e2cac516d4b4ba06e5603a45",
    "expanded\t47\tcfeb4b09a565954e45da6b7ac1dc94a0ee621585bf7ec354d17ae8bfbc65fa8d",
    "callbacks\t139\tf16387cdf69372ad22f8087106abb6e2dc6d6ba290fe3c2dce0f4d3af16dbd27",
    "neighbors\t214\t5532\ta3c9797508843b714fe30c5ccb1084ae8ed5ffe9e35a54ae203d154bbad95c75",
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
    assert_eq!((bodies.len(), actual.len()), (1214, 700));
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
    // The VM-park control contributes three witnesses and the saved-route
    // control two (the lost saved wait and the FoldList transcript).
    assert_eq!(
        results
            .lines()
            .filter(|line| line.starts_with("witness\t"))
            .count(),
        7
    );
}
