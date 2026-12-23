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
    "catalog\tcd73dbd461af7dd9569abe775c91e452fcb8e4fa13a7d8d7774676b52f5f5a39",
    "inlets\t46\t622be57dc9be7851ee4bf57b44329c60085b8aba4319e5d758fc502a6c033ab3",
    "library\t137\t1079\t1adbe27891725193f9f255cbbcea1ff470ba8a3a09f16844e74c397eb178c718",
    "lowered\t347\t79cfffad6888c05686a6cc9310f49bbccb97c502be5f35d3acfd33e12664b84b",
    "graph\t1840\t1498\t2904\t7cfbc8663f05bf7585b75516c90cd0a5862766fed1182a8611011d4af46e6328",
    "initializers\t74\t763b1c90c52195bba8c959d1319c2df6f6252fb5fa29ac3785b17a58b8cb558f",
    "expanded\t43\t28aca4a37fed5617bc1ca442d1a1db25252fff769e1cc370940e2f8ee53541c7",
    "callbacks\t128\tb783f31b5551966413a3b79d6e20e84503c03bf1c0fa25ec436aaeedcec1abdc",
    "neighbors\t143\t4216\t5627439f22dcf938aa5927e086c9906729b9e772f2636cfa49d5a26afde0fab3",
];

const NO_HASH: &[&str] = &[
    "catalog\tc26fe6de3cabb86636fc410150ca92a623b779d733f5b56bd329f308dac86c6b",
    "inlets\t46\t622be57dc9be7851ee4bf57b44329c60085b8aba4319e5d758fc502a6c033ab3",
    "library\t134\t1076\t02c344f00b11313ce0efbeb13bdb5ba6fa775cdabcca6ba5ce0f0f317136d9dd",
    "lowered\t347\t79cfffad6888c05686a6cc9310f49bbccb97c502be5f35d3acfd33e12664b84b",
    "graph\t1840\t1498\t2907\t16de47394c8ad9579e9a24c9c5e6908e227303d9e6254d8297822556bdc4b0d0",
    "initializers\t72\tf6e9dd5d4d8e1f0e2e6c4d3461396bf17551e2da82ebb3ec47ede6a15831fe0e",
    "expanded\t43\tb1154fac32f08993473180204aba68c0442c7d7344cbc9bdc12a58a6f867514b",
    "callbacks\t128\tf1b9a0a7517e260abaf6761f31cd3b7b97873d44934c560cc8b31dfcd727d7b6",
    "neighbors\t143\t4216\t134e4b4e881af90c94546e6716a4f0619e4961200c3ee0bc71749efcf5d4c731",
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
    assert_eq!((bodies.len(), actual.len()), (347, 243));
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
