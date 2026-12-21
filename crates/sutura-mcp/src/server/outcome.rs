//! Rendering a port's outcome as one [`CallToolResult`] shape - split out of `server.rs` (not a
//! second concern) purely because `cargo xtask max-lines` caps a file at a thousand lines: these
//! six functions turn an outcome (an answer, a refusal, a shed question, a timed-out wait, or a
//! failure) into the one result shape every call site above hands back, and share nothing with the
//! admission or dispatch code around them beyond the types below.

use rmcp::model::{CallToolResult, ContentBlock};
use sutura_app::agent_result::{AgentFailure, CertifiedResult, RawResult};
use sutura_app::surface::{SurfaceFailure, cause_chain};
use sutura_config::RequestTimeout;
use sutura_runtime::AtCapacity;

use crate::wire::{OutcomeContent, RawContent};

/// A raw answer or refusal, as one result shape - [`produced`]'s shape, over [`RawContent`].
pub(super) fn raw_produced(outcome: RawResult) -> CallToolResult {
    let outcome = match outcome {
        RawResult::Produced(outcome) => outcome,
        RawResult::Failed(failure) => return failed(failure.into()),
    };
    let content = RawContent::from(outcome);
    success(&content, content.as_text())
}

/// The peer waited out `server.request_timeout_seconds` and the question is still running.
///
/// **A failure and not a refusal**, for `at_capacity`'s reason one bound over: nothing was judged.
/// The HTTP surface answers the same fact `408` with `code: timeout`, and the argument for the
/// channel is the same - a caller must be able to tell *this went wrong* from *you may not ask
/// that*.
///
/// **No digits in the sentence, and that is the same call `at_capacity` makes.** The deadline is the
/// operator's own configuration: the answer to a bound too small for the questions a deployment
/// gets is a settings change or a narrower catalog, and neither is something the asking model can
/// do. So the number goes to the log, where an operator reads it.
///
/// **It does not say *try again*, deliberately.** The question is still executing and still holds
/// its slot, so an immediate repeat costs a second slot for the same answer. What it says instead is
/// the one thing the caller can act on: ask for less.
pub(super) fn outran_its_deadline(reply: RequestTimeout) -> CallToolResult {
    tracing::warn!(
        request_timeout_seconds = reply.seconds(),
        "gave up waiting for a tool call's answer: the question is still running and keeps its slot"
    );
    failed(AgentFailure::Timeout)
}

/// Every execution slot was taken for the whole admission window, so the question was shed.
///
/// **A failure and not a refusal**, which is the same call `sutura_http::problem` makes for the same
/// fact: a `RefusalReason` says *do not ask this again*, and this question was never judged - it did
/// not run. So it comes back on the third channel, with the one thing an agent can act on. Waiting
/// helps here, which is why the sentence says so and the `SurfaceFailure::Warehouse` one does not.
///
/// **The two numbers go to the log and not into the model's context.** They are an operator's own
/// configuration: the answer to a bound too small for the machine is a settings change, and the
/// answer to a window that expires under normal load is another replica. Neither is something the
/// caller can do.
pub(super) fn at_capacity(shed: &AtCapacity) -> CallToolResult {
    tracing::warn!(
        max_concurrent_queries = shed.bound(),
        admission_timeout_seconds = shed.waited().as_secs(),
        "shed a tool call: every execution slot was taken for the whole admission window"
    );
    failed(AgentFailure::AtCapacity)
}

/// An answer or a refusal, as one result shape.
pub(super) fn produced(outcome: CertifiedResult) -> CallToolResult {
    let outcome = match outcome {
        CertifiedResult::Produced(outcome) => outcome,
        CertifiedResult::Failed(failure) => return failed(failure.into()),
    };
    let content = OutcomeContent::from(&outcome);
    success(&content, content.as_text())
}

pub(super) fn success(content: &impl serde::Serialize, text: String) -> CallToolResult {
    match serde_json::to_value(content) {
        Ok(value) => {
            let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
            result.structured_content = Some(value);
            result
        }
        Err(error) => {
            tracing::error!(%error, "could not serialize tool outcome");
            failed(AgentFailure::Internal)
        }
    }
}

/// Something went wrong, said with no detail taken from the cause.
///
/// The text of a `SurfaceFailure`'s chain is a path, a table or a column, and this result reaches a
/// model's context. The cause goes to the log instead, which is the one place text is the point -
/// the same judgement `sutura_http::problem`'s internal failure already makes.
pub(super) fn could_not_answer(failure: &SurfaceFailure) -> CallToolResult {
    tracing::error!(error = %failure, causes = ?cause_chain(failure), "the agent surface could not answer");
    failed(AgentFailure::from(failure))
}

#[derive(serde::Serialize)]
struct FailureContent {
    outcome: &'static str,
    code: &'static str,
    retry: &'static str,
}

/// A cause-free tool failure, with the same code and retry guidance as the app.
#[expect(clippy::disallowed_methods, reason = "the typed renderer is the one SDK error constructor")]
pub(super) fn failed(failure: AgentFailure) -> CallToolResult {
    let detail = match failure {
        AgentFailure::AtCapacity => {
            "this deployment is already answering as many questions at once as it admits, and no slot came free while this call waited; ask again shortly"
        }
        AgentFailure::Timeout => {
            "this deployment gave up waiting for the answer to this question. It may still be running, so asking the same question again will not be faster and will take a second execution slot; ask for a narrower time range or fewer dimensions"
        }
        AgentFailure::Unavailable => "the data system did not answer",
        AgentFailure::IdentityUnavailable => {
            "the identity provider this deployment depends on did not answer; this may work if you try again shortly"
        }
        AgentFailure::IdentityNotLinked => {
            "your account is not linked at the identity provider this source runs you through; retrying will not help until it is linked"
        }
        AgentFailure::Internal => "this deployment could not answer",
    };
    let mut result = CallToolResult::error(vec![ContentBlock::text(detail)]);
    let content = FailureContent {
        outcome: "failure",
        code: failure.code(),
        retry: failure.retry().code(),
    };
    match serde_json::to_value(content) {
        Ok(value) => result.structured_content = Some(value),
        Err(error) => tracing::error!(%error, "could not serialize tool failure"),
    }
    result
}

#[cfg(test)]
mod tests {
    use rmcp::model::ContentBlock;
    use sutura_app::surface::{ErasedCause, SurfaceFailure};

    #[test]
    fn a_caller_with_no_linked_account_is_told_to_link_it_not_to_retry() {
        let result = super::could_not_answer(&SurfaceFailure::NotLinked {
            cause: ErasedCause::from("no account linked"),
        });
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let text = result
            .content
            .first()
            .and_then(ContentBlock::as_text)
            .map(|block| block.text.clone())
            .expect("a failure carries a text block");
        assert!(text.contains("not linked") && !text.contains("try again"), "{text}");
    }

    #[test]
    fn a_success_payload_that_cannot_serialize_returns_a_redacted_failure() {
        struct Broken;

        impl serde::Serialize for Broken {
            fn serialize<S>(&self, _serializer: S) -> Result<S::Ok, S::Error>
            where
                S: serde::Serializer,
            {
                Err(serde::ser::Error::custom("private serialization detail"))
            }
        }

        let result = super::success(&Broken, String::from("private result text"));
        assert_eq!(result.is_error, Some(true));
        assert_eq!(
            result.structured_content.as_ref().and_then(|value| value["code"].as_str()),
            Some("internal")
        );
        let wire = serde_json::to_string(&result).expect("a failure can be serialized");
        assert!(!wire.contains("private"), "{wire}");
    }
}
