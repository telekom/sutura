//! The one metric expression shape sutura compiles: a single aggregate over a single dataset field.

use sutura_domain::model::Aggregate;

/// Longest expression read. The shape is short, so anything longer is not it.
const MAX_EXPRESSION_BYTES: usize = 256;

/// Why an expression is not `AGG(dataset.field)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ExpressionError {
    #[error("the expression is empty or longer than {MAX_EXPRESSION_BYTES} bytes")]
    Size,
    #[error("the expression is not a single function call")]
    NotACall,
    #[error("the aggregate is not one sutura computes")]
    UnsupportedAggregate,
    #[error("`*` is not a field")]
    Star,
    #[error("a nested call, arithmetic, a filter or another operator is not compiled")]
    Operator,
    #[error("the argument is not `dataset.field` over plain identifiers")]
    Reference,
}

impl ExpressionError {
    /// The label a refusal carries in the catalog load status.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Size => "ossie_expression_size",
            Self::NotACall => "ossie_expression_not_a_call",
            Self::UnsupportedAggregate => "ossie_expression_unsupported_aggregate",
            Self::Star => "ossie_expression_star",
            Self::Operator => "ossie_expression_operator",
            Self::Reference => "ossie_expression_reference",
        }
    }
}

/// A `dataset.field` reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRef {
    dataset: String,
    field: String,
}

impl FieldRef {
    /// Reads two plain identifiers joined by one dot.
    pub fn parse(raw: &str) -> Result<Self, ExpressionError> {
        let (dataset, field) = raw.trim().split_once('.').ok_or(ExpressionError::Reference)?;
        if !identifier(dataset) || !identifier(field) {
            return Err(ExpressionError::Reference);
        }
        Ok(Self {
            dataset: dataset.to_owned(),
            field: field.to_owned(),
        })
    }

    #[must_use]
    pub fn dataset(&self) -> &str {
        &self.dataset
    }

    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }
}

/// `AGG(dataset.field)`, parsed once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregateRef {
    aggregate: Aggregate,
    target: FieldRef,
}

impl AggregateRef {
    /// Reads `SUM`, `AVG`, `MIN`, `MAX`, `COUNT`, and `COUNT_DISTINCT(x)` or `COUNT(DISTINCT x)`, in any
    /// letter case, over one `dataset.field`. Everything else is refused.
    pub fn parse(raw: &str) -> Result<Self, ExpressionError> {
        let text = raw.trim();
        if text.is_empty() || text.len() > MAX_EXPRESSION_BYTES {
            return Err(ExpressionError::Size);
        }
        let (name, rest) = text.split_once('(').ok_or(ExpressionError::NotACall)?;
        let inner = rest.strip_suffix(')').ok_or(ExpressionError::NotACall)?;
        if inner.contains(['(', ')']) {
            return Err(ExpressionError::Operator);
        }
        let mut aggregate = match name.trim().to_ascii_uppercase().as_str() {
            "SUM" => Aggregate::Sum,
            "AVG" => Aggregate::Avg,
            "MIN" => Aggregate::Min,
            "MAX" => Aggregate::Max,
            "COUNT" => Aggregate::Count,
            "COUNT_DISTINCT" => Aggregate::CountDistinct,
            _ => return Err(ExpressionError::UnsupportedAggregate),
        };
        let mut argument = inner.trim();
        if aggregate == Aggregate::Count
            && let Some((head, tail)) = argument.split_once(char::is_whitespace)
            && head.eq_ignore_ascii_case("distinct")
        {
            aggregate = Aggregate::CountDistinct;
            argument = tail.trim();
        }
        if argument == "*" {
            return Err(ExpressionError::Star);
        }
        if argument.contains(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '.')) {
            return Err(ExpressionError::Operator);
        }
        Ok(Self {
            aggregate,
            target: FieldRef::parse(argument)?,
        })
    }

    #[must_use]
    pub const fn aggregate(&self) -> Aggregate {
        self.aggregate
    }

    #[must_use]
    pub const fn target(&self) -> &FieldRef {
        &self.target
    }
}

fn identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

#[cfg(test)]
mod tests;
