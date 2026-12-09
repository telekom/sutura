use sutura_domain::measure::{AggregatedColumn, Term};
use sutura_domain::model::Aggregate;

use super::{
    BTreeMap, Cardinality, ColumnMetadata, ColumnName, DatasetAspect, Grain, Measure, RelationshipAspect, SuturaContent,
    SuturaDimension,
};

#[test]
fn dataset_aspect_fields_are_accounted_for() {
    let aspect = DatasetAspect::new(String::new(), String::new(), Vec::new(), String::new())
        .with_column_metadata(BTreeMap::new())
        .with_primary_key(Vec::new());
    let DatasetAspect {
        urn: _urn,                         // derived from platform/table, not security-relevant
        table: _table,                     // physical path, not security-relevant
        platform: _platform,               // physical path, not security-relevant
        columns: _columns,                 // physical shape, not security-relevant
        description: _description,         // prose, not security-relevant
        column_metadata: _column_metadata, // physical shape evidence, not security-relevant
        primary_key: _primary_key,         // physical shape evidence, not security-relevant
        tags: _tags,                       // catalog tags, not security-relevant
        terms: _terms,
        owners: _owners,
        facets: _facets,     // domains, incident counts and declared references, not security-relevant
        lineage: _lineage,   // names of upstream models, descriptive only
        siblings: _siblings, // names of sibling models, descriptive only
    } = aspect;
}

#[test]
fn sutura_content_fields_are_accounted_for() {
    let content = SuturaContent::new(
        String::new(),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(
            Aggregate::Sum,
            ColumnName::parse("c").expect("a test column is a column"),
        ))),
        String::new(),
        vec![Grain::Day],
    );
    let SuturaContent {
        model: _model,                       // a model name, not security-relevant
        measure: _measure,                   // the closed measure vocabulary, not security-relevant
        time_column: _time_column,           // a column name, not security-relevant
        grains: _grains,                     // the closed grain vocabulary, not security-relevant
        description: _description,           // prose, not security-relevant
        required_filters: _required_filters, // definitional filters, not audience -
        // `Audience` is a separate declaration `Metric::new` takes with no default
        dimensions: _dimensions, // dimension allowlists, not security-relevant
        anchor: _anchor,         // an expected value, not security-relevant
    } = content;
}

/// [`ColumnMetadata`] is `DatasetAspect::column_metadata`'s value type. Its fields are
/// physical-shape evidence `convert_columns` reads into [`Column::from_metadata`](sutura_domain::catalog::Column::from_metadata),
/// never anything `convert_model` treats as audience- or security-relevant.
#[test]
fn column_metadata_fields_are_accounted_for() {
    let metadata = ColumnMetadata::new(None, None);
    let ColumnMetadata {
        data_type: _data_type,     // a column's native type, not security-relevant
        description: _description, // prose, not security-relevant
        tags: _tags,               // discovery labels, not an access grant
        terms: _terms,
        nullable: _nullable, // a declared nullability, not security-relevant
    } = metadata;
}

/// [`RelationshipAspect`] is what `convert_relationship` reads to build a
/// [`Relationship`](sutura_domain::catalog::Relationship) - two endpoints, their columns and a
/// cardinality, none of which carries an audience or a security grant; a join licenses no
/// access the endpoints' own models did not already have.
#[test]
fn relationship_aspect_fields_are_accounted_for() {
    let relationship = RelationshipAspect::new(
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        Some(Cardinality::OneOne),
    );
    let RelationshipAspect {
        name: _name,               // a relationship name, not security-relevant
        from_model: _from_model,   // a model name, not security-relevant
        from_urn: _from_urn,       // the origin endpoint's own urn, reporting only
        from_column: _from_column, // a column name, not security-relevant
        to_model: _to_model,       // a model name, not security-relevant
        to_urn: _to_urn,           // the target endpoint's own urn, reporting only
        to_column: _to_column,     // a column name, not security-relevant
        cardinality: _cardinality, // the closed cardinality vocabulary, not security-relevant
    } = relationship;
}

/// [`SuturaDimension`] is one entry of [`SuturaContent::dimensions`] - already covered as a
/// whole field above, but destructured exhaustively here in its own right because
/// `allowed_values` is the one place a metric's dimension carries a value-level restriction;
/// it narrows what a question may filter to, not who may ask it, so it stays non-security the
/// same way `required_filters` does.
#[test]
fn sutura_dimension_fields_are_accounted_for() {
    use sutura_domain::catalog::Description;
    use sutura_domain::model::{ColumnName as DomainColumnName, DimensionName};

    let dimension = SuturaDimension::new(
        DimensionName::parse("d").expect("a test dimension name is a dimension name"),
        DomainColumnName::parse("c").expect("a test column is a column"),
        None,
        None,
        Description::default(),
    );
    let SuturaDimension {
        name: _name,                     // a dimension name, not security-relevant
        column: _column,                 // a column name, not security-relevant
        via: _via,                       // a relationship chain, not security-relevant
        allowed_values: _allowed_values, // a value-level filter restriction, not an audience
        description: _description,       // prose, not security-relevant
    } = dimension;
}
