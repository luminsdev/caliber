//! Safe RTSS (`RTSSSharedMemoryV2`) shared-memory parser and reader.
//!
//! Zero `unsafe` — Win32 shared-memory mapping is delegated to
//! `crate::core::platform::monitor::SharedMemoryReader`.

use crate::core::platform::monitor::{
    MAX_SHARED_MEMORY_BYTES, SharedMemoryError, SharedMemoryReader,
};
use crate::modules::monitor::fps::{is_excluded_process, normalize_process_name};
use crate::modules::monitor::types::FpsSample;

pub const RTSS_SHARED_MEMORY_NAME: &str = "RTSSSharedMemoryV2";
pub const RTSS_VALID_SIGNATURE: u32 = 0x5254_5353;
pub const RTSS_HEADER_METADATA_SIZE: usize = 20;

const RTSS_HEADER_MIN_SIZE: usize = 36;
const RTSS_STATISTICS_VERSION: u32 = 0x0002_0005;
const RTSS_LOW_METRICS_VERSION: u32 = 0x0002_000D;
const RTSS_FOREGROUND_VERSION: u32 = 0x0002_0010;
const MAX_APP_ARRAY_SIZE: u32 = 512;
const MAX_SAMPLE_AGE_MS: u32 = 2_000;
const MAX_PATH_BYTES: usize = 260;

// RTSSSharedMemoryV2 header field offsets.
const SIGNATURE_OFFSET: usize = 0;
const VERSION_OFFSET: usize = 4;
const APP_ENTRY_SIZE_OFFSET: usize = 8;
const APP_ARRAY_OFFSET_OFFSET: usize = 12;
const APP_ARRAY_SIZE_OFFSET: usize = 16;
const LAST_FOREGROUND_PID_OFFSET: usize = 68;

// RTSS_SHARED_MEMORY_APP_ENTRY field offsets (default MSVC alignment).
const PID_OFFSET: usize = 0;
const NAME_OFFSET: usize = 4;
const TIME0_OFFSET: usize = 268;
const TIME1_OFFSET: usize = 272;
const FRAMES_OFFSET: usize = 276;
const FRAME_TIME_MICROS_OFFSET: usize = 280;
const MIN_APP_ENTRY_SIZE: usize = FRAME_TIME_MICROS_OFFSET + 4;
const STAT_FRAME_TIME_BUF_FRAMERATE_OFFSET: usize = 5024;
const STAT_FRAMERATE_1_PERCENT_LOW_OFFSET: usize = 9176;
const STAT_FRAMERATE_01_PERCENT_LOW_OFFSET: usize = 9180;

#[derive(Debug, Clone, PartialEq)]
pub enum RtssReadResult {
    Unavailable,
    NoGame,
    FpsData(FpsSample),
    Error(String),
}

#[derive(Debug, Clone, Copy)]
struct RtssHeader {
    version: u32,
    app_entry_size: usize,
    app_array_offset: usize,
    app_array_size: usize,
    required_len: usize,
}

#[derive(Debug, Clone)]
struct RtssAppSample {
    age_ms: u32,
    sample: FpsSample,
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_le_bytes(arr))
}

