//! Decodes `DataHub`'s Avro v2 field path envelope into its logical field path.
//!
//! Plain field paths are returned verbatim. The v2 envelope carries schema version and type
//! segments that are useful to `DataHub` but are not part of a field's logical name.

/// The Avro v2 envelope was present but did not have a supported, complete shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AvroFieldPathError;

/// Whether this Avro v2 path belongs to the key schema.
pub(crate) fn is_key(raw: &str) -> bool {
    raw.starts_with("[version=2.0].[key=True].")
}

/// Removes Avro v2 schema annotations, including those between nested field names.
/// Plain paths are retained exactly, including names with literal brackets.
pub(crate) fn decode(raw: &str) -> Result<String, AvroFieldPathError> {
    if !raw.starts_with("[version=") {
        return Ok(raw.to_owned());
    }
    let mut rest = raw.strip_prefix("[version=2.0].").ok_or(AvroFieldPathError)?;
    let mut decoded = String::new();
    loop {
        if let Some(after_key) = rest.strip_prefix("[key=True].") {
            rest = after_key;
        } else if let Some(after_open) = rest.strip_prefix("[type=") {
            let (kind, trailing) = after_open.split_once("].").ok_or(AvroFieldPathError)?;
            if kind.is_empty() || kind.contains(['[', ']']) {
                return Err(AvroFieldPathError);
            }
            rest = trailing;
        } else {
            let (field, trailing) = rest.split_once('.').map_or((rest, None), |(field, tail)| (field, Some(tail)));
            if field.is_empty() || field.starts_with('[') || field.trim() != field {
                return Err(AvroFieldPathError);
            }
            if !decoded.is_empty() {
                decoded.push('.');
            }
            decoded.push_str(field);
            let Some(tail) = trailing else { return Ok(decoded) };
            rest = tail;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AvroFieldPathError, decode, is_key};

    #[test]
    fn plain_paths_are_preserved_verbatim() {
        for (input, expected) in [
            ("customer.address.city", "customer.address.city"),
            ("payload.type", "payload.type"),
            ("orderId", "orderId"),
            ("[literal]", "[literal]"),
        ] {
            assert_eq!(decode(input).as_deref(), Ok(expected));
        }
        assert!(is_key("[version=2.0].[key=True].[type=string].id"));
        assert!(!is_key("[version=2.0].[type=string].id"));
    }

    #[test]
    fn avro_v2_envelopes_decode_to_logical_paths() {
        for (input, expected) in [
            ("[version=2.0].[type=Order].[type=string].orderId", "orderId"),
            ("[version=2.0].[type=struct].address.[type=string].street", "address.street"),
            ("[version=2.0].[key=True].[type=string].id", "id"),
            (
                "[version=2.0].[type=Order].[type=record].[type=Address].[type=string].customer.address.city",
                "customer.address.city",
            ),
        ] {
            assert_eq!(decode(input).as_deref(), Ok(expected));
        }
    }

    #[test]
    fn malformed_or_unsupported_envelopes_are_refused() {
        for input in [
            "[version=1.0].[type=Order].[type=string].orderId",
            "[version=2.0].[type=].orderId",
            "[version=2.0].[type=Order].[type=string].",
            "[version=2.0].[type=Order].[type=string].customer..id",
            "[version=2.0].[type=Order].[type=string]. [type=Extra]",
        ] {
            assert_eq!(decode(input), Err(AvroFieldPathError));
        }
    }
}
