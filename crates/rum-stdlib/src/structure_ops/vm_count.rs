//! Both operations compare each incoming item with the retained representatives
//! in insertion order. Tally also increments the winning representative.
use super::*;
use rum_core::Symbol;
use rum_runtime::kernel_api::{
    FrameRootTrace, FrameRootVisitor,
    vm_reconstruct::library::{self, Cursor, Next},
};

#[derive(FrameRootTrace)]
struct Counts {
    head: Expr,
    test: Expr,
    items: SharedArgs,
    index: usize,
    peer: usize,
    counts: Vec<(Expr, usize)>,
    tally: bool,
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let tally = n == "Tally";
    let [Expr::Call { head, args: items }, test] = args.as_ref() else {
        let f = if tally {
            eval_tally
        } else {
            eval_delete_duplicates
        };
        // All custom-test inputs with candidates take the cursor above.
        return f(s, &system_expr(n), &args).map(Next::Done);
    };
    if !tally {
        surface::enforce_projected_call_memory_constraint(s, head, items.iter())?;
    }
    Ok(Next::Run(Box::new(Counts {
        head: head.as_ref().clone(),
        test: test.clone(),
        items: items.clone(),
        index: 0,
        peer: 0,
        counts: Vec::new(),
        tally,
    })))
}
impl Cursor for Counts {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        if let Some(value) = answer {
            if is_true_expr(&value) {
                let i = self.peer;
                self.counts[i].1 += 1;
                self.index += 1;
                self.peer = 0;
            } else {
                self.peer += 1;
            }
        }
        let Some(item) = self.items.get(self.index).cloned() else {
            let value = if self.tally {
                collection_stats::render_tally_counts(self.counts)
            } else {
                Expr::call(self.head, self.counts.into_iter().map(|(e, _)| e).collect())
            };
            return Ok(Next::Done(value));
        };
        let Some((other, _)) = self.counts.get(self.peer) else {
            self.counts.push((item, 1));
            self.index += 1;
            self.peer = 0;
            return Ok(Next::Run(self));
        };
        Ok(Next::Call(
            Expr::call(self.test.clone(), vec![item, other.clone()]),
            self,
        ))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.counts.capacity(), size_of::<(Expr, usize)>());
    }
}
