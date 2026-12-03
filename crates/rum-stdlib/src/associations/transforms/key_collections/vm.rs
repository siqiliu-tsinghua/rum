use super::*;
use crate::vm_cursors::batch::{Plan, collect};
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Next};

#[derive(FrameRootTrace)]
struct Fill {
    plan: KeyUnionPlan,
    missing: Vec<Expr>,
    function: Expr,
}
pub(in crate::associations) fn start(s: &mut Session, args: &SharedArgs) -> library::Result {
    if let [data, f] = args.as_ref() {
        if let Ok(collections) = parse_keyed_entry_forms_list_expr_with_diagnostics(data) {
            let plan = KeyUnionPlan::new(collections);
            let missing = plan.missing_keys();
            return Ok(collect(Fill {
                plan,
                missing,
                function: f.clone(),
            }));
        }
    }
    eval_key_union(s, &system_expr("KeyUnion"), args).map(Next::Done)
}
impl Plan for Fill {
    fn call(&self, i: usize) -> Option<Expr> {
        Some(Expr::call(
            self.function.clone(),
            vec![self.missing.get(i)?.clone()],
        ))
    }
    fn finish(self, _: &mut Session, answers: Vec<Expr>) -> library::Result {
        let fills = self.missing.into_iter().zip(answers).collect::<Vec<_>>();
        Ok(Next::Done(render_key_union_result(&self.plan, &fills)))
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.missing.capacity(), size_of::<Expr>());
        v.visit_vm_capacity(
            self.plan.union_entries.capacity()
                + self
                    .plan
                    .collections
                    .iter()
                    .map(Vec::capacity)
                    .sum::<usize>(),
            size_of::<AssociationEntryForm>(),
        );
        v.visit_vm_capacity(
            self.plan.collections.capacity(),
            size_of::<Vec<AssociationEntryForm>>(),
        );
        if let Some(indices) = &self.plan.indices {
            v.visit_vm_capacity(indices.capacity(), size_of::<HashMap<Expr, usize>>());
            v.visit_vm_capacity(
                indices.iter().map(HashMap::capacity).sum(),
                size_of::<(Expr, usize)>(),
            );
        }
    }
}
