use super::*;
use crate::runtime::{SessionRequestError, TraceEvent};

#[derive(Debug, Default, PartialEq, Eq)]
struct Observation {
    charges: Vec<usize>,
    trace: Vec<TraceEvent>,
    code: Vec<(Position, usize, usize)>,
}

fn switch_mode(force_code: bool, mode: &'static str, stage: usize) -> Observation {
    let mut s = session(true);
    s.eval_request("g:=123/;True").unwrap();
    let mut reads = 0;
    let mut changed = false;
    let (mut observed, result) = watch(
        move |o: &mut Observation, m, s| {
            if force_code {
                m.program.scalar_headroom = 0;
            }
            let pos = position(m, g());
            if pos.is_some_and(|(p, _)| p.stage() == 0) {
                reads += 1;
            }
            if reads == 2 {
                if changed {
                    o.charges.push(s.engine.active_bytes());
                    if let Some((p, compact)) = pos {
                        assert!(!compact, "{mode} must materialize before its next turn");
                        let block = &m.program.blocks[p.block];
                        o.code
                            .push((p, block.code.capacity(), block.completions.capacity()));
                    }
                } else if let Some((p, compact)) = pos {
                    if p.stage() == stage {
                        assert_eq!(compact, !force_code);
                        match mode {
                            "meter" => {
                                s.current_memory_limit = Some(usize::MAX);
                                s.note_accounting_arm();
                            }
                            "time" => {
                                s.current_time_deadline = Some(
                                    std::time::Instant::now() + std::time::Duration::from_secs(60),
                                );
                            }
                            "trace" => {
                                s.tracing_enabled = true;
                                m.program.tracing = true;
                            }
                            "profile" => {
                                m.program.profile = Some(Box::default());
                            }
                            _ => panic!("unknown observation"),
                        }
                        changed = true;
                    }
                }
            }
            Ok(())
        },
        || s.eval_request("{17,g,g}"),
    );
    let response = result.unwrap();
    observed.trace = response.trace;
    assert_eq!(response.value, s.lower_text("{17,123,123}").unwrap());
    assert!(!observed.charges.is_empty());
    if mode == "meter" {
        assert!(observed.charges[0] > size_of::<Machine>());
    }
    observed
}

#[test]
fn newly_armed_meter_trace_and_profile_materialize_at_each_current_phase() {
    for mode in ["meter", "time", "trace", "profile"] {
        for stage in 0..3 {
            assert_eq!(
                switch_mode(true, mode, stage),
                switch_mode(false, mode, stage),
                "{mode} stage {stage}"
            );
        }
    }
}

