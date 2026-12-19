//! A full positive cache gives up its expired entries before it evicts one that is still good.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use sutura_config::{Environment, Settings, Sources};

use super::{AssertionDigest, CACHE_CAPACITY, GoogleVerifier, RawTokenInfo, Secret, TokenInfoFailed, TokenInfoSource};

struct Counting(AtomicUsize);

impl TokenInfoSource for Counting {
    fn read(&self, _token: &Secret) -> Result<RawTokenInfo, TokenInfoFailed> {
        self.0.fetch_add(1, Ordering::SeqCst);
        serde_json::from_value(serde_json::json!({
            "aud": "dedicated.apps.googleusercontent.com",
            "azp": "dedicated.apps.googleusercontent.com",
            "sub": "subject-123",
            "scope": "openid email https://www.googleapis.com/auth/bigquery.readonly",
            "expires_in": "60",
            "email": "person@example.com",
            "email_verified": "true",
            "hd": "example.com",
        }))
        .map_err(|_cause| TokenInfoFailed::Unavailable)
    }
}

fn verifier() -> (GoogleVerifier, Arc<Counting>) {
    let overlay = "security:\n  inbound:\n    - id: google\n      path: /google/mcp\n      mode: direct\n      verifier: google_tokeninfo\n      resource: https://sutura.example.com/google/mcp\n      authorization_server: https://accounts.google.com\n      client_id: dedicated.apps.googleusercontent.com\n      hosted_domains: [example.com]\n      required_scopes: [https://www.googleapis.com/auth/bigquery.readonly]\n";
    let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay)).expect("a Google policy");
    let declaration = settings.security().inbound()[0].clone();
    let source = Arc::new(Counting(AtomicUsize::new(0)));
    let policy = declaration.google().expect("a Google policy").clone();
    (
        GoogleVerifier::over(
            declaration.id().clone(),
            policy,
            Arc::clone(&source) as Arc<dyn TokenInfoSource>,
        ),
        source,
    )
}

#[tokio::test]
async fn a_full_cache_drops_its_expired_entries_before_it_evicts_a_live_one() {
    let (verifier, source) = verifier();
    let now = Instant::now();
    for index in 0..CACHE_CAPACITY - 1 {
        verifier
            .verify(&format!("early-token-{index}"), now)
            .await
            .expect("an early token verifies");
    }
    verifier
        .verify("late-token", now + Duration::from_secs(30))
        .await
        .expect("a later token verifies");
    assert_eq!(verifier.positive.lock().len(), CACHE_CAPACITY);

    let reads = source.0.load(Ordering::SeqCst);
    verifier
        .verify("newest-token", now + Duration::from_secs(61))
        .await
        .expect("a new token verifies");
    assert_eq!(source.0.load(Ordering::SeqCst), reads + 1);
    let (kept, late_kept) = {
        let cache = verifier.positive.lock();
        (
            cache.len(),
            cache.contains_key(&AssertionDigest::of(&Secret::new("late-token"))),
        )
    };
    assert_eq!(kept, 2, "the expired entries were not dropped");
    assert!(late_kept, "the live entry was evicted");

    verifier
        .verify("late-token", now + Duration::from_secs(61))
        .await
        .expect("the live entry is still served");
    assert_eq!(source.0.load(Ordering::SeqCst), reads + 1, "the live entry was read again");
}