fn round_1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round_2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn parse_header_layout(header: &[u8]) -> Result<RtssHeader, SharedMemoryError> {
    if header.len() < RTSS_HEADER_METADATA_SIZE {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS header truncated ({} bytes, need at least {RTSS_HEADER_METADATA_SIZE})",
            header.len()
        )));
    }

    let signature = read_u32_le(header, SIGNATURE_OFFSET).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS signature out of bounds".to_string())
    })?;
    if signature != RTSS_VALID_SIGNATURE {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS signature invalid (0x{signature:08X})"
        )));
    }

    let version = read_u32_le(header, VERSION_OFFSET).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS version out of bounds".to_string())
    })?;
    if (version >> 16) != 2 {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS major version unsupported (0x{version:08X})"
        )));
    }

    let app_entry_size_raw = read_u32_le(header, APP_ENTRY_SIZE_OFFSET).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS appEntrySize out of bounds".to_string())
    })?;
    let app_array_offset_raw = read_u32_le(header, APP_ARRAY_OFFSET_OFFSET).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS appArrayOffset out of bounds".to_string())
    })?;
    let app_array_size_raw = read_u32_le(header, APP_ARRAY_SIZE_OFFSET).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS appArraySize out of bounds".to_string())
    })?;

    if app_array_size_raw > MAX_APP_ARRAY_SIZE {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS appArraySize ({app_array_size_raw}) exceeds max ({MAX_APP_ARRAY_SIZE})"
        )));
    }

    let app_entry_size = usize::try_from(app_entry_size_raw).map_err(|_| {
        SharedMemoryError::InvalidLayout("RTSS appEntrySize overflows usize".to_string())
    })?;
    let app_array_offset = usize::try_from(app_array_offset_raw).map_err(|_| {
        SharedMemoryError::InvalidLayout("RTSS appArrayOffset overflows usize".to_string())
    })?;
    let app_array_size = usize::try_from(app_array_size_raw).map_err(|_| {
        SharedMemoryError::InvalidLayout("RTSS appArraySize overflows usize".to_string())
    })?;

    if app_array_offset < RTSS_HEADER_MIN_SIZE {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS appArrayOffset ({app_array_offset}) is smaller than header ({RTSS_HEADER_MIN_SIZE})"
        )));
    }
    if app_entry_size < MIN_APP_ENTRY_SIZE {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS appEntrySize ({app_entry_size}) is smaller than minimum ({MIN_APP_ENTRY_SIZE})"
        )));
    }

    let array_bytes = app_array_size.checked_mul(app_entry_size).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS app array byte length overflowed".to_string())
    })?;
    let required_len = app_array_offset.checked_add(array_bytes).ok_or_else(|| {
        SharedMemoryError::InvalidLayout("RTSS total mapping length overflowed".to_string())
    })?;

    if required_len > MAX_SHARED_MEMORY_BYTES {
        return Err(SharedMemoryError::InvalidLayout(format!(
            "RTSS mapping length ({required_len}) exceeds maximum ({MAX_SHARED_MEMORY_BYTES} bytes)"
        )));
    }

    Ok(RtssHeader {
        version,
        app_entry_size,
        app_array_offset,
        app_array_size,
        required_len,
    })
}

/// Validates an RTSS v2 shared-memory header and returns the exact mapping length
/// required to read the application array safely.
///
/// Designed for `SharedMemoryReader::read_bounded`.
pub fn compute_rtss_required_len(header: &[u8]) -> Result<usize, SharedMemoryError> {
    parse_header_layout(header).map(|layout| layout.required_len)
}

/// Parses a copied `RTSSSharedMemoryV2` byte buffer into an active game [`FpsSample`].
///
/// Re-validates all header offsets and array bounds with checked arithmetic against
/// `memory.len()`, handles 32-bit wrapping `GetTickCount` arithmetic, and filters out
/// Caliber, browsers, WebView2, and Windows system compositors.
pub fn parse_rtss_memory(memory: &[u8], timestamp_ms: f64, current_tick: u32) -> RtssReadResult {
    if memory.len() < RTSS_HEADER_MIN_SIZE {
        return RtssReadResult::Unavailable;
    }

    let Ok(header) = parse_header_layout(memory) else {
        return RtssReadResult::Unavailable;
    };

    if header.required_len > memory.len() {
        return RtssReadResult::Unavailable;
    }

    let foreground_pid = if header.version >= RTSS_FOREGROUND_VERSION {
        read_u32_le(memory, LAST_FOREGROUND_PID_OFFSET).unwrap_or(0)
    } else {
        0
    };

    let mut foreground: Option<RtssAppSample> = None;
    let mut most_recent: Option<RtssAppSample> = None;

    for idx in 0..header.app_array_size {
        let Some(stride) = idx.checked_mul(header.app_entry_size) else {
            return RtssReadResult::Unavailable;
        };
        let Some(entry_offset) = header.app_array_offset.checked_add(stride) else {
            return RtssReadResult::Unavailable;
        };
        let Some(entry_end) = entry_offset.checked_add(header.app_entry_size) else {
            return RtssReadResult::Unavailable;
        };
        let Some(entry) = memory.get(entry_offset..entry_end) else {
            return RtssReadResult::Unavailable;
        };

        let Some(candidate) = read_app_sample(entry, header.version, timestamp_ms, current_tick)
        else {
            continue;
        };

        if foreground_pid != 0
            && candidate.sample.process_id == foreground_pid
            && foreground
                .as_ref()
                .is_none_or(|existing| candidate.age_ms < existing.age_ms)
        {
            foreground = Some(candidate.clone());
        }

        if most_recent
            .as_ref()
            .is_none_or(|existing| candidate.age_ms < existing.age_ms)
        {
            most_recent = Some(candidate);
        }
    }

    match foreground.or(most_recent) {
        Some(selected) => RtssReadResult::FpsData(selected.sample),
        None => RtssReadResult::NoGame,
    }
}