#[test]
fn resuming_on_a_smaller_thread_recalibrates_the_emitter() {
    fn record(entries: &mut Vec<bool>, m: &mut Machine, _: &mut Session) -> Result<(), EvalError> {
        if let Some((p, compact)) = position(m, g()) {
            if p.stage() == 0 {
                entries.push(compact);
            }
        }
        Ok(())
    }

    let session = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(|| {
            let mut s = session(true);
            s.set_native_stack_limit(8 << 20);
            s.eval_request("g:=123/;True").unwrap();
            let (entries, result) = watch(record, || {
                s.eval_request(r#"{g,g,InputString["next"],g,g}"#)
            });
            assert!(matches!(
                result.unwrap_err().error,
                SessionRequestError::InputRequired { .. }
            ));
            assert_eq!(entries, [false, true]);
            s
        })
        .unwrap()
        .join()
        .unwrap();
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let mut s = session;
            s.set_native_stack_limit(1 << 20);
            let (entries, result) = watch(record, || s.resume_eval_request_with_input("ok"));
            assert_eq!(
                result.unwrap().value,
                s.lower_text(r#"{123,123,"ok",123,123}"#).unwrap()
            );
            assert_eq!(entries, [false, true]);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn observed_entries_and_smaller_emitter_headroom_use_ordinary_code() {
    let _entry = NativeStackEntry::enter();
    for mode in ["meter", "trace", "profile", "stack"] {
        let mut s = session(true);
        s.eval_request("g:=123/;True").unwrap();
        let expr = s.lower_text("{g,g,g,g}").unwrap();
        let mut m = Machine::new(&s, expr).unwrap();
        let (arms, result) = watch(
            move |arms: &mut Vec<bool>, m, s| {
                if matches!(m.frames.last(),Some(Frame::Scope(f)) if matches!(f.phase,ScopePhase::ScalarGuard(..)))
                    && arms.len() == 2
                {
                    match mode {
                        "meter" => {
                            s.current_memory_limit = Some(usize::MAX);
                            s.note_accounting_arm();
                        }
                        "trace" => s.tracing_enabled = true,
                        "profile" => m.program.profile = Some(Box::default()),
                        _ => s.set_native_stack_limit(s.resource_limits.native_stack_limit / 2),
                    }
                }
                if let Some((p, compact)) = position(m, g()) {
                    if p.stage() == 0 {
                        arms.push(compact);
                    }
                }
                Ok(())
            },
            || m.run_until_input(&mut s),
        );
        assert_eq!(result.unwrap(), s.lower_text("{123,123,123,123}").unwrap());
        assert_eq!(arms, [false, true, false, mode == "stack"], "{mode}");
    }
}

#[test]
fn parked_push_and_guard_snapshot_have_ordinary_roots_and_charges() {
    use crate::runtime::debug_tools::resources::{MemoryOwner, vm_payload_bytes};

    let mut charges = Vec::new();
    for force_code in [true, false] {
        let mut s = session(true);
        s.eval_request("g:=123/;True").unwrap();
        let mut entries = 0;
        let (_, stopped) = watch(
            move |_: &mut (), m, s| {
                if force_code {
                    m.program.scalar_headroom = 0;
                }
                if let Some((pos, compact)) = position(m, g()) {
                    if pos.stage() == 0 {
                        entries += 1;
                        if entries == 2 {
                            assert_eq!(compact, !force_code);
                            s.vm_pause_handle().unwrap().request_pause();
                        }
                    }
                }
                Ok(())
            },
            || s.eval_request("{17,g,g}"),
        );
        assert_eq!(stopped.unwrap_err().error, SessionRequestError::Paused);
        s.current_memory_limit = Some(usize::MAX);
        s.note_accounting_arm();
        s.assert_maintained_memory_accounting();
        charges.push(s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension));
        assert_eq!(
            s.resume_paused_vm_request(false).unwrap().value,
            s.lower_text("{17,123,123}").unwrap()
        );
        assert_eq!(
            s.walked_memory_owner_bytes(MemoryOwner::PendingSuspension),
            0
        );
    }
    assert!(charges[0] > size_of::<Machine>());
    assert_eq!(
        charges[0], charges[1],
        "parked scalar root and backing capacity charge"
    );
    let _entry = NativeStackEntry::enter();
    let mut s = session(true);
    s.eval_request(r#"g:=123/;(InputString["guard"];True)"#)
        .unwrap();
    let expr = s.lower_text("g").unwrap();
    let mut m = Machine::new(&s, expr).unwrap();
    assert!(matches!(
        m.run_until_input(&mut s),
        Err(EvalError::InputRequired { .. })
    ));
    let mut guards = 0;
    for frame in &m.frames {
        if let Frame::Scope(f) = frame {
            if let ScopePhase::ScalarGuard(name, body, guard) = &f.phase {
                guards += 1;
                let old = Scope {
                    base: f.base,
                    pending: f.pending.clone(),
                    phase: ScopePhase::OwnGuard(
                        *name,
                        body.clone(),
                        vec![(**guard).clone()].into(),
                        1,
                    ),
                };
                let mut inline = Roots::default();
                let mut ordinary = Roots::default();
                f.trace_roots(&mut inline);
                old.trace_roots(&mut ordinary);
                assert_eq!(inline, ordinary);
                let compact = vm_payload_bytes(|v| {
                    f.trace_roots(v);
                    f.visit_capacity(v);
                });
                let ordinary = vm_payload_bytes(|v| {
                    old.trace_roots(v);
                    old.visit_capacity(v);
                });
                // The compact scalar phase stores its snapshot inline and
                // owns no SharedArgs allocation. The ordinary route's owner
                // header is the only difference; every other byte must agree.
                assert_eq!(
                    compact
                        + 2 * std::mem::size_of::<usize>()
                        + std::mem::size_of::<Vec<rum_core::Expr>>(),
                    ordinary,
                    "compact parks the ordinary roots; it omits only the replaced owner header"
                );
            }
        }
    }
    assert_eq!(guards, 1);
    m.values.push(s.resume_suspended_evaluation("yes").unwrap());
    assert_eq!(m.run_until_input(&mut s).unwrap(), Expr::small_integer(123));
    println!(
        "parked scalar bytes ordinary={} compact={}",
        charges[0], charges[1]
    );
}
