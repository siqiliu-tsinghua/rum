use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::reconstruct::arguments::Argument;
use crate::runtime::vm::{frames::Frame, machine::Machine};

#[derive(Default)]
struct Roots {
    exprs: Vec<Expr>,
    symbols: Vec<Symbol>,
    stores: Vec<(usize, usize)>,
}

impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, e: &Expr) {
        self.exprs.push(e.clone());
    }
    fn visit_symbol(&mut self, name: &Symbol) {
        self.symbols.push(*name);
    }
    fn visit_vm_capacity(&mut self, slots: usize, size: usize) {
        self.stores.push((slots, size));
    }
}

impl Roots {
    fn of(cursor: &Reconstruction) -> Self {
        let mut collected = Self::default();
        cursor.trace_roots(&mut collected);
        cursor.visit_capacity(&mut collected);
        collected
    }

    fn count(&self, expr: &Expr) -> usize {
        self.exprs.iter().filter(|e| *e == expr).count()
    }

    fn bytes(&self) -> usize {
        self.stores.iter().map(|(n, size)| n * size).sum()
    }
}

fn cursor(m: &mut Machine) -> &mut Reconstruction {
    m.frames
        .iter_mut()
        .find_map(|frame| match frame {
            Frame::Reconstruct(cursor) => Some(cursor.as_mut()),
            _ => None,
        })
        .unwrap()
}

fn wait(m: &mut Machine, s: &mut Session, label: &str) {
    let pause = m.run_until_input(s).unwrap_err();
    assert!(
        matches!(&pause, EvalError::InputRequired {request} if request.prompt == label),
        "{pause:?}"
    );
}

#[test]
fn prepared_pattern_and_guard_cannot_consume_an_adjacent_result() {
    let _stack = NativeStackEntry::enter();
    let mut s = Session::new_suspension_vm();
    s.eval_request("p[x_]:=x").unwrap();
    let child = s.lower_text("Input[]").unwrap();
    let m = Machine::new(&s, child.clone()).unwrap();
    for count in [0, 2] {
        for guard in [false, true] {
            let mut values = vec![Expr::string("parent"), Expr::string("prepared-prefix")];
            let op = if guard {
                Work::Match(Test::Guard(child.clone()))
            } else {
                values.extend([Expr::symbol("p"), child.clone()]);
                Work::Build(1)
            };
            let mut c = Reconstruction::with_work(op, 1);
            c.matched = true;
            let mut step = c.advance(&mut s, &mut values, &m.program).unwrap();
            if guard {
                assert!(matches!(step, Step::Continue));
                step = c.advance(&mut s, &mut values, &m.program).unwrap();
            }
            assert!(matches!(step, Step::Evaluate(_)));
            assert_eq!(values.len(), 2);
            values.extend(vec![system_expr("True"); count]);
            let before = values.clone();
            let reason = if guard {
                "invalid matcher answer slot"
            } else {
                "invalid prepared pattern result slot"
            };
            assert!(
                matches!(c.advance(&mut s,&mut values,&m.program),Err(EvalError::VmError(msg)) if msg==reason)
            );
            assert_eq!(values, before);
        }
    }
}

