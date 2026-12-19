//! `capability_of` names the same capability as the `governed` rows it replaced, for every method and path tried.

use axum::http::Method;
use sutura_app::Capability;

use crate::capability::{capability_of, governed};

/// What `capability_of` was before it read a static table: a scan of the `governed` rows.
fn by_scanning_the_rows(method: &Method, route: &str) -> Option<Capability> {
    governed()
        .into_iter()
        .find(|governed| governed.method() == method && governed.route() == route)
        .map(|governed| governed.capability())
}

fn methods() -> Vec<Method> {
    let mut methods = vec![
        Method::GET,
        Method::POST,
        Method::PUT,
        Method::DELETE,
        Method::PATCH,
        Method::HEAD,
        Method::OPTIONS,
    ];
    methods.push(Method::from_bytes(b"REPORT").expect("an extension method parses"));
    methods
}

fn paths() -> Vec<String> {
    let mut paths = vec![
        String::new(),
        String::from("/"),
        String::from("/v1"),
        String::from("/v1/"),
        String::from("/v1catalog"),
        String::from("/v2/catalog"),
        String::from("/V1/catalog"),
        String::from("/health"),
        String::from("/catalog"),
        String::from("/query"),
    ];
    for row in governed() {
        let route = row.route();
        paths.push(route.to_owned());
        paths.push(format!("{route}/"));
        paths.push(format!("{route}x"));
        paths.push(format!("{route}/extra"));
        paths.push(route.to_uppercase());
        paths.push(route.chars().take(route.len().saturating_sub(1)).collect());
        paths.push(route.strip_prefix("/v1").unwrap_or(route).to_owned());
    }
    paths
}

#[test]
fn capability_of_agrees_with_the_governed_rows_for_every_method_and_path() {
    let mut named = 0_usize;
    for method in methods() {
        for path in paths() {
            let found = capability_of(&method, &path);
            assert_eq!(found, by_scanning_the_rows(&method, &path), "{method} {path}");
            named += usize::from(found.is_some());
        }
    }
    assert_eq!(named, governed().len(), "each governed row is named once and nothing else is");
}
