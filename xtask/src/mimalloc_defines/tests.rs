//! The branches `check-mimalloc-defines` cannot reach through the built binary one process at a time:
//! the shape of a pin, and the parse of a list. The refusals are cells in `tests/mimalloc_defines.rs`.

use super::posture::{self, PostureError};
use super::{ExactVersion, NotExact};

#[test]
fn an_equals_requirement_of_three_numbers_is_a_pin() {
    for requirement in ["=3.7.3", "= 3.7.3", "=10.0.12"] {
        let pin: ExactVersion = requirement.parse().expect("a pin");
        assert_eq!(
            pin.as_str(),
            requirement.trim_start_matches('=').trim_start(),
            "{requirement}"
        );
    }
}

#[test]
fn anything_looser_than_an_exact_release_is_not_a_pin() {
    for requirement in [
        "3.7.3",
        "^3.7.3",
        "~3.7.3",
        ">=3.7.3",
        "=3.7",
        "=3.7.3.1",
        "=3.7.x",
        "=3.7.3-rc.1",
        "=",
        "",
        "=3..3",
    ] {
        assert_eq!(
            requirement.parse::<ExactVersion>(),
            Err(NotExact {
                requirement: requirement.to_owned()
            }),
            "{requirement}"
        );
    }
}

#[test]
fn a_list_is_split_on_whitespace_or_comma_and_each_item_on_its_first_equals() {
    let defines = posture::resolve("MI_SECURE=4,MI_PADDING_CHECK_BYTES=1").expect("the posture");
    let items: Vec<_> = defines.iter().map(|define| (define.name(), define.value())).collect();
    assert_eq!(items, [("MI_SECURE", Some("4")), ("MI_PADDING_CHECK_BYTES", Some("1"))]);
}

#[test]
fn an_empty_list_lacks_the_first_required_define() {
    assert_eq!(posture::resolve(""), Err(PostureError::Missing { name: "MI_SECURE" }));
}
