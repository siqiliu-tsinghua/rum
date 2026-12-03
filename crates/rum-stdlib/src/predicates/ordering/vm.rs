use super::*;
use rum_core::Symbol;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Lex {
    order: Expr,
    left: SharedArgs,
    right: SharedArgs,
    index: usize,
    reverse: bool,
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let head = system_expr(name.name());
    if name.is_system_name("OrderedQ") {
        if let [expr, order] = args.as_ref() {
            if let Expr::Call { args: items, .. } = expr {
                return Ok(Next::Run(Box::new(OrderedQComparatorState {
                    items: items.to_vec(),
                    ordering: order.clone(),
                    index: 0,
                })));
            }
        }
        // The comparator form reaches here only for an atomic, invalid input.
        return eval_ordered_q(s, &head, &args).map(Next::Done);
    }
    let [a, b, order] = args.as_ref() else {
        return eval_lexicographic_order(s, &head, &args).map(Next::Done);
    };
    let (left, right) = if let (Some(l), Some(r)) = (list_items(a), list_items(b)) {
        (l.to_vec().into(), r.to_vec().into())
    } else {
        (vec![a.clone()].into(), vec![b.clone()].into())
    };
    Ok(Next::Run(Box::new(Lex {
        order: order.clone(),
        left,
        right,
        index: 0,
        reverse: false,
    })))
}

impl Cursor for OrderedQComparatorState {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            if !comparator_says_before(&value) {
                return Ok(Next::Done(predicate_bool_expr(false)));
            }
            self.index += 1;
        }
        let Some(pair) = self.items.get(self.index..self.index + 2) else {
            return Ok(Next::Done(predicate_bool_expr(true)));
        };
        Ok(Next::Call(
            Expr::call(self.ordering.clone(), pair.to_vec()),
            self,
        ))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.items.capacity(), size_of::<Expr>());
    }
}
impl Cursor for Lex {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            if comparator_says_before(&value) {
                return Ok(Next::Done(order_result_expr(if self.reverse {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                })));
            }
            if self.reverse {
                self.index += 1;
            }
            self.reverse = !self.reverse;
        }
        let (Some(a), Some(b)) = (self.left.get(self.index), self.right.get(self.index)) else {
            return Ok(Next::Done(order_result_expr(
                self.left.len().cmp(&self.right.len()),
            )));
        };
        let args = if self.reverse {
            vec![b.clone(), a.clone()]
        } else {
            vec![a.clone(), b.clone()]
        };
        Ok(Next::Call(Expr::call(self.order.clone(), args), self))
    }
    fn visit_capacity(&self, _: &mut dyn FrameRootVisitor) {}
}
