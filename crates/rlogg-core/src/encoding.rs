//! Detection and decoding of text encodings.

use crate::index::Newline;
use crate::source::read_at;
use encoding_rs::Encoding;
use std::borrow::Cow;
use std::fs::File;
use std::io;

/// Encodings offered in menus, as names known to `encoding_rs`.
pub const NAMES: &[&str] = &[
    "UTF-8",
    "UTF-16LE",
    "UTF-16BE",
    "Big5",
    "gb18030",
    "Shift_JIS",
    "EUC-JP",
    "EUC-KR",
    "windows-1250",
    "windows-1251",
    "windows-1252",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "windows-1257",
    "windows-1258",
    "windows-874",
    "ISO-8859-2",
    "ISO-8859-15",
    "KOI8-R",
];

/// The encoding of a document. In every supported encoding a line feed is
/// stored as the single unit 0x0A, and that unit never occurs inside another
/// character, so lines can be split before decoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextEncoding(&'static Encoding);

impl TextEncoding {
    pub const UTF_8: TextEncoding = TextEncoding(encoding_rs::UTF_8);

    /// Looks up one of [`NAMES`], ignoring case.
    pub fn from_name(name: &str) -> Option<Self> {
        NAMES
            .iter()
            .find(|n| n.eq_ignore_ascii_case(name))
            .and_then(|n| Encoding::for_label(n.as_bytes()))
            .map(TextEncoding)
    }

    pub fn name(self) -> &'static str {
        self.0.name()
    }

    pub fn is_utf8(self) -> bool {
        self.0 == encoding_rs::UTF_8
    }

    pub fn newline(self) -> Newline {
        if self.0 == encoding_rs::UTF_16LE {
            Newline::Utf16Le
        } else if self.0 == encoding_rs::UTF_16BE {
            Newline::Utf16Be
        } else {
            Newline::Byte
        }
    }

    /// Decodes whole lines. Malformed input becomes U+FFFD.
    pub fn decode(self, bytes: &[u8]) -> Cow<'_, str> {
        self.0.decode_without_bom_handling(bytes).0
    }

    /// Length of this encoding's byte order mark at the start of `head`.
    pub fn bom_len(self, head: &[u8]) -> usize {
        match Encoding::for_bom(head) {
            Some((encoding, len)) if encoding == self.0 => len,
            _ => 0,
        }
    }
}

const HEAD_SAMPLE: usize = 256 * 1024;
const INNER_SAMPLE: usize = 64 * 1024;

/// Detects the encoding from the start of the file and a few places inside it.
/// A log often starts in plain ASCII and has other text only much later.
pub fn detect_file(file: &File, size: u64) -> io::Result<TextEncoding> {
    let mut sample = vec![0; HEAD_SAMPLE];
    let n = read_at(file, &mut sample, 0)?;
    sample.truncate(n);
    if let Some(encoding) = detect_unicode(&sample) {
        return Ok(encoding);
    }
    if size > n as u64 {
        // Drop the unfinished last line, so that no character is cut in two.
        let whole = memchr::memrchr(b'\n', &sample).map_or(n, |i| i + 1);
        sample.truncate(whole);
    }
    let mut part = vec![0; INNER_SAMPLE];
    for i in 1..=4u64 {
        let offset = size / 5 * i;
        if offset < HEAD_SAMPLE as u64 {
            continue;
        }
        let n = read_at(file, &mut part, offset)?;
        if let (Some(a), Some(b)) = (
            memchr::memchr(b'\n', &part[..n]),
            memchr::memrchr(b'\n', &part[..n]),
        ) {
            sample.extend_from_slice(&part[a..b]);
        }
    }
    Ok(detect_bytes(&sample))
}

fn detect_unicode(head: &[u8]) -> Option<TextEncoding> {
    if let Some((encoding, _)) = Encoding::for_bom(head) {
        return Some(TextEncoding(encoding));
    }
    // UTF-16 without a byte order mark: western text has a zero in most units.
    let units = head.len().min(4096) / 2;
    if units >= 2 {
        let zeros = |half: usize| {
            head[..units * 2]
                .iter()
                .skip(half)
                .step_by(2)
                .filter(|&&b| b == 0)
                .count()
        };
        let (even, odd) = (zeros(0), zeros(1));
        if odd * 10 > units * 6 && even * 10 < units {
            return Some(TextEncoding(encoding_rs::UTF_16LE));
        }
        if even * 10 > units * 6 && odd * 10 < units {
            return Some(TextEncoding(encoding_rs::UTF_16BE));
        }
    }
    None
}

fn detect_bytes(sample: &[u8]) -> TextEncoding {
    match std::str::from_utf8(sample) {
        Ok(_) => return TextEncoding::UTF_8,
        // The sample may end in the middle of a character.
        Err(e) if e.error_len().is_none() => return TextEncoding::UTF_8,
        Err(_) => {}
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(sample, true);
    let guess = detector.guess(None, chardetng::Utf8Detection::Deny);
    TextEncoding::from_name(guess.name()).unwrap_or(TextEncoding(guess))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(sample: &[u8]) -> &'static str {
        detect_unicode(sample)
            .unwrap_or_else(|| detect_bytes(sample))
            .name()
    }

    #[test]
    fn every_menu_name_is_known() {
        for name in NAMES {
            let encoding = TextEncoding::from_name(name).expect(name);
            assert_eq!(encoding.name(), *name);
        }
    }

    #[test]
    fn detects_unicode() {
        assert_eq!(detect(b"plain ascii\n"), "UTF-8");
        assert_eq!(detect("錯誤：連線逾時\n".as_bytes()), "UTF-8");
        assert_eq!(detect(&"錯誤".as_bytes()[..5]), "UTF-8");
        assert_eq!(detect(b"\xFF\xFEa\0"), "UTF-16LE");
        assert_eq!(detect(b"a\0b\0c\0\n\0"), "UTF-16LE");
        assert_eq!(detect(b"\0a\0b\0c\0\n"), "UTF-16BE");
        assert_eq!(detect(b""), "UTF-8");
    }

    #[test]
    fn detects_big5() {
        let text = "2026-01-01 錯誤：無法連線到資料庫伺服器，請稍後再試。\n".repeat(4);
        let (bytes, _, _) = encoding_rs::BIG5.encode(&text);
        assert_eq!(detect(&bytes), "Big5");
    }

    #[test]
    fn malformed_input_does_not_swallow_newlines() {
        for name in NAMES {
            let encoding = TextEncoding::from_name(name).unwrap();
            if encoding.newline() != Newline::Byte {
                continue;
            }
            for lead in 0x80..=0xFFu8 {
                let text = encoding.decode(&[lead, b'\n', b'x']).into_owned();
                assert_eq!(text.matches('\n').count(), 1, "{name} {lead:#x}");
            }
        }
    }
}
