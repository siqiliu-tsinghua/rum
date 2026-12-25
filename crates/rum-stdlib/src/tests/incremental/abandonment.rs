//! Installed guest routes. These are observations of current refusal points.
//! A small residual does not establish admission of the abandoned prefix.
use super::installed;
use rum_core::{Atom, Expr};
use std::cell::RefCell;

const HIGH: usize = 8 << 20;
const LARGE: usize = 8192;

// A separate stdlib-only payload witness. No access to the runtime's
// private admission log and no attempt to infer credit from these sizes.
thread_local! {
    static DISCARDS: RefCell<Option<Vec<(usize, usize, usize)>>> = const { RefCell::new(None) };
}

pub(crate) fn discarded(chunks: &Vec<Expr>) {
    DISCARDS.with_borrow_mut(|watch| {
        let Some(copies) = watch else { return };
        let mut bytes = 0;
        for chunk in chunks {
            let Expr::Call { head, args } = chunk else {
                panic!("expected chunk")
            };
            assert!(args.is_empty());
            let Expr::Atom(Atom::String(text)) = head.as_ref() else {
                panic!("expected text head")
            };
            bytes += text.capacity();
        }
        copies.push((chunks.len(), chunks.capacity(), bytes));
    });
}

fn constrained(body: &str, limit: usize, expected: &str, partw: &[&str]) {
    let mut s = installed();
    let input = format!("MemoryConstrained[{body},{limit},blocked]");
    let out = s.eval_request(&input).unwrap();
    assert_eq!(out.value, s.lower_text(expected).unwrap(), "{input}");
    assert_eq!(out.messages.len(), partw.len(), "{input}");
    for (message, source) in out.messages.iter().zip(partw) {
        assert_eq!(message.symbol, "Extract");
        assert_eq!(message.tag, "partw");
        assert_eq!(
            message.text,
            format!(r#"Part 2 of List["{source}"] does not exist."#)
        );
    }
    assert_eq!(s.active_memory_limit(), None);
}

#[test]
fn take_list_drops_the_empty_chunks_before_returning_the_residual() {
    constrained(
        r#"TakeList["abc"[42],{0,0,1}]"#,
        HIGH,
        r#"{"abc"[],"abc"[],"abc"[42]}"#,
        &[],
    );
    let residual = r#"TakeList["abc"[42],{0,0,2}]"#;
    constrained(residual, HIGH, residual, &[]);

    for bytes in [1, LARGE] {
        // Each zero takes no arguments, but still copies the entire head.
        let take = |last| {
            format!(
                r#"Length[TakeList[StringRepeat["x",{bytes}][42],Append[ConstantArray[0,128],{last}]]]"#
            )
        };
        for limit in [262144, HIGH] {
            let completed = if limit < HIGH && bytes == LARGE {
                "blocked"
            } else {
                "129"
            };
            constrained(&take(1), limit, completed, &[]);
            DISCARDS.set(Some(vec![]));
            constrained(&take(2), limit, "2", &[]);
            // Two evaluations, each abandoning 128 simultaneous copies.
            assert_eq!(DISCARDS.take().unwrap(), [(128, 129, 128 * bytes); 2]);
        }
    }
}

#[test]
fn extract_distinguishes_refusal_before_selection_on_retry_and_on_publication() {
    constrained(
        r#"Extract[{"abc"},{{1},{1},{1}}]"#,
        HIGH,
        r#"{"abc","abc","abc"}"#,
        &[],
    );
    let residual = r#"Extract[{"abc"},{{1},{1},{2}}]"#;
    constrained(residual, HIGH, residual, &["abc"; 2]);

    for bytes in [1, LARGE] {
        let source = "x".repeat(bytes);
        let extract = |last| {
            format!(
                r#"Length[Extract[{{StringRepeat["x",{bytes}]}},Append[ConstantArray[{{1}},128],{{{last}}}]]]"#
            )
        };
        constrained(&extract(2), 1, "blocked", &[]);
        // Even a one-byte selection hits this limit after the first message.
        constrained(&extract(2), 262144, "blocked", &[&source]);
        for limit in [786432, HIGH] {
            let completed = if limit < HIGH && bytes == LARGE {
                "blocked"
            } else {
                "129"
            };
            constrained(&extract(1), limit, completed, &[]);
            constrained(&extract(2), limit, "2", &[source.as_str(); 2]);
        }
    }
}

#[test]
fn table_constant_text_and_slot_limits_are_distinct() {
    // A literal reaches the constant path. StringRepeat in the body would
    // instead measure a sequence of guest evaluations.
    for (bytes, count) in [(1, 128), (LARGE, 128), (1, 32768)] {
        let table = format!(r#"Length[Table["{}",{{{count}}}]]"#, "x".repeat(bytes));
        let fits = bytes == 1 && count == 128;
        constrained(&table, 262144, if fits { "128" } else { "blocked" }, &[]);
        constrained(&table, HIGH, &count.to_string(), &[]);
    }
    let mut s = installed();
    let out = s.eval_request(r#"Table["abc",{3}]"#).unwrap();
    assert!(out.messages.is_empty());
    assert_eq!(out.value, s.lower_text(r#"{"abc","abc","abc"}"#).unwrap());
}
