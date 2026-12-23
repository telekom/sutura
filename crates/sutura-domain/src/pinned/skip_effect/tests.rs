use serde_json::Value;

use super::SkipEffect;

/// A match with no wildcard: a new variant stops compiling here until it is added to `ALL`.
const fn listed(effect: SkipEffect) -> bool {
    match effect {
        SkipEffect::DatasetLeftOut
        | SkipEffect::DatasetDegraded
        | SkipEffect::OtherElementLeftOut
        | SkipEffect::OtherElementDegraded => true,
    }
}

const ALL: [SkipEffect; 4] = [
    SkipEffect::DatasetLeftOut,
    SkipEffect::DatasetDegraded,
    SkipEffect::OtherElementLeftOut,
    SkipEffect::OtherElementDegraded,
];

#[test]
fn the_code_of_every_effect_is_the_name_serde_writes() {
    for effect in ALL {
        assert!(listed(effect));
        assert_eq!(
            serde_json::to_value(effect).expect("an effect serializes"),
            Value::from(effect.code())
        );
    }
}
