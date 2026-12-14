use super::*;
use crate::runtime::{
    native_stack_guard::NativeStackEntry, profiling::logical::test_support, vm::machine::Machine,
};

fn plan_bytes(m: &mut Machine) {
    let before = m.payload_bytes();
    let plan = m.program.profile.as_mut().unwrap();
    let outer = plan.sites.capacity();
    plan.sites.reserve_exact(outer + 17);
    let added = (plan.sites.capacity() - outer) * size_of::<Vec<Range>>();
    assert!(added > 0);
    assert_eq!(m.payload_bytes(), before + added, "profile block capacity");

    let before = m.payload_bytes();
    let sites = &mut m.program.profile.as_mut().unwrap().sites[m.program.entry];
    assert!(sites.iter().any(|(_, _, s)| matches!(s, Site::Argument)));
    let old = sites.capacity();
    sites.reserve_exact(old + 29);
    let extra = (sites.capacity() - old) * size_of::<Range>();
    assert!(extra > 0);
    assert_eq!(m.payload_bytes(), before + extra, "profile range capacity");
}

#[test]
fn active_code_and_two_parked_profile_buffers_are_owned_once() {
    let _enabled = test_support::enabled();
    let _entry = NativeStackEntry::enter();
    let mut s = Session::new_suspension_vm();
    let input = s
        .lower_text(r#"{11,InputString["a"],InputString["b"]}"#)
        .unwrap();
    let mut m = Machine::new(&s, input).unwrap();
    plan_bytes(&mut m);
    let mut owner = None;
    for (prompt, answer) in [("a", "one"), ("b", "two")] {
        assert!(
            matches!(m.run_until_input(&mut s),Err(EvalError::InputRequired {request}) if request.prompt==prompt)
        );
        assert_eq!(test_support::active(), 0);
        let bytes = m.payload_bytes();
        let mut held = m.take_profile().unwrap();
        let root = &held.0[0].record;
        let identity = (root.epoch.id, root.record);
        assert_eq!(
            *owner.get_or_insert(identity),
            identity,
            "new root on second wait"
        );
        let without = m.payload_bytes();
        assert_eq!(
            bytes,
            without + size_of::<Parked>() + held.0.capacity() * size_of::<Saved>(),
            "parked profile capacity"
        );
        held.0.reserve_exact(held.0.capacity() + 19);
        let actual = held.0.capacity();
        assert!(actual > held.0.len());
        m.state.as_mut().unwrap().profile = Some(held);
        assert_eq!(
            m.payload_bytes(),
            without + size_of::<Parked>() + actual * size_of::<Saved>(),
            "spare parked capacity"
        );
        plan_bytes(&mut m);
        m.values
            .push(s.resume_suspended_evaluation(answer).unwrap());
    }
    let done = m.run_until_input(&mut s).unwrap();
    assert_eq!(done, s.lower_text(r#"{11,"one","two"}"#).unwrap());
    assert!(m.take_profile().is_none());
    assert!(m.frames.is_empty());
    assert_eq!(test_support::active(), 0);
    Session::logical_profile_test_assert_quiescent();
}
