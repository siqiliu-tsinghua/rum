use super::*;
use crate::runtime::debug_tools::resources::MemoryOwner;
use std::collections::BTreeSet;

#[derive(Clone, rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum Restore {
    Lexical,
    Block(Arc<Vec<(Symbol, BlockSymbolState, usize)>>),
    Module(usize),
}

impl Restore {
    pub(super) fn abandon(&self, c: &mut AbandonmentContext<'_>) {
        match self {
            Self::Lexical => (),
            Self::Block(saved) => {
                for (name, state, depth) in saved.iter().rev() {
                    c.restore_single_block_scope(*name, state.clone(), *depth);
                }
            }
            Self::Module(depth) => c.finish_module_activation(*depth),
        }
    }
    pub(super) fn finish(&self, s: &mut Session, result: Outcome) -> Outcome {
        match self {
            Self::Lexical => result,
            Self::Module(depth) => s.finish_module_scope(*depth, result),
            Self::Block(saved) => {
                for (name, state, depth) in saved.iter().rev() {
                    s.abandon_single_block_scope(*name, state.clone(), *depth);
                }
                result
            }
        }
    }
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Bindings {
    pub(super) restore: Restore,
    items: Vec<(Symbol, Option<Expr>)>,
    cursor: usize,
    locals: SymbolExprMap,
    symbols: Vec<Symbol>,
    body: Expr,
}

/// Atom-only `Block[{local}, body]` shapes have no observable scope state:
/// a user local, self-evaluating initializer and null/atom/local body deliver
/// the same value without clearing or restoring the symbol.
pub(super) fn atom_block(s: &Session, args: &[Expr]) -> Option<Expr> {
    let [spec, body] = args else {
        return None;
    };
    let Expr::Call { head, args: items } = spec else {
        return None;
    };
    if !is_system_symbol_name(head, "List") {
        return None;
    }
    let [item] = items.as_ref() else {
        return None;
    };
    let (local, init) = parse_module_binding_item(item)?;
    if local.is_system() {
        return None;
    }
    let init = match init {
        Some(expr) if expr_is_self_evaluating_atom(&expr) => Some(expr),
        Some(_) => return None,
        None => None,
    };
    if matches!(body, Expr::Atom(Atom::Symbol(symbol)) if *symbol == local) {
        return Some(init.unwrap_or_else(|| body.clone()));
    }
    if expr_is_self_evaluating_atom(body) {
        return Some(body.clone());
    }
    if let Expr::Atom(Atom::Symbol(symbol)) = body {
        if symbol.is_system_name("Null") && s.symbol_is_atom_evaluation_stable_uncached(symbol) {
            return Some(body.clone());
        }
    }
    None
}

fn flat_call_body(expr: &Expr) -> bool {
    let Expr::Call { head, args } = expr else {
        return false;
    };
    matches!(head.as_ref(), Expr::Atom(Atom::Symbol(_)))
        && args.iter().all(|arg| matches!(arg, Expr::Atom(_)))
}

pub(super) fn start(s: &mut Session, name: Symbol, args: &[Expr]) -> Result<Next, EvalError> {
    let with = name.is_system_name("With");
    if with && args.len() > 2 {
        let mut body = args[args.len() - 1].clone();
        for decl in args[..args.len() - 1].iter().rev() {
            if parse_with_binding_list(decl).is_none() {
                return Ok(Next::Return(s.invalid_call_with_arg_form(
                    "With",
                    args,
                    "expected a list of symbol assignments or rules as the first argument",
                )));
            }
            body = Expr::call(system_expr("With"), vec![decl.clone(), body]);
        }
        return Ok(Next::Eval(body, Phase::Tail));
    }
    let [spec, body] = args else {
        return Ok(Next::Return(s.invalid_call_with_exact_arg_count(
            name.name(),
            args,
            2,
        )));
    };
    let items = if with {
        let Some(bindings) = parse_with_binding_list(spec) else {
            return Ok(Next::Return(s.invalid_call_with_arg_form(
                "With",
                args,
                "expected a list of symbol assignments or rules as the first argument",
            )));
        };
        bindings
            .into_iter()
            .map(|(name, rhs)| (name, Some(rhs)))
            .collect()
    } else {
        let Some(bindings) = parse_module_binding_list(spec) else {
            return Ok(Next::Return(s.invalid_call_with_arg_form(
                name.name(),
                args,
                "expected a list of symbols or symbol initializers as the first argument",
            )));
        };
        bindings
    };
    let mut locals = SymbolExprMap::default();
    let mut symbols = Vec::new();
    let restore = if with {
        Restore::Lexical
    } else if name.is_system_name("Block") {
        let mut saved = Vec::new();
        for (symbol, _) in &items {
            let state = s.capture_single_block_symbol_state(symbol);
            s.clear_single_block_symbol_state(symbol, &state);
            let depth = s.push_dynamic_own_value_binding(*symbol, None);
            saved.push((*symbol, state, depth));
        }
        Restore::Block(Arc::new(saved))
    } else {
        for (symbol, _) in &items {
            let fresh = !locals.contains_key(symbol);
            locals.insert(
                *symbol,
                Expr::Atom(Atom::Symbol(s.allocate_fresh_symbol(symbol))),
            );
            if fresh {
                symbols.push(*symbol);
            }
        }
        let depth = s.module_activations.len();
        s.module_activations.push(ModuleActivation {
            gensyms: locals
                .values()
                .filter_map(expr_as_symbol)
                .copied()
                .collect(),
            escaped: false,
            side_table_stamp: s.current_side_table_stamp(),
        });
        s.refresh_memory_owner(MemoryOwner::ModuleActivations);
        Restore::Module(depth)
    };
    Box::new(Bindings {
        restore,
        items,
        cursor: 0,
        locals,
        symbols,
        body: body.clone(),
    })
    .advance(s, None)
}

impl Bindings {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.items.capacity(), size_of::<(Symbol, Option<Expr>)>());
        v.visit_vm_capacity(self.locals.capacity(), size_of::<(Symbol, Expr)>());
        v.visit_vm_capacity(self.symbols.capacity(), size_of::<Symbol>());
        self.restore.visit_capacity(v);
    }
}
impl Restore {
    pub(super) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        if let Restore::Block(saved) = self {
            v.visit_vm_capacity(
                saved.capacity(),
                size_of::<(Symbol, BlockSymbolState, usize)>(),
            );
            // A detached message definition's tag is a bare String: the
            // root trace has no string channel, so its backing leaves S for
            // the whole body otherwise. Keep the modeled length continuous
            // across the detach, exactly as the session owner priced it.
            for (_, state, _) in saved.iter() {
                for (key, _) in &state.messages {
                    v.visit_vm_capacity(key.tag.capacity(), 1);
                }
            }
        }
    }
}
impl Bindings {
    pub(in crate::runtime::vm) fn initializer(&self) -> Option<usize> {
        self.cursor.checked_sub(1)
    }

