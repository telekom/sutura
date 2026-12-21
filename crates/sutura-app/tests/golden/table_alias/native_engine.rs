#[test]
fn a_table_named_period_is_read_through_its_alias_at_the_native_engine() {
    for spelling in super::SPELLINGS {
        let Some(read) = super::reads_a_table_named::<Warehouse>(spelling) else {
            return;
        };
        assert_eq!(
            read,
            Ok(super::expected()),
            "{} read a table named {spelling} wrongly",
            <Warehouse as crate::adapters::DataSystemUnderTest>::NAME
        );
    }
}
