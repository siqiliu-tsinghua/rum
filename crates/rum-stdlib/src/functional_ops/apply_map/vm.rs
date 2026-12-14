//! Scan owns the unvisited postorder suffix. The Library frame checks
//! and discards each callback result before the next call can be issued.
use super::*;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Scan {
    operator: Expr,
    remaining: Vec<Expr>,
}

pub(crate) fn vm_scan(s: &mut Session, args: SharedArgs) -> library::Result {
    match normalize_map_like_call(s, &system_expr("Scan"), &args, MapLikeFlavor::Scan) {
        MapLikeNormalization::OperatorForm(expr) | MapLikeNormalization::Immediate(expr) => {
            Ok(Next::Done(expr))
        }
        MapLikeNormalization::Call {
            operator,
            expr,
            config,
        } => {
            let mut remaining = run_with_native_stack_guard(s, |depth| {
                collect_scan_parts_with_config(&expr, config, &depth)
            })?;
            remaining.reverse();
            Ok(Next::Run(Box::new(Scan {
                operator,
                remaining,
            })))
        }
    }
}

impl Cursor for Scan {
    fn advance(mut self: Box<Self>, _: &mut Session, _: Option<Expr>) -> library::Result {
        match self.remaining.pop() {
            Some(part) => Ok(Next::Call(
                Expr::call(self.operator.clone(), vec![part]),
                self,
            )),
            None => Ok(Next::Done(system_expr("Null"))),
        }
    }

    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.remaining.capacity(), size_of::<Expr>());
    }
}

pub(crate) fn vm_comap(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let apply = name.is_system_name("ComapApply");
    let normalize = if apply {
        normalize_comap_apply_call
    } else {
        normalize_comap_call
    };
    match normalize(s, &system_expr(name.name()), &args) {
        CommonArgMapNormalization::OperatorForm(expr)
        | CommonArgMapNormalization::Immediate(expr) => Ok(Next::Done(expr)),
        CommonArgMapNormalization::Call {
            functions,
            common_expr,
            config,
        } => {
            let body = if apply {
                Expr::call(system_expr("Apply"), vec![slot_expr(), common_expr.clone()])
            } else {
                Expr::call(slot_expr(), vec![common_expr.clone()])
            };
            let (mapped, _) =
                map_parts_with_config(&functions, &function_body_operator(body), config);
            Ok(Next::Tail(mapped))
        }
    }
}
