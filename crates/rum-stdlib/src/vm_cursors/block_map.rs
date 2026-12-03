use super::batch::{Plan, collect};
use crate::functional_ops::vm_positive_usize;
use rum_core::{Expr, SharedArgs};
use rum_runtime::kernel_api::{
    FrameRootTrace, FrameRootVisitor, Session, system_expr,
    vm_reconstruct::library::{self, Next},
};

#[derive(FrameRootTrace)]
struct Windows {
    operator: Expr,
    head: Expr,
    items: SharedArgs,
    size: usize,
    offset: usize,
}
pub(super) fn start(s: &mut Session, args: SharedArgs) -> library::Result {
    if let [operator, Expr::Call { head, args: items }, size, tail @ ..] = args.as_ref() {
        if let (Some(size), Some(offset)) = (
            vm_positive_usize(size),
            match tail {
                [] => vm_positive_usize(size),
                [offset] => vm_positive_usize(offset),
                _ => None,
            },
        ) {
            return Ok(collect(Windows {
                operator: operator.clone(),
                head: head.as_ref().clone(),
                items: items.clone(),
                size,
                offset,
            }));
        }
    }
    crate::functional_ops::eval_block_map(s, &system_expr("BlockMap"), &args).map(Next::Done)
}
impl Plan for Windows {
    fn call(&self, i: usize) -> Option<Expr> {
        let at = i.checked_mul(self.offset)?;
        let items = self.items.get(at..at.checked_add(self.size)?)?;
        Some(Expr::call(
            self.operator.clone(),
            vec![Expr::call(self.head.clone(), items.to_vec())],
        ))
    }
    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        Ok(Next::Done(Expr::call(system_expr("List"), answers)))
    }
    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}
