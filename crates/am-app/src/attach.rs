//! Ways an attachment gets into the composer (plan 3.10, M6-F02): file and folder pickers, a
//! pasted clipboard image saved as a draft file, and cleanup of old draft files. The UI never
//! writes floor files; the engine copies from these paths at send time.

use std::path::PathBuf;

use crate::composer::drafts_dir;

/// "Pick files or images" (several at once).
pub async fn pick_files() -> Vec<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Attach files or images")
        .pick_files()
        .await
        .map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect())
        .unwrap_or_default()
}

/// "Pick a folder": passed to the agent as a path, not copied.
pub async fn pick_folder() -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Attach a folder (passed as a path)")
        .pick_folder()
        .await
        .map(|h| h.path().to_path_buf())
}

/// What the clipboard holds, decided from which formats are present (no data is read).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    /// A registered "PNG" format: its bytes are saved as they are.
    Png,
    /// A device-independent bitmap (`CF_DIB`/`CF_DIBV5`): decoded and written as PNG.
    Dib,
    /// Anything else (plain text, files, empty): not an image, so the caller pastes text.
    Other,
}

/// Image formats win over text (a screenshot tool may also put text on the clipboard).
/// `has(f)` says whether format `f` is on the clipboard; `png` is the id of the "PNG" format.
pub fn classify(png: Option<u32>, has: impl Fn(u32) -> bool) -> ClipKind {
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    if png.is_some_and(&has) {
        ClipKind::Png
    } else if has(CF_DIB) || has(CF_DIBV5) {
        ClipKind::Dib
    } else {
        ClipKind::Other
    }
}

/// An image on the clipboard saved as `pasted-<time>.png` in the drafts folder; `None` when the
/// clipboard holds no image (the caller then pastes text). Read in-process: no subprocess, and
/// the format check alone costs microseconds.
pub async fn paste_image() -> Option<PathBuf> {
    // Check first, so plain text never creates the folder or touches the disk.
    if !clipboard_has_image() {
        return None;
    }
    let dir = drafts_dir();
    std::fs::create_dir_all(&dir).ok()?;
    let file = dir.join(format!(
        "pasted-{}.png",
        chrono::Local::now().format("%H%M%S-%9f")
    ));
    save_clipboard_image(&file).then_some(file)
}

#[cfg(windows)]
fn png_format() -> Option<u32> {
    clipboard_win::register_format("PNG").map(|n| n.get())
}

#[cfg(windows)]
pub(crate) fn clipboard_has_image() -> bool {
    classify(png_format(), clipboard_win::is_format_avail) != ClipKind::Other
}

#[cfg(windows)]
fn save_clipboard_image(file: &std::path::Path) -> bool {
    use clipboard_win::{formats::RawData, Getter};
    let Ok(_clip) = clipboard_win::Clipboard::new_attempts(3) else {
        return false;
    };
    let read = |format| {
        let size = clipboard_win::raw::size(format)?.get();
        if size > 64_000_000 {
            return None;
        }
        let mut bytes = Vec::new();
        RawData(format).read_clipboard(&mut bytes).ok()?;
        Some(bytes)
    };
    let png = png_format();
    let bytes = match classify(png, clipboard_win::is_format_avail) {
        ClipKind::Png => png.and_then(read),
        ClipKind::Dib => read(if clipboard_win::is_format_avail(8) {
            8
        } else {
            17
        })
        .and_then(|d| dib_to_png(&d)),
        ClipKind::Other => None,
    };
    bytes.is_some_and(|b| !b.is_empty() && std::fs::write(file, b).is_ok())
}

#[cfg(not(windows))]
pub(crate) fn clipboard_has_image() -> bool {
    false
}

#[cfg(not(windows))]
fn save_clipboard_image(_file: &std::path::Path) -> bool {
    false
}

/// A `CF_DIB` block (BITMAPINFOHEADER then pixels; 24 or 32 bits, uncompressed or bit-fields) as
/// PNG bytes. Colours are opaque: clipboard DIBs rarely carry a trustworthy alpha channel.
pub fn dib_to_png(d: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |o: usize| {
        d.get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let hdr = u32_at(0)? as usize;
    let w = u32_at(4)? as i32;
    let h = u32_at(8)? as i32;
    let bpp = u16::from_le_bytes(d.get(14..16)?.try_into().ok()?) as usize;
    let comp = u32_at(16)?;
    let clr_used = u32_at(32)? as usize;
    if hdr < 40 || w <= 0 || h == 0 || !(bpp == 24 || bpp == 32) || !(comp == 0 || comp == 3) {
        return None;
    }
    let (w, top_down, h) = (w as usize, h < 0, h.unsigned_abs() as usize);
    if w > 8192 || h > 8192 || w * h > 16_000_000 {
        return None;
    }
    // Bit-field masks follow a 40-byte header as three extra DWORDs (inside it for V4/V5).
    let masks = if comp == 3 && hdr == 40 { 12 } else { 0 };
    let start = hdr + masks + clr_used * 4;
    let stride = (w * bpp).div_ceil(32) * 4;
    let px = d.get(start..)?;
    if px.len() < stride * h {
        return None;
    }
    let bytes = bpp / 8;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let row = &px[(if top_down { y } else { h - 1 - y }) * stride..][..stride];
        for x in 0..w {
            let p = &row[x * bytes..];
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(out)
}

/// Pick supported PRD reference image formats.
pub async fn pick_images() -> Vec<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_title("Import reference images")
        .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
        .pick_files()
        .await
        .map(|v| v.into_iter().map(|h| h.path().to_path_buf()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_only_is_not_an_image() {
        // CF_UNICODETEXT (13) and CF_TEXT (1) only.
        assert_eq!(
            classify(Some(0xC100), |f| f == 13 || f == 1),
            ClipKind::Other
        );
        assert_eq!(classify(None, |_| false), ClipKind::Other);
    }

    #[test]
    fn png_beats_dib_and_dib_beats_text() {
        assert_eq!(
            classify(Some(0xC100), |f| f == 0xC100 || f == 8 || f == 13),
            ClipKind::Png
        );
        assert_eq!(classify(Some(0xC100), |f| f == 8 || f == 13), ClipKind::Dib);
        assert_eq!(classify(None, |f| f == 17), ClipKind::Dib);
    }

    fn dib(w: i32, h: i32, bpp: u16, pixels: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 40];
        d[0..4].copy_from_slice(&40u32.to_le_bytes());
        d[4..8].copy_from_slice(&w.to_le_bytes());
        d[8..12].copy_from_slice(&h.to_le_bytes());
        d[12..14].copy_from_slice(&1u16.to_le_bytes());
        d[14..16].copy_from_slice(&bpp.to_le_bytes());
        d.extend_from_slice(pixels);
        d
    }

    #[test]
    fn dib_decodes_to_png() {
        // 2x1 24-bit: blue, red (BGR), row padded to 8 bytes.
        let d = dib(2, 1, 24, &[255, 0, 0, 0, 0, 255, 0, 0]);
        let png = dib_to_png(&d).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let mut r = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut buf).unwrap();
        assert_eq!(&buf[..6], &[0, 0, 255, 255, 0, 0]);
    }

    #[test]
    fn bad_dib_is_rejected() {
        assert!(dib_to_png(&[1, 2, 3]).is_none());
        assert!(dib_to_png(&dib(2, 2, 24, &[0; 4])).is_none()); // too few pixels
        assert!(dib_to_png(&dib(2, 1, 8, &[0; 8])).is_none()); // unsupported depth
    }
}
