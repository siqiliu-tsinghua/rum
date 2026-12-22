//! S4 argument and traversal resolution across pauses.
use super::super::descriptors::{Checks, accept};

fn equality(id: &str, source: &str, pauses: &[(&str, &str, &str)], expected: &str) {
    let fixture = super::make(id, source, pauses, Some(expected), "List[]");
    let result = accept(&fixture, Checks::ALL);
    super::super::support::faults::assert_all();
    let accepted = result.unwrap_or_else(|error| panic!("{id}: {error:?}"));
    println!(
        "{id} strict equality PASS: {:?}; log={}",
        accepted.observation, accepted.log
    );
}

#[test]
fn s4_argument_twice() {
    equality(
        "s4.argument-twice",
        r#"hv={{1,2},{3,4}};hv[[(InputString["first"];1),(InputString["later"];2)]]+=10;hv"#,
        &[("InputString", "first", "1"), ("InputString", "later", "2")],
        "List[List[1, 12], List[3, 4]]",
    );
}

#[test]
fn s4_rewrite_exprs() {
    equality(
        "s4.rewrite-exprs",
        r#"Replace[1,(InputString["rules"];1->2)]"#,
        &[("InputString", "rules", "1")],
        "2",
    );
}

#[test]
fn s4_rewrite_compiled() {
    equality(
        "s4.rewrite-compiled",
        r#"ReplaceAll[1,(InputString["rules"];1->2)]"#,
        &[("InputString", "rules", "1")],
        "2",
    );
}

#[test]
fn s4_cases_spec() {
    equality(
        "s4.cases-spec",
        r#"Cases[{2},Rule[(InputString["spec"];2),9]]"#,
        &[("InputString", "spec", "1")],
        "List[9]",
    );
}

#[test]
fn s4_cases_traversal() {
    equality(
        "s4.cases-traversal",
        r#"Cases[{1},1,(InputString["level"];{1})]"#,
        &[("InputString", "level", "{1}")],
        "List[1]",
    );
}

#[test]
fn s4_position_traversal() {
    equality(
        "s4.position-traversal",
        r#"Position[{1},1,(InputString["level"];{1})]"#,
        &[("InputString", "level", "{1}")],
        "List[List[1]]",
    );
}

#[test]
fn s4_count_traversal() {
    equality(
        "s4.count-traversal",
        r#"Count[{1},1,(InputString["level"];{1})]"#,
        &[("InputString", "level", "{1}")],
        "1",
    );
}

#[test]
fn s4_cases_shared() {
    equality(
        "s4.cases-shared",
        r#"Cases[{2},Rule[(InputString["spec"];2),9],(InputString["level"];{1})]"#,
        &[
            ("InputString", "spec", "1"),
            ("InputString", "level", "{1}"),
        ],
        "List[9]",
    );
}
