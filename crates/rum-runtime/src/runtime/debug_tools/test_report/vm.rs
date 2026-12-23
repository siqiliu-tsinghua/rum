//! Each option, test input and comparison is a child bytecode evaluation.
//! The buffered input capture ends before the comparison evaluates expected output.
use super::model::{TestCaseSpec, TestReportOptions};
use super::*;
use crate::runtime::kernel_api::{FrameRootTrace, FrameRootVisitor};
use crate::runtime::model::OutputMark;
use crate::runtime::vm::scope::{Next, Phase};

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) struct Report {
    args: SharedArgs,
    properties: Option<Expr>,
    options: TestReportOptions,
    tests: Vec<Expr>,
    rendered: Vec<Expr>,
    successes: usize,
}

#[derive(rum_derive::FrameRootTrace)]
pub(in crate::runtime) enum ReportPhase {
    Option(Report, SymbolOptions, usize),
    Input(Report, TestCaseSpec, Option<Vec<Expr>>, Instant, OutputMark),
    Compare(Report, TestCaseSpec, Option<Vec<Expr>>, EvalCapturedOutcome),
}

impl Session {
    pub(in crate::runtime) fn vm_report(&mut self, args: SharedArgs) -> Result<Next, EvalError> {
        let head = system_expr("TestReport");
        let (p, explicit) = match args.as_ref() {
            [_] => (None, None),
            [_, second] => match self.parse_test_report_options(second) {
                Some(opts) => (None, Some(opts)),
                None => (Some(second.clone()), None),
            },
            [_, p, opt] => match self.parse_test_report_options(opt) {
                Some(opts) => (Some(p.clone()), Some(opts)),
                None => return Ok(Next::Return(Expr::call_with_shared_args(head, args))),
            },
            _ => return Ok(Next::Return(Expr::call_with_shared_args(head, args))),
        };
        let r = Report {
            args,
            properties: p,
            options: Default::default(),
            tests: vec![],
            rendered: vec![],
            successes: 0,
        };
        if let Some(opts) = explicit {
            r.options(self, opts, 0)
        } else {
            r.begin(self)
        }
    }
}

impl Report {
    fn options(
        mut self,
        s: &mut Session,
        explicit: SymbolOptions,
        mut i: usize,
    ) -> Result<Next, EvalError> {
        while let Some(key) = ["SameTest", "TimeConstraint", "MemoryConstraint"].get(i) {
            match s.raw_option_value_for_symbol(Some(&explicit), &Symbol::system("TestReport"), key)
            {
                Some((v, false)) => {
                    return Ok(Next::Eval(
                        v,
                        Phase::Report(Box::new(ReportPhase::Option(self, explicit, i))),
                    ));
                }
                other => self.set(i, other.map(|(v, _)| v)),
            }
            i += 1;
        }
        self.begin(s)
    }
    fn set(&mut self, i: usize, value: Option<Expr>) {
        match i {
            0 => self.options.same_test = Some(value.unwrap_or_else(|| system_expr("SameQ"))),
            1 => {
                self.options.time_constraint =
                    value.filter(|v| !is_system_symbol_name(v, "Infinity"))
            }
            _ => {
                self.options.memory_constraint =
                    value.filter(|v| !is_system_symbol_name(v, "Infinity"))
            }
        }
    }
    fn begin(mut self, s: &mut Session) -> Result<Next, EvalError> {
        if let Some(merged) = s.merge_test_report_objects(&self.args[0]) {
            return self.finish(s, merged);
        }
        let Some(tests) = parsing::parse_test_case_exprs(&self.args[0]) else {
            return Ok(Next::Return(Expr::call_with_shared_args(
                system_expr("TestReport"),
                self.args,
            )));
        };
        self.tests = tests;
        self.next(s)
    }
    fn finish(self, s: &mut Session, report: Expr) -> Result<Next, EvalError> {
        s.project_association_properties(
            "TestReport",
            &[Expr::string("<omitted>")],
            report,
            self.properties,
        )
        .map(Next::Return)
    }
    fn next(mut self, s: &mut Session) -> Result<Next, EvalError> {
        let Some(expr) = self.tests.get(self.rendered.len()) else {
            let values = std::mem::take(&mut self.rendered);
            let summary = report::render_test_report_summary(
                self.successes,
                values.len() - self.successes,
                values,
            );
            return self.finish(s, summary);
        };
        let Some(case) = parsing::parse_test_case(expr) else {
            return Ok(Next::Return(Expr::call_with_shared_args(
                system_expr("TestReport"),
                self.args,
            )));
        };
        let expected = s.normalize_expected_message_exprs(case.expected_messages.clone())?;
        let wrapped =
            evaluation::wrap_test_case_with_constraints(case.input.clone(), &self.options);
        Ok(Next::Eval(
            wrapped,
            Phase::Report(Box::new(ReportPhase::Input(
                self,
                case,
                expected,
                Instant::now(),
                s.output_mark(),
            ))),
        ))
    }
}

