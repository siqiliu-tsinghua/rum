use super::success;
use rum_host::{HostSession, HostTyped};

pub(super) const SOWN_LIST_LEN: usize = 2_000;

pub(super) struct Growth {
    before: i64,
    bytes: i64,
}

fn integer_value(session: &mut HostSession, source: &str) -> i64 {
    let result = success(session, source);
    match result.value.typed {
        HostTyped::Integer(value) => value,
        other => panic!("expected integer for {source:?}, got {other:?}"),
    }
}

pub(super) fn growth(session: &mut HostSession, run: impl FnOnce(&mut HostSession)) -> Growth {
    let before = integer_value(session, "MemoryInUse[]");
    run(session);
    let after = integer_value(session, "MemoryInUse[]");
    Growth {
        before,
        bytes: after - before,
    }
}

pub(super) fn assert_released(
    label: &str,
    abandoned: Growth,
    without_reap: Growth,
    mut completed_session: HostSession,
) {
    let completed = growth(&mut completed_session, |session| {
        let result = success(session, &format!("Reap[Sow[Range[{SOWN_LIST_LEN}]]; 1]"));
        assert_eq!(result.termination, None);
    });
    assert_eq!(abandoned.before, without_reap.before, "{label} baseline");
    assert_eq!(abandoned.before, completed.before, "{label} baseline");
    let payload = integer_value(
        &mut completed_session,
        &format!("ByteCount[Range[{SOWN_LIST_LEN}]]"),
    );
    println!(
        "{label}=before:{},abandoned:{},without_reap:{},completed:{},payload:{payload}",
        abandoned.before, abandoned.bytes, without_reap.bytes, completed.bytes
    );

    // The worklist, evaluation stack and monitor or cancellation bookkeeping
    // also grow without Reap. Only the empty Reap scope slots should remain
    // above that baseline, exactly as after normal completion.
    assert_eq!(
        abandoned.bytes - without_reap.bytes,
        completed.bytes,
        "{label} retained a different Reap charge after abandonment"
    );
    // Even if both paths retain the same list, neither may keep a whole payload.
    assert!(
        abandoned.bytes < payload && completed.bytes < payload,
        "{label} grew by at least one payload"
    );
}

#[test]
fn memory_in_use_charges_the_sown_list_only_while_reap_is_live() {
    let sample = |n: usize| {
        let mut session = HostSession::new();
        let live = integer_value(
            &mut session,
            &format!("First[Reap[Sow[Range[{n}]]; MemoryInUse[]]]"),
        );
        let after = integer_value(&mut session, "MemoryInUse[]");
        let payload = integer_value(&mut session, &format!("ByteCount[Range[{n}]]"));
        (live, after, payload)
    };
    let (empty_live, empty_after, empty_payload) = sample(0);
    let (live, after, payload) = sample(SOWN_LIST_LEN);
    // Each small integer contributes one Expr slot. The list may have spare slots.
    assert!(payload - empty_payload >= (SOWN_LIST_LEN * size_of::<rum_core::Expr>()) as i64);
    assert_eq!(live - empty_live, payload - empty_payload);
    assert_eq!(after, empty_after);
}
