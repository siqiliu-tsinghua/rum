//! Own one admitted host request through input waits and terminal rendering.

use std::io::{self, BufRead, Write};

use rum_host::{
    HostCancelHandle, HostEvalOutcome, HostEvalSuccess, HostFailureCode, HostInputRequest,
    HostOutputEvent, HostSession, HostTerminationReason, Ordered,
};
use rum_terminal::{render_host_failure, render_host_message};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RequestExit {
    Continue,
    Eof,
}

pub(super) enum InputEvent {
    Answer(String),
    Eof,
    Interrupted,
}

/// An answer reader must own (or borrow) the source reader's buffering.
/// A terminal reader may advertise password entry only when it can
/// suppress all echo, including placeholders, and restore terminal state.
pub(super) trait RequestInput {
    fn password_available(&self) -> bool;
    fn read_answer(
        &mut self,
        password: bool,
        prompt: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<InputEvent>;
}

pub(super) struct AnswerInput<'a, R> {
    pub reader: &'a mut R,
    #[cfg(unix)]
    pub terminal: Option<&'a super::terminal::Terminal>,
}

impl<R: BufRead> RequestInput for AnswerInput<'_, R> {
    fn password_available(&self) -> bool {
        #[cfg(unix)]
        if self.terminal.is_some() {
            return true;
        }
        false
    }

    fn read_answer(
        &mut self,
        password: bool,
        prompt: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<InputEvent> {
        #[cfg(unix)]
        if let Some(terminal) = self.terminal {
            return terminal.read_answer(self.reader, password, prompt);
        }
        prompt()?;
        PlainInput(self.reader).read_answer(password)
    }
}

pub(super) struct PlainInput<'a, R>(pub(super) &'a mut R);

impl<R: BufRead> PlainInput<'_, R> {
    fn read_answer(&mut self, password: bool) -> io::Result<InputEvent> {
        if password {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "password input unavailable",
            ));
        }
        let mut answer = String::new();
        match self.0.read_line(&mut answer) {
            Ok(0) => Ok(InputEvent::Eof),
            Ok(_) => {
                // Remove one line ending, retaining whitespace and any preceding CR.
                if answer.ends_with('\n') {
                    answer.pop();
                    if answer.ends_with('\r') {
                        answer.pop();
                    }
                } else if answer.ends_with('\r') {
                    answer.pop();
                }
                Ok(InputEvent::Answer(answer))
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(InputEvent::Interrupted),
            Err(error) => Err(error),
        }
    }
}

/// Host outputs are cumulative across suspensions, including cancellation.
#[derive(Default)]
struct Delivered(usize);

impl Delivered {
    fn write(
        &mut self,
        output: &mut impl Write,
        outcome: &Ordered<HostEvalOutcome>,
    ) -> io::Result<()> {
        for event in outcome.events_from(self.0) {
            // A failed write may have delivered a prefix. Never replay that event.
            self.0 += 1;
            match event {
                HostOutputEvent::Print(line) => writeln!(output, "{line}")?,
                HostOutputEvent::Message(message) => {
                    writeln!(output, "{}", render_host_message(message))?
                }
            }
        }
        Ok(())
    }
}

