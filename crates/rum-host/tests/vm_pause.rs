#![cfg(feature = "suspension-vm")]

use rum_host::{Capability, CapabilityPolicy, HostEvalOutcome, HostSession, HostVmOutcome};

#[test]
fn host_breakpoint_steps_one_opcode_without_interactive_capability() {
    let mut vm = HostSession::builder()
        .with_capability_policy(CapabilityPolicy::allow([Capability::Pure]))
        .build_suspension_vm();
    vm.pause_handle().request_pause();
    assert!(matches!(vm.eval("1 + 2"), HostVmOutcome::Paused { .. }));
    assert!(matches!(
        vm.resume_with_input("wrong channel"),
        HostVmOutcome::Evaluation(HostEvalOutcome::Failure(_))
    ));
    // Two Push instructions, then Plus completes the root block.
    assert!(matches!(vm.step(), HostVmOutcome::Paused { .. }));
    assert!(matches!(vm.step(), HostVmOutcome::Paused { .. }));
    assert!(
        matches!(vm.step(), HostVmOutcome::Evaluation(HostEvalOutcome::Success(s)) if s.value.text == "3")
    );
    assert!(
        matches!(vm.eval("InputString[]"), HostVmOutcome::Evaluation(HostEvalOutcome::Success(s)) if s.value.text == "$Failed")
    );
}
