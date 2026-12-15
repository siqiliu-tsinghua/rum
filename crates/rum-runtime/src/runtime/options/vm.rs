use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::vm::scope::{Next, Phase};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum VmOptions {
    Explicit(Query, SharedArgs),
    Value(Query),
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Query {
    target: Symbol,
    explicit: Option<SymbolOptions>,
    items: Vec<(Expr, Symbol)>,
    values: Vec<Expr>,
    many: bool,
}

impl Session {
    pub(in crate::runtime) fn vm_options(&mut self, args: SharedArgs) -> Result<Next, EvalError> {
        let invalid = |s: &mut Session, e: OptionsNormalizationError| {
            Next::Return(s.invalid_call_with_arg_form("OptionValue", &args, e.message()))
        };
        let (target, explicit, query) = match args.as_ref() {
            [key] => {
                let query = match self.parse_option_value_query(key) {
                    Ok(q) => q,
                    Err(e) => return Ok(invalid(self, e)),
                };
                let Some(scope) = self.option_value_scopes.last() else {
                    return Ok(Next::Return(self.invalid_call_with_arg_range(
                        "OptionValue",
                        &args,
                        2,
                        3,
                    )));
                };
                (scope.target, Some(scope.explicit.clone()), query)
            }
            [owner, key] | [owner, _, key] => {
                let Some(target) = self.normalize_symbol_target_expr(owner, true) else {
                    return Ok(invalid(self, OptionsNormalizationError::InvalidTarget));
                };
                let query = match self.parse_option_value_query(key) {
                    Ok(q) => q,
                    Err(e) => return Ok(invalid(self, e)),
                };
                (target, None, query)
            }
            _ => {
                return Ok(Next::Return(self.invalid_call_with_arg_range(
                    "OptionValue",
                    &args,
                    1,
                    3,
                )));
            }
        };
        let (items, many) = match query {
            OptionValueQuery::Single { original, name } => (vec![(original, name)], false),
            OptionValueQuery::Many(items) => (items, true),
        };
        let query = Query {
            target,
            explicit,
            items,
            many,
            values: Vec::new(),
        };
        if args.len() == 3 {
            return Ok(Next::Eval(
                args[1].clone(),
                Phase::Options(Box::new(VmOptions::Explicit(query, args))),
            ));
        }
        query.advance(self)
    }
}

impl VmOptions {
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        value: Expr,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Explicit(mut query, args) => match s.parse_option_entries_from_resolved(&value) {
                Ok(entries) => {
                    query.explicit = Some(SymbolOptions::from_entries(entries));
                    query.advance(s)
                }
                Err(e) => Ok(Next::Return(s.invalid_call_with_arg_form(
                    "OptionValue",
                    &args,
                    e.message(),
                ))),
            },
            Self::Value(mut q) => {
                q.values.push(value);
                q.advance(s)
            }
        }
    }
}
impl Query {
    fn advance(mut self, s: &mut Session) -> Result<Next, EvalError> {
        while let Some((original, name)) = self.items.get(self.values.len()) {
            let defaults = s.options_for_symbol(&self.target);
            let explicit = self
                .explicit
                .as_ref()
                .and_then(|opts| opts.entry(name).or_else(|| opts.entry_by_name(name.name())));
            let default = defaults
                .entry(name)
                .or_else(|| defaults.entry_by_name(name.name()));
            if explicit.is_some() && default.is_none() {
                s.push_message(
                    "OptionValue",
                    "nodef",
                    format!("Unknown option {name} for {}.", self.target),
                );
            }
            let Some(entry) = explicit.or(default) else {
                s.push_message(
                    "OptionValue",
                    "optnf",
                    format!(
                        "Option name {name} not found in defaults for {}.",
                        self.target
                    ),
                );
                self.values.push(original.clone());
                continue;
            };
            if entry.delayed {
                return Ok(Next::Eval(
                    entry.value.clone(),
                    Phase::Options(Box::new(VmOptions::Value(self))),
                ));
            }
            self.values.push(entry.value.clone());
        }
        if self.many {
            Ok(Next::Return(Expr::call(system_expr("List"), self.values)))
        } else {
            self.values
                .pop()
                .map(Next::Return)
                .ok_or_else(|| EvalError::VmError("missing scalar option".into()))
        }
    }
}

impl VmOptions {
    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        {
            let (Self::Value(q) | Self::Explicit(q, _)) = self;
            use crate::runtime::vm::scope::visit_vec;
            visit_vec(v, &q.values);
            visit_vec(v, &q.items);
            if let Some(options) = &q.explicit {
                v.visit_vm_capacity(options.capacity(), size_of::<SymbolOptionEntry>());
            }
        }
    }
}

impl Session {
    #[doc(hidden)]
    pub fn vm_option_snapshot<R: OptionReentry>(
        &mut self,
        consumer: R,
    ) -> Option<(u64, Vec<Expr>)> {
        if !self.check_option_reentry::<R>() {
            return None;
        }
        Some((
            self.option_domain_generation(),
            self.option_rule_exprs_for_symbol(&Symbol::system(consumer.symbol_name())),
        ))
    }

    #[doc(hidden)]
    pub fn vm_option_snapshot_current<R: OptionReentry>(&mut self, _: R, generation: u64) -> bool {
        self.check_option_resume::<R>(generation)
    }
}

impl Session {
    #[doc(hidden)]
    pub fn vm_array_filter_padding(&self) -> Option<(Expr, bool)> {
        self.raw_option_value_for_symbol(None, &Symbol::system("ArrayFilter"), "Padding")
    }
}
