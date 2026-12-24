//! Opt-in non-interactive writes. The kernel streams an unblocked line to
//! stdout immediately. Only messages and blocked lines arrive in this suffix.
use super::*;
use rum_host::{HostOutputEvent, Ordered};

const BLOCKED_PRINT_BYTES: usize = 8 * 1024 * 1024;

fn write_suffix(view: &Ordered<HostEvalOutcome>, seen: usize) -> io::Result<()> {
    for event in view.events_from(seen) {
        match event {
            HostOutputEvent::Print(line) => write_stdout_line(line)?,
            HostOutputEvent::Message(message) => {
                writeln!(io::stderr().lock(), "{}", render_host_message(message))?;
            }
        }
    }
    Ok(())
}

pub(super) fn eval_request(
    session: &mut HostSession,
    error_context: &str,
    request: impl FnOnce(&mut HostSession) -> Ordered<HostEvalOutcome>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let cancel = session.cancel_handle();
    let broken_pipe = Arc::new(AtomicBool::new(false));
    let retiring = Arc::new(AtomicBool::new(false));
    let in_cleanup = Arc::clone(&retiring);
    let sink = stdout_print_sink(cancel.clone(), Arc::clone(&broken_pipe), move || {
        in_cleanup.load(Ordering::Relaxed)
    });
    if !session.set_ordered_print_sink(sink, BLOCKED_PRINT_BYTES) {
        return Err(
            io::Error::other("ordered writer requires an idle session without a sink").into(),
        );
    }

    let view = request(session);
    let mut writes = if broken_pipe.load(Ordering::Relaxed) {
        Ok(())
    } else {
        write_suffix(&view, 0)
    };
    if matches!(view.outcome(), HostEvalOutcome::InputRequired(_)) {
        // A failed write must never strand the guest or skip its cleanup.
        if writes.is_err() {
            broken_pipe.store(true, Ordering::Relaxed);
        }
        retiring.store(true, Ordering::Relaxed);
        cancel.cancel();
        let retired = session.eval_ordered("").omit_implicit_cancel();
        if writes.is_ok() && !broken_pipe.load(Ordering::Relaxed) {
            writes = write_suffix(&retired, view.event_count());
        }
    }
    session.clear_print_sink();
    if let Err(error) = writes {
        if error.kind() == io::ErrorKind::BrokenPipe {
            return Ok(ExitCode::SUCCESS);
        }
        return Err(error.into());
    }
    if broken_pipe.load(Ordering::Relaxed) {
        return Ok(ExitCode::SUCCESS);
    }
    match view.into_outcome() {
        HostEvalOutcome::Success(done) => {
            write_stdout_line(&done.value.text)?;
            Ok(ExitCode::SUCCESS)
        }
        HostEvalOutcome::Failure(mut failure) => {
            if let Some(code) = exit_code_from_failure(&failure) {
                return Ok(code);
            }
            failure.messages.clear();
            Err(host_failure_to_cli_error(failure, error_context))
        }
        HostEvalOutcome::InputRequired(mut wait) => {
            wait.messages.clear();
            Err(input_suspension_to_cli_error(wait))
        }
    }
}
