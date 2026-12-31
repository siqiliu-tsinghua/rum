//! Vary only the installed key. No tag text occurs in the file or the request.
use super::*;
use crate::runtime::debug_tools::resources::{
    MemoryOwner,
    occurrence::{Bytes, session_breakdown},
};

mod rollback;

const EXTRA: usize = 131_072;
const HIGH: usize = 100_000_000;
const BODY: &str = concat!(
    r#"before=MemoryInUse[];InputString["one"];first=MemoryInUse[];"#,
    r#"InputString["two"];second=MemoryInUse[];77"#,
);

fn prepared(script: &str, long: bool) -> Session {
    let mut s = session(&[("Key.rum", script), ("Outer.rum", r#"Get["Key`"]"#)]);
    s.register_builtin(BuiltinSpec::ordinary(
        "NativeGet",
        "Take the native file route.",
        |s, _, args| s.eval_get(args),
        MemoryGrowthContract::NonAmplifying,
    ));
    let suffix = if long { EXTRA / 2 } else { 0 };
    let tag = format!("a{}", "é".repeat(suffix));
    s.eval_request(&format!(r#"MessageName[Global`f,"{tag}"]="x""#))
        .unwrap();
    assert_eq!(s.inspect("f").unwrap().message_tags, [tag]);
    s
}

// Total, live keys and parked frames. Check both the maintained S and
// the independent occurrence arithmetic before comparing the two sessions.
fn row(s: &Session) -> [usize; 3] {
    let oracle = session_breakdown(s);
    let total = s.current_memory_proxy_bytes_for_test();
    assert_eq!(oracle.total(), Bytes::Exact(total));
    if s.current_memory_limit.is_some() {
        s.assert_maintained_memory_accounting();
        assert_eq!(s.checkpoint_memory_proxy_bytes(), Some(total));
    }
    let owner = |field: MemoryOwner| {
        let n = s.walked_memory_owner_bytes(field);
        assert_eq!(oracle.field(field.name()), Bytes::Exact(n));
        n
    };
    [
        total,
        owner(MemoryOwner::MessageDefinitions),
        owner(MemoryOwner::PendingSuspension),
    ]
}

fn delta<const N: usize>(short: [usize; N], long: [usize; N], units: [usize; N]) {
    for i in 0..N {
        assert_eq!(
            long[i],
            short[i] + units[i] * EXTRA,
            "column {i}, {short:?} -> {long:?}"
        );
    }
}

fn commit(file: &str, query: &str, armed: bool, long: bool) -> ([[usize; 3]; 4], [usize; 3]) {
    let mut s = prepared(file, long);
    let source = if armed {
        format!("MemoryConstrained[{query},{HIGH},blocked]")
    } else {
        query.to_owned()
    };
    let start = row(&s);
    suspended(s.eval_request(&source), "one");
    assert_eq!(s.current_memory_limit, armed.then_some(HIGH));
    let one = row(&s);
    suspended(s.resume_eval_request_with_input("ok"), "two");
    let two = row(&s);
    assert_eq!(
        s.resume_eval_request_with_input("ok").unwrap().value,
        Expr::small_integer(77)
    );
    let end = row(&s);
    let Expr::Call { args, .. } = s.eval_request("{before,first,second}").unwrap().value else {
        panic!("missing guest observations")
    };
    idle(&mut s);
    (
        [start, one, two, end],
        std::array::from_fn(|i| expr_as_non_negative_usize(&args[i]).unwrap()),
    )
}

#[test]
fn get_charges_each_captured_tag_once_until_commit() {
    let inner = format!("Block[{{f}},Block[{{f}},{BODY}]]");
    let get = r#"Get["Key`"]"#;
    for armed in [true, false] {
        // The outer Block detaches the only key before capture. The inner
        // case retains both an earlier copy and the original detached tag.
        for (file, query, live, parked) in [
            (BODY, r#"Block[{f},Get["Key`"]]"#, 0, 1),
            (BODY, get, 1, 1),
            (BODY, r#"NativeGet["Key`"]"#, 1, 1),
            (inner.as_str(), get, 0, 2),
            (BODY, r#"Get["Outer`"]"#, 1, 2),
        ] {
            let (short, active) = commit(file, query, armed, false);
            let (long, more) = commit(file, query, armed, true);
            eprintln!("{query} armed={armed} {live}+{parked} {short:?} -> {long:?}");
            delta(short[0], long[0], [1, 1, 0]);
            delta(short[3], long[3], [1, 1, 0]);
            for i in [1, 2] {
                delta(short[i], long[i], [live + parked, live, parked]);
            }
            delta(active, more, [live + parked; 3]);
        }
    }
}

#[test]
fn public_file_transfers_the_native_charge_to_the_rollback_frame() {
    let run = |long| {
        let mut s = prepared("MemoryInUse[]", long);
        let mut limits = s.resource_limits();
        limits.eval_memory_limit = Some(HIGH);
        s.set_resource_limits(limits);
        let result = s.eval_file_request("Key.rum").unwrap();
        let active = expr_as_non_negative_usize(&result.value).unwrap();
        let committed = row(&s);
        s.set_file_io(Some(FileIoProvider::new(Files(BTreeMap::from([(
            "Key.rum".into(),
            r#"InputString["batch"]"#.into(),
        )])))));
        let handle = s.request_cancel_handle();
        suspended(s.eval_file_request("Key.rum"), "batch");
        let wait = row(&s);
        handle.cancel();
        s.finish_cancelled_pending_evaluation_request().unwrap();
        idle(&mut s);
        (active, committed, wait, row(&s))
    };
    let a = run(false);
    let b = run(true);
    delta(a.1, b.1, [1, 1, 0]);
    delta(a.3, b.3, [1, 1, 0]);
    delta(a.2, b.2, [2, 1, 1]);
    assert_eq!(b.0, a.0 + 2 * EXTRA);
}

#[test]
fn restored_keys_are_live_until_a_script_opens_a_file() {
    let run = |long| {
        let mut source = session_with_test_control_builtins();
        // Keep each tag within the image's individual string bound. All
        // four belong to the same symbol but own distinct buffers.
        let suffix = "x".repeat(if long { EXTRA / 4 } else { 0 });
        for i in 0..4 {
            source
                .eval_request(&format!(r#"MessageName[Global`f,"m{i}{suffix}"]="v""#))
                .unwrap();
        }
        source.eval_request("f=11").unwrap();
        let image = source.encode_binary_snapshot().unwrap();
        let mut s = session_with_test_control_builtins()
            .import_binary_snapshot(&image)
            .unwrap();
        assert_eq!(s.inspect("f").unwrap().message_tags.len(), 4);
        s.set_file_io(Some(FileIoProvider::new(Files(BTreeMap::from([(
            "Key.rum".into(),
            r#"ClearAll[f];InputString["restore"]"#.into(),
        )])))));
        let start = row(&s);
        let q = format!(r#"MemoryConstrained[Get["Key`"],{HIGH}]"#);
        let handle = s.request_cancel_handle();
        suspended(s.eval_snapshot_restore_request(&q), "restore");
        let parked = row(&s);
        handle.cancel();
        s.finish_cancelled_pending_evaluation_request().unwrap();
        idle(&mut s);
        let restored = row(&s);
        let failure = s.restore_snapshot_request(&q).unwrap_err();
        assert!(
            matches!(failure.error, SessionRequestError::Other { ref message }
            if message == "snapshot restore unexpectedly requested input")
        );
        idle(&mut s);
        assert_eq!(s.inspect("f").unwrap().message_tags.len(), 4);
        [start, parked, restored, row(&s)]
    };
    let short = run(false);
    let long = run(true);
    for i in [0, 2, 3] {
        delta(short[i], long[i], [1, 1, 0]);
    }
    delta(short[1], long[1], [1, 0, 1]);
}

#[test]
fn late_ceiling_refuses_the_first_effect_on_wake() {
    let run = |long, limit| {
        let file = format!(
            r#"InputString["one"];atWake=MemoryInUse[];MemoryConstrained[marker=1,{limit},blocked]"#
        );
        let mut s = prepared(&file, long);
        suspended(s.eval_request(r#"Get["Key`"]"#), "one");
        let result = s.resume_eval_request_with_input("ok").unwrap();
        let marker = s.eval_request("marker").unwrap().value;
        let sample = s.eval_request("atWake").unwrap().value;
        (
            expr_as_non_negative_usize(&sample).unwrap(),
            (result.value, marker),
        )
    };
    let limit = run(false, HIGH).0.next_multiple_of(4096) + 3 * EXTRA / 2;
    let allowed = (Expr::small_integer(1), Expr::small_integer(1));
    assert_eq!(run(false, limit).1, allowed);
    assert_eq!(run(true, limit + EXTRA).1, allowed);
    assert_eq!(
        run(true, limit).1,
        (Expr::symbol("blocked"), Expr::small_integer(0))
    );
}

#[test]
fn restored_limit_sees_files_opened_or_closed_between_waits() {
    let run = |long, add| {
        let armed = r#"MemoryConstrained[InputString["one"],100000000]"#;
        let plain = r#"InputString["two"]"#;
        let get = r#"Get["Key`"]"#;
        let (outer, inner) = if add {
            (format!("{armed};{get};77"), plain)
        } else {
            (format!("{get};{plain};77"), armed)
        };
        let mut s = prepared("", long);
        s.set_file_io(Some(FileIoProvider::new(Files(BTreeMap::from([
            ("Outer.rum".into(), outer),
            ("Key.rum".into(), inner.into()),
        ])))));
        suspended(s.eval_request(r#"Get["Outer`"]"#), "one");
        let first = row(&s);
        suspended(s.resume_eval_request_with_input("ok"), "two");
        // The guest left MemoryConstrained. The host sees the displaced
        // limit again and must be able to admit against the new queue.
        assert_eq!(s.current_memory_limit, Some(HIGH));
        let second = row(&s);
        let result = s.resume_eval_request_with_input("ok").unwrap();
        assert_eq!(result.value, Expr::small_integer(77));
        idle(&mut s);
        [first, second, row(&s)]
    };
    for (add, counts) in [(true, [1, 2, 0]), (false, [2, 1, 0])] {
        let a = run(false, add);
        let b = run(true, add);
        for (i, copies) in counts.into_iter().enumerate() {
            delta(a[i], b[i], [1 + copies, 1, copies]);
        }
    }
}
