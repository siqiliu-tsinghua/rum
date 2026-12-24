//! Retire an admitted, unserviceable input request without changing its reason.
use rum_host::{
    HostCancelHandle, HostEvalOutcome, HostFailureCode, HostInputSuspension, HostSession,
    HostStructuredOutput, HostStructuredOutputKind, HostTerminationReason, Ordered,
};

pub(super) fn eval_without_input(
    session: &mut HostSession,
    cancel: &HostCancelHandle,
    code: &str,
) -> Ordered<HostEvalOutcome> {
    let first = session.eval_for_adapter(code);
    let HostEvalOutcome::InputRequired(wait) = first.outcome() else {
        return first;
    };
    let request = wait.request.clone();
    drop(first);
    cancel.cancel();
    // Resume consumes cancellation before input conversion. This publication
    // already owns the entire prefix, including deferred and cleanup events.
    let retired = session.resume_for_adapter("");
    let notice = retired.has_implicit_cancel();
    retired.omit_implicit_cancel().map_outcome(|outcome| {
        let (prints, mut messages, trace) = match outcome {
            HostEvalOutcome::Success(response)
                if response.termination == Some(HostTerminationReason::Cancelled) =>
            {
                (response.prints, response.messages, response.trace)
            }
            HostEvalOutcome::Failure(failure) if failure.code == HostFailureCode::Cancelled => {
                (failure.prints, failure.messages, failure.trace)
            }
            // A synthetic failure has no checkpoint to splice into the wait.
            other => return other,
        };
        if notice {
            messages.pop();
        }
        let mut suspension = HostInputSuspension {
            request,
            prints,
            messages,
            trace,
            outputs: Vec::new(),
        };
        // Keep the public descriptive outcome consistent with the rendered output,
        // without exposing the cancellation's synthetic result or message.
        suspension.outputs = suspension
            .prints
            .iter()
            .map(|text| HostStructuredOutput {
                kind: HostStructuredOutputKind::Print,
                text: text.clone(),
            })
            .chain(
                suspension
                    .messages
                    .iter()
                    .map(|message| HostStructuredOutput {
                        kind: HostStructuredOutputKind::Message,
                        text: format!("{}::{}: {}", message.symbol, message.tag, message.text),
                    }),
            )
            .chain(suspension.trace.iter().map(|event| HostStructuredOutput {
                kind: HostStructuredOutputKind::Trace,
                text: format!("{event:?}"),
            }))
            .collect();
        HostEvalOutcome::InputRequired(suspension)
    })
}
