//! Admission-boundary controls for the restricted Extract pilot: exact hand-derived
//! amounts, one-byte deltas, empty plans, metered refusal and nested minima.
use super::*;

#[test]
fn restricted_high_limit_matches_production_with_exact_admissions() {
    let text = "x".repeat(4096);
    for count in [3usize, 1] {
        let body = format!(r#"Extract[{{"{text}"}},{{{}}}]"#, positions(count));
        let input = |limit: usize| format!("MemoryConstrained[{body},{limit},blocked]");
        let mut plain = legacy_extract();
        let expected = plain.eval_request(&input(HIGH)).unwrap();
        assert!(expected.messages.is_empty());
        let mut pilot = accounted();
        let (child, item) = source_weights(&pilot, &body);
        assert_eq!(child, item, "the fixture's source child is fully packed");
        let (out, log) = observe(&mut pilot, &input(HIGH));
        let out = out.unwrap();
        assert_eq!(out, expected);
        assert_eq!(coverage(&log.events, Place::Extract), Ok(()));

        let head = independent(&system_expr("List"));

        // Hand-derived amounts: exact reserved capacity, the whole vector
        // with both live copies per selection, and publication. The child
        // weight already includes its inline slot.
        let plan = count * (size_of::<Vec<()>>() + 40);
        let mut offered: Vec<_> = (0..=count)
            .map(|i| count * size_of::<Vec<()>>() + i * 40)
            .collect();
        offered.push(plan + count * SLOT);
        for k in 0..count {
            offered.push(plan + k * child + (count - k) * SLOT + 2 * child);
        }
        offered.push(plan + count * child + SLOT + head);
        // Excess is exercised separately by forcing a larger real reserve.
        assert_eq!(
            states(&log).first().expect("a reserved state").capacity,
            count,
            "reserve owns exactly the requested capacity"
        );
        let admissions = admitted(&log);
        assert_eq!(
            admissions
                .iter()
                .map(|(_, _, bytes)| *bytes)
                .collect::<Vec<_>>(),
            offered,
            "admission amounts for {count} selections"
        );
        for (session, retained, bytes) in &admissions {
            assert_eq!(*session, admissions[0].0);
            assert_eq!(*retained, 0);
            // Every admission is immediately preceded by its projection.
            let event = log
                .events
                .iter()
                .find(|event| matches!(event.action, Action::Admit { bytes: b, .. } if b == *bytes))
                .unwrap();
            assert!(matches!(
                log.events[event.at - 1].action,
                Action::Project { bytes: b, .. } if b == *bytes
            ));
        }

        // The collection states are the real clones: exact reserved
        // capacity, one spare slot filled at a time.
        let mut expected_states = vec![State {
            len: 0,
            capacity: count,
            occupied: 0,
        }];
        for k in 1..=count {
            expected_states.push(State {
                len: k,
                capacity: count,
                occupied: k * item,
            });
        }
        // The publish phase transfers the finished vector unchanged.
        expected_states.push(expected_states.last().unwrap().clone());
        assert_eq!(states(&log), expected_states);
        assert_eq!(log.waiting, None);
        println!("high count={count} child={child} item={item} admissions={offered:?}");
    }
}

#[test]
fn one_byte_deltas_stop_at_each_exact_admission_boundary() {
    let text = "x".repeat(4096);
    let count = 5;
    let body = format!(r#"Extract[{{"{text}"}},{{{}}}]"#, positions(count));
    let input = |limit: usize| format!("MemoryConstrained[{body},{limit},blocked]");
    let mut pilot = accounted();
    let (_, item) = source_weights(&pilot, &body);
    let (out, log) = observe(&mut pilot, &input(HIGH));
    out.unwrap();
    let admissions = admitted(&log);
    let baseline = admissions[0].0;
    for (session, _, _) in &admissions {
        assert_eq!(*session, baseline);
    }
    let bytes: Vec<usize> = admissions.iter().map(|(_, _, b)| *b).collect();
    let blocked = accounted().lower_text("blocked").unwrap();
    let mut thresholds: Vec<usize> = bytes.clone();
    thresholds.sort_unstable();
    thresholds.dedup();
    for threshold in thresholds {
        let limit = baseline + threshold - 1;
        let refusing = bytes.iter().position(|b| *b >= threshold).unwrap();
        let mut pilot = accounted();
        let (out, log) = observe(&mut pilot, &input(limit));
        let out = out.unwrap();
        assert_eq!(out.value, blocked);
        assert!(out.messages.is_empty());
        let done = admitted(&log);
        assert_eq!(done.len(), refusing, "threshold {threshold}");
        assert_eq!(
            done.iter().map(|(_, _, b)| *b).collect::<Vec<_>>(),
            bytes[..refusing]
        );
        if refusing == 0 {
            // Refused before any attempt: no owner mutation happened.
            assert_eq!(
                coverage(&log.events, Place::Extract),
                Err(Gap::MissingAttempt)
            );
            continue;
        }
        assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
        // The refused interval leaves the previous prefix dead.
        if refusing <= count + 1 {
            assert_eq!(abandons(&log), [State::default()]);
            assert!(states(&log).is_empty());
            assert_eq!(log.waiting, None);
            continue;
        }
        let prefix = refusing - count - 2;
        assert_eq!(
            abandons(&log),
            [State {
                len: prefix,
                capacity: count,
                occupied: prefix * item,
            }],
            "threshold {threshold}"
        );
        assert!(
            !log.events
                .iter()
                .any(|e| matches!(e.action, Action::Transfer(_)))
        );
        assert_eq!(log.waiting, None);
    }
    println!(
        "boundaries S={baseline} bytes={bytes:?} exact={}",
        baseline + bytes.iter().copied().max().unwrap()
    );
}

#[test]
fn an_empty_plan_admits_nothing_and_publishes_an_empty_list() {
    let body = r#"Extract[{"abc"},{}]"#;
    let input = |limit: usize| format!("MemoryConstrained[{body},{limit},blocked]");
    let mut plain = legacy_extract();
    let expected = plain.eval_request(&input(HIGH)).unwrap();
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &input(HIGH));
    let out = out.unwrap();
    assert_eq!(out, expected);
    assert_eq!(out.value, pilot.lower_text("{}").unwrap());
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    let head = independent(&system_expr("List"));
    let admissions = admitted(&log);
    assert_eq!(
        admissions
            .iter()
            .map(|(_, _, bytes)| *bytes)
            .collect::<Vec<_>>(),
        vec![0, SLOT + head]
    );
    assert_eq!(log.waiting, None);
}

#[test]
fn a_metered_refusal_after_three_accepted_updates_abandons_the_prefix() {
    let text = "x".repeat(4096);
    let count = 6;
    let body = format!(r#"Extract[{{"{text}"}},{{{}}}]"#, positions(count));
    let input = |limit: usize| format!("MemoryConstrained[{body},{limit},blocked]");
    let mut pilot = accounted();
    let (_, item) = source_weights(&pilot, &body);
    let (out, log) = observe(&mut pilot, &input(HIGH));
    out.unwrap();
    let admissions = admitted(&log);
    let baseline = admissions[0].0;
    // After the plan comes reserve, six selections and publication. Below the
    // fourth selection's amount refuses exactly after three updates.
    let fourth = admissions[count + 1 + 4].2;
    let limit = baseline + fourth - 1;
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &input(limit));
    let out = out.unwrap();
    assert_eq!(out.value, pilot.lower_text("blocked").unwrap());
    assert!(out.messages.is_empty());
    assert_eq!(admitted(&log).len(), count + 1 + 4);
    let prefix = |len: usize| State {
        len,
        capacity: count,
        occupied: len * item,
    };
    assert_eq!(
        states(&log),
        vec![prefix(0), prefix(1), prefix(2), prefix(3)],
        "three accepted updates"
    );
    assert_eq!(abandons(&log), [prefix(3)]);
    assert!(
        !log.events
            .iter()
            .any(|e| matches!(e.action, Action::Transfer(_)))
    );
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    // Cleanup: no lease was opened and no credit survives the request.
    assert_eq!(pilot.retention_snapshot(), None);
    assert_eq!(pilot.active_memory_limit(), None);
    assert_eq!(log.waiting, None);
    println!("metered S={baseline} limit={limit} item={item} admitted=3 refused before update 4");
}

#[test]
fn a_nested_lower_minimum_governs_the_pilot_admission() {
    let text = "x".repeat(4096);
    let body = format!(r#"Extract[{{"{text}"}},{{{}}}]"#, positions(3));
    let nested = |low: usize, high: usize| {
        format!("MemoryConstrained[MemoryConstrained[{body},{low},inner],{high},outer]")
    };
    let mut pilot = accounted();
    let (out, log) = observe(&mut pilot, &nested(HIGH, HIGH));
    let out = out.unwrap();
    let Expr::Call { args, .. } = &out.value else {
        panic!("expected list result")
    };
    assert_eq!(args.len(), 3);
    assert_eq!(coverage(&log.events, Place::Extract), Ok(()));
    let admissions = admitted(&log);
    let baseline = admissions[0].0;
    let exact = baseline + admissions.iter().map(|(_, _, b)| *b).max().unwrap();
    let (out, _) = observe(&mut pilot, &nested(exact, HIGH));
    let out = out.unwrap();
    let Expr::Call { args, .. } = &out.value else {
        panic!("expected list result")
    };
    assert_eq!(args.len(), 3);
    let (out, _) = observe(&mut pilot, &nested(exact - 1, HIGH));
    let out = out.unwrap();
    assert_eq!(out.value, pilot.lower_text("inner").unwrap());
    // The outer minimum governs the same admission when it is lower.
    let (out, _) = observe(&mut pilot, &nested(HIGH, 1));
    let out = out.unwrap();
    assert_eq!(out.value, pilot.lower_text("outer").unwrap());
    println!("nested minimum S={baseline} exact={exact}");
}
