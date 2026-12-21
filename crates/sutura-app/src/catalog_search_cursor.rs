//! Bounded state carried between federated catalog search pages.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::sync::atomic::{AtomicU64, Ordering};

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use sutura_domain::catalog::CatalogSearchRequest;
use sutura_domain::model::ModelName;

use crate::catalog_search_merge::MergeOrder;

/// The cursor is bounded even when catalogs return many matches.
pub const MAX_CURSOR_BYTES: usize = 256 * 1024;
/// Maximum number of distinct identities that can be tracked in a search.
pub const MAX_SEEN_IDENTITIES: usize = 4096;
/// Maximum number of catalog cursors carried between pages.
pub const MAX_CATALOGS: usize = 128;
/// Maximum incomplete successful pages per provider in one walk.
pub const MAX_PROVIDER_PAGES: u16 = 128;

/// Cursor data is untrusted. A caller must still check every returned hit against its scoped view.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchCursor {
    catalogs: BTreeMap<String, Option<String>>,
    #[serde(default)]
    failures: BTreeSet<String>,
    #[serde(default)]
    retired: BTreeMap<String, RetryableFailure>,
    #[serde(default)]
    pages: BTreeMap<String, u16>,
    seen: BTreeSet<ModelName>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum RetryableFailure {
    Unavailable,
    DeadlineExceeded,
    PageLimit,
}

/// Why a search cursor cannot be accepted or extended.
#[derive(Debug, thiserror::Error)]
pub enum CursorError {
    #[error("catalog search cursor is invalid")]
    Invalid,
    #[error("catalog search cursor exceeds its bound")]
    TooLarge,
    #[error("could not generate a catalog search cursor key")]
    Entropy(#[from] getrandom::Error),
}

pub(crate) type ProviderVisibility = Vec<(String, Vec<ModelName>)>;

/// Canonical request data authenticated with every cursor. `visible_models` is the current scoped
/// snapshot, and catalog names must be passed in precedence order.
#[expect(clippy::map_err_ignore, reason = "cursor inputs receive one uniform refusal")]
pub(crate) fn request_binding(
    snapshot: &str,
    generation: &[u8; 32],
    can_run_sql: bool,
    catalogs: &[String],
    provider_visibility: &ProviderVisibility,
    request: &CatalogSearchRequest,
    order: MergeOrder,
) -> Result<Vec<u8>, CursorError> {
    #[derive(serde::Serialize)]
    struct Binding<'a> {
        snapshot: &'a str,
        generation: &'a [u8; 32],
        can_run_sql: bool,
        catalogs: &'a [String],
        provider_visibility: &'a ProviderVisibility,
        query: Option<&'a str>,
        filters: &'a sutura_domain::catalog::CatalogSearchFilter,
        limit: u16,
        visible_models: &'a [ModelName],
        order: MergeOrder,
    }
    let binding = Binding {
        snapshot,
        generation,
        can_run_sql,
        catalogs,
        provider_visibility,
        query: request.query(),
        filters: request.filters(),
        limit: request.limit(),
        visible_models: request.visible_models(),
        order,
    };
    serde_json::to_vec(&binding).map_err(|_| CursorError::Invalid)
}

/// Encrypts cursor state and binds it to a caller-scoped request.
///
/// A changed loaded-catalog generation or process restart invalidates the cursor; an unchanged
/// refresh retains it. Provider cursors remain encrypted.
pub struct CursorCodec {
    key: LessSafeKey,
    prefix: [u8; 4],
    counter: AtomicU64,
}

