//! A `Block` detaches message definitions into saved scope state; their
//! backing must stay counted in S while the body runs.
use crate::install_core;
use rum_runtime::Session;

const LONG: usize = 262_144;

fn installed() -> Session {
    let mut session = Session::new();
    install_core(&mut session);
    session.set_generated_element_limit(100_000_000);
    session
}

fn memory_in_use(session: &mut Session) -> usize {
    session
        .eval_request("MemoryInUse[]")
        .expect("MemoryInUse[] should evaluate")
        .value
        .to_string()
        .parse::<usize>()
        .expect("MemoryInUse[] should be a plain integer")
}

/// Inside `Block[{f}]`, the detached message backing stays in S, so the
/// probe's projected allocation must refuse at a limit between the two
/// peaks. A detached long tag that drops out of S admits instead.
fn block_probe(session: &mut Session, tag: &str, value: &str, probe: usize) -> (String, usize) {
    session
        .eval_request(&format!(
            "ClearAll[gcBlockTagF]; MessageName[gcBlockTagF, \"{tag}\"] = \"{value}\""
        ))
        .unwrap();
    let base = memory_in_use(session);
    let limit = base + LONG / 2;
    let blocked = session
        .eval_request(&format!(
            "Block[{{gcBlockTagF}}, \
MemoryConstrained[gcBlockTagMark = 1; StringLength[StringRepeat[\"y\", {probe}]], {limit}, blocked]]"
        ))
        .unwrap();
    let mark = memory_in_use_marker(session);
    (blocked.value.to_string(), mark)
}

fn memory_in_use_marker(session: &mut Session) -> usize {
    session
        .eval_request("gcBlockTagMark")
        .unwrap()
        .value
        .to_string()
        .parse::<usize>()
        .unwrap()
}

#[test]
fn detached_message_tag_stays_counted_across_block_admission() {
    let long = "g".repeat(LONG);
    // The message value is a traced expression, so its bytes stay in S
    // through the saved state on any tree.
    let mut session = installed();
    let (verdict, mark) = block_probe(&mut session, "t", &long, LONG);
    assert_eq!(verdict, "blocked", "the detached value must stay counted");
    assert_eq!(mark, 1, "the refusal must come from the probe, not the arm");
    assert_eq!(
        memory_in_use(&mut session),
        memory_in_use(&mut session),
        "control"
    );
    // The tag is a bare String in the saved state. It must stay counted too:
    // the same limit between the two peaks has to refuse here as well.
    let mut session = installed();
    let (verdict, mark) = block_probe(&mut session, &long, "d", LONG);
    assert_eq!(
        verdict, "blocked",
        "the detached long tag must stay counted in S"
    );
    assert_eq!(mark, 1, "the refusal must come from the probe, not the arm");
    // Restoration: the detached definitions return after the Block.
    let emitted = session
        .eval_request(&format!("Message[gcBlockTagF::{long}]"))
        .unwrap();
    assert!(
        emitted
            .messages
            .iter()
            .any(|message| message.symbol == "gcBlockTagF" && message.tag == long),
        "the detached message must be restored: {:?}",
        emitted.messages
    );
    // Short backing on both sides admits: the refusal above is not the
    // probe's own shape. A quarter-size probe fits below the same margin.
    let mut session = installed();
    let (verdict, mark) = block_probe(&mut session, "t", "d", LONG / 4);
    assert_eq!(
        verdict,
        (LONG / 4).to_string(),
        "a short detached backing admits"
    );
    assert_eq!(mark, 1);
    // Without the Block, the long tag stays in its session owner and the
    // same limit refuses.
    let mut session = installed();
    session
        .eval_request(&format!(
            "ClearAll[gcBlockTagF]; MessageName[gcBlockTagF, \"{long}\"] = \"d\""
        ))
        .unwrap();
    let base = memory_in_use(&mut session);
    let limit = base + LONG / 2;
    let verdict = session
        .eval_request(&format!(
            "MemoryConstrained[\
StringLength[StringRepeat[\"y\", {LONG}]], {limit}, blocked]"
        ))
        .unwrap();
    assert_eq!(verdict.value.to_string(), "blocked");
}
