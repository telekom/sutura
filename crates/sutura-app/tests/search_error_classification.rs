#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use sutura_app::catalog_search::SearchError;
    use sutura_app::catalog_search_cursor::CursorError;

    #[test]
    fn an_oversized_server_cursor_is_not_a_bad_request() {
        let failure = SearchError::Cursor(CursorError::TooLarge);
        assert!(!failure.is_invalid_request());
    }
}
