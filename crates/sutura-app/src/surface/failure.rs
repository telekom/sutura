//! [`SurfaceFailure`]'s own methods - split out of `surface.rs` to keep that file under the
//! hygiene gate's line cap.

use super::SurfaceFailure;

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
