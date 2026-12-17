use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::machine::probe::with_turn_observer;
use crate::runtime::vm::scope::{Phase as ScopePhase, Scope};
use crate::runtime::{system_expr, test_builtins};
use std::cell::RefCell;
use std::rc::Rc;

mod effects;
mod observation;
mod ownership;

fn session(compact: bool) -> Session {
    let mut s = Session::new();
    // A trace forces ordinary, individually observable turns. Check the
    // same guard effects both there and on the compact execution path.
    s.enable_tracing(!compact);
    test_builtins::register_test_control_builtins(&mut s);
    test_builtins::register_test_vm_template_builtins(&mut s);
    test_builtins::register_test_arithmetic_builtins(&mut s);
    s.install_vm_iterator_preflight(|_, _, _, _| Ok(()));
    s
}

// Observe the interpreter at the start of the checked turn, independently of
// the constructor. Changes to state on that turn show up on the following one.
fn watch<T: Default + 'static, R>(
    mut observer: impl FnMut(&mut T, &mut Machine, &mut Session) -> Result<(), EvalError> + 'static,
    run: impl FnOnce() -> R,
) -> (T, R) {
    let data = Rc::new(RefCell::new(T::default()));
    let out = Rc::clone(&data);
    let result = with_turn_observer(
        Box::new(move |m, s| observer(&mut out.borrow_mut(), m, s)),
        run,
    );
    (Rc::into_inner(data).unwrap().into_inner(), result)
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Roots {
    exprs: Vec<Expr>,
    symbols: Vec<Symbol>,
}

impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, expr: &Expr) {
        self.exprs.push(expr.clone());
    }
    fn visit_symbol(&mut self, name: &Symbol) {
        self.symbols.push(*name);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Position {
    base: usize,
    block: usize,
    pc: usize,
    completion: usize,
    catch_return: bool,
}

impl Position {
    fn stage(self) -> usize {
        self.pc + self.completion
    }
}

fn position(m: &Machine, name: Symbol) -> Option<(Position, bool)> {
    let symbol = Expr::Atom(Atom::Symbol(name));
    match m.frames.last()? {
        Frame::GuardedScalar(rhs) if rhs.source == symbol => {
            let p = Position {
                base: rhs.base,
                block: rhs.block,
                catch_return: rhs.catch_return,
                pc: usize::from(!matches!(rhs.phase, Phase::Unissued)),
                completion: usize::from(matches!(rhs.phase, Phase::Completed)),
            };
            Some((p, true))
        }
        Frame::Code(c) => {
            let b = m.program.blocks.get(c.block)?;
            let [(0, 1, held)] = b.completions.as_slice() else {
                return None;
            };
            if held.expr != symbol || !matches!(b.code.as_slice(), [Instruction::Push(_)]) {
                return None;
            }
            assert_eq!(c.last_pc, 0);
            Some((
                Position {
                    base: c.base,
                    block: c.block,
                    pc: c.pc,
                    completion: c.next_completion,
                    catch_return: c.catch_return,
                },
                false,
            ))
        }
        _ => None,
    }
}

fn g() -> Symbol {
    Symbol::new("Global`", "g")
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Counts {
    guards: usize,
    pushes: usize,
    completions: usize,
    returns: usize,
    compact: usize,
    constructors: usize,
}

fn count_reads(definition: &str, expected: Counts) {
    let _entry = NativeStackEntry::enter();
    let mut s = session(true);
    s.eval_request(definition).unwrap();
    let expr = s.lower_text("Do[g,{10000}]").unwrap();
    let mut m = Machine::new(&s, expr).unwrap();
    let mark = m.program.watermark();
    m.program.observed_body = Some((Expr::small_integer(123), 0, 0));
    let mut release = None;
    let (mut counts, value) = watch(
        move |c: &mut Counts, m, _| {
            if let Some((block, depth)) = release.take() {
                assert_eq!(m.frames.len() + 1, depth);
                assert_eq!(m.program.blocks.len(), block);
                assert_eq!(m.values.last(), Some(&Expr::small_integer(123)));
                c.returns += 1;
            }
            if let Some(Frame::Scope(scope)) = m.frames.last() {
                if matches!(
                    scope.phase,
                    ScopePhase::ScalarGuard(..) | ScopePhase::OwnGuard(..)
                ) {
                    assert!(scope.pending.is_some());
                    c.guards += 1;
                }
            }
            if let Some((pos, compact)) = position(m, g()) {
                match pos.stage() {
                    0 => {
                        assert_eq!(m.values.len(), pos.base);
                        c.compact += usize::from(compact);
                    }
                    1 => {
                        assert_eq!(m.values.get(pos.base), Some(&Expr::small_integer(123)));
                        c.pushes += 1;
                    }
                    2 => {
                        c.completions += 1;
                        release = Some((pos.block, m.frames.len()));
                    }
                    _ => panic!("unexpected RHS position {pos:?}"),
                }
            }
            Ok(())
        },
        || m.run_until_input(&mut s),
    );
    assert_eq!(value.unwrap(), system_expr("Null"));
    assert_eq!(m.program.watermark(), mark);
    counts.constructors = m.program.observed_body.unwrap().1;
    println!("{definition} {counts:?}");
    assert_eq!(counts, expected);
}

#[test]
fn true_guard_issues_completes_and_releases_ten_thousand_rhs_blocks() {
    count_reads(
        "g:=123/;True",
        Counts {
            guards: 10000,
            pushes: 10000,
            completions: 10000,
            returns: 10000,
            compact: 9999,
            constructors: 1,
        },
    );
}

#[test]
fn literal_true_guard_fast_paths_scalar_body_and_rechecks_true_stability() {
    let _entry = NativeStackEntry::enter();
    let mut s = session(true);
    s.eval_request("g:=123/;True").unwrap();
    assert_eq!(
        s.eval_request("{g,g}").unwrap().value,
        s.lower_text("{123,123}").unwrap()
    );

    let true_symbol = Symbol::system("True");
    let binding = s.push_dynamic_own_value_binding(
        true_symbol,
        Some(Expr::Atom(Atom::Symbol(Symbol::system("False")))),
    );
    assert_eq!(
        s.eval_request("g").unwrap().value,
        s.lower_text("g").unwrap()
    );
    s.truncate_dynamic_own_value_bindings(binding);
    assert_eq!(s.eval_request("g").unwrap().value, Expr::small_integer(123));

    s.store_immediate_symbol_own_value(
        true_symbol,
        Expr::Atom(Atom::Symbol(Symbol::system("False"))),
    );
    assert_eq!(
        s.eval_request("g").unwrap().value,
        s.lower_text("g").unwrap()
    );
    s.definitions
        .get_mut(&true_symbol)
        .unwrap()
        .clear_own_values();
    s.bump_evaluation_epoch_for_symbol(&true_symbol);
    assert_eq!(s.eval_request("g").unwrap().value, Expr::small_integer(123));

    s.eval_request("h:=123/;False").unwrap();
    assert_eq!(
        s.eval_request("h").unwrap().value,
        s.lower_text("h").unwrap()
    );
}

#[test]
fn false_guard_evaluates_ten_thousand_times_without_rhs_entry() {
    count_reads(
        "g:=123/;False",
        Counts {
            guards: 10000,
            ..Counts::default()
        },
    );
}

#[test]
fn plain_delayed_keeps_ten_thousand_constructors_and_releases() {
    count_reads(
        "g:=123",
        Counts {
            guards: 0,
            pushes: 10000,
            completions: 10000,
            returns: 10000,
            compact: 0,
            constructors: 10000,
        },
    );
}

#[test]
#[cfg(target_pointer_width = "64")]
fn charged_layout_matches_c12() {
    let sizes = (
        size_of::<Frame>(),
        size_of::<Machine>(),
        size_of::<Program>(),
        size_of::<Scope>(),
    );
    println!(
        "charged layout Frame={} Machine={} Program={} Scope={}",
        sizes.0, sizes.1, sizes.2, sizes.3
    );
    // 2026-12-15 D1: boxed VM payloads shrink Frame 160->120 and Scope
    // 216->120; maintained frame weights add 32 bytes to Machine 328->360.
    // 2026-12-17 PVM11: Program's reusable Module template list adds one Vec
    // (24 bytes) to Program 168->192 and Machine 360->384.
    assert_eq!(sizes, (120, 384, 192, 120));
}