impl CursorCodec {
    /// Generate one secret and nonce prefix for this process.
    #[expect(clippy::disallowed_methods, reason = "cursor encryption needs fresh process key material")]
    #[expect(clippy::map_err_ignore, reason = "key construction has one uniform refusal")]
    pub fn generate() -> Result<Self, CursorError> {
        let mut key = [0; 32];
        let mut prefix = [0; 4];
        getrandom::fill(&mut key)?;
        getrandom::fill(&mut prefix)?;
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).map_err(|_| CursorError::Invalid)?);
        Ok(Self {
            key,
            prefix,
            counter: AtomicU64::new(0),
        })
    }

    #[cfg(test)]
    pub(crate) fn new(key: [u8; 32]) -> Self {
        Self {
            key: LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).expect("valid fixture key")),
            prefix: [7; 4],
            counter: AtomicU64::new(0),
        }
    }

    /// Decode an authenticated cursor, enforcing the same limits as encoding.
    #[expect(clippy::map_err_ignore, reason = "cursor inputs receive one uniform refusal")]
    pub fn parse(&self, raw: &str, binding: &[u8]) -> Result<SearchCursor, CursorError> {
        if raw.len() > MAX_CURSOR_BYTES {
            return Err(CursorError::TooLarge);
        }
        let bytes = URL_SAFE_NO_PAD.decode(raw).map_err(|_| CursorError::Invalid)?;
        let (nonce, payload) = bytes.split_at_checked(12).ok_or(CursorError::Invalid)?;
        let nonce: [u8; 12] = nonce.try_into().map_err(|_| CursorError::Invalid)?;
        let mut payload = payload.to_vec();
        let clear = self
            .key
            .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(binding), &mut payload)
            .map_err(|_| CursorError::Invalid)?;
        let cursor: SearchCursor = serde_json::from_slice(clear).map_err(|_| CursorError::Invalid)?;
        cursor.check_bounds()?;
        Ok(cursor)
    }

    /// Encode state without truncating it: a bound violation is an explicit error.
    #[expect(clippy::map_err_ignore, reason = "cursor inputs receive one uniform refusal")]
    #[expect(clippy::little_endian_bytes, reason = "cursor nonces must have a stable representation")]
    pub fn encode(&self, cursor: &SearchCursor, binding: &[u8]) -> Result<String, CursorError> {
        cursor.check_bounds()?;
        let counter = self
            .counter
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| value.checked_add(1))
            .map_err(|_| CursorError::TooLarge)?;
        let mut nonce = [0; 12];
        let (prefix, sequence) = nonce.split_at_mut(4);
        prefix.copy_from_slice(&self.prefix);
        sequence.copy_from_slice(&counter.to_le_bytes());
        let mut payload = serde_json::to_vec(cursor).map_err(|_| CursorError::Invalid)?;
        self.key
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(binding), &mut payload)
            .map_err(|_| CursorError::Invalid)?;
        let mut output = nonce.to_vec();
        output.extend(payload);
        let encoded = URL_SAFE_NO_PAD.encode(output);
        if encoded.len() > MAX_CURSOR_BYTES {
            return Err(CursorError::TooLarge);
        }
        Ok(encoded)
    }
}

impl SearchCursor {
    fn check_bounds(&self) -> Result<(), CursorError> {
        if self.catalogs.len() > MAX_CATALOGS
            || self.failures.len() > MAX_CATALOGS
            || self.retired.len() > MAX_CATALOGS
            || self.pages.len() > MAX_CATALOGS
            || self.pages.values().any(|count| *count >= MAX_PROVIDER_PAGES)
            || self.seen.len() > MAX_SEEN_IDENTITIES
            || self
                .catalogs
                .iter()
                .any(|(name, after)| name.len() > 256 || after.as_ref().is_some_and(|value| value.len() > 4096))
        {
            return Err(CursorError::TooLarge);
        }
        Ok(())
    }

    /// Cursor for each catalog with another page. Exhausted catalogs are absent.
    #[must_use]
    pub const fn catalogs(&self) -> &BTreeMap<String, Option<String>> {
        &self.catalogs
    }

