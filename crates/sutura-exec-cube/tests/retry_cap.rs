#![forbid(unsafe_code)]
//! A query Cube keeps computing, resubmitted until the bytes sent reach the cap.

#[cfg(test)]
mod tests {
    use sutura_domain::identity::Secret;
    use sutura_domain::warehouse::deadline::{Budget, Deadline};
    use sutura_exec_cube::CubeTransport as _;
    use sutura_exec_cube::http::{Endpoint, HttpCube, HttpCubeError, ReadBounds};
    use sutura_http_client::test_support::{FakeServer, Scripted};

    /// No result was read, so the caller is not told one was too large, and neither the deadline
    /// nor a grant stopped it. The query is 5 MiB, so the second submission passes the 8 MiB cap
    /// after one request.
    #[test]
    fn an_exhausted_resubmission_cap_is_not_a_result_that_did_not_fit() {
        let server = FakeServer::start(vec![Scripted::ok(&serde_json::json!({ "error": "Continue wait" }))]);
        let cube = HttpCube::new(
            Endpoint::parse(&server.endpoint()).expect("the fake server's own endpoint is usable"),
            ReadBounds::parse(10, 1 << 20).expect("a positive timeout and cap are usable bounds"),
            None,
        );
        let deadline = Deadline::opened_at(
            std::time::Instant::now(),
            Budget::parse(core::time::Duration::from_secs(30)).expect("a budget"),
        );
        let query = serde_json::json!({ "filters": "x".repeat(5 << 20) });
        let error = cube
            .load(&query, &Secret::new(String::from("token")), deadline)
            .expect_err("the cap ends the resubmission");
        assert!(matches!(error, HttpCubeError::StillComputing { .. }), "{error:?}");
        assert!(!cube.result_did_not_fit(&error), "{error}");
        assert!(!cube.deadline_exceeded(&error), "{error}");
        assert!(!cube.source_refused(&error), "{error}");
        assert_eq!(server.finish().len(), 1);
    }
}
