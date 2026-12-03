use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
enum Finish {
    Direct(SharedArgs),
    List(SharedArgs),
    Counts(Option<Vec<Expr>>),
}

#[derive(FrameRootTrace)]
struct Values {
    pending: Vec<CatenateStep>,
    values: Vec<Expr>,
    finish: Finish,
}

pub(in crate::associations) fn collect_values(
    s: &mut Session,
    name: Symbol,
    args: SharedArgs,
) -> library::Result {
    let n = name.name();
    let Some(data) = args.first() else {
        return native(s, n, &args);
    };
    let (mut pending, finish) = if let Some(entries) = association_entry_forms_from_expr(data) {
        let finish = match (n, args.len()) {
            ("Catenate", 1) => Finish::Direct(args.clone()),
            ("Counts", 1 | 2) => match counts_spec_keys(args.get(1)) {
                Ok(spec) => Finish::Counts(spec),
                Err(_) => return native(s, n, &args),
            },
            _ => return native(s, n, &args),
        };
        (
            entries
                .into_iter()
                .map(|e| CatenateStep::AssociationValue {
                    value: e.value,
                    delayed: e.delayed,
                })
                .collect(),
            finish,
        )
    } else if let ("Catenate", 1, Some(items)) = (n, args.len(), list_items(data)) {
        (
            catenate_steps_for_list_items(items),
            Finish::List(args.clone()),
        )
    } else {
        return native(s, n, &args);
    };
    pending.reverse();
    Ok(Next::Run(Box::new(Values {
        pending,
        values: Vec::new(),
        finish,
    })))
}
fn native(s: &mut Session, n: &str, args: &SharedArgs) -> library::Result {
    let handler = if n == "Counts" {
        eval_counts
    } else {
        eval_catenate
    };
    handler(s, &system_expr(n), args).map(Next::Done)
}
impl Cursor for Values {
    fn advance(mut self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            self.values.push(value)
        }
        match self.pending.pop() {
            Some(CatenateStep::Append(items)) => self.values.extend(items),
            Some(CatenateStep::AssociationValue {
                value,
                delayed: true,
            }) => return Ok(Next::Call(value, self)),
            Some(CatenateStep::AssociationValue {
                value,
                delayed: false,
            }) => self.values.push(value),
            Some(CatenateStep::Invalid(expr)) => {
                let Finish::List(args) = &self.finish else {
                    return Err(EvalError::VmError("invalid Catenate step".into()));
                };
                return Ok(Next::Done(s.invalid_call_with_message(
                    "Catenate",
                    args,
                    "invrp",
                    invalid_association_or_list_message(&expr),
                )));
            }
            None => {
                return Ok(Next::Done(match self.finish {
                    Finish::Direct(args) => {
                        finish_catenate_direct_association_values(s, args, self.values)?
                    }
                    Finish::List(_) => Expr::call(system_expr("List"), self.values),
                    Finish::Counts(spec) => render_count_association_for_spec(self.values, spec),
                }));
            }
        }
        Ok(Next::Run(self))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.pending.capacity(), size_of::<CatenateStep>());
        v.visit_vm_capacity(
            self.values.capacity()
                + self
                    .pending
                    .iter()
                    .map(|p| {
                        if let CatenateStep::Append(a) = p {
                            a.capacity()
                        } else {
                            0
                        }
                    })
                    .sum::<usize>(),
            size_of::<Expr>(),
        );
        if let Finish::Counts(Some(keys)) = &self.finish {
            v.visit_vm_capacity(keys.capacity(), size_of::<Expr>())
        }
    }
}
