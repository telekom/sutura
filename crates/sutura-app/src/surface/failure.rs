//! The surface's error types and the one implementation's failure mapping - split out of
//! `surface.rs` to keep that file under the hygiene gate's line cap.
//!
//! `ErasedCause`, `SurfaceFailure`, `ServiceNotStarted`, `cause_chain` and `broker_failure` live
//! here; `surface.rs` re-exports them, so `surface::SurfaceFailure` and friends keep their paths.
//! [`SurfaceFailure`]'s own methods are at the bottom of this file.

use sutura_domain::pinned::{NotValidated, PinnedDefinitions};

use crate::warehouses::Warehouses;

/// A typed error, owned, with its type erased and its `#[source]` chain intact.
///
/// `Send + Sync` because a transport may answer on a blocking pool, so a failure crosses a thread
/// boundary on the way back.
pub type ErasedCause = Box<dyn core::error::Error + Send + Sync + 'static>;

/// A broker failure, as [`SurfaceFailure::NotLinked`] when a cause in its chain is
/// [`sutura_domain::identity::DelegationFailed::NotLinked`] at any hop, and
/// [`SurfaceFailure::Broker`] otherwise.
pub(crate) fn broker_failure(cause: ErasedCause) -> SurfaceFailure {
    let not_linked =
        core::iter::successors(Some(&*cause as &(dyn core::error::Error + 'static)), |error| error.source()).any(|error| {
            error
                .downcast_ref::<sutura_domain::identity::DelegationFailed>()
                .is_some_and(sutura_domain::identity::DelegationFailed::is_not_linked)
        });
    if not_linked {
        SurfaceFailure::NotLinked { cause }
    } else {
        SurfaceFailure::Broker { cause }
    }
}

/// Something went wrong that is not a refusal.
///
/// Neither variant is something a caller can fix by asking differently, which is why neither is a
/// refusal: one is our own bundle or generator being wrong, and the other is the data system not
/// answering.
///
/// The variants are exhaustive and stay exhaustive - a transport chooses its status code from the
/// split - and each one carries the cause it was built from rather than a rendering of it.
///
/// **Each one is recorded as `failed`, by [`Self::as_str`] alone.** The audit record names the
/// variant and who the call was delegated as; the cause chain stays on the transport's own log line,
/// which is what [`cause_chain`] is for, because a cause can quote what a data system answered.
#[derive(Debug, thiserror::Error)]
pub enum SurfaceFailure {
    /// The pinned bundle would not compile this question, or the splitter built a two-source plan
    /// this workspace could not then assemble.
    ///
    /// **The message names neither, and that is deliberate since `telekom/sutura#338`.** The three
    /// sentences on this variant's path - this `Display`, the HTTP sink's log line and the MCP tool
    /// result a model reads - each blamed the bundle, which was true of the only cause this could
    /// carry and stopped being true when `sutura_semantic::CompileFailure` gained its second arm: an
    /// assembly failure is a defect in this workspace's own wiring, not a bundle that fails to hold
    /// what it names. The cause is kept as a `#[source]` and says which, so the sentence does not
    /// have to guess. **No sentence on this variant's path blames the pinned bundle**, and that is
    /// registered in `xtask`'s `ABSENCES` table rather than left to review - all three wordings are
    /// scanned for across every crate's library source.
    ///
    /// **The limit, next to the claim:** nothing drives this variant through either transport. No
    /// test builds a bundle that will not compile, or a plan that will not assemble, and asks for it
    /// over HTTP or MCP - so the `500` an assembly failure now gets and the sentence a caller reads
    /// with it are held by the code and by no cell. What IS measured is one layer in:
    /// `crates/sutura-app/tests/differential/federated.rs` sees an assembly failure as a failure
    /// rather than as a refusal.
    #[error("the question could not be compiled")]
    Compile {
        #[source]
        cause: ErasedCause,
    },
    #[error("the data system did not answer")]
    Warehouse {
        #[source]
        cause: ErasedCause,
    },
    /// The credential broker did not answer, so nothing could be executed as the asking subject.
    ///
    /// **Its own variant because the two outages are retried differently**, which `docs/adr/0014`
    /// states as a requirement rather than a preference: an authorization server that is down comes
    /// back, and a caller told the same sentence for both will retry a data-system outage the same
    /// way and learn nothing. A transport chooses a different code for it.
    #[error("the credential broker did not answer")]
    Broker {
        #[source]
        cause: ErasedCause,
    },
    /// The broker answered that the caller has no account linked at the identity provider a
    /// source runs them through ([`sutura_domain::identity::DelegationFailed::NotLinked`]).
    ///
    /// Apart from [`Self::Broker`] because retrying does not help and the caller can act on it.
    #[error("the caller has no linked account at the identity provider")]
    NotLinked {
        #[source]
        cause: ErasedCause,
    },
    /// Credentials came back that do not fit the request: a wiring defect on this side.
    ///
    /// Not a refusal - the question was fine - and not [`Self::Broker`] either, because a broker that
    /// answered and a broker that could not be reached are different things to whoever is paged. A
    /// caller can do nothing about it, so what it becomes on the wire is an internal failure.
    ///
    /// **What it covers grew, and the variant did not**, deliberately: the grant naming another
    /// subject, covering another source set, carrying a deadline that had passed, or a refusal naming
    /// a source nobody asked about are one thing to a transport - this deployment is wrong about its
    /// own identity wiring - and four things to whoever reads the log line, which is where the typed
    /// cause is. Splitting them here would ask each transport to pick a status code for a distinction
    /// that changes nothing a caller can do.
    #[error("the credentials that came back do not fit this request")]
    Miswired {
        #[source]
        cause: ErasedCause,
    },
}

/// The deployment's pre-flight over a refreshed bundle: what boot ran over the first one, run again
/// over the next, with the same refusal.
///
/// Held by the service because it is handed the data systems the check asks, and a composition
/// root has already given those up by the time a refresh runs.
pub type AdoptionGate<W> = Box<dyn Fn(&PinnedDefinitions, &Warehouses<W>) -> Result<(), ErasedCause> + Send + Sync>;

/// Every cause beneath `error`, outermost first.
///
/// **A logging concern, and it lives here because this is where the erasure happens.** `Display` on
/// a `thiserror` enum prints the outermost message only, so a line that formatted the error would
/// say "the data system did not answer" and drop the driver's own complaint - which is the half that
/// names the table, the column or the file. This is called by whoever writes the line, not by
/// whoever builds the error, which is the difference between an error that can be inspected and one
/// that has already been turned into prose.
#[must_use]
pub fn cause_chain(error: &(dyn core::error::Error + 'static)) -> Vec<String> {
    let mut chain = Vec::new();
    let mut cursor = error.source();
    while let Some(cause) = cursor {
        chain.push(cause.to_string());
        cursor = cause.source();
    }
    chain
}

/// Why a service could not be started.
#[derive(Debug, thiserror::Error)]
pub enum ServiceNotStarted {
    /// A catalog adapter could not produce a bundle.
    #[error("the catalog could not be loaded")]
    Catalog {
        #[source]
        cause: ErasedCause,
    },
    /// The catalog contributions do not compose: two sources define one element, certify different
    /// versions, or one of them supplies a kind its declaration does not.
    #[error("the catalog contributions do not compose")]
    Composition {
        #[source]
        cause: crate::assemble::CompositionError,
    },
    /// The bundle loaded and an anchor did not reproduce the number its author certified, or could
    /// not be run at all.
    ///
    /// **This is the readiness gate, and it is a startup failure rather than a degraded mode.** A
    /// bundle whose anchors do not hold is a set of definitions that no longer computes the numbers
    /// somebody signed off on; serving it would answer questions with figures nobody certified.
    #[error("the pinned bundle is not fit to serve")]
    NotValidated {
        #[source]
        cause: NotValidated,
    },
}

impl SurfaceFailure {
    /// The variant's spelling, for the audit record.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match *self {
            Self::Compile { .. } => "compile",
            Self::Warehouse { .. } => "warehouse",
            Self::Broker { .. } => "broker",
            Self::NotLinked { .. } => "not_linked",
            Self::Miswired { .. } => "miswired",
        }
    }
}
