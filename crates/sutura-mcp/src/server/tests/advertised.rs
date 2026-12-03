//! Whether a capability is advertised at all - the whole-set listing, the per-scope difference,
//! and the control that a caller cannot route around the listing by naming an unadvertised tool.
//!
//! A file of its own for the same 1000-line reason [`super::deadline`] is. Moved out of
//! `super::tests` unchanged, except that the two scope-listing tests' expected sets also exclude
//! [`Capability::DescribeCatalogStatusDetail`] now that it exists.

use rmcp::ServiceError;
use rmcp::model::ErrorCode;
use sutura_app::prompt::CatalogProse;
use sutura_app::{Capability, Permitted};

use super::{a_certified_question, ask, certified_service, connected, describe, permitting};

/// Every tool the shared source declares is advertised, with the schema that was generated for it -
/// except `RunRemoteLeg` and `DescribeCatalogStatusDetail`, which `Asking::TheProcessOwner` strips the
/// same as every other caller: the former is the node-to-node channel
/// `docs/adr/20261017032054-leg-transport-between-sutura-nodes.md` describes, never a tool call; the
/// latter is an operator surface read over HTTP only. So even a process owner permitted everything
/// does not see either.
///
/// **Over the wire and not over the function**, which is the whole reason this test exists beside
/// `crate::tool`'s own: the list a client receives is framed and parsed by the SDK, so this is the
/// assertion that the filtering, the naming and the schema survive the transport - and, for
/// `RunRemoteLeg`, that `AgentSurface::asked`'s `TheProcessOwner` arm strips it, not only the
/// `PerRequest` arm `asking.rs` covers.
#[tokio::test]
async fn the_whole_tool_set_is_advertised_with_its_generated_schemas() {
    let client = connected(certified_service()).await;
    let tools = client.list_all_tools().await.expect("tools/list answers");
    let advertised: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    let expected: Vec<&str> = Capability::every()
        .filter(|capability| !matches!(capability, Capability::RunRemoteLeg | Capability::DescribeCatalogStatusDetail))
        .map(Capability::id)
        .collect();
    assert_eq!(advertised, expected, "{advertised:?}");
    for capability in Capability::every()
        .filter(|capability| !matches!(capability, Capability::RunRemoteLeg | Capability::DescribeCatalogStatusDetail))
    {
        let tool = tools
            .iter()
            .find(|tool| tool.name.as_ref() == capability.id())
            .expect("every capability is advertised");
        // The schema on the wire is the generated one, byte for byte - not a description of it.
        assert_eq!(*tool.input_schema.as_ref(), crate::tool::input_schema(capability));
    }
    drop(client.cancel().await);
}

/// **THE property of this slice, over the wire.** A caller without a scope does not see the tool it
/// lacks.
///
/// `docs/implementation-plan.md` names this test. It asserts the presentation half; the invocation
/// half - which is the control - is the test below it.
#[tokio::test]
async fn the_advertised_tools_differ_by_scope() {
    let everything = connected(certified_service()).await;
    let advertised = everything.list_all_tools().await.expect("tools/list answers");
    // `RunRemoteLeg` and `DescribeCatalogStatusDetail` are stripped from every caller's list
    // unconditionally, including a process owner permitted everything - the former is the
    // node-to-node channel `docs/adr/20261017032054-leg-transport-between-sutura-nodes.md`
    // describes, never a tool call; the latter is an operator surface read over HTTP only.
    assert_eq!(advertised.len(), Capability::every().count() - 2, "{advertised:?}");
    assert!(
        !advertised
            .iter()
            .any(|tool| tool.name.as_ref() == Capability::RunRemoteLeg.id()),
        "{advertised:?}"
    );
    assert!(
        !advertised
            .iter()
            .any(|tool| tool.name.as_ref() == Capability::DescribeCatalogStatusDetail.id()),
        "{advertised:?}"
    );
    drop(everything.cancel().await);

    let catalog_only = permitting(
        certified_service(),
        Permitted::granted_by([Capability::DescribeCatalog.scope()]),
        CatalogProse::Quoted,
    )
    .await;
    let tools = catalog_only.list_all_tools().await.expect("tools/list answers");
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, [Capability::DescribeCatalog.id()], "{names:?}");
    drop(catalog_only.cancel().await);

    // Fail closed: a verified caller whose token named no capability scope sees nothing at all.
    let nobody = permitting(
        certified_service(),
        Permitted::granted_by(["openid", "profile"]),
        CatalogProse::Quoted,
    )
    .await;
    let tools = nobody.list_all_tools().await.expect("tools/list answers");
    assert!(tools.is_empty(), "{tools:?}");
    drop(nobody.cancel().await);
}

/// **The control, as opposed to the presentation above.** A caller that names a tool it was never
/// shown is refused rather than answered.
///
/// This is the test that decides whether the filtering is a control or a courtesy, and it says
/// courtesy: the tool list can be skipped entirely - `call_tool` is reachable without it - so what
/// stops an ungranted call is `Permitted::includes` inside the handler and nothing else.
#[tokio::test]
async fn a_tool_that_was_not_advertised_is_refused_when_it_is_called_anyway() {
    let client = permitting(
        certified_service(),
        Permitted::granted_by([Capability::DescribeCatalog.scope()]),
        CatalogProse::Quoted,
    )
    .await;
    // Never advertised to this caller, and asked for by name regardless.
    let error = client
        .call_tool(ask(&a_certified_question()))
        .await
        .expect_err("a capability this caller was not granted is not answered");
    let ServiceError::McpError(data) = error else {
        panic!("expected a protocol error, got {error:?}");
    };
    assert_eq!(data.code, ErrorCode::METHOD_NOT_FOUND, "{data:?}");
    // And the message names the scope that would grant it, so an operator can act on it.
    assert!(data.message.contains(Capability::AskMetric.scope()), "{}", data.message);

    // The capability it WAS granted still answers, so the refusal above is about the grant rather
    // than about the transport having stopped working.
    let result = client
        .call_tool(describe())
        .await
        .expect("the granted capability is answered");
    assert_ne!(result.is_error, Some(true), "{result:?}");
    drop(client.cancel().await);
}