#[test]
fn pending_orderless_retry_retains_its_input_and_charges_the_index_cursor() {
    let _stack = NativeStackEntry::enter();
    let mut s = Session::new_suspension_vm();
    s.eval_request("SetAttributes[u,Orderless]").unwrap();
    s.eval_request(r#"u[(x_ /; Input["guard"]),y_]:=pair[x,y]"#)
        .unwrap();
    let mut m = Machine::new(&s, s.lower_text(r#"u[InputString["prefix"],9]"#).unwrap()).unwrap();
    wait(&mut m, &mut s, "prefix");
    m.values
        .push(s.resume_suspended_evaluation("held-reply").unwrap());
    wait(&mut m, &mut s, "guard");
    let c = cursor(&mut m);
    let with = Roots::of(c);
    let i = c
        .work
        .iter()
        .position(|w| {
            matches!(w, Work::Match(Test::Argument(arg))
        if matches!(**arg,Argument::Retry(Branches::Partitions(_),_)))
        })
        .unwrap();
    let saved = c.work.remove(i);
    let without = Roots::of(c);
    let Work::Match(Test::Argument(arg)) = &saved else {
        panic!("retry")
    };
    let Argument::Retry(Branches::Partitions(plan), bindings) = &**arg else {
        panic!("cursor")
    };
    assert_eq!(plan.indices, [1]);
    assert_eq!(plan.head.depth, 1);
    let reply = Expr::string("held-reply");
    assert_eq!(with.count(&reply) - without.count(&reply), 1);
    let mut nested = Roots::default();
    visit_arg(&plan.arg, &mut nested);
    visit_args(&plan.rest, &mut nested);
    let bytes = size_of::<Argument>()
        + size_of::<Partitions>()
        + plan.indices.capacity() * size_of::<usize>()
        + nested.bytes()
        + bindings.capacity() * size_of::<(Symbol, Expr)>();
    assert_eq!(with.bytes() - without.bytes(), bytes);
    c.work.insert(i, saved);
    m.values
        .push(s.resume_suspended_evaluation("False").unwrap());
    wait(&mut m, &mut s, "guard");
    m.values
        .push(s.resume_suspended_evaluation("True").unwrap());
    let answer = m.run_until_input(&mut s).unwrap();
    assert_eq!(answer, s.lower_text(r#"pair["held-reply",9]"#).unwrap());
}

#[test]
fn unissued_guard_owns_its_option_entries_until_selection() {
    let _stack = NativeStackEntry::enter();
    let mut s = Session::new_suspension_vm();
    s.eval_request(r#"read[x_,OptionsPattern[]]:=Condition[Condition[OptionValue[key],Input["one"]],Input["two"]]"#).unwrap();
    let mut m = Machine::new(&s, s.lower_text(r#"read[3,key->"saved-option"]"#).unwrap()).unwrap();
    wait(&mut m, &mut s, "one");
    assert_eq!(s.option_value_scopes.len(), 1);
    let c = cursor(&mut m);
    let with = Roots::of(c);
    let i = c
        .work
        .iter()
        .position(|w| matches!(w, Work::Match(Test::ScopedGuard(..))))
        .unwrap();
    let saved = c.work.remove(i);
    let without = Roots::of(c);
    let Work::Match(Test::ScopedGuard(_, scope)) = &saved else {
        panic!("guard")
    };
    let value = Expr::string("saved-option");
    assert_eq!(with.count(&value) - without.count(&value), 1);
    assert_eq!(with.symbols.len() - without.symbols.len(), 2);
    assert!(scope.explicit().capacity() > 0);
    assert_eq!(
        with.bytes() - without.bytes(),
        scope.explicit().capacity() * size_of::<crate::runtime::options::SymbolOptionEntry>()
    );
    c.work.insert(i, saved);
    m.values
        .push(s.resume_suspended_evaluation("True").unwrap());
    wait(&mut m, &mut s, "two");
    assert_eq!(s.option_value_scopes.len(), 1);
    m.values
        .push(s.resume_suspended_evaluation("True").unwrap());
    assert_eq!(m.run_until_input(&mut s).unwrap(), value);
    assert!(s.option_value_scopes.is_empty());
}

#[test]
fn orderless_cursor_keeps_subset_and_wrapped_singleton_order() {
    let blank = MatcherNode::Blank {
        head_constraint: None,
    };
    let single = MatcherArg::Single(blank.clone());
    let sequence = |greediness| {
        MatcherArg::Sequence(CompiledSequencePattern {
            min_len: 0,
            max_len: Some(4),
            matcher: blank.clone(),
            name: None,
            checks: Vec::new(),
            greediness,
        })
    };
    let group = vec![single.clone(), sequence(SequenceGreediness::Shortest)];
    for arg in [
        single.clone(),
        sequence(SequenceGreediness::Shortest),
        sequence(SequenceGreediness::Longest),
        MatcherArg::PatternSequenceGroup(group.clone()),
        MatcherArg::OrderlessPatternSequenceGroup(group),
    ] {
        for n in 0..=6 {
            let values: Vec<_> = (0..n).map(Expr::small_integer).collect();
            for (flat, one_identity) in [(false, false), (true, false), (true, true)] {
                let head = Head {
                    orderless: true,
                    flat: flat.then(|| system_expr("Plus")),
                    one_identity,
                    depth: 0,
                };
                let rest = vec![single.clone()];
                let expected = Session::vm_orderless_choices(
                    &arg,
                    &rest,
                    &values,
                    head.flat.as_ref(),
                    one_identity,
                );
                let mut plan =
                    Partitions::new(head, arg.clone(), rest, values.clone().into(), false);
                for candidate in expected {
                    assert_eq!(plan.next_pair(), Some(candidate), "{arg:?} n={n}");
                }
                assert!(plan.is_empty());
                assert!(plan.next_pair().is_none());
            }
        }
    }
}
