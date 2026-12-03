use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
enum Lookup {
    Data(SharedArgs),
    Key(SharedArgs, Expr),
    Default(PreparedLookup, Option<Expr>),
    Wrapper(PreparedLookup, Option<Expr>),
}

pub(crate) fn start(s: &mut Session, args: SharedArgs) -> library::Result {
    match args.as_ref() {
        [key] => Ok(Next::Done(keyed_operator_form_slot_first(
            "Lookup",
            key.clone(),
        ))),
        [data, _, ..] if args.len() <= 4 => {
            Ok(Next::Call(data.clone(), Box::new(Lookup::Data(args))))
        }
        _ => Ok(Next::Done(s.invalid_call_with_message(
            "Lookup",
            &args,
            "argb",
            lookup_arg_count_message(args.len()),
        ))),
    }
}

impl Cursor for Lookup {
    fn advance(self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> library::Result {
        let value = answer.ok_or_else(|| EvalError::VmError("missing lookup value".into()))?;
        Ok(match *self {
            Self::Data(args) => Next::Call(args[1].clone(), Box::new(Self::Key(args, value))),
            Self::Key(args, data) => {
                let Some(lookup) = prepare_lookup(&data, &value) else {
                    s.push_message(
                        "Lookup",
                        "invrl",
                        invalid_association_or_rule_list_message(&data),
                    );
                    let mut parts = vec![data, value];
                    parts.extend(args.iter().skip(2).cloned());
                    return Ok(Next::Done(Expr::call(system_expr("Lookup"), parts)));
                };
                let wrapper = args.get(3).cloned();
                match args.get(2).filter(|_| lookup.plan.has_missing) {
                    Some(default) => {
                        Next::Call(default.clone(), Box::new(Self::Default(lookup, wrapper)))
                    }
                    None => finish(lookup, None, wrapper),
                }
            }
            Self::Default(lookup, wrapper) => finish(lookup, Some(value), wrapper),
            Self::Wrapper(lookup, default) => {
                Next::Done(lookup.outcome.into_expr(default.as_ref(), Some(&value)))
            }
        })
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        if let Self::Default(lookup, _) | Self::Wrapper(lookup, _) = self {
            let mut pending = vec![&lookup.outcome];
            while let Some(child) = pending.pop() {
                if let LookupOutcome::List(items) = child {
                    v.visit_vm_capacity(items.capacity(), size_of::<LookupOutcome>());
                    pending.extend(items);
                }
            }
        }
    }
}

fn finish(lookup: PreparedLookup, default: Option<Expr>, wrapper: Option<Expr>) -> Next {
    if let Some(wrapper) = wrapper.filter(|_| lookup.plan.has_hit) {
        Next::Call(wrapper, Box::new(Lookup::Wrapper(lookup, default)))
    } else {
        Next::Done(lookup.outcome.into_expr(default.as_ref(), None))
    }
}