    /// With substitutes a result into later initializers and the body.
    /// Module and Block store it. Each explicit read is a fresh demand.
    pub(in crate::runtime::vm) fn substitutions(
        &self,
        mut visit: impl FnMut(Symbol, Option<usize>, &Expr),
    ) {
        if !matches!(self.restore, Restore::Lexical) {
            return;
        }
        let Some(current) = self.initializer() else {
            return;
        };
        let name = self.items[current].0;
        for (i, (next, init)) in self.items.iter().enumerate().skip(self.cursor) {
            if let Some(init) = init {
                visit(name, Some(i), init);
            }
            if *next == name {
                return;
            }
        }
        visit(name, None, &self.body);
    }

    pub(super) fn advance(
        mut self: Box<Self>,
        s: &mut Session,
        result: Option<Outcome>,
    ) -> Result<Next, EvalError> {
        if let Some(result) = result {
            let value = match result {
                Ok(value) => value,
                Err(e) => return self.restore.finish(s, Err(e)).map(Next::Return),
            };
            let symbol = self.items[self.cursor - 1].0;
            match self.restore {
                Restore::Lexical => {
                    self.locals.insert(symbol, value);
                }
                Restore::Block(_) => {
                    s.definitions.entry(symbol).or_default().store_own_value(
                        value,
                        Box::default(),
                        false,
                    );
                    s.bump_evaluation_epoch_for_symbol(&symbol);
                }
                Restore::Module(_) => {
                    s.store_module_initializer_value(&self.locals, &symbol, value)
                }
            }
        }
        while let Some((_, init)) = self.items.get(self.cursor) {
            self.cursor += 1;
            if let Some(init) = init {
                let expr = substitute_lexical_bindings(init, &self.locals, &BTreeSet::new());
                return Ok(Next::Eval(expr, Phase::Bindings(self)));
            }
        }
        let Bindings {
            restore,
            locals,
            symbols,
            body: raw_body,
            ..
        } = *self;
        let reusable_body = match &restore {
            Restore::Module(_) => !symbols.is_empty() && matches!(raw_body, Expr::Call { .. }),
            Restore::Block(_) => symbols.is_empty() && flat_call_body(&raw_body),
            Restore::Lexical => false,
        };
        if reusable_body {
            return Ok(Next::ModuleBody {
                body: raw_body,
                symbols,
                locals,
                restore,
            });
        }
        let body = substitute_lexical_bindings(&raw_body, &locals, &BTreeSet::new());
        Ok(Next::Eval(body, Phase::Bound(restore)))
    }
}
