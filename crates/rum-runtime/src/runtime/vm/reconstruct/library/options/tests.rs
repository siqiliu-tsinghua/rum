use super::*;
use crate::runtime::native_stack_guard::NativeStackEntry;
use crate::runtime::vm::machine::Machine;
use crate::runtime::vm::reconstruct::{Reconstruction, Work, part};

fn heads() -> Box<Heads> {
    Box::new(Heads {
        name: Symbol::system("Depth"),
        args: vec![Expr::string("source")].into(),
    })
}

#[test]
fn validation_drops_the_unissued_request_on_fault_and_unwind() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let mut s = Session::new_suspension_vm();
    let name = Symbol::system("Depth");
    for unwind in [false, true] {
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            s.vm_option_step(name, Some(true), |s| {
                assert!(s.vm_validating_options("Depth"));
                assert_eq!(s.vm_planned_heads("Level"), None);
                assert_eq!(s.vm_planned_heads("Depth"), Some(true));
                assert_eq!(s.vm_planned_heads("Depth"), None);
                s.vm_request_option(Expr::string("unissued"), heads())?;
                if unwind {
                    panic!("fault after selection");
                }
                s.vm_request_option(Expr::string("second"), heads())
            })
        }));
        if unwind {
            let Err(payload) = outcome else {
                panic!("missing unwind")
            };
            assert_eq!(
                payload.downcast_ref::<&str>(),
                Some(&"fault after selection")
            );
        } else {
            assert!(
                matches!(outcome, Ok(Err(EvalError::VmError(message))) if message == "invalid option request slot")
            );
        }
        assert!(s.option_plan().is_none());
        assert!(
            matches!(s.vm_option_step(name, None, |s| s.vm_request_option(Expr::string("fresh"), heads())),
            Ok(Next::Call(call, _)) if call == Expr::string("fresh"))
        );
        assert!(s.option_plan().is_none());
    }
}

#[test]
fn library_and_replacement_cursors_refuse_adjacent_operands_before_consumption() {
    let _stack = NativeStackEntry::enter();
    let mut s = Session::new_suspension_vm();
    let m = Machine::new(&s, Expr::small_integer(1)).unwrap();
    let args = vec![
        s.lower_text("{1,2}").unwrap(),
        s.lower_text("1:>(7/;True)").unwrap(),
    ]
    .into();
    for (waiting, count) in [(true, 0), (true, 2), (false, 1)] {
        let part::Step::Continue(p) = part::Part::start(&mut s, &args).unwrap() else {
            panic!("expected a guarded Part cursor");
        };
        for op in [Work::Part(p, waiting), Work::Library(heads(), waiting)] {
            let mut cursor = Reconstruction::with_work(op, 1);
            let mut values = vec![Expr::string("caller")];
            values.extend(vec![Expr::string("neighbor"); count]);
            let before = values.clone();
            assert!(matches!(cursor.advance(&mut s,&mut values,&m.program),
                Err(EvalError::VmError(message)) if message=="invalid library cursor result slot"));
            assert_eq!(values, before);
        }
    }
}

#[derive(Default)]
struct Roots {
    expressions: Vec<Expr>,
    capacity: Vec<(usize, usize)>,
}
impl FrameRootVisitor for Roots {
    fn visit_expr(&mut self, e: &Expr) {
        self.expressions.push(e.clone());
    }
    fn visit_symbol(&mut self, _: &Symbol) {}
    fn visit_vm_capacity(&mut self, slots: usize, width: usize) {
        self.capacity.push((slots, width));
    }
}

#[test]
fn runtime_option_phases_trace_their_arguments_and_owned_storage() {
    let mut s = Session::new_suspension_vm();
    let mut roots = Roots::default();
    heads().trace_roots(&mut roots);
    assert_eq!(roots.expressions, [Expr::string("source")]);
    let width = size_of::<crate::runtime::options::SymbolOptionEntry>();
    for (name, source) in [
        ("Names", r#"Names["Global`chosen",SpellingCorrection->ask]"#),
        (
            "DumpSave",
            r#"DumpSave["persist.rum",{chosen},CompressionLevel->ask]"#,
        ),
    ] {
        let Expr::Call { args, .. } = s.lower_text(source).unwrap() else {
            panic!()
        };
        let step = s.vm_option_step(Symbol::system(name), None, |s| match name {
            "Names" => s.eval_names(&args),
            _ => s.eval_dump_save(&args),
        });
        let Ok(Next::Call(call, cursor)) = step else {
            panic!("{source} must issue its explicit read")
        };
        assert_eq!(call, Expr::symbol("ask"));
        let mut roots = Roots::default();
        cursor.trace_roots(&mut roots);
        cursor.visit_capacity(&mut roots);
        for item in args.iter().chain([&call]) {
            assert!(roots.expressions.contains(item), "{name}: {item}");
        }
        assert!(roots.capacity.contains(&(1, width)), "{name}");
        if name == "DumpSave" {
            assert!(
                roots
                    .capacity
                    .iter()
                    .any(|&(slots, w)| w == 1 && slots >= "persist.rum".len())
            );
        } else {
            assert_eq!(roots.capacity.len(), 2);
        }
        assert!(
            matches!(cursor.advance(&mut s,None), Err(EvalError::VmError(message)) if message == format!("missing {name} option"))
        );
    }
}
