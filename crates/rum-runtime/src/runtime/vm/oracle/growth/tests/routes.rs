//! Pending sites are expected to trip the diagnostic today. Keep the guest
//! result, the attempted mutation and the handoff as distinct observations.
use super::{
    check::{Gap, coverage},
    *,
};
use crate::runtime::test_builtins::session_with_test_control_builtins;

#[test]
fn extract_retries_a_discarded_prefix() {
    let text = "x".repeat(4096);
    for (last, limit, calls) in [(1, 8388608, 1), (2, 8388608, 2), (2, 1, 0)] {
        let mut s = legacy_extract();
        let body = format!(r#"Extract[{{"{text}"}},{{{{1}},{{1}},{{{last}}}}}]"#);
        let input = format!("MemoryConstrained[{body},{limit},blocked]");
        let (out, log) = observe(&mut s, &input);
        let out = out.unwrap();
        let expected = match (last, limit) {
            (_, 1) => s.lower_text("blocked").unwrap(),
            (1, _) => s
                .lower_text(&format!(r#"{{"{text}","{text}","{text}"}}"#))
                .unwrap(),
            _ => s.lower_text(&body).unwrap(),
        };
        assert_eq!(out.value, expected);
        assert_eq!(out.messages.len(), if last == 2 { calls } else { 0 });
        for msg in out.messages {
            assert_eq!(
                (msg.symbol.as_str(), msg.tag.as_str()),
                ("Extract", "partw")
            );
        }
        let opens: Vec<_> = log
            .events
            .iter()
            .filter(|e| e.action == Action::Open)
            .collect();
        assert_eq!(opens.len(), calls);
        for open in opens {
            let key = open.key;
            assert_eq!(key.name, Symbol::system("Extract"));
            assert_eq!(key.owner, Some((Place::Extract, open.at)));
            assert_eq!(log.events[key.call].action, Action::Enter);
            let mut state = State::default();
            let mut attempts = 0;
            let mut transfers = 0;
            let mut discards = 0;
            let mut releases = 0;
            for e in log.events.iter().filter(|e| e.key.owner == key.owner) {
                assert_eq!(key.call, e.key.call);
                match e.action {
                    Action::Attempt {
                        before, additional, ..
                    } => {
                        assert_eq!(before, state);
                        assert_eq!(additional, 1);
                        attempts += 1;
                    }
                    Action::Changed(after) => {
                        assert_eq!(after.len, attempts);
                        assert!(after.capacity >= after.len);
                        assert_eq!(
                            after.occupied - state.occupied,
                            size_of::<Expr>() + text.len()
                        );
                        state = after;
                    }
                    Action::Transfer(out) => {
                        assert_eq!(out, state);
                        transfers += 1;
                    }
                    Action::Abandon(prefix) => {
                        assert_eq!(prefix, state);
                        assert_eq!(attempts, 3);
                        discards += 1;
                    }
                    Action::Release => releases += 1,
                    _ => (),
                }
            }
            assert_eq!((attempts, releases), (3, 1));
            assert_eq!(
                (state.len, transfers, discards),
                if last == 1 { (3, 1, 0) } else { (2, 0, 1) }
            );
        }
        let gap = if calls == 0 {
            Gap::MissingAttempt
        } else {
            Gap::Skipped
        };
        assert_eq!(coverage(&log.events, Place::Extract), Err(gap));
    }
}

#[test]
fn table_clones_the_text_after_the_slot_check() {
    for (count, limit) in [(8, 8388608), (128, 262144), (32768, 262144)] {
        let mut s = session_with_test_control_builtins();
        let text = "x".repeat(if count == 32768 { 1 } else { 8192 });
        let input = format!(r#"MemoryConstrained[Table["{text}",{{{count}}}],{limit},blocked]"#);
        let (out, log) = observe(&mut s, &input);
        let out = out.unwrap();
        assert!(out.messages.is_empty());
        if count == 8 {
            let Expr::Call { args, .. } = out.value else {
                panic!("expected table")
            };
            assert_eq!(args.as_slice(), vec![Expr::string(&text); count]);
        } else {
            assert_eq!(out.value, s.lower_text("blocked").unwrap());
        }
        let events: Vec<_> = log
            .events
            .iter()
            .filter(|e| e.key.name == Symbol::system("Table"))
            .map(|e| e.action)
            .collect();
        let slots = (count + 1) * size_of::<Expr>();
        let (Action::Enter, Action::Open, Action::Begin) = (events[0], events[1], events[2]) else {
            panic!("missing constant path");
        };
        assert_eq!(
            events[3],
            Action::Project {
                bytes: slots,
                limit: Some(limit)
            }
        );
        if count == 32768 {
            assert_eq!(events[4..], [Action::End, Action::Release, Action::Return]);
            assert_eq!(
                coverage(&log.events, Place::ConstantTable),
                Err(Gap::MissingAttempt)
            );
        } else {
            let occupied = count * (size_of::<Expr>() + text.len());
            assert!(
                matches!(events[4], Action::Admit { bytes, retained: 0, .. } if bytes == slots)
            );
            assert_eq!(
                events[5..],
                [
                    Action::Attempt {
                        before: State::default(),
                        additional: count,
                        receipt: None
                    },
                    Action::Transfer(State {
                        len: count,
                        capacity: count,
                        occupied
                    }),
                    Action::End,
                    Action::Release,
                    Action::Return,
                ]
            );
            // Even the vector alone exceeds the successful projection.
            assert_eq!(
                coverage(&log.events, Place::ConstantTable),
                Err(Gap::Short {
                    offered: slots,
                    needed: occupied
                })
            );
        }
    }
}
