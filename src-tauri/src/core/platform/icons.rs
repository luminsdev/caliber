//! Isolated Win32 Executable Icon Extractor & Bounded Cache.
//!
//! Extracts 32x32 embedded application icons from local `.exe` files under
//! Standard User privileges without invoking shell extensions or network paths.
//! All `unsafe` Win32 GDI/Shell calls remain isolated in this module behind
//! RAII handle guards.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 GDI and Shell icon extraction FFI adapter"
)]

use std::collections::HashMap;
use std::path::Path;

use base64::Engine as _;

use crate::core::platform::strip_verbatim_prefix;

pub const MAX_CACHED_ICONS: usize = 256;
const MAX_ICON_DIMENSION: u32 = 256;
const MAX_EXE_PATH_LEN: usize = 4096;

/// Validated local `.exe` path ready for Win32 icon extraction and caching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedExePath {
    pub display_path: String,
    pub cache_key: String,
}

/// Validates and normalizes a candidate executable path for icon extraction.
///
/// Rejects empty strings, control characters, relative paths, UNC/network
/// shares (`\\server\share\...` which can stall Windows for 30s+ on SMB
/// timeouts), and non-`.exe` files.
pub fn normalize_local_exe_path(raw: &str) -> Option<NormalizedExePath> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_EXE_PATH_LEN {
        return None;
    }
    if trimmed.chars().any(|ch| ch.is_control()) {
        return None;
    }

    let cleaned = strip_verbatim_prefix(Path::new(trimmed));
    let bytes = cleaned.as_bytes();
    if bytes.len() < 7 {
        // Shortest valid path: `C:\a.exe` (8 chars), or `C:\.exe` (7).
        return None;
    }

    // Must start with an ASCII drive letter followed by `:\` or `:/`.
    // This explicitly rejects UNC paths (`\\server\share`), device paths (`\\.\`),
    // and relative paths.
    if !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || (bytes[2] != b'\\' && bytes[2] != b'/')
    {
        return None;
    }

    let ext = Path::new(&cleaned).extension()?.to_str()?;
    if !ext.eq_ignore_ascii_case("exe") {
        return None;
    }

    let normalized_slashes = cleaned.replace('/', "\\");
    let cache_key = normalized_slashes.to_ascii_lowercase();
    Some(NormalizedExePath {
        display_path: normalized_slashes,
        cache_key,
    })
}

/// Converts a top-down 32-bit BGRA icon bitmap (plus optional 32-bit BGRA
/// monochrome mask bitmap for legacy non-alpha icons) into a PNG data URI.
pub fn bgra_icon_to_png_data_uri(
    width: u32,
    height: u32,
    bgra: &[u8],
    mask_bgra: Option<&[u8]>,
) -> Option<String> {
    if width == 0 || height == 0 || width > MAX_ICON_DIMENSION || height > MAX_ICON_DIMENSION {
        return None;
    }

    let expected_len = usize::try_from(width)
        .ok()?
        .checked_mul(usize::try_from(height).ok()?)?
        .checked_mul(4)?;
    if bgra.len() != expected_len {
        return None;
    }

    let has_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
    let mask_slice = mask_bgra.filter(|m| m.len() == expected_len);

    let mut rgba = Vec::with_capacity(expected_len);
    for (idx, px) in bgra.as_chunks::<4>().0.iter().enumerate() {
        let b = px[0];
        let g = px[1];
        let r = px[2];
        let a = if has_alpha {
            px[3]
        } else if let Some(mask) = mask_slice {
            let offset = idx * 4;
            // Win32 AND mask: white (non-zero) = transparent, black (0) = opaque.
            let is_transparent =
                mask[offset] != 0 || mask[offset + 1] != 0 || mask[offset + 2] != 0;
            if is_transparent { 0 } else { 255 }
        } else {
            255
        };
        rgba.extend_from_slice(&[r, g, b, a]);
    }

    let mut png_bytes = Vec::with_capacity(expected_len / 2);
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
    }

    let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Some(format!("data:image/png;base64,{encoded}"))
}

#[derive(Debug, Clone)]
struct CachedIconEntry {
    data_uri: Option<String>,
    last_used: u64,
}

/// Bounded in-memory LRU cache for extracted executable icons (including
/// negative cache entries for icon-less executables).
#[derive(Debug)]
pub struct BoundedIconCache {
    max_entries: usize,
    clock: u64,
    entries: HashMap<String, CachedIconEntry>,
}

impl Default for BoundedIconCache {
    fn default() -> Self {
        Self::new(MAX_CACHED_ICONS)
    }
}

