use super::*;
use crate::option_consumers::OptionConsumer;
use crate::vm_cursors::options;
use rum_runtime::kernel_api::vm_reconstruct::library::{self, Cursor, Next};

#[derive(FrameRootTrace)]
struct Rule {
    pattern: StringPattern,
    guard: Option<StringRuleGuard>,
    output: Expr,
}

#[derive(FrameRootTrace)]
enum Phase {
    Scan,
    Guard(usize),
    Output,
}

#[derive(FrameRootTrace)]
struct Strings {
    rules: Vec<Rule>,
    values: Vec<String>,
    list: bool,
    replace: bool,
    config: StringCasesConfig,
    limit: usize,
    chars: Vec<char>,
    index: usize,
    rule: usize,
    end: usize,
    accepted: usize,
    phase: Phase,
    bindings: SymbolExprMap,
    text: String,
    matches: Vec<Expr>,
    output: Vec<Expr>,
}

pub(crate) fn start(s: &mut Session, name: Symbol, args: SharedArgs) -> library::Result {
    let n = name.name();
    let residual = || Next::Done(Expr::call_with_shared_args(system_expr(n), args.clone()));
    if args.len() == 1 {
        return Ok(residual());
    }
    if !(2..=4).contains(&args.len()) {
        return Ok(Next::Done(s.invalid_call_with_arg_range(n, &args, 2, 4)));
    }
    let owner = if n == "StringCases" {
        if parse_exact_string_case_spec(&args[1]).is_none() {
            return Ok(residual());
        }
        OptionConsumer::StringCases
    } else {
        if parse_exact_string_replacement_rules(&args[1]).is_none() {
            return Ok(residual());
        }
        OptionConsumer::StringReplace
    };
    options::read(s, owner, args.clone(), &args[2..])
}

pub(crate) fn finish_options(
    _: &mut Session,
    owner: OptionConsumer,
    args: SharedArgs,
    opts: &[Expr],
) -> library::Result {
    let replace = owner == OptionConsumer::StringReplace;
    let residual = || {
        Next::Done(Expr::call_with_shared_args(
            system_expr(owner.symbol_name()),
            args.clone(),
        ))
    };
    let Some((limit, config)) = (if replace {
        parse_string_match_limit_and_options(opts).map(|(n, match_config)| {
            (
                n,
                StringCasesConfig {
                    match_config,
                    ..Default::default()
                },
            )
        })
    } else {
        parse_string_cases_limit_and_options(opts)
    }) else {
        return Ok(residual());
    };
    let (list, mut values) = if let Some(v) = expr_as_string(&args[0]) {
        (false, vec![v.to_owned()])
    } else if let Some(v) = expr_as_string_list(&args[0]) {
        (true, v)
    } else {
        return Ok(residual());
    };
    let rules = if replace {
        let Some(parsed) = parse_exact_string_replacement_rules(&args[1]) else {
            return Ok(residual());
        };
        let rules = match parsed {
            ParsedExactStringReplacementRules::Guarded(r) => r,
            ParsedExactStringReplacementRules::Unguarded(r) => r
                .into_iter()
                .map(|rule| GuardedExactStringReplacementRule { rule, guard: None })
                .collect(),
        };
        rules
            .into_iter()
            .map(|r| {
                let (ExactStringReplacementValue::Immediate(output)
                | ExactStringReplacementValue::Delayed(output)) = r.rule.replacement;
                Rule {
                    pattern: r.rule.pattern,
                    output,
                    guard: r.guard,
                }
            })
            .collect()
    } else {
        let Some(parsed) = parse_exact_string_case_spec(&args[1]) else {
            return Ok(residual());
        };
        let rules = match parsed {
            ParsedExactStringCaseSpec::Guarded(r) => r,
            ParsedExactStringCaseSpec::Unguarded(ExactStringCaseSpec::Rules(r)) => r
                .into_iter()
                .map(|rule| GuardedExactStringCaseRule { rule, guard: None })
                .collect(),
            ParsedExactStringCaseSpec::Unguarded(spec @ ExactStringCaseSpec::Patterns(_)) => {
                let mut out = values
                    .iter()
                    .map(|v| list_expr(matcher::collect_string_cases(v, &spec, limit, config)));
                return Ok(Next::Done(if list {
                    list_expr(out.collect())
                } else {
                    out.next().ok_or_else(invalid)?
                }));
            }
        };
        rules
            .into_iter()
            .map(|r| {
                let (ExactStringCaseOutput::Immediate(output)
                | ExactStringCaseOutput::Delayed(output)) = r.rule.output;
                Rule {
                    pattern: r.rule.pattern,
                    output,
                    guard: r.guard,
                }
            })
            .collect()
    };
    values.reverse();
    let Some(first) = values.pop() else {
        return Ok(Next::Done(list_expr(Vec::new())));
    };
    Ok(Next::Run(Box::new(Strings {
        rules,
        list,
        replace,
        values,
        limit,
        config,
        chars: first.chars().collect(),
        index: 0,
        rule: 0,
        end: 0,
        accepted: 0,
        phase: Phase::Scan,
        bindings: SymbolExprMap::default(),
        text: String::new(),
        matches: Vec::new(),
        output: Vec::new(),
    })))
}

fn invalid() -> EvalError {
    EvalError::VmError("invalid string match cursor".into())
}

