use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use sutura_domain::identity::{CredentialBroker, Minted, PrincipalChain, RequestContext, SourceSet, Subject};
use sutura_domain::model::{ModelName, SourceName};
use sutura_domain::visibility::{CallerListing, VisibleTables};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use super::{CatalogVisibility, Held, Listed, Listings};
use crate::Warehouses;
use crate::surface::SurfaceFailure;
use crate::tests_support::{FixedBroker, FixedWarehouse, bundle_over, shared_posture};

#[expect(clippy::disallowed_types, reason = "the test gate waits only up to the request deadline")]
type GateReceiver = std::sync::Mutex<mpsc::Receiver<()>>;

#[derive(Debug, thiserror::Error)]
#[error("the listing did not answer")]
struct ListingUnavailable;

struct GatedFailureListing {
    calls: Arc<AtomicUsize>,
    entered: mpsc::SyncSender<()>,
    release: Arc<GateReceiver>,
}

impl CallerListing for GatedFailureListing {
    type Error = ListingUnavailable;

    fn visible_to(
        &self,
        _credential: &sutura_domain::identity::Presented,
        _deadline: Deadline,
    ) -> Result<VisibleTables, Self::Error> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            if self.entered.send(()).is_err() {
                return Err(ListingUnavailable);
            }
            if self
                .release
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv_timeout(Duration::from_secs(10))
                .is_err()
            {
                return Err(ListingUnavailable);
            }
        }
        Err(ListingUnavailable)
    }
}

struct CountListing(Arc<AtomicUsize>);

impl CallerListing for CountListing {
    type Error = Infallible;

    fn visible_to(
        &self,
        _credential: &sutura_domain::identity::Presented,
        _deadline: Deadline,
    ) -> Result<VisibleTables, Self::Error> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(VisibleTables::default())
    }
}

struct GatedRefusalBroker {
    calls: Arc<AtomicUsize>,
    entered: mpsc::SyncSender<()>,
    release: Arc<GateReceiver>,
}

#[derive(Debug, thiserror::Error)]
#[error("the test could not signal broker entry")]
struct TestSignalFailed;

impl CredentialBroker for GatedRefusalBroker {
    type Error = TestSignalFailed;

    fn mint(&self, _context: &RequestContext, sources: &SourceSet) -> Result<Minted, Self::Error> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            self.entered.send(()).map_err(|_send_error| TestSignalFailed)?;
            self.release
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv_timeout(Duration::from_secs(10))
                .map_err(|_timeout| TestSignalFailed)?;
        }
        Ok(Minted::Refused {
            source: sources.iter().next().expect("the request has one source").clone(),
        })
    }
}

struct CountingRefusalBroker(Arc<AtomicUsize>);

impl CredentialBroker for CountingRefusalBroker {
    type Error = Infallible;

    fn mint(&self, _context: &RequestContext, sources: &SourceSet) -> Result<Minted, Self::Error> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Minted::Refused {
            source: sources.iter().next().expect("the request has one source").clone(),
        })
    }
}

fn context() -> RequestContext {
    RequestContext::of(PrincipalChain::of(Subject::TheDeploymentItself))
}

fn source() -> SourceName {
    SourceName::parse("local").expect("the test source is valid")
}

fn warehouses(source: SourceName) -> Warehouses<FixedWarehouse> {
    Warehouses::of(FixedWarehouse::new(source, shared_posture()))
}

fn deadline() -> Deadline {
    deadline_for(Duration::from_secs(30))
}

fn deadline_for(duration: Duration) -> Deadline {
    Deadline::opened_at(
        Instant::now(),
        Budget::parse(duration).expect("the test deadline is positive"),
    )
}