pub(super) fn drive(
    session: &mut HostSession,
    input: &mut impl RequestInput,
    output: &mut impl Write,
    source: &str,
    render: impl FnOnce(&HostEvalSuccess) -> String,
) -> io::Result<RequestExit> {
    // A rejected overlap owns no cancellation handle and must preserve its caller.
    let cancel = session
        .pending_input_request()
        .is_none()
        .then(|| session.cancel_handle());
    let mut outcome = session.eval_for_borrowed_adapter(source);
    let mut delivered = Delivered::default();

    loop {
        let delivery = delivered.write(output, &outcome);
        match outcome.into_outcome() {
            HostEvalOutcome::Success(mut response) => {
                delivery?;
                response.messages.clear();
                writeln!(output, "{}", render(&response))?;
                return Ok(RequestExit::Continue);
            }
            HostEvalOutcome::Failure(mut failure) => {
                delivery?;
                failure.messages.clear();
                writeln!(output, "{}", render_host_failure(&failure))?;
                return Ok(RequestExit::Continue);
            }
            HostEvalOutcome::InputRequired(suspension) => {
                let cancel = cancel
                    .as_ref()
                    .expect("only an admitted evaluation can request input");
                let request = &suspension.request;
                // Keep every fallible operation inside the retirement boundary.
                let wait = (|| {
                    delivery?;
                    if request.password && !input.password_available() {
                        return Ok(None);
                    }
                    let prompt = if request.prompt.is_empty() {
                        "input> "
                    } else {
                        &request.prompt
                    };
                    let answer = input.read_answer(request.password, || {
                        output.write_all(prompt.as_bytes())?;
                        output.flush()
                    })?;
                    if request.password && matches!(answer, InputEvent::Answer(_)) {
                        // Hidden entry suppresses Enter's echo too. Start the
                        // guest result on its own line, inside the I/O boundary.
                        writeln!(output)?;
                    }
                    Ok(Some(answer))
                })();

                match wait {
                    Ok(Some(InputEvent::Answer(answer))) => {
                        outcome = session.resume_for_adapter(answer);
                    }
                    Ok(Some(InputEvent::Eof)) => {
                        abandon(
                            session,
                            cancel,
                            output,
                            &mut delivered,
                            request,
                            Abandon::Eof,
                        )?;
                        return Ok(RequestExit::Eof);
                    }
                    Ok(Some(InputEvent::Interrupted)) => {
                        abandon(
                            session,
                            cancel,
                            output,
                            &mut delivered,
                            request,
                            Abandon::Interrupt,
                        )?;
                        return Ok(RequestExit::Continue);
                    }
                    Ok(None) => {
                        abandon(
                            session,
                            cancel,
                            output,
                            &mut delivered,
                            request,
                            Abandon::Password,
                        )?;
                        return Ok(RequestExit::Continue);
                    }
                    Err(error) => {
                        // Even an unusable writer cannot prevent host retirement.
                        // Preserve the original I/O error after best-effort reporting.
                        let _ = abandon(
                            session,
                            cancel,
                            output,
                            &mut delivered,
                            request,
                            Abandon::Io,
                        );
                        return Err(error);
                    }
                }
            }
        }
    }
}

enum Abandon {
    Eof,
    Interrupt,
    Password,
    Io,
}

fn abandon(
    session: &mut HostSession,
    cancel: &HostCancelHandle,
    output: &mut impl Write,
    delivered: &mut Delivered,
    request: &HostInputRequest,
    reason: Abandon,
) -> io::Result<()> {
    cancel.cancel();
    // Cancellation wins before this dummy value is converted or delivered.
    let outcome = session.resume_for_adapter("");
    let outcome = outcome.omit_implicit_cancel();
    // End the unanswered prompt before the first deferred line or notice.
    let separator = writeln!(output);
    let cleanup = delivered.write(output, &outcome);
    // Report the input reason even if the cleanup writer failed.
    let notice = match reason {
        Abandon::Eof | Abandon::Interrupt => writeln!(output, "! input cancelled"),
        Abandon::Password | Abandon::Io => {
            let prompt = if request.prompt.is_empty() {
                String::new()
            } else {
                format!(": {}", request.prompt)
            };
            let detail = if matches!(reason, Abandon::Password) {
                " (password input unavailable)"
            } else {
                ""
            };
            writeln!(output, "! input required{prompt}{detail}")
        }
    };
    match outcome.into_outcome() {
        HostEvalOutcome::Success(response) => {
            if response.termination != Some(HostTerminationReason::Cancelled) {
                return Err(io::Error::other(format!(
                    "input cancellation returned unexpected termination: {:?}",
                    response.termination
                )));
            }
        }
        HostEvalOutcome::Failure(mut failure) => {
            if failure.code != HostFailureCode::Cancelled {
                failure.messages.clear();
                let _ = writeln!(output, "{}", render_host_failure(&failure));
                return Err(io::Error::other("input cancellation failed"));
            }
        }
        HostEvalOutcome::InputRequired(_) => {
            return Err(io::Error::other(
                "input cancellation left a pending request",
            ));
        }
    }
    separator.and(cleanup).and(notice)
}
