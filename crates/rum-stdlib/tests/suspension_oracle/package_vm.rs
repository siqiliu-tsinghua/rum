#[test]
fn original_package_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C6 package",
        rum_runtime::kernel_api::VM_PACKAGE_FAMILY,
        include_str!("inventory/vm-package-c6.tsv"),
        (4, 5, 5, 25),
    );
}

#[test]
fn original_retirement_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C6 retirement",
        rum_runtime::kernel_api::VM_RETIREMENT_FAMILY,
        include_str!("inventory/vm-retirement-c6.tsv"),
        (3, 9, 11, 40),
    );
}

#[test]
fn traced_package_and_retirement_descriptors_agree_at_each_pause() {
    use super::descriptors::{Checks, Variant, accept};
    use rum_runtime::kernel_api::{VM_PACKAGE_FAMILY, VM_RETIREMENT_FAMILY};
    let mut count = 0;
    for d in super::fixtures::primary::descriptors() {
        let (head, _) = d.entry.split_once('.').unwrap();
        if !VM_PACKAGE_FAMILY.contains(&head) && !VM_RETIREMENT_FAMILY.contains(&head) {
            continue;
        }
        let mut f = (d.factory)(d.entry, Variant::Middle);
        f.pause_trace = None;
        f.trace_replay = true;
        f.breakpoint = false;
        let direct = accept(&f, Checks::ALL).unwrap_or_else(|e| panic!("direct {}: {e:?}", d.id));
        f.breakpoint = true;
        let vm = accept(&f, Checks::ALL).unwrap_or_else(|e| panic!("VM {}: {e:?}", d.id));
        assert_eq!(direct.pauses.len(), vm.pauses.len(), "{}", d.id);
        for (w, v) in direct
            .pauses
            .iter()
            .chain([&direct.observation])
            .zip(vm.pauses.iter().chain([&vm.observation]))
        {
            for i in 0..w.trace.len().max(v.trace.len()) {
                assert_eq!(w.trace.get(i), v.trace.get(i), "{} trace event {i}", d.id);
            }
            assert_eq!(w, v, "{}", d.id);
        }
        assert_eq!(
            (direct.projections, direct.log),
            (vm.projections, vm.log),
            "{}",
            d.id
        );
        count += 1;
    }
    assert_eq!(count, 16);
    println!(
        "C6 traced descriptors={count} completion_runs={} PASS",
        count * 4
    );
}

#[test]
fn nested_file_cursor_survives_instruction_steps_and_cancellation() {
    use super::support::{files, session};
    use rum_runtime::{EvalTerminationReason, SessionRequestError};
    let files = [
        ("/oracle/outer.rum".into(), "Begin[\"NestedLoad`\"]\nGet[\"/oracle/inner.rum\"]\nEnd[]\nGlobal`log".into()),
        ("/oracle/inner.rum".into(), "Print[$InputFileName]\nAppendTo[Global`log,$InputFileName]\nAppendTo[Global`log,$Context]".into()),
    ];
    let source = r#"Get["/oracle/outer.rum"]"#;
    let mut direct = session::new();
    files::configure_memory(&mut direct, &files);
    let expected = direct.eval_request(source).unwrap();
    assert_eq!(
        expected.value.to_string(),
        r#"List["/oracle/inner.rum", "NestedLoad`"]"#
    );
    for cancel in [false, true] {
        let mut vm = session::new();
        files::configure_memory(&mut vm, &files);
        vm.vm_pause_handle().unwrap().request_pause();
        let mut result = vm.eval_request(source);
        let mut steps = 0;
        while result
            .as_ref()
            .is_err_and(|e| e.error == SessionRequestError::Paused)
        {
            assert!(vm.pending_input_request().is_none());
            assert!(steps < 128, "file cursor failed to make progress");
            // This is a debugger stop after entering the nested file.
            if cancel
                && result
                    .as_ref()
                    .is_err_and(|e| e.prints.iter().any(|p| p == "/oracle/inner.rum"))
            {
                vm.request_cancel_handle().cancel();
                break;
            }
            result = vm.resume_paused_vm_request(true);
            steps += 1;
        }
        if cancel {
            let cancelled = vm
                .finish_cancelled_pending_evaluation_request()
                .unwrap()
                .unwrap();
            assert_eq!(
                cancelled.termination,
                Some(EvalTerminationReason::Cancelled)
            );
            assert_eq!(
                vm.eval_request("Global`log").unwrap().value.to_string(),
                "List[]"
            );
        } else {
            assert_eq!(result.unwrap(), expected);
        }
        assert!(steps > 2);
        assert_eq!(
            vm.eval_request("$InputFileName").unwrap().value.to_string(),
            "\"\""
        );
        assert_eq!(
            vm.eval_request("$Context").unwrap().value.to_string(),
            "\"Global`\""
        );
    }
}