/// Reads and parses `RTSSSharedMemoryV2` via a [`SharedMemoryReader`], reusing `scratch`
/// across polling ticks to avoid multi-megabyte `VirtualAlloc`/`VirtualFree` churn.
///
/// Samples `sample_tick` *after* `read_bounded_into` finishes copying shared memory so a
/// concurrent RTSS `dwTime1` update during the read cannot advance past `current_tick`
/// and trigger spurious 32-bit unsigned underflow staleness.
pub fn read_rtss_into(
    reader: &dyn SharedMemoryReader,
    timestamp_ms: f64,
    sample_tick: impl FnOnce() -> u32,
    scratch: &mut Vec<u8>,
) -> RtssReadResult {
    match reader.read_bounded_into(
        RTSS_SHARED_MEMORY_NAME,
        RTSS_HEADER_METADATA_SIZE,
        &compute_rtss_required_len,
        scratch,
    ) {
        Ok(()) => {
            let current_tick = sample_tick();
            parse_rtss_memory(scratch, timestamp_ms, current_tick)
        }
        Err(SharedMemoryError::NotFound | SharedMemoryError::Inactive) => {
            RtssReadResult::Unavailable
        }
        Err(SharedMemoryError::InvalidLayout(detail)) => {
            tracing::warn!(error = %detail, "RTSS shared memory layout is invalid or unsupported");
            RtssReadResult::Unavailable
        }
        Err(SharedMemoryError::AccessDenied) => {
            tracing::warn!("Permission denied while reading RTSS shared memory");
            RtssReadResult::Error(
                "Permission denied while reading RTSS frame-rate data.".to_string(),
            )
        }
        Err(SharedMemoryError::OsError(detail)) => {
            tracing::warn!(error = %detail, "Failed to read RTSS shared memory");
            RtssReadResult::Error(
                "Unable to read RTSS frame-rate data. Restart RTSS and try again.".to_string(),
            )
        }
    }
}

/// Reads and parses `RTSSSharedMemoryV2` via a [`SharedMemoryReader`].
#[cfg(test)]
pub fn read_rtss(
    reader: &dyn SharedMemoryReader,
    timestamp_ms: f64,
    sample_tick: impl FnOnce() -> u32,
) -> RtssReadResult {
    let mut scratch = Vec::new();
    read_rtss_into(reader, timestamp_ms, sample_tick, &mut scratch)
}

fn read_app_sample(
    entry: &[u8],
    version: u32,
    timestamp_ms: f64,
    current_tick: u32,
) -> Option<RtssAppSample> {
    let pid = read_u32_le(entry, PID_OFFSET)?;
    if pid == 0 {
        return None;
    }

    let raw_name = read_null_terminated_ascii(entry, NAME_OFFSET, MAX_PATH_BYTES);
    let process_name = normalize_process_name(&raw_name);
    if process_name.is_empty() || is_excluded_process(&process_name) {
        return None;
    }

    let time0 = read_u32_le(entry, TIME0_OFFSET)?;
    let time1 = read_u32_le(entry, TIME1_OFFSET)?;
    let frames = read_u32_le(entry, FRAMES_OFFSET)?;
    let frame_time_micros = read_u32_le(entry, FRAME_TIME_MICROS_OFFSET)?;

    // RTSS timestamps use the wrapping 32-bit Windows uptime clock (`GetTickCount`).
    let elapsed = time1.wrapping_sub(time0);
    let age_ms = current_tick.wrapping_sub(time1);
    if time0 == 0 || time1 == 0 || elapsed == 0 || frames == 0 || age_ms > MAX_SAMPLE_AGE_MS {
        return None;
    }

    let stat_fps = if version >= RTSS_STATISTICS_VERSION {
        read_fps_x10(entry, STAT_FRAME_TIME_BUF_FRAMERATE_OFFSET)
    } else {
        None
    };

    let fps_f64 =
        stat_fps.unwrap_or_else(|| round_1(1000.0 * f64::from(frames) / f64::from(elapsed)));
    if !fps_f64.is_finite() || fps_f64 <= 0.0 {
        return None;
    }

    let frame_time_f64 = if frame_time_micros > 0 {
        round_2(f64::from(frame_time_micros) / 1000.0)
    } else {
        round_2(1000.0 / fps_f64)
    };
    if !frame_time_f64.is_finite() || frame_time_f64 <= 0.0 {
        return None;
    }

    let low1 = if version >= RTSS_LOW_METRICS_VERSION {
        read_fps_x10(entry, STAT_FRAMERATE_1_PERCENT_LOW_OFFSET)
    } else {
        None
    };
    let low01 = if version >= RTSS_LOW_METRICS_VERSION {
        read_fps_x10(entry, STAT_FRAMERATE_01_PERCENT_LOW_OFFSET)
    } else {
        None
    };

    let fps = round_1(fps_f64) as f32;
    let frame_time_ms = frame_time_f64 as f32;
    if !fps.is_finite() || fps <= 0.0 || !frame_time_ms.is_finite() || frame_time_ms <= 0.0 {
        return None;
    }

    Some(RtssAppSample {
        age_ms,
        sample: FpsSample {
            process_name,
            process_id: pid,
            fps,
            frame_time_ms,
            fps_1_percent_low: low1.and_then(finite_positive_f32),
            fps_01_percent_low: low01.and_then(finite_positive_f32),
            timestamp_ms,
        },
    })
}

