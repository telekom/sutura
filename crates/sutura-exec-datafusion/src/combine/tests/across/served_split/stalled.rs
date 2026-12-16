//! A reading node whose partition read never yields a batch, and the caller's deadline that ends the
//! combine waiting on it. Not beside the cells that read partitions, for the reason `tokens` gives.

use core::time::Duration;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use datafusion::arrow::datatypes::SchemaRef;
use datafusion::error::DataFusionError;
use datafusion::execution::SendableRecordBatchStream;
use datafusion::physical_plan::stream::RecordBatchStreamAdapter;
use futures_util::stream;
use sutura_domain::model::SourceName;
use sutura_domain::plan::{ExecuteError, FederationCombiner as _};
use sutura_domain::warehouse::deadline::{Budget, Deadline};
use tokio::runtime::Runtime;
use url::Url;

use super::super::{Authority, listening, roomy, served, servers};
use super::{DISTINCT, FixtureReader, Granting, Peer, caller, partitions, planning, source, whole};
use crate::combine::tests::UNBOUNDED;
use crate::combine::{CombineError, DataFusionCombiner, Nodes};

/// A reading node whose every partition read answers a stream that never yields.
fn stalling(servers: &Runtime, authority: &Authority) -> Url {
    let signed = authority.sign();
    let reader = FixtureReader(
        |_: &SourceName, _: &[u8], schema: &SchemaRef| -> Result<SendableRecordBatchStream, DataFusionError> {
            Ok(Box::pin(RecordBatchStreamAdapter::new(
                Arc::clone(schema),
                stream::pending::<Result<_, DataFusionError>>(),
            )))
        },
    );
    let worker =
        Nodes::worker_reading(roomy(), authority.identity(&signed), Some(Arc::new(reader))).expect("a reading worker builds");
    served(
        servers,
        listening(&signed, authority.peers()),
        worker,
        Arc::new(AtomicUsize::new(0)),
    )
}

#[test]
fn a_stage_that_stalls_is_refused_as_the_deadline_when_it_runs_out_and_not_waited_for() {
    let servers = servers();
    let authority = Authority::generate();
    let payments = Peer::serve(&servers, &authority);
    let geo = [stalling(&servers, &authority), stalling(&servers, &authority)];
    let others = core::iter::once(payments.url.clone()).chain(geo.iter().cloned());
    let nodes = planning(&servers, &authority, others)
        .reading(source("geo"), geo)
        .reading(source("payments"), [payments.url]);
    let combiner = DataFusionCombiner::across(nodes).expect("a combiner builds");
    let runner = Granting {
        schema: Arc::clone(whole(DISTINCT).schema()),
        partitions: partitions(DISTINCT),
        caller: caller(),
        read_here: AtomicUsize::new(0),
    };
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(2)).expect("two seconds"));

    let started = Instant::now();
    let answer = combiner.execute(combiner.plan(&super::sum_plan(true)), &runner, UNBOUNDED, deadline);
    let waited = started.elapsed();

    assert!(
        matches!(answer, Err(ExecuteError::Combine(CombineError::DeadlineExceeded))),
        "{answer:?}"
    );
    // The deadline is two seconds. The ceiling is that plus the wait for a refusal to cross the
    // nodes (a 4 s ceiling in CI, 8 s locally), far under any fixed cap of the barrier's own, so a
    // barrier that stops later than that ceiling fails it.
    let ceiling = sutura_dev::tolerance::Tolerance::from_env().ceiling(Duration::from_secs(4), Duration::from_secs(8));
    assert!(waited < ceiling, "waited {waited:?} against a two second deadline");
}
