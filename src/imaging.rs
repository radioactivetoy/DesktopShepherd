//! One place that decodes pictures with safe limits.

/// Size limits stop a tiny file that claims a gigantic picture from eating the memory.
fn limited(mut reader: image::ImageReader<impl std::io::BufRead + std::io::Seek>) -> Result<image::DynamicImage, String> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}

/// Decodes a website's icon: it is shown at a few dozen pixels, so anything that claims to be huge
/// is refused before its pixels are made (a small download could otherwise ask for 512 MB).
/// Of an .ico with several sizes only the biggest (at most 256 px) is decoded.
pub fn decode_icon_limited(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}

/// Decodes a picture held in memory (format guessed from its content).
pub fn decode_bytes_limited(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| e.to_string())?;
    limited(reader)
}

/// Decodes a picture file (format guessed from its content).
pub fn decode_file_limited(path: impl AsRef<std::path::Path>) -> Result<image::DynamicImage, String> {
    let reader = image::ImageReader::open(path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    limited(reader)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::new(w, h).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// Rewrites the size a PNG's header claims (and the header's checksum).
    fn claim_size(mut bytes: Vec<u8>, w: u32, h: u32) -> Vec<u8> {
        bytes[16..20].copy_from_slice(&w.to_be_bytes());
        bytes[20..24].copy_from_slice(&h.to_be_bytes());
        let mut crc = !0u32;
        for b in &bytes[12..29] {
            crc ^= *b as u32;
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        bytes[29..33].copy_from_slice(&(!crc).to_be_bytes());
        bytes
    }

    #[test]
    fn icons_claiming_a_huge_size_are_refused() {
        assert!(decode_icon_limited(&png(64, 64)).is_ok());
        assert!(decode_icon_limited(&claim_size(png(1, 1), 16000, 16000)).is_err());
        assert!(decode_icon_limited(&png(1025, 1)).is_err());
        assert!(decode_icon_limited(&png(1024, 1024)).is_ok());
    }

    #[test]
    fn an_icon_file_with_several_sizes_still_opens() {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        let frames: Vec<_> = [16u32, 32, 256]
            .iter()
            .map(|&s| IcoFrame::as_png(&vec![255u8; (s * s * 4) as usize], s, s, image::ExtendedColorType::Rgba8).unwrap())
            .collect();
        let mut out = Vec::new();
        IcoEncoder::new(&mut out).encode_images(&frames).unwrap();
        assert_eq!(decode_icon_limited(&out).unwrap().width(), 256);
    }
}
