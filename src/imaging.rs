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

/// The endings of the picture files that can be shown (the last ones through Windows' own decoder).
pub fn is_picture(path: &std::path::Path) -> bool {
    const TYPES: [&str; 8] = ["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"];
    path.extension().and_then(|x| x.to_str()).is_some_and(|x| TYPES.contains(&x.to_ascii_lowercase().as_str()))
}

/// Decodes a picture file (format guessed from its content). Types the app can't read itself (GIF:
/// its first frame, WebP, TIFF) go to Windows' own decoder. Never call this on the UI thread.
pub fn decode_file_limited(path: impl AsRef<std::path::Path>) -> Result<image::DynamicImage, String> {
    let reader = image::ImageReader::open(&path).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if !reader.format().is_some_and(|f| f.reading_enabled()) {
        return decode_with_windows(path.as_ref());
    }
    limited(reader)
}

/// Windows' own picture decoder (WIC), with the same limits.
#[cfg(windows)]
fn decode_with_windows(path: &std::path::Path) -> Result<image::DynamicImage, String> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, WICConvertBitmapSource, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    let read = || -> windows::core::Result<Option<image::RgbaImage>> {
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let decoder = factory.CreateDecoderFromFilename(&windows::core::HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            let frame = decoder.GetFrame(0)?;
            let (mut w, mut h) = (0u32, 0u32);
            frame.GetSize(&mut w, &mut h)?;
            let Some(bytes) = rgba_bytes(w, h) else { return Ok(None) };
            let rgba = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &frame)?;
            let mut px = vec![0u8; bytes];
            rgba.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
            Ok(image::RgbaImage::from_raw(w, h, px))
        }
    };
    // (The objects are gone before COM is closed again.)
    let started = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = read();
    if started {
        unsafe { CoUninitialize() };
    }
    match result {
        Ok(Some(img)) => Ok(image::DynamicImage::ImageRgba8(img)),
        Ok(None) => Err("the picture is empty or too large".into()),
        Err(e) => Err(e.message()),
    }
}

/// The memory a `w` x `h` picture takes; None when it is empty or over the limits.
#[cfg(windows)]
fn rgba_bytes(w: u32, h: u32) -> Option<usize> {
    let bytes = w as u64 * h as u64 * 4;
    ((1..=16384).contains(&w) && (1..=16384).contains(&h) && bytes <= 512 * 1024 * 1024).then_some(bytes as usize)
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

    #[cfg(windows)]
    #[test]
    fn windows_reads_the_types_the_app_cannot() {
        // A 1 x 1 GIF.
        let gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\x00\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
        let file = std::env::temp_dir().join(format!("desktopshepherd-test-{}.gif", std::process::id()));
        std::fs::write(&file, gif).unwrap();
        let img = decode_file_limited(&file);
        let _ = std::fs::write(&file, b"GIF89a nonsense");
        let broken = decode_file_limited(&file);
        let _ = std::fs::remove_file(&file);
        let img = img.unwrap().to_rgba8();
        assert_eq!((img.dimensions(), img.get_pixel(0, 0).0), ((1, 1), [255, 0, 0, 255]));
        assert!(broken.is_err());
        assert_eq!(rgba_bytes(16384, 16384), None);
        assert_eq!(rgba_bytes(0, 5), None);
        assert_eq!(rgba_bytes(10, 5), Some(200));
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
