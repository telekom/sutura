//! The RDBMS catalog type, shared by the single-kind and mixed-kind opening paths.

pub(crate) type Rdbms = sutura_catalog_rdbms::RdbmsCatalog<super::descriptions::Reader>;
