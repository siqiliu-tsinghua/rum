//! Compare the entire language response, including retries and message order.
use super::*;

#[test]
fn a_shape_miss_runs_the_supplied_parser_even_after_a_bad_index() {
    for body in [
        "Extract[]",
        "Extract[{{1}}]",
        "Extract[{42},{{1}},Hold]",
        "Extract[{42},{{1}},Hold,extra]",
        "Extract[f[42],{{1}}]",
        "Extract[42,{}]",
        "Extract[{},{{}}]",
        "Extract[{42},1]",
        "Extract[{42},{1}]",
        "Extract[{42},{{0}}]",
        "Extract[{42},{{-1}}]",
        "Extract[{42},{{1.25}}]",
        "Extract[{42},{{9223372036854775808}}]",
        "Extract[{42},{{1,1}}]",
        "Extract[{42},{{1},1}]",
        "Extract[{42},{{All}}]",
        "Extract[{42},{{Span[1,2]}}]",
        "Extract[{42},{{Span[1,2,0]}}]",
        "Extract[{42},{{Key[x]}}]",
        "Extract[{42},{{Key[x,y]}}]",
        "Extract[{42},{{2},{}}]",
        "Extract[{42},{{2},{1,1}}]",
        "Extract[{42},{{2},{0}}]",
        "Extract[{42},{{2},{Key[x]}}]",
        "Extract[{42},{{2},{1},z}]",
        "Extract[{42},g[{1}]]",
    ] {
        let input = format!("MemoryConstrained[{body},{HIGH},blocked]");
        let mut plain = legacy_extract();
        let (expected, old) = observe(&mut plain, &input);
        let (actual, new) = observe(&mut Session::new(), &input);
        assert_eq!(actual.unwrap(), expected.unwrap(), "{body}");
        // A deliberately malformed suffix must keep the armed legacy
        // prefix, even if the first path is an out-of-range singleton.
        let actions = |log: record::Recording| {
            log.events
                .into_iter()
                .filter(|e| e.key.name == Symbol::system("Extract"))
                .map(|e| e.action)
                .collect::<Vec<_>>()
        };
        let actions = (actions(old), actions(new));
        assert_eq!(actions.0, actions.1, "{body}");
        assert!(
            !actions
                .1
                .iter()
                .any(|a| matches!(a, Action::Project { .. } | Action::Plan(Step::Start(_)))),
            "{body}"
        );
    }
}

#[test]
fn first_missing_index_uses_a_stack_singleton_then_an_unarmed_retry() {
    for paths in ["{{2},{3},{1}}", "{{1},{2},{3}}", "{{1},{1},{2}}"] {
        let residual = format!("Extract[{{42}},{paths}]");
        let input = format!("MemoryConstrained[{residual},{HIGH},blocked]");
        let mut plain = legacy_extract();
        let mut s = Session::new();
        let (out, log) = observe(&mut s, &input);
        let out = out.unwrap();
        assert_eq!(out, plain.eval_request(&input).unwrap());
        assert_eq!(out.value, s.lower_text(&residual).unwrap());
        assert_eq!(out.messages.len(), 2);
        for m in out.messages {
            assert_eq!(
                (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()),
                ("Extract", "partw", "Part 2 of List[42] does not exist.")
            );
        }
        let shadow = s.accounting_shadow().unwrap().snapshot();
        assert_eq!((shadow.callbacks, shadow.walker_fallbacks), (0, 1));
        let calls: Vec<_> = log
            .events
            .iter()
            .filter(|e| e.key.name == Symbol::system("Extract") && e.action == Action::Enter)
            .map(|e| e.key.call)
            .collect();
        assert_eq!(calls.len(), 2);
        let actions = |call| {
            log.events
                .iter()
                .filter(|e| e.key.call == call)
                .map(|e| e.action)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            actions(calls[0]),
            [
                Action::Enter,
                Action::Open,
                Action::Begin,
                Action::Attempt {
                    before: State::default(),
                    additional: 1,
                    receipt: None
                },
                Action::Abandon(State::default()),
                Action::End,
                Action::Release,
                Action::Return
            ]
        );
        let retry = actions(calls[1]);
        assert!(retry.contains(&Action::Plan(Step::Parse)));
        assert!(
            !retry
                .iter()
                .any(|a| matches!(a, Action::Project { .. } | Action::Plan(Step::Start(_))))
        );
        assert_eq!(coverage(&log.events, Place::Extract), Err(Gap::Skipped));
    }
}

#[test]
fn positions_are_checked_after_argument_evaluation() {
    let mut s = Session::new();
    for position in ["1.0", "1+0", "1"] {
        let input = format!("MemoryConstrained[Extract[{{42}},{{{{{position}}}}}],{HIGH},blocked]");
        let (out, log) = observe(&mut s, &input);
        assert_eq!(out.unwrap().value, s.lower_text("{42}").unwrap());
        assert_eq!(coverage(&log.events, Place::Extract), Ok(()), "{position}");
    }
}