#[test]
fn concurrent_waiters_share_an_uncached_listing_failure() {
    let source = source();
    let calls = Arc::new(AtomicUsize::new(0));
    let (release, wait) = mpsc::sync_channel(1);
    let (entered, reached) = mpsc::sync_channel(1);
    let visibility = Arc::new(CatalogVisibility::new().listing(
        source.clone(),
        GatedFailureListing {
            calls: Arc::clone(&calls),
            entered,
            release: Arc::new(GateReceiver::new(wait)),
        },
    ));
    let warehouses = warehouses(source);
    let pinned = bundle_over(&[("orders", "local", "orders")]);
    let context = context();

    std::thread::scope(|scope| {
        let first =
            scope.spawn(|| visibility.hidden_from(&FixedBroker::GrantsShared, &warehouses, &context, &pinned, deadline()));
        reached
            .recv_timeout(Duration::from_secs(10))
            .expect("the first caller reached the listing");
        let flight = visibility
            .flights
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(context.chain())
            .map(Arc::clone)
            .expect("the leader published its flight");
        let second =
            scope.spawn(|| visibility.hidden_from(&FixedBroker::GrantsShared, &warehouses, &context, &pinned, deadline()));
        let until = Instant::now() + Duration::from_secs(10);
        let mut joined = false;
        while Instant::now() < until {
            if Arc::strong_count(&flight) >= 5 {
                joined = true;
                break;
            }
            std::thread::yield_now();
        }
        release.send(()).expect("the listing gate opens");

        assert!(joined, "the second caller joined the leader's flight before it was released");
        assert!(matches!(
            first.join().expect("the leader thread completed"),
            Err(SurfaceFailure::Warehouse { .. })
        ));
        assert!(matches!(
            second.join().expect("the waiter thread completed"),
            Err(SurfaceFailure::Warehouse { .. })
        ));
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn concurrent_waiters_share_an_uncached_missing_grant() {
    let source = source();
    let broker_calls = Arc::new(AtomicUsize::new(0));
    let (release, wait) = mpsc::sync_channel(1);
    let (entered, reached) = mpsc::sync_channel(1);
    let broker = GatedRefusalBroker {
        calls: Arc::clone(&broker_calls),
        entered,
        release: Arc::new(GateReceiver::new(wait)),
    };
    let listing_calls = Arc::new(AtomicUsize::new(0));
    let visibility = Arc::new(CatalogVisibility::new().listing(source.clone(), CountListing(Arc::clone(&listing_calls))));
    let warehouses = warehouses(source);
    let pinned = bundle_over(&[("orders", "local", "orders")]);
    let context = context();
    let orders = ModelName::parse("orders").expect("the test model is valid");

    std::thread::scope(|scope| {
        let first = scope.spawn(|| visibility.hidden_from(&broker, &warehouses, &context, &pinned, deadline()));
        reached
            .recv_timeout(Duration::from_secs(10))
            .expect("the first caller reached the broker");
        let flight = visibility
            .flights
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(context.chain())
            .map(Arc::clone)
            .expect("the leader published its flight");
        let second = scope.spawn(|| visibility.hidden_from(&broker, &warehouses, &context, &pinned, deadline()));
        let until = Instant::now() + Duration::from_secs(10);
        let mut joined = false;
        while Instant::now() < until {
            if Arc::strong_count(&flight) >= 5 {
                joined = true;
                break;
            }
            std::thread::yield_now();
        }
        release.send(()).expect("the broker gate opens");

        assert!(joined, "the second caller joined the leader's flight before it was released");
        assert!(
            first
                .join()
                .expect("the leader thread completed")
                .is_ok_and(|hidden| hidden.hides(&orders)),
            "a missing grant succeeds with its model hidden"
        );
        assert!(
            second
                .join()
                .expect("the waiter thread completed")
                .is_ok_and(|hidden| hidden.hides(&orders)),
            "the waiter receives the same successful hidden-model result"
        );
    });
    assert_eq!(broker_calls.load(Ordering::SeqCst), 1);
    assert_eq!(listing_calls.load(Ordering::SeqCst), 0);
    assert!(visibility.dials_for(context.chain()), "a missing grant is not cached");
}

#[test]
fn an_expired_deadline_does_not_dial_after_waiting_for_the_flight_board() {
    let source = source();
    let broker_calls = Arc::new(AtomicUsize::new(0));
    let broker = CountingRefusalBroker(Arc::clone(&broker_calls));
    let visibility = CatalogVisibility::new().listing(source.clone(), CountListing(Arc::new(AtomicUsize::new(0))));
    let warehouses = warehouses(source);
    let pinned = bundle_over(&[("orders", "local", "orders")]);
    let context = context();
    let short = deadline_for(Duration::from_millis(20));
    let flight_board = visibility.flights.lock().unwrap_or_else(std::sync::PoisonError::into_inner);

    std::thread::scope(|scope| {
        let (entered, reached) = mpsc::sync_channel(1);
        let visibility = &visibility;
        let broker = &broker;
        let warehouses = &warehouses;
        let context = &context;
        let pinned = &pinned;
        let caller = scope.spawn(move || {
            if entered.send(()).is_err() {
                return Err(SurfaceFailure::Warehouse {
                    cause: crate::surface::ErasedCause::from("the test could not signal caller entry"),
                });
            }
            visibility.hidden_from(broker, warehouses, context, pinned, short)
        });
        reached
            .recv_timeout(Duration::from_secs(10))
            .expect("the caller is ready to list");
        std::thread::sleep(Duration::from_millis(30));
        drop(flight_board);
        assert!(matches!(
            caller.join().expect("the caller thread completed"),
            Err(SurfaceFailure::Warehouse { .. })
        ));
    });
    assert_eq!(broker_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn an_elected_leader_rechecks_a_fresh_listing() {
    let source = source();
    let calls = Arc::new(AtomicUsize::new(0));
    let visibility = CatalogVisibility::new().listing(source.clone(), CountListing(Arc::clone(&calls)));
    let context = context();
    assert!(visibility.cached(context.chain()).expect("the cache is readable").is_none());

    let tables = Arc::new(Listings::from([(source.clone(), VisibleTables::default())]));
    visibility.hold(
        context.chain().clone(),
        Held::Listed(Listed {
            at: Instant::now(),
            tables: Arc::clone(&tables),
        }),
    );

    let found = visibility
        .list_once(&FixedBroker::Unreachable, &warehouses(source), &context, deadline())
        .expect("a leader reads the listing filled before it started");
    assert!(Arc::ptr_eq(&found, &tables));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}
