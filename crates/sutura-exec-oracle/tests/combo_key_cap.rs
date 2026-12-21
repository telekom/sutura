#![forbid(unsafe_code)]

//! The cap on the iteration count that keys the session's combo key, against a loopback listener
//! rather than an Oracle. `tests/dial.rs` holds the verifier's own count; this holds the second.

#[cfg(test)]
mod combo_key_cap {
    use std::sync::mpsc;
    use std::time::Duration;

    use sutura_conformance::corpus;
    use sutura_domain::warehouse::ResultBudget;
    use sutura_exec_oracle::{Channel, Dial, OracleError, OracleWarehouse};

    /// **A server-sent combo-key iteration count above the driver's cap is refused at once.** Every
    /// field the driver reads before it is valid, so a count that went unchecked would derive a key
    /// over `u32::MAX` iterations. The connect runs on its own thread, so one still deriving after
    /// twenty seconds fails this cell's own assertion.
    #[test]
    fn a_combo_key_iteration_count_above_the_cap_is_refused_at_once() {
        let blocks = "00".repeat(32);
        let session = [
            ("AUTH_PBKDF2_VGEN_COUNT", "1"),
            ("AUTH_VFR_DATA", "00"),
            ("AUTH_SESSKEY", blocks.as_str()),
            ("AUTH_PBKDF2_SDER_COUNT", "4294967295"),
            ("AUTH_PBKDF2_CSK_SALT", "00"),
        ];
        let port = sutura_dev::tns_listener::authenticating(&session).expect("the fake listener binds");
        let (told, answered) = mpsc::channel();
        drop(std::thread::spawn(move || {
            let dial = Dial::new("127.0.0.1", port, "FREEPDB1", Channel::Plaintext).within(Duration::from_secs(5));
            let budget = ResultBudget::of_bytes(core::num::NonZeroUsize::new(1024).expect("a test budget is positive"));
            let opened = OracleWarehouse::connect(
                corpus::source(),
                corpus::posture(),
                dial,
                "sutura",
                "not-a-real-password",
                budget,
            );
            let _ignored = told.send(opened.map(drop));
        }));
        let returned = answered
            .recv_timeout(Duration::from_secs(20))
            .expect("the connect returns at once for a combo-key iteration count above the cap");
        let error = returned.expect_err("the connect is refused");
        assert!(matches!(error, OracleError::Connect { .. }), "{error:?}");
        let cause = std::error::Error::source(&error)
            .expect("the refusal carries the driver's cause")
            .to_string();
        assert!(cause.contains("more than the 1048576"), "{cause}");
        assert!(cause.contains("AUTH_PBKDF2_SDER_COUNT"), "{cause}");
    }
}