fn finite_positive_f32(value: f64) -> Option<f32> {
    let converted = value as f32;
    if converted.is_finite() && converted > 0.0 {
        Some(converted)
    } else {
        None
    }
}

fn read_fps_x10(entry: &[u8], field_offset: usize) -> Option<f64> {
    let raw = read_u32_le(entry, field_offset)?;
    if raw == 0 {
        return None;
    }
    Some(round_1(f64::from(raw) / 10.0))
}

fn read_null_terminated_ascii(bytes: &[u8], offset: usize, max_len: usize) -> String {
    let Some(rest) = bytes.get(offset..) else {
        return String::new();
    };
    let slice = &rest[..rest.len().min(max_len)];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let mut out = String::with_capacity(end);
    for &byte in &slice[..end] {
        if byte.is_ascii() {
            out.push(char::from(byte));
        } else {
            out.push('?');
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::core::platform::monitor::MAX_SHARED_MEMORY_BYTES;

    const RTSS_VERSION_2_16: u32 = 0x0002_0010;
    const APP_ENTRY_SIZE: usize = 10_240;
    const APP_ARRAY_OFFSET: usize = 512;

    struct TestAppEntry<'a> {
        index: usize,
        entry_size: usize,
        pid: u32,
        name: &'a str,
        time0: u32,
        time1: u32,
        frames: u32,
        frame_time_micros: u32,
        stat_fps_x10: u32,
        low_1_x10: u32,
        low_01_x10: u32,
    }

    fn write_u32(buf: &mut [u8], offset: usize, value: u32) {
        buf[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn create_rtss_memory(app_entry_size: usize, app_array_size: usize) -> Vec<u8> {
        let mut memory = vec![0u8; APP_ARRAY_OFFSET + app_entry_size * app_array_size];
        write_u32(&mut memory, 0, RTSS_VALID_SIGNATURE);
        write_u32(&mut memory, 4, RTSS_VERSION_2_16);
        write_u32(&mut memory, 8, app_entry_size as u32);
        write_u32(&mut memory, 12, APP_ARRAY_OFFSET as u32);
        write_u32(&mut memory, 16, app_array_size as u32);
        memory
    }

    fn write_app_entry(memory: &mut [u8], app: &TestAppEntry<'_>) {
        let offset = APP_ARRAY_OFFSET + app.entry_size * app.index;
        write_u32(memory, offset, app.pid);
        let name_bytes = app.name.as_bytes();
        let copy_len = name_bytes.len().min(259);
        memory[offset + 4..offset + 4 + copy_len].copy_from_slice(&name_bytes[..copy_len]);
        memory[offset + 4 + copy_len] = 0;
        write_u32(memory, offset + 268, app.time0);
        write_u32(memory, offset + 272, app.time1);
        write_u32(memory, offset + 276, app.frames);
        write_u32(memory, offset + 280, app.frame_time_micros);
        if app.entry_size >= 5028 {
            write_u32(memory, offset + 5024, app.stat_fps_x10);
        }
        if app.entry_size >= 9184 {
            write_u32(memory, offset + 9176, app.low_1_x10);
            write_u32(memory, offset + 9180, app.low_01_x10);
        }
    }

    #[test]
    fn parses_valid_v2_rtss_mapping_and_prefers_foreground_pid() {
        let mut memory = create_rtss_memory(APP_ENTRY_SIZE, 2);
        write_u32(&mut memory, 68, 4242);

        // Foreground app is slightly older than background app, but must be preferred via offset 68.
        write_app_entry(
            &mut memory,
            &TestAppEntry {
                index: 0,
                entry_size: APP_ENTRY_SIZE,
                pid: 4242,
                name: r"C:\Games\Cyberpunk\cyberpunk2077.exe",
                time0: 1000,
                time1: 2000,
                frames: 144,
                frame_time_micros: 6944,
                stat_fps_x10: 1440,
                low_1_x10: 1180,
                low_01_x10: 960,
            },
        );
        write_app_entry(
            &mut memory,
            &TestAppEntry {
                index: 1,
                entry_size: APP_ENTRY_SIZE,
                pid: 5151,
                name: r"C:\Games\Other\other.exe",
                time0: 1900,
                time1: 2900,
                frames: 60,
                frame_time_micros: 16667,
                stat_fps_x10: 600,
                low_1_x10: 550,
                low_01_x10: 500,
            },
        );

        let required = compute_rtss_required_len(&memory[..RTSS_HEADER_METADATA_SIZE])
            .expect("valid RTSS header must compute exact length");
        assert_eq!(required, memory.len());

        let result = parse_rtss_memory(&memory, 1_700_000_000_000.0, 3000);
        let RtssReadResult::FpsData(sample) = result else {
            panic!("expected FpsData, got {result:?}");
        };

        assert_eq!(sample.process_name, "cyberpunk2077.exe");
        assert_eq!(sample.process_id, 4242);
        assert_eq!(sample.fps, 144.0);
        assert_eq!(sample.frame_time_ms, 6.94);
        assert_eq!(sample.fps_1_percent_low, Some(118.0));
        assert_eq!(sample.fps_01_percent_low, Some(96.0));
        assert_eq!(sample.timestamp_ms, 1_700_000_000_000.0);
    }

    #[test]
    fn handles_32bit_tick_count_wraparound_without_false_staleness() {
        let mut memory = create_rtss_memory(APP_ENTRY_SIZE, 1);
        write_u32(&mut memory, 68, 4242);
        write_app_entry(
            &mut memory,
            &TestAppEntry {
                index: 0,
                entry_size: APP_ENTRY_SIZE,
                pid: 4242,
                name: "wrapgame.exe",
                time0: u32::MAX - 500,
                time1: 200,
                frames: 84,
                frame_time_micros: 8333,
                stat_fps_x10: 0,
                low_1_x10: 0,
                low_01_x10: 0,
            },
        );

        let fresh = parse_rtss_memory(&memory, 1234.0, 400);
        let RtssReadResult::FpsData(sample) = fresh else {
            panic!("expected fresh FpsData across 32-bit wraparound, got {fresh:?}");
        };
        assert_eq!(sample.process_name, "wrapgame.exe");
        assert!(sample.fps > 119.0 && sample.fps < 121.0);
        assert_eq!(sample.frame_time_ms, 8.33);

        let stale = parse_rtss_memory(&memory, 5678.0, 3_000);
        assert_eq!(stale, RtssReadResult::NoGame);

        // Also verify current_tick wrapping past u32::MAX when time1 is near u32::MAX.
        let mut memory2 = create_rtss_memory(APP_ENTRY_SIZE, 1);
        write_app_entry(
            &mut memory2,
            &TestAppEntry {
                index: 0,
                entry_size: APP_ENTRY_SIZE,
                pid: 4242,
                name: "wrapgame2.exe",
                time0: u32::MAX - 1200,
                time1: u32::MAX - 200,
                frames: 120,
                frame_time_micros: 8333,
                stat_fps_x10: 1200,
                low_1_x10: 0,
                low_01_x10: 0,
            },
        );
        assert!(matches!(
            parse_rtss_memory(&memory2, 1.0, 100),
            RtssReadResult::FpsData(_)
        ));
    }

    #[test]
    fn excludes_caliber_browsers_and_system_compositors() {
        let mut memory = create_rtss_memory(APP_ENTRY_SIZE, 5);
        write_u32(&mut memory, 68, 1001);
        let excluded_entries = [
            (0, 1001, r"C:\Program Files\Caliber\Caliber.exe"),
            (1, 1002, r"C:\Program Files\WebView\msedgewebview2.exe"),
            (2, 1003, r"C:\Windows\System32\dwm.exe"),
            (3, 1004, r"C:\Program Files\Google\Chrome\chrome.exe"),
        ];
        for (index, pid, name) in excluded_entries {
            write_app_entry(
                &mut memory,
                &TestAppEntry {
                    index,
                    entry_size: APP_ENTRY_SIZE,
                    pid,
                    name,
                    time0: 1000,
                    time1: 2000,
                    frames: 60,
                    frame_time_micros: 16667,
                    stat_fps_x10: 600,
                    low_1_x10: 0,
                    low_01_x10: 0,
                },
            );
        }
        write_app_entry(
            &mut memory,
            &TestAppEntry {
                index: 4,
                entry_size: APP_ENTRY_SIZE,
                pid: 2005,
                name: r"C:\Games\Hades\hades.exe",
                time0: 1000,
                time1: 2000,
                frames: 120,
                frame_time_micros: 8333,
                stat_fps_x10: 1200,
                low_1_x10: 0,
                low_01_x10: 0,
            },
        );

        let result = parse_rtss_memory(&memory, 1.0, 2500);
        let RtssReadResult::FpsData(sample) = result else {
            panic!("expected hades.exe after excluding non-game apps, got {result:?}");
        };
        assert_eq!(sample.process_name, "hades.exe");
        assert_eq!(sample.process_id, 2005);

        let mut only_excluded = create_rtss_memory(APP_ENTRY_SIZE, 2);
        write_app_entry(
            &mut only_excluded,
            &TestAppEntry {
                index: 0,
                entry_size: APP_ENTRY_SIZE,
                pid: 1001,
                name: "CALIBER.EXE",
                time0: 1000,
                time1: 2000,
                frames: 60,
                frame_time_micros: 16667,
                stat_fps_x10: 600,
                low_1_x10: 0,
                low_01_x10: 0,
            },
        );
        write_app_entry(
            &mut only_excluded,
            &TestAppEntry {
                index: 1,
                entry_size: APP_ENTRY_SIZE,
                pid: 1002,
                name: "chrome.exe",
                time0: 1000,
                time1: 2000,
                frames: 60,
                frame_time_micros: 16667,
                stat_fps_x10: 600,
                low_1_x10: 0,
                low_01_x10: 0,
            },
        );
        assert_eq!(
            parse_rtss_memory(&only_excluded, 1.0, 2500),
            RtssReadResult::NoGame
        );
    }

    #[test]
    fn rejects_invalid_signature_version_and_overflowing_array() {
        // Invalid signature
        let mut bad_sig = create_rtss_memory(APP_ENTRY_SIZE, 1);
        write_u32(&mut bad_sig, 0, 0xDEAD_BEEF);
        assert!(compute_rtss_required_len(&bad_sig[..RTSS_HEADER_METADATA_SIZE]).is_err());
        assert_eq!(
            parse_rtss_memory(&bad_sig, 1.0, 2000),
            RtssReadResult::Unavailable
        );

        // Unsupported major version (v1 and v3)
        for bad_ver in [0x0001_0000u32, 0x0003_0000u32] {
            let mut buf = create_rtss_memory(APP_ENTRY_SIZE, 1);
            write_u32(&mut buf, 4, bad_ver);
            assert!(compute_rtss_required_len(&buf[..RTSS_HEADER_METADATA_SIZE]).is_err());
            assert_eq!(
                parse_rtss_memory(&buf, 1.0, 2000),
                RtssReadResult::Unavailable
            );
        }

        // Integer overflow in app_array_offset + app_array_size * app_entry_size
        let mut overflow_hdr = [0u8; RTSS_HEADER_METADATA_SIZE];
        write_u32(&mut overflow_hdr, 0, RTSS_VALID_SIGNATURE);
        write_u32(&mut overflow_hdr, 4, RTSS_VERSION_2_16);
        write_u32(&mut overflow_hdr, 8, u32::MAX);
        write_u32(&mut overflow_hdr, 12, 512);
        write_u32(&mut overflow_hdr, 16, 512);
        assert!(compute_rtss_required_len(&overflow_hdr).is_err());
        assert_eq!(
            parse_rtss_memory(&overflow_hdr, 1.0, 2000),
            RtssReadResult::Unavailable
        );

        // Exceeds 16 MiB cap
        let mut huge_hdr = [0u8; RTSS_HEADER_METADATA_SIZE];
        write_u32(&mut huge_hdr, 0, RTSS_VALID_SIGNATURE);
        write_u32(&mut huge_hdr, 4, RTSS_VERSION_2_16);
        write_u32(&mut huge_hdr, 8, 65_536);
        write_u32(&mut huge_hdr, 12, 512);
        write_u32(&mut huge_hdr, 16, 512);
        assert!(compute_rtss_required_len(&huge_hdr).is_err());

        // Truncated mapping where header claims more bytes than buffer contains
        let mut truncated = create_rtss_memory(APP_ENTRY_SIZE, 1);
        truncated.truncate(2048);
        assert_eq!(
            parse_rtss_memory(&truncated, 1.0, 2000),
            RtssReadResult::Unavailable
        );

        // App count exceeding 512 cap
        let mut too_many = [0u8; RTSS_HEADER_METADATA_SIZE];
        write_u32(&mut too_many, 0, RTSS_VALID_SIGNATURE);
        write_u32(&mut too_many, 4, RTSS_VERSION_2_16);
        write_u32(&mut too_many, 8, 284);
        write_u32(&mut too_many, 12, 512);
        write_u32(&mut too_many, 16, 513);
        assert!(compute_rtss_required_len(&too_many).is_err());

        // Valid SDK-sized mapping (>4 MiB, <=16 MiB) must be accepted
        let mut sdk_hdr = [0u8; RTSS_HEADER_METADATA_SIZE];
        write_u32(&mut sdk_hdr, 0, RTSS_VALID_SIGNATURE);
        write_u32(&mut sdk_hdr, 4, 0x0002_0015);
        write_u32(&mut sdk_hdr, 8, 12_416);
        write_u32(&mut sdk_hdr, 12, 2_396_256);
        write_u32(&mut sdk_hdr, 16, 256);
        let sdk_len = compute_rtss_required_len(&sdk_hdr).expect("valid SDK header");
        assert!(sdk_len > 4 * 1024 * 1024 && sdk_len <= MAX_SHARED_MEMORY_BYTES);
    }

    #[test]
    fn gates_optional_fields_by_rtss_version_and_entry_size() {
        // Version 2.4 ignores StatFrameTimeBufFramerate and derives FPS from frames/elapsed.
        let mut v24 = create_rtss_memory(APP_ENTRY_SIZE, 1);
        write_u32(&mut v24, 4, 0x0002_0004);
        write_app_entry(
            &mut v24,
            &TestAppEntry {
                index: 0,
                entry_size: APP_ENTRY_SIZE,
                pid: 4242,
                name: "game.exe",
                time0: 1000,
                time1: 2000,
                frames: 120,
                frame_time_micros: 8333,
                stat_fps_x10: 9990,
                low_1_x10: 800,
                low_01_x10: 700,
            },
        );
        let RtssReadResult::FpsData(s24) = parse_rtss_memory(&v24, 1.0, 2500) else {
            panic!("expected v2.4 sample");
        };
        assert_eq!(s24.fps, 120.0);
        assert_eq!(s24.fps_1_percent_low, None);
        assert_eq!(s24.fps_01_percent_low, None);

        // Version 2.12 exposes stat FPS but not 1%/0.1% lows.
        let mut v212 = create_rtss_memory(APP_ENTRY_SIZE, 1);
        write_u32(&mut v212, 4, 0x0002_000C);
        write_app_entry(
            &mut v212,
            &TestAppEntry {
                index: 0,
                entry_size: APP_ENTRY_SIZE,
                pid: 4242,
                name: "game.exe",
                time0: 1000,
                time1: 2000,
                frames: 120,
                frame_time_micros: 8333,
                stat_fps_x10: 1350,
                low_1_x10: 900,
                low_01_x10: 800,
            },
        );
        let RtssReadResult::FpsData(s212) = parse_rtss_memory(&v212, 1.0, 2500) else {
            panic!("expected v2.12 sample");
        };
        assert_eq!(s212.fps, 135.0);
        assert_eq!(s212.fps_1_percent_low, None);
        assert_eq!(s212.fps_01_percent_low, None);

        // Compact 284-byte entry derives FPS without panicking on missing stat offsets.
        let mut compact = create_rtss_memory(284, 1);
        write_app_entry(
            &mut compact,
            &TestAppEntry {
                index: 0,
                entry_size: 284,
                pid: 4242,
                name: "compact.exe",
                time0: 1000,
                time1: 2000,
                frames: 100,
                frame_time_micros: 0,
                stat_fps_x10: 0,
                low_1_x10: 0,
                low_01_x10: 0,
            },
        );
        let RtssReadResult::FpsData(sc) = parse_rtss_memory(&compact, 1.0, 2500) else {
            panic!("expected compact sample");
        };
        assert_eq!(sc.fps, 100.0);
        assert_eq!(sc.frame_time_ms, 10.0);
    }

    #[test]
    fn read_rtss_samples_tick_count_after_shared_memory_read() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU32, Ordering};

        struct TickAdvancingReader {
            tick: Arc<AtomicU32>,
        }

        impl SharedMemoryReader for TickAdvancingReader {
            fn read_bounded(
                &self,
                _name: &str,
                header_len: usize,
                compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
            ) -> Result<Vec<u8>, SharedMemoryError> {
                // Simulate a 16ms GetTickCount tick occurring while mapping/copying SHM.
                let new_tick = self.tick.fetch_add(16, Ordering::SeqCst) + 16;
                let mut memory = create_rtss_memory(APP_ENTRY_SIZE, 1);
                write_u32(&mut memory, 68, 4242);
                write_app_entry(
                    &mut memory,
                    &TestAppEntry {
                        index: 0,
                        entry_size: APP_ENTRY_SIZE,
                        pid: 4242,
                        name: "toctou.exe",
                        time0: new_tick - 1000,
                        time1: new_tick,
                        frames: 120,
                        frame_time_micros: 8333,
                        stat_fps_x10: 1200,
                        low_1_x10: 0,
                        low_01_x10: 0,
                    },
                );
                let req = compute_len(&memory[..header_len])?;
                Ok(memory[..req].to_vec())
            }
        }

        let tick = Arc::new(AtomicU32::new(50_000));
        let reader = TickAdvancingReader {
            tick: Arc::clone(&tick),
        };
        let result = read_rtss(&reader, 1_000.0, || tick.load(Ordering::SeqCst));
        let RtssReadResult::FpsData(sample) = result else {
            panic!("expected fresh FpsData when tick sampled after read_bounded, got {result:?}");
        };
        assert_eq!(sample.process_name, "toctou.exe");
        assert_eq!(sample.fps, 120.0);
    }

    #[test]
    fn read_rtss_scrubs_win32_jargon_from_error_messages() {
        struct ErrorReader(SharedMemoryError);
        impl SharedMemoryReader for ErrorReader {
            fn read_bounded(
                &self,
                _name: &str,
                _header_len: usize,
                _compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
            ) -> Result<Vec<u8>, SharedMemoryError> {
                Err(self.0.clone())
            }
        }

        let os_res = read_rtss(
            &ErrorReader(SharedMemoryError::OsError(
                "OpenFileMappingW / MapViewOfFile failed (HRESULT 0x80070005)".to_string(),
            )),
            1_000.0,
            || 2_000,
        );
        match os_res {
            RtssReadResult::Error(message) => {
                assert_eq!(
                    message,
                    "Unable to read RTSS frame-rate data. Restart RTSS and try again."
                );
                for forbidden in ["OpenFileMappingW", "MapViewOfFile", "HRESULT", "SHM"] {
                    assert!(!message.contains(forbidden));
                }
            }
            other => panic!("expected RtssReadResult::Error, got {other:?}"),
        }

        let access_res = read_rtss(
            &ErrorReader(SharedMemoryError::AccessDenied),
            1_000.0,
            || 2_000,
        );
        assert_eq!(
            access_res,
            RtssReadResult::Error(
                "Permission denied while reading RTSS frame-rate data.".to_string()
            )
        );

        let layout_res = read_rtss(
            &ErrorReader(SharedMemoryError::InvalidLayout(
                "bad MapViewOfFile length".to_string(),
            )),
            1_000.0,
            || 2_000,
        );
        assert_eq!(layout_res, RtssReadResult::Unavailable);
    }

    proptest! {
        #[test]
        fn proptest_parse_rtss_memory_never_panics_on_arbitrary_bytes(
            bytes in prop::collection::vec(any::<u8>(), 0..4096),
            tick in any::<u32>(),
        ) {
            if let Ok(req_len) = compute_rtss_required_len(&bytes) {
                prop_assert!(req_len <= MAX_SHARED_MEMORY_BYTES);
            }
            if let RtssReadResult::FpsData(sample) = parse_rtss_memory(&bytes, 1_000.0, tick) {
                prop_assert!(sample.fps.is_finite() && sample.fps > 0.0);
                prop_assert!(sample.frame_time_ms.is_finite() && sample.frame_time_ms > 0.0);
                if let Some(low1) = sample.fps_1_percent_low {
                    prop_assert!(low1.is_finite() && low1 > 0.0);
                }
                if let Some(low01) = sample.fps_01_percent_low {
                    prop_assert!(low01.is_finite() && low01 > 0.0);
                }
                prop_assert!(!sample.process_name.is_empty());
                prop_assert!(sample.process_id > 0);
            }
        }
    }
}
