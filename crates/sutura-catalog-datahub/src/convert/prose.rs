//! The line-ending rule for prose `DataHub` serves.

use std::borrow::Cow;

/// `text` with every line ending written as `\n`: `\r\n` and a lone `\r` both become one `\n`.
///
/// `Description::parse` refuses `\r` because, for a description authored in a file, normalising
/// would alter the author's text and the refusal names the file. A `DataHub` description has no file
/// and no author to send back to an editor, and a CRLF there is a line ending the source system
/// chose. Folding keeps the prose, where refusing dropped it whole.
///
/// A lone `\r` is folded too, because it is the old Mac line ending and cannot be told from an
/// overwrite trick by anything this adapter can see; as `\n` it prints on its own line and
/// overwrites nothing. **Limit:** this is the only change. Every other control character,
/// including `U+0085`, still reaches `Description::parse` and is refused, and the stored text is
/// the folded one, so its bytes (and any digest of them) differ from the source's.
pub(super) fn fold_line_endings(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}
