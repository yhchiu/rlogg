//! Decompression of single-file archives.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

/// Recognizes a compressed file by its first bytes.
pub fn sniff(path: &Path) -> io::Result<Option<Format>> {
    let mut head = Vec::new();
    File::open(path)?.take(6).read_to_end(&mut head)?;
    Ok(match head.as_slice() {
        [0x1F, 0x8B, ..] => Some(Format::Gzip),
        [b'B', b'Z', b'h', b'1'..=b'9', ..] => Some(Format::Bzip2),
        [0xFD, b'7', b'z', b'X', b'Z', 0] => Some(Format::Xz),
        [0x28, 0xB5, 0x2F, 0xFD, ..] => Some(Format::Zstd),
        _ => None,
    })
}

/// Decompresses `path` into `out`. Files made of several concatenated streams
/// are read completely.
pub fn decompress(
    path: &Path,
    format: Format,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let input = BufReader::with_capacity(256 * 1024, File::open(path)?);
    match format {
        Format::Gzip => copy(flate2::bufread::MultiGzDecoder::new(input), out, cancel),
        Format::Bzip2 => copy(bzip2::bufread::MultiBzDecoder::new(input), out, cancel),
        Format::Xz => copy(lzma_rust2::XzReader::new(input, true), out, cancel),
        Format::Zstd => decompress_zstd(input, out, cancel),
    }
}

fn copy(mut from: impl Read, to: &mut impl Write, cancel: &AtomicBool) -> io::Result<()> {
    let mut buf = vec![0; 256 * 1024];
    while !cancel.load(Ordering::Relaxed) {
        match from.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => to.write_all(&buf[..n])?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn decompress_zstd(
    mut input: BufReader<File>,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> io::Result<()> {
    use io::BufRead;
    use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
    use ruzstd::decoding::StreamingDecoder;
    while !cancel.load(Ordering::Relaxed) && !input.fill_buf()?.is_empty() {
        match StreamingDecoder::new(&mut input) {
            Ok(decoder) => copy(decoder, out, cancel)?,
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                length,
                ..
            })) => {
                io::copy(&mut (&mut input).take(length.into()), &mut io::sink())?;
            }
            Err(e) => return Err(io::Error::new(io::ErrorKind::InvalidData, e.to_string())),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(data: &[u8]) -> io::Result<Vec<u8>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("archive");
        std::fs::write(&path, data)?;
        let format = sniff(&path)?.expect("a known format");
        let mut out = Vec::new();
        decompress(&path, format, &mut out, &AtomicBool::new(false))?;
        Ok(out)
    }

    #[test]
    fn concatenated_gzip_streams() {
        let mut data = Vec::new();
        for part in ["one\n", "two\n"] {
            let mut encoder = flate2::write::GzEncoder::new(&mut data, Default::default());
            encoder.write_all(part.as_bytes()).unwrap();
            encoder.finish().unwrap();
        }
        assert_eq!(unpack(&data).unwrap(), b"one\ntwo\n");
    }

    #[test]
    fn concatenated_bzip2_streams() {
        let mut data = Vec::new();
        for part in ["one\n", "two\n"] {
            let mut encoder = bzip2::write::BzEncoder::new(&mut data, Default::default());
            encoder.write_all(part.as_bytes()).unwrap();
            encoder.finish().unwrap();
        }
        assert_eq!(unpack(&data).unwrap(), b"one\ntwo\n");
    }

    #[test]
    fn zstd_with_a_skippable_frame() {
        let level = ruzstd::encoding::CompressionLevel::Fastest;
        let mut data = ruzstd::encoding::compress_to_vec(&b"one\n"[..], level);
        data.extend_from_slice(b"\x50\x2A\x4D\x18\x03\0\0\0abc");
        data.extend(ruzstd::encoding::compress_to_vec(&b"two\n"[..], level));
        assert_eq!(unpack(&data).unwrap(), b"one\ntwo\n");
    }

    #[test]
    fn xz() {
        // Made with `Python's `lzma.compress(b"one\ntwo\n")`.
        let data = b"\xfd\x37\x7a\x58\x5a\x00\x00\x04\xe6\xd6\xb4\x46\x02\x00\x21\x01\x16\x00\
            \x00\x00\x74\x2f\xe5\xa3\x01\x00\x07\x6f\x6e\x65\x0a\x74\x77\x6f\x0a\x00\
            \x51\xab\x9e\xaf\x57\x75\x70\x49\x00\x01\x20\x08\xbb\x19\xd9\xbb\x1f\xb6\
            \xf3\x7d\x01\x00\x00\x00\x00\x04\x59\x5a";
        assert_eq!(unpack(data).unwrap(), b"one\ntwo\n");
    }

    #[test]
    fn damaged_archives_are_errors() {
        assert!(unpack(b"\x1F\x8B\x08\0garbage").is_err());
        assert!(unpack(b"\x28\xB5\x2F\xFDgarbage").is_err());
    }

    #[test]
    fn plain_text_is_not_an_archive() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert_eq!(sniff(file.path()).unwrap(), None);
        std::fs::write(file.path(), "BZh is how this log starts").unwrap();
        assert_eq!(sniff(file.path()).unwrap(), None);
    }
}
