//! Whole native records for the completed-segment lifecycle in docs/dev/profiling.md.
use crate::oracle::{
    descriptors::{Fixture, Pause},
    support::{observe, session},
};
use rum_runtime::RuntimeInputKind;

#[test]
fn completed_segments_preserve_whole_native_rows() {
    // Profiling flags are process settings; isolate them without mutating the
    // environment shared by the other tests in this binary.
    if std::env::var_os("RUM_COMPLETED_SEGMENTS_CHILD").is_none() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.args([
            "--exact",
            "completed_segments::completed_segments_preserve_whole_native_rows",
            "--nocapture",
        ]);
        for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("RUM_PROFILE_")) {
            child.env_remove(name);
        }
        child.env("RUM_COMPLETED_SEGMENTS_CHILD", "1");
        child.env("RUM_PROFILE_EVALUATION_CACHE_INCREMENTAL", "0");
        for flag in [
            "LEXICAL_SUBSTITUTION",
            "BUILTIN_TIMING",
            "DEFINITION_RULE_TIMING",
            "RULE_RHS_TIMING",
            "EVALUATION_CACHE",
        ] {
            child.env(format!("RUM_PROFILE_{flag}"), "1");
        }
        assert!(child.status().unwrap().success());
        return;
    }

    for (name, source, setup, prompts, answers) in [
        (
            "direct.prep",
            "c11f[Input[\"rule\"]]",
            "log={};c11f[83]:=89;",
            &["rule"][..],
            &["83"][..],
        ),
        (
            "direct.two",
            "c11f[Input[\"rule\"]]",
            "log={};c11f[83]:=Input[\"finish\"];",
            &["rule", "finish"][..],
            &["83", "89"][..],
        ),
        (
            "replace.two",
            "ReplaceAll[c11f[1],1:>Input[\"rule\"]]",
            "log={};c11f[83]:=Input[\"finish\"];",
            &["rule", "finish"][..],
            &["83", "89"][..],
        ),
        (
            "unheld.two",
            "ReplaceAllUnheld[c11f[1],1:>Input[\"rule\"]]",
            "log={};c11f[83]:=Input[\"finish\"];",
            &["rule", "finish"][..],
            &["83", "89"][..],
        ),
    ] {
        let mut fixture = Fixture::new(name, source);
        fixture.setup = setup.into();
        assert_eq!(prompts.len(), answers.len(), "{name}: planned answers");
        fixture.pauses = prompts
            .iter()
            .zip(answers)
            .map(|(&prompt, &answer)| Pause {
                prompt: prompt.into(),
                kind: RuntimeInputKind::Input,
                answer: answer.into(),
            })
            .collect();
        let [(direct, direct_rows), (paused, paused_rows)] = [true, false].map(|queued| {
            let (run, rows) = fixture.native_profile(queued, session::new).unwrap();
            assert!(run.output.is_ok(), "{name} queued={queued}");
            for family in ["Runtime {", "Builtin {", "Definition {"] {
                assert!(
                    rows.iter()
                        .any(|(key, row)| key.starts_with(family) && row[0] > 0),
                    "{name} queued={queued}: missing nonempty {family}"
                );
            }
            for phase in [
                "prepare_arguments.total",
                "definition.rhs.total",
                "evaluate.total",
            ] {
                assert!(
                    rows.iter()
                        .any(|(key, row)| key.contains(phase) && row[0] > 0),
                    "{name} queued={queued}: missing nonempty {phase}"
                );
            }
            let observation = observe::Observation::from_output(&run.output);
            (observation, rows)
        });
        assert!(
            direct_rows.len() > 3 && direct_rows.iter().map(|(_, row)| row[0]).sum::<u64>() > 3
        );
        assert_eq!(
            paused_rows, direct_rows,
            "{name}: complete native ten-field rows"
        );
        observe::compare(&paused, &direct).unwrap();
        if session::force_requested() {
            for ((key, expected), (_, actual)) in direct_rows.iter().zip(&paused_rows) {
                eprintln!("COMPLETED VM ROW {name} {key} direct={expected:?} paused={actual:?}");
            }
        }
        eprintln!(
            "COMPLETED SEGMENT ROWS PASS case={name} whole_native_rows=SAME nonempty_families=Runtime,Builtin,Definition rows={}",
            direct_rows.len()
        );
    }
}
