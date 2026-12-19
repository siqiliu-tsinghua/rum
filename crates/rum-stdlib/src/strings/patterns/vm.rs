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
    // Like the guarded pattern consumers, diagnose malformed bounds on
    // the prepared lhs before parsing rules or evaluating any options.
    if let Some(bad) = args.get(1).and_then(first_invalid_string_repeated_bounds) {
        let range = rum_runtime::core_builtin_specs()
            .iter()
            .find(|spec| spec.name == bad.symbol)
            .and_then(|spec| spec.messages.iter().find(|m| m.tag == "range"))
            .ok_or_else(invalid)?;
        s.push_message(
            bad.symbol,
            range.tag,
            range.template.replace("`1`", &bad.spec.to_string()),
        );
        return Ok(residual());
    }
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
        if validate_replacement_rules(&args[1]).is_none() {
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

// A malformed rule must still stop us before any delayed option runs. Only
// the list, rule shape and pattern can fail; splitting the RHS is infallible.
// Build the owned rules once in finish_options, not across a possible pause.
fn validate_replacement_rules(expr: &Expr) -> Option<()> {
    for rule in replacement_rule_items(expr)? {
        let (lhs, ..) = replacement_rule_parts(rule)?;
        parse_string_pattern(lhs)?;
    }
    Some(())
}

fn invalid() -> EvalError {
    EvalError::VmError("invalid string match cursor".into())
}

fn single_exact_literal<'a>(
    rules: &'a [Rule],
    replace: bool,
    match_config: StringPatternMatchConfig,
) -> Option<&'a [char]> {
    if replace && rules.len() == 1 && rules[0].guard.is_none() {
        matcher::exact_literal_pattern(&rules[0].pattern, match_config)
            .filter(|literal| !literal.is_empty())
    } else {
        None
    }
}

impl Strings {
    fn next_rule(mut self: Box<Self>) -> library::Result {
        self.rule += 1;
        self.phase = Phase::Scan;
        self.bindings.clear();
        Ok(Next::Run(self))
    }

    // Even in a mixed rule list, an exact literal has at most one end and
    // no bindings. Share this test with lookahead; unlike the single-rule
    // bulk scan it changes neither the cursor position nor the guard order.
    fn match_rule(&self, rule: &Rule) -> Option<matcher::StringPatternMatchState> {
        let config = self.config.match_config;
        if self.replace {
            if let Some(literal) = matcher::exact_literal_pattern(&rule.pattern, config) {
                if !self.chars.get(self.index..)?.starts_with(literal) {
                    return None;
                }
                return Some(matcher::StringPatternMatchState {
                    end: self.index + literal.len(),
                    bindings: SymbolExprMap::default(),
                });
            }
        }
        matcher::best_pattern_match_state(&rule.pattern, &self.chars, self.index, config)
    }

