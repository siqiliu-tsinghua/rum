//! Collect one VM return for each planned guest expression. The owner supplies
//! the element operation and the same final reconstruction used by its builtin.
use rum_core::Expr;
use rum_runtime::kernel_api::{
    FrameRootTrace, FrameRootVisitor, Session,
    vm_reconstruct::library::{self, Cursor, Next},
};

pub(crate) trait Plan: FrameRootTrace + Send + Sync + Sized + 'static {
    fn call(&self, index: usize) -> Option<Expr>;
    fn finish(self, session: &mut Session, answers: Vec<Expr>) -> library::Result;
    fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor);
}

#[derive(FrameRootTrace)]
struct Batch<P: FrameRootTrace> {
    plan: P,
    answers: Vec<Expr>,
}

pub(crate) fn collect<P: Plan>(plan: P) -> Next {
    Next::Run(Box::new(Batch {
        plan,
        answers: Vec::new(),
    }))
}

impl<P: Plan> Cursor for Batch<P> {
    fn advance(
        mut self: Box<Self>,
        session: &mut Session,
        answer: Option<Expr>,
    ) -> library::Result {
        if let Some(value) = answer {
            self.answers.push(value);
        }
        match self.plan.call(self.answers.len()) {
            Some(call) => Ok(Next::Call(call, self)),
            None => self.plan.finish(session, self.answers),
        }
    }
    fn visit_capacity(&self, visitor: &mut dyn FrameRootVisitor) {
        visitor.visit_vm_capacity(self.answers.capacity(), size_of::<Expr>());
        self.plan.visit_capacity(visitor);
    }
}
