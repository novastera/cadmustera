//! Wraps image samples as PNG. PDF and PNG pack samples the same way, so nothing is
//! converted: a scan with one bit per pixel stays that small.

use flate2::{Compression, Crc, write::ZlibEncoder};
use std::io::{self, Write};

pub(crate) enum Color<'a> {
    Gray,
    Rgb,
    /// RGB entries.
    Palette(&'a [u8]),
}

/// `samples` are rows from top to bottom, each starting on a new byte. `None` if there
/// are too few of them, or PNG has no such format.
pub(crate) fn encode(
    (width, height): (u32, u32),
    bits: u8,
    color: Color<'_>,
    samples: &[u8],
) -> Option<Vec<u8>> {
    let (kind, channels) = match color {
        Color::Gray if matches!(bits, 1 | 2 | 4 | 8 | 16) => (0, 1),
        Color::Rgb if matches!(bits, 8 | 16) => (2, 3),
        Color::Palette(entries) if matches!(bits, 1 | 2 | 4 | 8) && !entries.is_empty() => (3, 1),
        _ => return None,
    };
    let bits_per_pixel = usize::from(bits) * channels;
    let row = (width as usize).checked_mul(bits_per_pixel)?.div_ceil(8);
    let samples = samples.get(..row.checked_mul(height as usize)?)?;
    if samples.is_empty() {
        return None;
    }

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend([bits, kind, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    if let Color::Palette(entries) = color {
        // At most as many entries as the bits can count.
        let end = entries.len().min(3 << bits) / 3 * 3;
        chunk(&mut out, b"PLTE", &entries[..end]);
    }
    let differences = kind != 3 && bits >= 8;
    let data = compress(samples, row, differences.then_some(bits_per_pixel / 8));
    chunk(&mut out, b"IDAT", &data.ok()?);
    chunk(&mut out, b"IEND", &[]);
    Some(out)
}

/// Rows as PNG stores them: a filter byte, then the samples or, for photos, their
/// difference to the pixel before, `pixel` bytes back.
fn compress(samples: &[u8], row: usize, pixel: Option<usize>) -> io::Result<Vec<u8>> {
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::fast());
    let mut line = Vec::with_capacity(row + 1);
    for samples in samples.chunks_exact(row) {
        line.clear();
        line.push(u8::from(pixel.is_some()));
        match pixel {
            Some(pixel) => {
                let first = pixel.min(row);
                line.extend(&samples[..first]);
                let pairs = samples[first..].iter().zip(samples);
                line.extend(pairs.map(|(now, before)| now.wrapping_sub(*before)));
            }
            None => line.extend(samples),
        }
        zlib.write_all(&line)?;
    }
    zlib.finish()
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(data);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    out.extend(crc.sum().to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_exact_file() {
        // Two rows of ten pixels in one bit each.
        let png = encode((10, 2), 1, Color::Gray, &[0xAA, 0x80, 0x55, 0x40]).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..29], [0, 0, 0, 10, 0, 0, 0, 2, 1, 0, 0, 0, 0]);
        // The checksum every PNG ends with.
        assert!(png.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82"));
        let start = png.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        let mut raw = Vec::new();
        let mut zlib = flate2::read::ZlibDecoder::new(&png[start..]);
        io::Read::read_to_end(&mut zlib, &mut raw).unwrap();
        assert_eq!(raw, [0, 0xAA, 0x80, 0, 0x55, 0x40]);
    }

    #[test]
    fn photos_are_stored_as_differences() {
        let rows = compress(&[10, 20, 30, 11, 22, 33], 6, Some(3)).unwrap();
        let mut raw = Vec::new();
        io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&rows[..]), &mut raw).unwrap();
        assert_eq!(raw, [1, 10, 20, 30, 1, 2, 3]);
    }

    #[test]
    fn missing_samples_are_no_image() {
        assert!(encode((10, 3), 1, Color::Gray, &[0; 4]).is_none());
        assert!(encode((u32::MAX, u32::MAX), 16, Color::Rgb, &[0; 4]).is_none());
        assert!(encode((0, 0), 8, Color::Gray, &[]).is_none());
    }
}
