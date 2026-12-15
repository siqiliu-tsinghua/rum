use super::*;
use crate::runtime::SessionRequestError;

#[derive(Debug, PartialEq, Eq)]
struct Turn {
    pos: Option<Position>,
    roots: Roots,
    keys: Roots,
    values: Vec<Expr>,
    mark: (usize, usize),
    temps: Vec<(usize, usize, usize)>,
}

fn owner_turns(force_code: bool) -> Vec<Turn> {
    let _entry = NativeStackEntry::enter();
    let mut s = session(true);
    s.eval_request("g:=123/;True").unwrap();
    let expr = s.lower_text("{17,g,g}").unwrap();
    let mut m = Machine::new(&s, expr).unwrap();
    // Give the caller a nonzero block ordinal and a live definition. Keep a
    // real parent temporary so a premature release is visible before it runs.
    let lhs = s.lower_text("parent[0]").unwrap();
    m.program
        .definition(&s, &lhs, &Expr::small_integer(9), None)
        .unwrap();
    let callee = s.lower_text("{17,g,g}").unwrap();
    let code = m
        .program
        .temporary_code(&s, callee, 0, false, None)
        .unwrap();
    m.replace_frames(vec![Frame::Code(code)]);
    let before = m.program.watermark();
    let parents = m.program.temporaries.clone();
    let child_lhs = s.lower_text("child[0]").unwrap();
    let mut reads = 0;
    let mut after = false;
    let (turns, result) = watch(
        move |turns: &mut Vec<Turn>, m, s| {
            if force_code {
                m.program.scalar_headroom = 0;
            }
            let pos = position(m, g());
            if pos.is_some_and(|(p, _)| p.stage() == 0) {
                reads += 1;
            }
            if reads != 2 || pos.is_none() && !after {
                return Ok(());
            }
            let mut roots = Roots::default();
            if let Some((p, compact)) = pos {
                assert_eq!(compact, !force_code);
                assert!(p.catch_return);
                let b = &m.program.blocks[p.block];
                assert_eq!(b.is_empty(), compact);
                b.trace_roots(&mut roots);
                m.frames.last().unwrap().trace_roots(&mut roots);
                assert_eq!(
                    roots.exprs,
                    [Expr::small_integer(123), Expr::Atom(Atom::Symbol(g()))]
                );
                assert!(roots.symbols.is_empty());
                assert_eq!(
                    m.program.temporaries.last(),
                    Some(&(p.block, before.0, before.1))
                );
                assert_eq!(p.block, before.0);
                if p.stage() == 1 {
                    // A later child must allocate above the reservation. Only its
                    // owner may release it. The RHS then owns this new definition.
                    m.program
                        .definition(s, &child_lhs, &Expr::small_integer(31), None)?;
                    let child = m.program.temporary_code(
                        s,
                        Expr::small_integer(42),
                        p.base + 1,
                        false,
                        None,
                    )?;
                    let top = m.program.watermark();
                    m.program.release_block(p.block);
                    assert_eq!(m.program.watermark(), top);
                    m.program.release_block(child.block);
                }
                after = p.stage() == 2;
            } else {
                after = false;
                assert_eq!(
                    m.program.watermark(),
                    before,
                    "parent block and definition watermark at RHS return"
                );
                assert_eq!(m.program.temporaries, parents);
            }
            let mut keys = Roots::default();
            m.active_evaluations.trace_roots(&mut keys);
            let symbol = Expr::Atom(Atom::Symbol(g()));
            if pos.is_some() {
                assert_eq!(keys.exprs, [symbol.clone()], "cycle key at active RHS");
                assert!(
                    matches!(
                        m.active_evaluations
                            .enter(m.frames.len(), s.evaluation_epoch, symbol),
                        Err(EvalError::EvaluationCycleDetected { .. })
                    ),
                    "key must match the live entry epoch"
                );
            } else {
                assert!(keys.exprs.is_empty(), "key escaped RHS return");
            }
            turns.push(Turn {
                pos: pos.map(|(p, _)| p),
                roots,
                keys,
                values: m.values.clone(),
                mark: m.program.watermark(),
                temps: m.program.temporaries.clone(),
            });
            Ok(())
        },
        || m.run_until_input(&mut s),
    );
    assert_eq!(result.unwrap(), s.lower_text("{17,123,123}").unwrap());
    assert_eq!(
        turns
            .iter()
            .map(|t| t.pos.map(Position::stage))
            .collect::<Vec<_>>(),
        [Some(0), Some(1), Some(2), None],
        "Push, symbol completion, return, caller"
    );
    turns
}