impl BoundedIconCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            clock: 0,
            entries: HashMap::new(),
        }
    }

    pub fn get(&mut self, cache_key: &str) -> Option<Option<String>> {
        let entry = self.entries.get_mut(cache_key)?;
        self.clock = self.clock.saturating_add(1);
        entry.last_used = self.clock;
        Some(entry.data_uri.clone())
    }

    pub fn insert(&mut self, cache_key: String, data_uri: Option<String>) {
        if !self.entries.contains_key(&cache_key)
            && self.entries.len() >= self.max_entries
            && let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest_key);
        }
        self.clock = self.clock.saturating_add(1);
        self.entries.insert(
            cache_key,
            CachedIconEntry {
                data_uri,
                last_used: self.clock,
            },
        );
    }

    pub fn clear(&mut self) {
        self.clock = 0;
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Extracts the primary embedded 32x32 application icon from a validated local
/// `.exe` path as a `data:image/png;base64,...` URI.
///
/// Returns `None` when the executable has no embedded icon, is inaccessible,
/// or no longer exists (allowing the UI to render a calibrated vector glyph).
#[cfg(windows)]
pub fn extract_local_exe_icon_data_uri(normalized: &NormalizedExePath) -> Option<String> {
    win32_icon_impl::extract_exe_icon(&normalized.display_path)
}

#[cfg(not(windows))]
pub fn extract_local_exe_icon_data_uri(_normalized: &NormalizedExePath) -> Option<String> {
    None
}

#[cfg(windows)]
mod win32_icon_impl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::path::Path;

    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
        GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    };
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
    use windows::core::PCWSTR;

    use crate::core::platform::to_wide_null;

    use super::{MAX_ICON_DIMENSION, bgra_icon_to_png_data_uri};

    struct IconGuard(HICON);

    impl Drop for IconGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was returned by `ExtractIconExW` and is destroyed once on drop.
                unsafe {
                    let _ = DestroyIcon(self.0);
                }
            }
        }
    }

    struct GdiObjectGuard(HGDIOBJ);

    impl Drop for GdiObjectGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` is an owned GDI bitmap handle returned by `GetIconInfo`.
                unsafe {
                    let _ = DeleteObject(self.0);
                }
            }
        }
    }

    struct ScreenDcGuard(HDC);

    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was acquired from `GetDC(None)` and must be released once.
                unsafe {
                    let _ = ReleaseDC(None, self.0);
                }
            }
        }
    }

    fn read_bitmap_bgra(hdc: HDC, bitmap: HBITMAP, width: u32, height: u32) -> Option<Vec<u8>> {
        let height_i32 = i32::try_from(height).ok()?;
        let width_i32 = i32::try_from(width).ok()?;
        let neg_height = height_i32.checked_neg()?;

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
                biWidth: width_i32,
                // Negative height requests a top-down DIB directly matching PNG scanline order.
                biHeight: neg_height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let byte_len = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        let mut pixels = vec![0_u8; byte_len];

        // SAFETY: `hdc` is a valid screen DC, `bitmap` is a valid HBITMAP not selected into `hdc`,
        // `pixels` has exact capacity `width * height * 4` for 32-bit `BI_RGB` scanlines, and
        // `bmi.bmiHeader.biSize` matches `size_of::<BITMAPINFOHEADER>()`.
        let scanlines = unsafe {
            GetDIBits(
                hdc,
                bitmap,
                0,
                height,
                Some(pixels.as_mut_ptr().cast::<c_void>()),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };

        if scanlines <= 0 {
            return None;
        }
        Some(pixels)
    }

    pub fn extract_exe_icon(display_path: &str) -> Option<String> {
        if !Path::new(display_path).is_file() {
            return None;
        }

        let wide = to_wide_null(display_path);
        let mut large_icon = HICON::default();
        // SAFETY: `wide` is NUL-terminated UTF-16 and `large_icon` is a valid stack out-slot for 1 icon.
        let extracted =
            unsafe { ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut large_icon), None, 1) };
        if extracted == 0 || large_icon.is_invalid() {
            return None;
        }
        let icon_guard = IconGuard(large_icon);

        let mut icon_info = ICONINFO::default();
        // SAFETY: `icon_guard.0` is a valid HICON and `icon_info` is a writable stack struct.
        unsafe { GetIconInfo(icon_guard.0, &mut icon_info) }.ok()?;
        let _color_guard = GdiObjectGuard(HGDIOBJ(icon_info.hbmColor.0));
        let _mask_guard = GdiObjectGuard(HGDIOBJ(icon_info.hbmMask.0));

        if icon_info.hbmColor.is_invalid() {
            return None;
        }

        let mut bmp = BITMAP::default();
        let bmp_size = i32::try_from(size_of::<BITMAP>()).ok()?;
        // SAFETY: `icon_info.hbmColor` is a valid HBITMAP and `bmp` matches `size_of::<BITMAP>()`.
        let got_bytes = unsafe {
            GetObjectW(
                HGDIOBJ(icon_info.hbmColor.0),
                bmp_size,
                Some((&mut bmp as *mut BITMAP).cast::<c_void>()),
            )
        };
        if got_bytes == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            return None;
        }

        let width = u32::try_from(bmp.bmWidth).ok()?;
        let height = u32::try_from(bmp.bmHeight).ok()?;
        if width > MAX_ICON_DIMENSION || height > MAX_ICON_DIMENSION {
            return None;
        }

        // SAFETY: Acquires a read-only screen device context, released by `ScreenDcGuard`.
        let hdc = unsafe { GetDC(None) };
        if hdc.is_invalid() {
            return None;
        }
        let dc_guard = ScreenDcGuard(hdc);

        let bgra = read_bitmap_bgra(dc_guard.0, icon_info.hbmColor, width, height)?;
        let has_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
        let mask_bgra = if !has_alpha && !icon_info.hbmMask.is_invalid() {
            read_bitmap_bgra(dc_guard.0, icon_info.hbmMask, width, height)
        } else {
            None
        };

        bgra_icon_to_png_data_uri(width, height, &bgra, mask_bgra.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_local_exe_path_accepts_drive_exe_and_rejects_unc_relative_and_non_exe() {
        let ok = normalize_local_exe_path(r"\\?\C:\Program Files\VS Code\Code.EXE").unwrap();
        assert_eq!(ok.display_path, r"C:\Program Files\VS Code\Code.EXE");
        assert_eq!(ok.cache_key, r"c:\program files\vs code\code.exe");

        let forward = normalize_local_exe_path("D:/Tools/node.exe").unwrap();
        assert_eq!(forward.display_path, r"D:\Tools\node.exe");
        assert_eq!(forward.cache_key, r"d:\tools\node.exe");

        assert!(normalize_local_exe_path("").is_none());
        assert!(normalize_local_exe_path("   ").is_none());
        assert!(normalize_local_exe_path(r"\\fileserver\share\app.exe").is_none());
        assert!(normalize_local_exe_path(r"\\?\UNC\fileserver\share\app.exe").is_none());
        assert!(normalize_local_exe_path(r"relative\app.exe").is_none());
        assert!(normalize_local_exe_path(r"C:\Windows\System32\kernel32.dll").is_none());
        assert!(normalize_local_exe_path("C:\\bad\0path\\app.exe").is_none());
    }

    #[test]
    fn bgra_icon_to_png_data_uri_encodes_valid_rgba_png_with_alpha_and_mask_fallback() {
        // 2x1 icon with explicit alpha: pixel 0 = red opaque, pixel 1 = transparent
        let bgra = [0_u8, 0, 255, 255, 0, 255, 0, 0];
        let uri = bgra_icon_to_png_data_uri(2, 1, &bgra, None).unwrap();
        assert!(uri.starts_with("data:image/png;base64,"));
        let raw_png = base64::engine::general_purpose::STANDARD
            .decode(&uri["data:image/png;base64,".len()..])
            .unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(raw_png));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0_u8; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!(info.width, 2);
        assert_eq!(info.height, 1);
        assert_eq!(&buf[..8], &[255, 0, 0, 255, 0, 255, 0, 0]);

        // Legacy 2x1 icon with zero alpha channel + AND mask (pixel 0 opaque black mask, pixel 1 transparent white mask)
        let legacy_bgra = [10_u8, 20, 30, 0, 40, 50, 60, 0];
        let mask_bgra = [0_u8, 0, 0, 0, 255, 255, 255, 0];
        let masked_uri = bgra_icon_to_png_data_uri(2, 1, &legacy_bgra, Some(&mask_bgra)).unwrap();
        let masked_png = base64::engine::general_purpose::STANDARD
            .decode(&masked_uri["data:image/png;base64,".len()..])
            .unwrap();
        let decoder2 = png::Decoder::new(std::io::Cursor::new(masked_png));
        let mut reader2 = decoder2.read_info().unwrap();
        let mut buf2 = vec![0_u8; reader2.output_buffer_size().unwrap()];
        let _ = reader2.next_frame(&mut buf2).unwrap();
        assert_eq!(&buf2[..8], &[30, 20, 10, 255, 60, 50, 40, 0]);

        // Invalid dimensions or mismatched lengths fail closed.
        assert!(bgra_icon_to_png_data_uri(0, 16, &[], None).is_none());
        assert!(bgra_icon_to_png_data_uri(2, 2, &bgra, None).is_none());
    }

    #[test]
    fn bounded_icon_cache_evicts_least_recently_used_and_clears_completely() {
        let mut cache = BoundedIconCache::new(2);
        cache.insert("a.exe".into(), Some("data:a".into()));
        cache.insert("b.exe".into(), None);
        // Touch a.exe so b.exe becomes least recently used.
        assert_eq!(cache.get("a.exe"), Some(Some("data:a".into())));

        cache.insert("c.exe".into(), Some("data:c".into()));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.get("b.exe"), None);
        assert_eq!(cache.get("a.exe"), Some(Some("data:a".into())));
        assert_eq!(cache.get("c.exe"), Some(Some("data:c".into())));

        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get("a.exe"), None);
    }
}