#[test]
fn c6_capabilities_argument_order_and_late_declared_heads_match() {
    use super::support::{files, observe::Observation, session};
    use rum_runtime::{Capability, CapabilityPolicy};
    let mut views = Vec::new();
    for breakpoint in [false, true] {
        let mut s = session::new();
        files::configure_memory(
            &mut s,
            &[(
                "/oracle/Late.rum".into(),
                "BeginPackage[\"Late`\"]\nLate`f[x_]:=x+2\nEndPackage[]".into(),
            )],
        );
        let result = super::support::drive::start(
            &mut s,
            r#"DeclarePackage["Late`",{"f"}];Late`f[5]"#,
            breakpoint,
        );
        assert_eq!(result.as_ref().unwrap().value.to_string(), "7");
        let mut view = vec![Observation::from_output(&result)];
        s.set_capability_policy(CapabilityPolicy::allow([
            Capability::Pure,
            Capability::Diagnostic,
        ]));
        for source in [
            r#"Get[(AppendTo[Global`log,1];"denied.rum")]"#,
            r#"Needs[(AppendTo[Global`log,2];"Denied`")]"#,
            r#"BeginPackage["NoDependencies`",{"Denied`"}]"#,
            r#"Monitor[(AppendTo[Global`log,3];73),0]"#,
            r#"RestoreSealedReferences["Denied`",HoldComplete[AppendTo[Global`log,4]]]"#,
            r#"ValueQ[(AppendTo[Global`log,5];Get["denied.rum"])]"#,
            "{Global`log,$Context,$Packages}",
        ] {
            view.push(Observation::from_output(&super::support::drive::start(
                &mut s, source, breakpoint,
            )));
        }
        assert_eq!(
            s.eval_request("Global`log").unwrap().value.to_string(),
            "List[1, 2, 3]"
        );
        assert!(s.pending_input_request().is_none());
        // Check the fixed D1 answers as well as delivery equality. A
        // denial in the wrong phase could preserve the log but change
        // which operation reported the error.
        let needs = (
            "General",
            "sandbox",
            "Needs is not permitted in this sandbox.",
        );
        let restore = (
            "RestoreSealedReferences",
            "mode",
            "RestoreSealedReferences is only valid inside a snapshot restore.",
        );
        let expected = [
            ("7", None, None),
            (
                "$Failed",
                Some((
                    "General",
                    "sandbox",
                    "Get is not permitted in this sandbox.",
                )),
                None,
            ),
            ("$Failed", Some(needs), None),
            ("$Failed", Some(needs), None),
            ("73", None, Some("0")),
            ("$Failed", Some(restore), None),
            ("True", None, None),
            (
                r#"List[List[1, 2, 3], "Global`", List["Late`"]]"#,
                None,
                None,
            ),
        ];
        assert_eq!(view.len(), expected.len());
        for (observation, (answer, diagnostic, printed)) in view.iter().zip(expected) {
            assert_eq!(
                observation
                    .value
                    .as_ref()
                    .map(ToString::to_string)
                    .as_deref(),
                Some(answer)
            );
            assert!(observation.error.is_none() && observation.termination.is_none());
            assert!(observation.trace.is_empty());
            assert!(observation.prints.iter().map(String::as_str).eq(printed));
            assert!(
                observation
                    .messages
                    .iter()
                    .map(|m| (m.symbol.as_str(), m.tag.as_str(), m.text.as_str()))
                    .eq(diagnostic)
            );
        }
        views.push(view);
    }
    assert_eq!(views[0], views[1]);
}
