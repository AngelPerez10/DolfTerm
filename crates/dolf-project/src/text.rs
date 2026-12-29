//! Text that should be UTF-8 and may not be.

use std::borrow::Cow;

/// First byte that alone is a character that can be seen.
const PRINTABLE: u8 = 0xA0;

/// `bytes` as Git for Windows takes them for a path: a byte that is not UTF-8 is the character
/// with that number, or its two hexadecimal digits if that one cannot be seen. A file written in
/// the code page of a western computer reads as it was meant.
pub(crate) fn decode(bytes: &[u8]) -> Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let mut text = String::with_capacity(bytes.len() + bytes.len() / 8);
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for &byte in chunk.invalid() {
            if byte >= PRINTABLE {
                text.push(char::from(byte));
            } else {
                text.extend(
                    [byte >> 4, byte & 0xf]
                        .map(|n| char::from(b"0123456789abcdef"[usize::from(n)])),
                );
            }
        }
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_that_is_not_utf_8_is_its_character() {
        for (bytes, text) in [
            (&b"plain"[..], "plain"),
            ("\u{c1}ngel".as_bytes(), "\u{c1}ngel"),
            (b"\xc1ngel", "\u{c1}ngel"),
            (b"a\xf1", "a\u{f1}"),
            (b"\xa0\x9f\x80", "\u{a0}9f80"),
            // The start of a longer character, cut.
            (b"\xe2\x82x", "\u{e2}82x"),
            (b"", ""),
        ] {
            assert_eq!(decode(bytes), text, "{bytes:?}");
        }
    }
}
