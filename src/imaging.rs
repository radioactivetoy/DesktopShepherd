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
