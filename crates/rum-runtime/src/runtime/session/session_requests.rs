use super::super::*;
use super::request_errors::request_syntax_failure;
use crate::runtime::model::OutputMark;
use crate::suspended_request_error;
use std::num::NonZeroU64;

mod batch;
mod checkpoint;
mod eval;
mod ordered;
mod publication;
mod resume;
mod retirement;
mod tickets;

use checkpoint::RequestCheckpoint;
use tickets::admission_owner;

type OrderCollector<'a> = Option<&'a mut StreamOrder>;

impl Session {
    #[doc(hidden)]
    pub fn finish_cancelled_pending_evaluation_request(
        &mut self,
    ) -> Result<Option<SessionEvalResponse>, SessionRequestFailure> {
        self.retire_cancelled(None)
    }

    pub fn complete_request(&self, prefix: &str) -> SessionCompletionResponse {
        let prefix = prefix.trim().to_string();
        let matches = self.complete_symbol_prefix(&prefix);

        SessionCompletionResponse { prefix, matches }
    }

    pub fn is_complete_request(&self, input: &str) -> SessionIsCompleteResponse {
        if input.trim().is_empty() {
            return SessionIsCompleteResponse {
                status: SessionCompletenessStatus::Complete,
                indent: None,
                diagnostic: None,
            };
        }

        match parse_with_diagnostics(input) {
            Ok(_) => SessionIsCompleteResponse {
                status: SessionCompletenessStatus::Complete,
                indent: None,
                diagnostic: None,
            },
            Err(diagnostic) => {
                let diagnostic = diagnostic.structured();

                if diagnostic.is_incomplete {
                    SessionIsCompleteResponse {
                        status: SessionCompletenessStatus::Incomplete,
                        indent: Some(suggest_continuation_indent(input)),
                        diagnostic: Some(diagnostic),
                    }
                } else {
                    SessionIsCompleteResponse {
                        status: SessionCompletenessStatus::Invalid,
                        indent: None,
                        diagnostic: Some(diagnostic),
                    }
                }
            }
        }
    }

    pub fn parse_request(
        &self,
        input: &str,
    ) -> Result<SessionParseResponse, SessionRequestFailure> {
        let parsed = parse_with_diagnostics(input).map_err(request_syntax_failure)?;
        Ok(SessionParseResponse { parsed })
    }

    pub fn lower_request(
        &mut self,
        input: &str,
    ) -> Result<SessionLowerResponse, SessionRequestFailure> {
        let checkpoint = RequestCheckpoint::new(self);
        let parsed = parse_with_diagnostics(input).map_err(request_syntax_failure)?;
        let expr = self.lower_syntax_expr(parsed.syntax()).map_err(|err| {
            self.finish_request_failure(None, checkpoint, ReportedOutput::at(checkpoint.mark), err)
        })?;

        Ok(SessionLowerResponse { expr })
    }

    pub fn inspect_request(&self, name: &str) -> Option<SessionInspectResponse> {
        let info = self.inspect(name)?;
        let definitions = self.inspect_definition_catalog(name).unwrap_or_default();
        let message_catalog = self.inspect_message_catalog(Some(name)).unwrap_or_default();

        Some(SessionInspectResponse {
            info,
            definitions,
            message_catalog,
        })
    }
}

fn suggest_continuation_indent(input: &str) -> String {
    let base_indent = input
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map(|line| {
            line.chars()
                .take_while(|ch| ch.is_whitespace())
                .collect::<String>()
        })
        .unwrap_or_default();

    format!("{base_indent}  ")
}
