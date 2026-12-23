//! Reversible percent encoding for embedded STEP text inside a Calibr document.

use crate::error::ModelError;

/// Encodes `text` so it fits in one quoted document string: `%`, `/`, `"`, `\`, CR and LF become `%XX`.
pub fn encode_payload(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '%' | '/' | '"' | '\\' | '\r' | '\n' => out.push_str(&format!("%{:02X}", ch as u32)),
            other => out.push(other),
        }
    }
    out
}

/// Reverses [`encode_payload`], failing on a truncated or non-hex `%` escape.
pub fn decode_payload(text: &str) -> Result<String, ModelError> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] != b'%' {
            out.push(bytes[idx]);
            idx += 1;
            continue;
        }
        let hi = bytes.get(idx + 1).copied().and_then(hex_value);
        let lo = bytes.get(idx + 2).copied().and_then(hex_value);
        match (hi, lo) {
            (Some(hi), Some(lo)) => out.push(hi * 16 + lo),
            _ => {
                return Err(ModelError::InvalidStepPayload(format!(
                    "malformed escape at byte {idx}"
                )));
            }
        }
        idx += 3;
    }
    String::from_utf8(out)
        .map_err(|err| ModelError::InvalidStepPayload(format!("decoded text is not UTF-8: {err}")))
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
