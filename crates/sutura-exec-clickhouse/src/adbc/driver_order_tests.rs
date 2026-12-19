//! A linked driver is the one opened, and the environment variable is not read beside it.

use sutura_adbc::DriverLocation;

use super::located;

#[test]
fn a_linked_driver_is_chosen_and_the_environment_path_is_not_read() {
    let linked = DriverLocation::parse("/linked/stand-in/libadbc_driver_clickhouse.so").expect("an absolute path");
    let chosen = located(Some(linked.clone()), || {
        panic!("the environment path was read beside a linked driver")
    })
    .expect("a linked driver is a location");
    assert_eq!(chosen, linked);
}