impl Strings {
    fn next_rule(mut self: Box<Self>) -> library::Result {
        self.rule += 1;
        self.phase = Phase::Scan;
        self.bindings.clear();
        Ok(Next::Run(self))
    }
    fn finish_value(mut self: Box<Self>) -> library::Result {
        let value = if self.replace {
            self.text.extend(self.chars[self.index..].iter());
            Expr::string(std::mem::take(&mut self.text))
        } else {
            list_expr(std::mem::take(&mut self.matches))
        };
        if !self.list {
            return Ok(Next::Done(value));
        }
        self.output.push(value);
        let Some(next) = self.values.pop() else {
            return Ok(Next::Done(list_expr(self.output)));
        };
        self.chars = next.chars().collect();
        self.rule = 0;
        self.index = 0;
        self.accepted = 0;
        self.phase = Phase::Scan;
        self.bindings.clear();
        Ok(Next::Run(self))
    }
    fn output(mut self: Box<Self>, i: usize) -> library::Result {
        let rule = &self.rules[self.rule];
        let expr = if let Some(guard) = rule.guard.as_ref().and_then(|g| g.guards.get(i)) {
            self.phase = Phase::Guard(i);
            library::guard_with_bindings(guard, &self.bindings)
        } else {
            self.phase = Phase::Output;
            substitute_lexical_bindings(&rule.output, &self.bindings, &BTreeSet::new())
        };
        Ok(Next::Call(expr, self))
    }
}

impl Cursor for Strings {
    fn advance(mut self: Box<Self>, _: &mut Session, answer: Option<Expr>) -> library::Result {
        match self.phase {
            Phase::Guard(i) => {
                return if is_system_symbol_name(&answer.ok_or_else(invalid)?, "True") {
                    self.output(i + 1)
                } else {
                    self.next_rule()
                };
            }
            Phase::Output => {
                let value = answer.ok_or_else(invalid)?;
                if self.replace {
                    if let Some(text) = expr_as_string(&value) {
                        self.text.push_str(text);
                    } else {
                        self.text.push_str(&value.to_string());
                    }
                    if self.end == self.index && self.index < self.chars.len() {
                        self.text.push(self.chars[self.index]);
                    }
                } else {
                    self.matches.push(value);
                }
                let Some(next) = next_string_match_index(
                    self.index,
                    self.end,
                    self.chars.len(),
                    self.config.overlaps,
                ) else {
                    return self.finish_value();
                };
                self.index = next;
                self.accepted += 1;
                self.rule = 0;
                self.bindings.clear();
                self.phase = Phase::Scan;
                return Ok(Next::Run(self));
            }
            Phase::Scan => (),
        }
        if self.accepted >= self.limit {
            return self.finish_value();
        }
        let Some(rule) = self.rules.get(self.rule) else {
            // All rules failed at this index. Copy the run of characters that
            // no rule can start at in one step instead of one VM round trip
            // per character; a match at the next index is handed back to the
            // normal Scan phase, and the budget bounds interrupt latency.
            let mut budget = 1024;
            loop {
                let Some(ch) = self.chars.get(self.index).copied() else {
                    return self.finish_value();
                };
                if self.replace {
                    self.text.push(ch);
                }
                self.index += 1;
                self.rule = 0;
                budget -= 1;
                if budget == 0 || self.index >= self.chars.len() {
                    return Ok(Next::Run(self));
                }
                let matches = self.rules.iter().any(|rule| {
                    matcher::best_pattern_match_state(
                        &rule.pattern,
                        &self.chars,
                        self.index,
                        self.config.match_config,
                    )
                    .is_some()
                });
                if matches {
                    return Ok(Next::Run(self));
                }
            }
        };
        let Some(hit) = matcher::best_pattern_match_state(
            &rule.pattern,
            &self.chars,
            self.index,
            self.config.match_config,
        ) else {
            return self.next_rule();
        };
        self.end = hit.end;
        self.bindings = hit.bindings;
        self.output(0)
    }
    fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        v.visit_vm_capacity(self.rules.capacity(), size_of::<Rule>());
        for rule in &self.rules {
            rule.pattern.vm_capacity(v);
            if let Some(g) = &rule.guard {
                v.visit_vm_capacity(g.guards.len(), size_of::<Expr>());
            }
        }
        v.visit_vm_capacity(self.values.capacity(), size_of::<String>());
        for e in &self.values {
            v.visit_vm_capacity(e.capacity(), 1);
        }
        v.visit_vm_capacity(self.chars.capacity(), size_of::<char>());
        v.visit_vm_capacity(self.text.capacity(), 1);
        v.visit_vm_capacity(self.bindings.capacity(), size_of::<(Symbol, Expr)>());
        v.visit_vm_capacity(
            self.matches.capacity() + self.output.capacity(),
            size_of::<Expr>(),
        );
    }
}

impl StringPattern {
    fn vm_capacity(&self, v: &mut dyn FrameRootVisitor) {
        match self {
            Self::Literal(chars) => v.visit_vm_capacity(chars.capacity(), size_of::<char>()),
            Self::Capture { inner, .. }
            | Self::Shortest(inner)
            | Self::Longest(inner)
            | Self::Repeated { pattern: inner, .. } => {
                v.visit_vm_capacity(1, size_of::<Self>());
                inner.vm_capacity(v);
            }
            Self::Sequence(parts) | Self::Alternatives(parts) => {
                v.visit_vm_capacity(parts.capacity(), size_of::<Self>());
                for p in parts {
                    p.vm_capacity(v);
                }
            }
            Self::Except { excluded, inner } => {
                v.visit_vm_capacity(1 + usize::from(inner.is_some()), size_of::<Self>());
                excluded.vm_capacity(v);
                if let Some(p) = inner {
                    p.vm_capacity(v);
                }
            }
            Self::RegularExpression(r) => r.vm_capacity(v),
            _ => (),
        }
    }
}
