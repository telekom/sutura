//! Scoped catalog search on the blocking pool.

use std::sync::Arc;
use std::time::Instant;

use rmcp::model::CallToolResult;
use sutura_app::surface::{Surface, cause_chain};
use sutura_config::RequestTimeout;
use sutura_domain::warehouse::deadline::Deadline;

use super::{Turn, outcome};

pub(super) async fn call<S>(
    service: &Arc<S>,
    turn: Turn<'_>,
    reply: RequestTimeout,
    context: sutura_domain::identity::RequestContext,
    can_run_sql: bool,
    input: sutura_app::catalog_search::SearchInput,
    prose: sutura_app::prompt::CatalogProse,
) -> Result<CallToolResult, rmcp::ErrorData>
where
    S: Surface,
{
    let deadline = Deadline::opened_at(Instant::now(), reply.budget());
    let search = async {
        let slot = match turn.admit().await {
            Ok(slot) => slot,
            Err(shed) => return Ok(outcome::at_capacity(&shed)),
        };
        let service = Arc::clone(service);
        let working = sutura_runtime::spawn_carrying_span(move || {
            let result = service.search_catalog(
                &context,
                can_run_sql,
                input.request(),
                input.order(),
                input.catalogs(),
                input.after(),
                deadline,
            );
            drop(slot);
            result
        });
        match working.await {
            Ok(Ok(mut page)) => {
                if matches!(prose, sutura_app::prompt::CatalogProse::Omitted) {
                    page.omit_prose();
                }
                match serde_json::to_value(page) {
                    Ok(value) => {
                        let mut result = CallToolResult::success(vec![rmcp::model::ContentBlock::text(value.to_string())]);
                        result.structured_content = Some(value);
                        Ok(result)
                    }
                    Err(cause) => {
                        tracing::error!(error = %cause, "the catalog search page could not be encoded");
                        Ok(outcome::failed(sutura_app::agent_result::AgentFailure::Internal))
                    }
                }
            }
            Ok(Err(cause)) => {
                if !cause.is_invalid_request() {
                    tracing::error!(error = %cause, causes = ?cause_chain(&cause), "the catalog search could not answer");
                }
                match cause.class() {
                    sutura_app::catalog_search::SearchErrorClass::InvalidRequest => {
                        Err(super::RenderedCause::outer_only(&cause).into_error_data())
                    }
                    sutura_app::catalog_search::SearchErrorClass::Unavailable => {
                        Ok(outcome::failed(sutura_app::agent_result::AgentFailure::Unavailable))
                    }
                    sutura_app::catalog_search::SearchErrorClass::Internal => {
                        Ok(outcome::failed(sutura_app::agent_result::AgentFailure::Internal))
                    }
                }
            }
            Err(cause) => {
                tracing::error!(error = %cause, "searching the catalog panicked");
                Ok(outcome::failed(sutura_app::agent_result::AgentFailure::Internal))
            }
        }
    };
    tokio::time::timeout(reply.duration(), search)
        .await
        .unwrap_or_else(|_elapsed| Ok(outcome::outran_its_deadline(reply)))
}
