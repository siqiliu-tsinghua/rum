//! Eager bounds of a held LazyTable descriptor, in evaluation order.
use super::*;

#[derive(FrameRootTrace)]
pub(super) struct Bounds {
    args: SharedArgs,
    iterator: Expr,
    bounds: [Expr; 3],
    slot: usize,
}

impl Bounds {
    pub(super) fn prepare(s: &mut Session, args: SharedArgs) -> Transition {
        let [_, spec] = args.as_ref() else {
            return Ok(Next::Done(s.invalid_call_with_exact_arg_count(
                "LazyTable",
                &args,
                2,
            )));
        };
        let one = Expr::small_integer(1);
        let (iterator, bounds) = match list_items(spec) {
            Some([i, hi]) => (i, [one.clone(), hi.clone(), one]),
            Some([i, lo, hi]) => (i, [lo.clone(), hi.clone(), one]),
            Some([i, lo, hi, step]) => (i, [lo.clone(), hi.clone(), step.clone()]),
            _ => return Ok(Next::Done(invalid_lazy_table_spec(s, &args))),
        };
        if expr_as_symbol(iterator).is_none() {
            return Ok(Next::Done(invalid_lazy_table_spec(s, &args)));
        }
        let first = bounds[0].clone();
        let iterator = iterator.clone();
        Ok(Next::Call(
            first,
            Box::new(Self {
                args,
                iterator,
                bounds,
                slot: 0,
            }),
        ))
    }
}

impl Cursor for Bounds {
    fn advance(mut self: Box<Self>, s: &mut Session, answer: Option<Expr>) -> Transition {
        self.bounds[self.slot] =
            answer.ok_or_else(|| EvalError::VmError("missing LazyTable bound".into()))?;
        self.slot += 1;
        if let Some(next) = self.bounds.get(self.slot) {
            return Ok(Next::Call(next.clone(), self));
        }
        let [lo, hi, step] = self.bounds;
        finish_lazy_table(s, &self.args, &self.iterator, &self.args[0], lo, hi, step)
            .map(Next::Done)
    }

    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}