impl ReportPhase {
    pub(in crate::runtime) fn input_index(&self) -> Option<usize> {
        match self {
            Self::Input(report, ..) => Some(report.rendered.len()),
            _ => None,
        }
    }

    pub(in crate::runtime) fn mark(&self) -> Option<OutputMark> {
        if let Self::Input(_, _, _, _, mark) = self {
            Some(*mark)
        } else {
            None
        }
    }
    pub(in crate::runtime) fn resume(
        self,
        s: &mut Session,
        result: Result<Expr, EvalError>,
    ) -> Result<Next, EvalError> {
        match self {
            Self::Option(mut r, explicit, i) => {
                r.set(i, Some(result?));
                r.options(s, explicit, i + 1)
            }
            Self::Input(r, case, expected, started, mark) => {
                let outcome = s.finalize_top_level_control_flow(result);
                let outcome = s.finish_eval_expr_with_stream_capture(started, mark, outcome)?;
                let actual = evaluation::finish_test_case_input_outcome(started, outcome);
                let f = case
                    .same_test
                    .clone()
                    .or_else(|| r.options.same_test.clone())
                    .unwrap_or_else(|| system_expr("SameQ"));
                let compare = Expr::call(f, vec![actual.value.clone(), case.expected.clone()]);
                Ok(Next::Eval(
                    compare,
                    Phase::Report(Box::new(Self::Compare(r, case, expected, actual))),
                ))
            }
            Self::Compare(mut r, case, expected, actual) => {
                let output_match = is_system_symbol_name(&result?, "True");
                let messages: Vec<_> = actual
                    .messages
                    .iter()
                    .cloned()
                    .map(runtime_message_name_expr)
                    .collect();
                let messages_match = expected.as_deref().unwrap_or(&[]) == messages;
                let (success, value) = report::render_test_case_result(
                    case,
                    expected,
                    actual,
                    messages_match,
                    output_match,
                );
                r.rendered.push(value);
                r.successes += usize::from(success);
                r.next(s)
            }
        }
    }
}

impl ReportPhase {
    pub(in crate::runtime) fn visit_capacity(&self, v: &mut dyn FrameRootVisitor) {
        use crate::runtime::vm::scope::visit_vec;
        let report = match self {
            Self::Option(report, options, _) => {
                v.visit_vm_capacity(options.capacity(), size_of::<SymbolOptionEntry>());
                report
            }
            Self::Input(report, case, expected, ..) | Self::Compare(report, case, expected, _) => {
                if let Some(e) = expected {
                    visit_vec(v, e);
                }
                if let Some(e) = &case.expected_messages {
                    visit_vec(v, e);
                }
                if let Self::Compare(_, _, _, actual) = self {
                    visit_vec(v, &actual.messages);
                    visit_vec(v, &actual.prints);
                    for m in &actual.messages {
                        v.visit_vm_capacity(
                            m.text.capacity() + m.tag.capacity() + m.symbol.capacity(),
                            1,
                        );
                    }
                    for p in &actual.prints {
                        v.visit_vm_capacity(p.capacity(), 1);
                    }
                }
                report
            }
        };
        visit_vec(v, &report.tests);
        visit_vec(v, &report.rendered);
    }
}