#[test]
fn turn_roots_cycle_key_and_parent_watermarks_agree_with_ordinary_code() {
    let ordinary = owner_turns(true);
    let compact = owner_turns(false);
    assert_eq!(compact, ordinary);
    for turn in compact {
        println!(
            "pc/completion={:?} values={} roots={} keys={} mark={:?} temporaries={:?}",
            turn.pos.map(|p| (p.pc, p.completion)),
            turn.values.len(),
            turn.roots.exprs.len(),
            turn.keys.exprs.len(),
            turn.mark,
            turn.temps
        );
    }
}

#[test]
fn injected_return_uses_the_captured_catch_and_truncates_to_base() {
    let mut s = session(true);
    s.eval_request("g:=123/;True").unwrap();
    let (hits, outcome) = watch(
        |hits: &mut usize, m, s| {
            if position(m, g()).is_some_and(|(p, compact)| compact && p.stage() == 1) {
                *hits += 1;
                // Change the live catch bit after entry. The active frame owns the old bit.
                s.store_immediate_symbol_own_value(g(), Expr::small_integer(8));
                return Err(EvalError::Return {
                    value: Expr::small_integer(77),
                });
            }
            Ok(())
        },
        || s.eval_request("{17,g,g,g}"),
    );
    assert_eq!(hits, 1);
    assert_eq!(
        outcome.unwrap().value,
        s.lower_text("{17,123,77,8}").unwrap()
    );
}

#[test]
fn injected_fault_releases_the_interval_and_runs_inner_cleanup_first() {
    let _entry = NativeStackEntry::enter();
    let mut s = session(true);
    s.eval_request("g:=123/;True; log=0").unwrap();
    let expr = s
        .lower_text("WithCleanup[WithCleanup[{g,g},log=10*log+1],log=10*log+2]")
        .unwrap();
    let mut m = Machine::new(&s, expr).unwrap();
    let mark = m.program.watermark();
    let (hits, outcome) = watch(
        |hits: &mut usize, m, _| {
            if position(m, g()).is_some_and(|(p, compact)| compact && p.stage() == 2) {
                *hits += 1;
                return Err(error("injected scalar fault"));
            }
            Ok(())
        },
        || m.run_until_input(&mut s),
    );
    assert_eq!(hits, 1);
    assert!(
        matches!(outcome, Err(EvalError::VmError(message)) if message.contains("injected scalar fault"))
    );
    assert_eq!(m.program.watermark(), mark);
    assert!(m.program.temporaries.is_empty());
    let mut keys = Roots::default();
    m.active_evaluations.trace_roots(&mut keys);
    assert_eq!(keys, Roots::default());
    assert_eq!(
        s.eval_request("{log,g}").unwrap().value,
        s.lower_text("{12,123}").unwrap()
    );
}

#[test]
fn unstable_completion_enters_its_child_above_the_materialized_interval() {
    let mut s = session(true);
    s.eval_request(r#"g:=123/;True; replacement:=(InputString["child"];41)"#)
        .unwrap();
    let mut slot = None;
    let (hits, stopped) = watch(
        move |hits: &mut usize, m, _| {
            if let Some((p, true)) = position(m, g()) {
                assert!(
                    p.stage() != 2,
                    "stability check left the changed value in the compact frame"
                );
                if p.stage() == 1 {
                    *hits += 1;
                    slot = Some(p.block);
                    m.values[p.base] =
                        Expr::Atom(Atom::Symbol(Symbol::new("Global`", "replacement")));
                }
            }
            if let Some(slot) = slot {
                if m.program.temporaries.last().is_some_and(|t| t.0 > slot) {
                    assert_eq!(m.program.blocks[slot].len(), 1);
                    assert!(m.frames.iter().any(
                        |f| matches!(f,Frame::Code(c) if c.block==slot && c.next_completion==1)
                    ));
                    *hits += 1;
                }
            }
            Ok(())
        },
        || s.eval_request("{17,g,g}"),
    );
    assert!(
        hits > 1,
        "the stability check must schedule the changed value"
    );
    assert!(
        matches!(stopped.unwrap_err().error,SessionRequestError::InputRequired{request} if request.prompt=="child")
    );
    assert_eq!(
        s.resume_eval_request_with_input("ok").unwrap().value,
        s.lower_text("{17,123,41}").unwrap()
    );
}
