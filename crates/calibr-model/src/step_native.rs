//! Part 21 history comment that carries a Calibr document inside a STEP file.

use crate::error::ModelError;
use crate::ids::ContentHash;
use crate::payload::{decode_payload, encode_payload};

/// Leading word of the Part 21 comment that holds a Calibr document.
pub const HISTORY_TAG: &str = "CALIBR1";

/// Encodes a Calibr document text so it can sit inside a `/* ... */` comment.
///
/// Builds on [`encode_payload`] and also escapes apostrophes, control bytes and every non-ASCII
/// byte, so no `/` or line break can end or open a comment.
pub fn encode_history(document_text: &str) -> String {
    let mut out = String::with_capacity(document_text.len());
    for byte in encode_payload(document_text).bytes() {
        let plain = byte.is_ascii_graphic() && byte != b'\'' && byte != b'/';
        if plain || byte == b' ' {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Reverses [`encode_history`].
pub fn decode_history(encoded: &str) -> Result<String, ModelError> {
    decode_payload(encoded)
}

/// Formats the comment body `CALIBR1 <geometry hash> <encoded document>`.
pub fn history_comment(geometry_hash: &ContentHash, encoded: &str) -> String {
    format!("{HISTORY_TAG} {} {encoded}", geometry_hash.to_hex())
}

/// Splits a comment body into `(geometry hash hex, encoded document)` when it is a history comment.
pub fn parse_history_comment(comment: &str) -> Option<(&str, &str)> {
    let rest = comment.strip_prefix(HISTORY_TAG)?.strip_prefix(' ')?;
    rest.split_once(' ')
}