    /// Replace the provider cursors after one page.
    pub fn set_catalogs(&mut self, catalogs: BTreeMap<String, Option<String>>) -> Result<(), CursorError> {
        let previous = std::mem::replace(&mut self.catalogs, catalogs);
        if let Err(error) = self.check_bounds() {
            self.catalogs = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Consecutive provider failures carried across pages. Two failures end that provider's walk.
    pub(crate) fn record_failure(&mut self, name: &str, cause: RetryableFailure) -> bool {
        if self.failures.remove(name) {
            self.retired.insert(String::from(name), cause);
            return true;
        }
        self.failures.insert(String::from(name));
        false
    }

    pub(crate) fn retired(&self) -> impl Iterator<Item = (&str, RetryableFailure)> {
        self.retired.iter().map(|(name, cause)| (name.as_str(), *cause))
    }

    /// A successful provider page starts a fresh consecutive-failure count.
    pub(crate) fn clear_failures(&mut self, name: &str) {
        self.failures.remove(name);
    }

    /// Count incomplete successful pages across requests, retiring a provider at the bound.
    pub(crate) fn record_page(&mut self, name: &str, complete: bool) -> bool {
        if complete {
            self.pages.remove(name);
            return false;
        }
        let count = self.pages.entry(String::from(name)).or_default();
        *count += 1;
        if *count >= MAX_PROVIDER_PAGES {
            self.pages.remove(name);
            self.retired.insert(String::from(name), RetryableFailure::PageLimit);
            return true;
        }
        false
    }

    /// Record one visible canonical model. Returns false if already emitted.
    pub fn record(&mut self, name: ModelName) -> Result<bool, CursorError> {
        if self.seen.contains(&name) {
            return Ok(false);
        }
        if self.seen.len() >= MAX_SEEN_IDENTITIES {
            return Err(CursorError::TooLarge);
        }
        Ok(self.seen.insert(name))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{CursorCodec, CursorError, MAX_SEEN_IDENTITIES, SearchCursor};
    use sutura_domain::model::ModelName;

    #[test]
    fn cursor_round_trips_seen_models_and_only_remaining_catalogs() {
        let mut cursor = SearchCursor::default();
        let name = ModelName::parse("orders").expect("fixture name");
        assert!(cursor.record(name.clone()).expect("within bound"));
        cursor
            .set_catalogs(BTreeMap::from([(String::from("second"), Some(String::from("next")))]))
            .expect("within bound");
        let codec = CursorCodec::new([7; 32]);
        let encoded = codec.encode(&cursor, b"caller and query").expect("encodes");
        assert!(matches!(
            codec.parse(&encoded, b"different caller"),
            Err(CursorError::Invalid)
        ));
        let mut restored = codec.parse(&encoded, b"caller and query").expect("decodes");
        assert!(!restored.record(name).expect("already seen"));
        assert_eq!(restored.catalogs().len(), 1);
        assert_eq!(restored.catalogs().get("second").and_then(Option::as_deref), Some("next"));
    }

    #[test]
    fn cursor_hides_provider_state_and_rejects_another_scope() {
        use base64::Engine as _;
        let mut cursor = SearchCursor::default();
        cursor
            .set_catalogs(BTreeMap::from([(
                String::from("catalog"),
                Some(String::from("private_dataset_identifier")),
            )]))
            .expect("within bound");
        let codec = CursorCodec::new([7; 32]);
        let first = codec.encode(&cursor, b"caller one").expect("encodes");
        let second = codec.encode(&cursor, b"caller one").expect("encodes");
        assert_ne!(first, second);
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(first.as_bytes())
            .expect("base64");
        assert!(
            !bytes
                .windows(b"private_dataset_identifier".len())
                .any(|window| window == b"private_dataset_identifier")
        );
        assert!(matches!(codec.parse(&first, b"caller two"), Err(CursorError::Invalid)));
    }

    #[test]
    fn cursor_refuses_to_drop_seen_identities_when_full() {
        let mut cursor = SearchCursor::default();
        for number in 0..MAX_SEEN_IDENTITIES {
            let name = ModelName::parse(format!("model_{number}")).expect("fixture name");
            assert!(cursor.record(name).expect("within bound"));
        }
        let extra = ModelName::parse("extra").expect("fixture name");
        assert!(matches!(cursor.record(extra), Err(CursorError::TooLarge)));
    }
}