    fn scan_after_all_rules_failed(mut self: Box<Self>) -> library::Result {
        let start = self.index;
        let len = self.chars.len();
        if let Some(literal) =
            single_exact_literal(&self.rules, self.replace, self.config.match_config)
        {
            if start >= len {
                return self.finish_value();
            }
            let limit = start.saturating_add(1024).min(len);
            let last_start = len.checked_sub(literal.len());
            let search_end = last_start.map_or(limit, |last| limit.min(last + 1));
            let mut cursor = start + 1;
            let match_start = loop {
                if cursor >= search_end {
                    break None;
                }
                let Some(offset) = self.chars[cursor..search_end]
                    .iter()
                    .position(|&ch| ch == literal[0])
                else {
                    break None;
                };
                let candidate = cursor + offset;
                if self.chars[candidate..].starts_with(literal) {
                    break Some(candidate);
                }
                cursor = candidate + 1;
            };
            let stop = match_start.unwrap_or(limit);
            self.text.extend(self.chars[start..stop].iter());
            self.index = stop;
            self.rule = 0;
            if let Some(candidate) = match_start {
                self.end = candidate + literal.len();
                self.bindings.clear();
                return self.output(0);
            }
            return if stop < len {
                Ok(Next::Run(self))
            } else {
                self.finish_value()
            };
        }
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
            if self
                .rules
                .iter()
                .any(|rule| self.match_rule(rule).is_some())
            {
                return Ok(Next::Run(self));
            }
        }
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
                if self.replace && self.end == self.chars.len() {
                    if let Some(literal) =
                        single_exact_literal(&self.rules, self.replace, self.config.match_config)
                    {
                        if !matches!(self.config.overlaps, StringSearchOverlaps::Overlapping)
                            || literal.len() == 1
                        {
                            self.index = self.end;
                            return self.finish_value();
                        }
                    }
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
        if let Some(literal) =
            single_exact_literal(&self.rules, self.replace, self.config.match_config)
        {
            if self.rule == 0 {
                if self.index >= self.chars.len() {
                    return self.finish_value();
                }
                if self.chars[self.index..].starts_with(literal) {
                    self.end = self.index + literal.len();
                    self.bindings.clear();
                    return self.output(0);
                }
            }
            return self.scan_after_all_rules_failed();
        }
        let Some(rule) = self.rules.get(self.rule) else {
            return self.scan_after_all_rules_failed();
        };
        let Some(hit) = self.match_rule(rule) else {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The fast run predicate is only equivalent to the general matcher for an
    /// exact, case-sensitive, non-empty literal; enumerate small strings to
    /// keep a false negative (which would skip a match) from ever passing.
    #[test]
    fn exact_literal_suffix_predicate_agrees_with_the_general_matcher() {
        let mut samples: Vec<Vec<char>> = Vec::new();
        for len in 0..=4 {
            for bits in 0..(1u32 << len) {
                samples.push(
                    (0..len)
                        .map(|i| if bits & (1 << i) == 0 { 'a' } else { 'b' })
                        .collect(),
                );
            }
        }
        let config = StringPatternMatchConfig::default();
        for literal_len in 1..=3 {
            for bits in 0..(1u32 << literal_len) {
                let literal: Vec<char> = (0..literal_len)
                    .map(|i| if bits & (1 << i) == 0 { 'a' } else { 'b' })
                    .collect();
                let pattern = StringPattern::Literal(literal.clone());
                let eligible = matcher::exact_literal_pattern(&pattern, config)
                    .filter(|literal| !literal.is_empty())
                    .expect("exact literals are eligible");
                assert_eq!(eligible, literal.as_slice());
                for chars in &samples {
                    for index in 0..chars.len() {
                        let general =
                            matcher::best_pattern_match_state(&pattern, chars, index, config)
                                .is_some();
                        let fast = chars[index..].starts_with(eligible);
                        assert_eq!(general, fast, "literal {literal:?} at {index} of {chars:?}");
                    }
                }
            }
        }
    }

    fn literal_rule(literal: &[char], output: &str) -> Rule {
        Rule {
            pattern: StringPattern::Literal(literal.to_vec()),
            guard: None,
            output: Expr::string(output),
        }
    }

    fn cursor(chars: &str, literal: &[char], output: &str) -> Box<Strings> {
        Box::new(Strings {
            rules: vec![literal_rule(literal, output)],
            values: Vec::new(),
            list: false,
            replace: true,
            config: StringCasesConfig::default(),
            limit: 1,
            chars: chars.chars().collect(),
            index: 0,
            rule: 0,
            end: 0,
            accepted: 0,
            phase: Phase::Scan,
            bindings: SymbolExprMap::default(),
            text: String::new(),
            matches: Vec::new(),
            output: Vec::new(),
        })
    }

    /// Drive the cursor to completion, answering a replacement call with
    /// `answer`; the answer must be the expected replacement every time.
    fn run_to_done(mut cursor: Box<dyn Cursor>, session: &mut Session, answer: &str) -> Expr {
        let mut pending = None;
        loop {
            match cursor.advance(session, pending.take()).unwrap() {
                Next::Done(value) => return value,
                Next::Run(next) => cursor = next,
                Next::Call(expr, next) => {
                    assert_eq!(expr, Expr::string(answer));
                    cursor = next;
                    pending = Some(Expr::string(answer));
                }
                Next::Tail(_) => panic!("unexpected tail step"),
            }
        }
    }

    /// A miss run longer than the 1,024-character budget must hand back to the
    /// Scan phase and still replace the literal at the end of the run.
    #[test]
    fn exact_literal_run_crosses_the_budget_and_replaces() {
        let chars = format!("{}ab", "z".repeat(1500));
        let expected = format!("{}X", "z".repeat(1500));
        let mut session = Session::new();
        let done = run_to_done(cursor(&chars, &['a', 'b'], "X"), &mut session, "X");
        assert_eq!(done, Expr::string(expected));
    }

    /// Case folding keeps the general matcher: an exact suffix test is not
    /// equivalent under IgnoreCase, so the run must still stop at "AB".
    #[test]
    fn ignore_case_keeps_the_general_lookahead() {
        let chars = format!("{}AB", "z".repeat(1500));
        let expected = format!("{}X", "z".repeat(1500));
        let mut cursor = cursor(&chars, &['a', 'b'], "X");
        cursor.config.match_config = StringPatternMatchConfig { ignore_case: true };
        let mut session = Session::new();
        let done = run_to_done(cursor, &mut session, "X");
        assert_eq!(done, Expr::string(expected));
    }

    /// More than one rule keeps the general lookahead; the run stops where the
    /// second rule can start.
    #[test]
    fn multiple_rules_keep_the_general_lookahead() {
        let chars = format!("{}cd", "z".repeat(1200));
        let expected = format!("{}Y", "z".repeat(1200));
        let mut cursor = cursor(&chars, &['a', 'b'], "X");
        cursor.rules.push(literal_rule(&['c', 'd'], "Y"));
        let mut session = Session::new();
        let done = run_to_done(cursor, &mut session, "Y");
        assert_eq!(done, Expr::string(expected));
    }

    #[test]
    fn exact_literal_scan_copies_between_unicode_matches_and_tail() {
        let mut cursor = cursor("异a异a", &['异'], "Q");
        cursor.limit = 10;
        let mut session = Session::new();
        let done = run_to_done(cursor, &mut session, "Q");
        assert_eq!(done, Expr::string("QaQa"));
    }

    #[test]
    fn exact_literal_scan_skips_false_first_character_candidates() {
        let mut cursor = cursor("aaaaaab", &['a', 'a', 'a', 'b'], "X");
        cursor.limit = 10;
        let mut session = Session::new();
        let done = run_to_done(cursor, &mut session, "X");
        assert_eq!(done, Expr::string("aaaX"));
    }

    #[test]
    fn exact_literal_matches_finish_at_the_end_and_respect_limit() {
        let mut all = cursor("abXabYab", &['a', 'b'], "Q");
        all.limit = 10;
        let mut session = Session::new();
        let done = run_to_done(all, &mut session, "Q");
        assert_eq!(done, Expr::string("QXQYQ"));
        let mut limited = cursor("abXabYab", &['a', 'b'], "Q");
        limited.limit = 2;
        let done = run_to_done(limited, &mut session, "Q");
        assert_eq!(done, Expr::string("QXQYab"));
    }

    /// Overlapping replacement advances by one character after a match, so a
    /// match ending at the input tail still leaves the trailing prefix for
    /// the following scan; only non-overlapping (or a one-character literal)
    /// can finish directly at the tail.
    #[test]
    fn overlapping_exact_literal_at_tail_keeps_trailing_character() {
        let mut cursor = cursor("aaaa", &['a', 'a'], "X");
        cursor.limit = 10;
        cursor.config.overlaps = StringSearchOverlaps::Overlapping;
        let mut session = Session::new();
        let done = run_to_done(cursor, &mut session, "X");
        assert_eq!(done, Expr::string("XXXa"));
    }
}
