//! Read-only hardware sensor chain: HWiNFO64 shared memory primary with strictly
//! filtered Win32 PDH ACPI thermal zone fallback.
//!
//! 100% safe Rust — all Win32 shared-memory and PDH FFI lives in
//! `crate::core::platform::monitor`.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::core::platform::monitor::{
    AcpiThermalReader, AcpiZoneReading, MAX_SHARED_MEMORY_BYTES, PdhAcpiThermalReader,
    SharedMemoryError, SharedMemoryReader, Win32SharedMemoryReader,
};
use crate::modules::monitor::types::{
    CpuTelemetry, GpuSource, GpuTelemetry, SensorProviderKind, SensorStatus, TemperatureSource,
};

pub const HWINFO_GLOBAL_MAP_NAME: &str = r"Global\HWiNFO_SENS_SM2";
pub const HWINFO_LOCAL_MAP_NAME: &str = r"Local\HWiNFO_SENS_SM2";
pub const HWINFO_SIGNATURE_ACTIVE: u32 = u32::from_le_bytes(*b"HWiS");
/// Replaces the active signature when HWiNFO64 stops sharing while another reader still holds the
/// memory. Existing readers disagree on the byte order, so both count.
const HWINFO_SIGNATURES_INACTIVE: [u32; 2] =
    [u32::from_le_bytes(*b"DEAD"), u32::from_be_bytes(*b"DEAD")];
pub const HWINFO_HEADER_MIN_SIZE: usize = 44;
pub const HWINFO_SENSOR_ELEMENT_MIN_SIZE: usize = 264;
pub const HWINFO_READING_ELEMENT_MIN_SIZE: usize = 316;

const HWINFO_SENSORS_STRING_LEN: usize = 128;
const HWINFO_UNIT_STRING_LEN: usize = 16;
const MAX_HWINFO_SENSORS: u32 = 512;
const MAX_HWINFO_READINGS: u32 = 4096;

const ACPI_MIN_PLAUSIBLE_C: f32 = 20.0;
const ACPI_MAX_PLAUSIBLE_C: f32 = 115.0;
const ACPI_BIOS_STUB_TEMPS_C: [f32; 3] = [27.85, 26.85, 25.85];
const ACPI_BIOS_STUB_TOLERANCE_C: f32 = 0.1501;
const ACPI_DYNAMIC_VARIATION_THRESHOLD_C: f32 = 1.5 - 1e-4;
const ACPI_FROZEN_MIN_SAMPLES: u32 = 30;
const ACPI_FROZEN_MAX_TEMP_DELTA_C: f32 = 0.05;
const ACPI_FROZEN_MIN_CPU_SWING_PERCENT: f32 = 15.0 - 1e-4;
const MAX_TRACKED_ACPI_ZONES: usize = 64;

const HWINFO_RUNNING_DETAIL: &str = "Connected to HWiNFO64 shared memory";
const ACPI_RUNNING_DETAIL: &str =
    "Using approximate ACPI thermal zone (start HWiNFO64 for exact per-core temperatures)";
const HWINFO_OFFLINE_REASON: &str = "HWiNFO64 shared memory is offline. Start HWiNFO64 with Shared Memory Support enabled for CPU temperatures.";
const HWINFO_SHARING_OFF_REASON: &str = "HWiNFO64 turned off Shared Memory Support. The free version does this after 12 hours. Turn it on again in the HWiNFO64 settings.";

/// Windows-1252 lookup table for byte values `0x80..=0x9F`.
/// Undefined CP1252 slots (`0x81`, `0x8D`, `0x8F`, `0x90`, `0x9D`) map to `U+FFFD`.
const CP1252_80_9F: [char; 32] = [
    '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
    '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SensorReadingBundle {
    pub cpu_temperature_c: Option<f32>,
    pub cpu_temperature_source: TemperatureSource,
    pub cpu_core_temperatures_c: Vec<f32>,
    pub cpu_power_watts: Option<f32>,
    pub gpu_name: Option<String>,
    pub gpu_temperature_c: Option<f32>,
    pub gpu_hotspot_c: Option<f32>,
    pub gpu_power_watts: Option<f32>,
    pub gpu_fan_percent: Option<f32>,
    pub gpu_core_clock_mhz: Option<u32>,
    pub gpu_memory_clock_mhz: Option<u32>,
    pub gpu_usage_percent: Option<f32>,
}

impl SensorReadingBundle {
    fn has_gpu_reading(&self) -> bool {
        self.gpu_temperature_c.is_some()
            || self.gpu_hotspot_c.is_some()
            || self.gpu_power_watts.is_some()
            || self.gpu_fan_percent.is_some()
            || self.gpu_core_clock_mhz.is_some()
            || self.gpu_memory_clock_mhz.is_some()
            || self.gpu_usage_percent.is_some()
    }

    fn has_supported_reading(&self) -> bool {
        self.cpu_temperature_c.is_some()
            || self.cpu_power_watts.is_some()
            || !self.cpu_core_temperatures_c.is_empty()
            || self.has_gpu_reading()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HwinfoParseError {
    #[error("HWiNFO shared memory header is truncated ({actual} bytes, need at least {required})")]
    TruncatedHeader { actual: usize, required: usize },
    #[error("HWiNFO shared memory was turned off")]
    SharingOff,
    #[error("HWiNFO shared memory signature is invalid (0x{found:08X})")]
    InvalidSignature { found: u32 },
    #[error("HWiNFO {section} element size ({actual}) is smaller than minimum ({min})")]
    ElementSizeTooSmall {
        section: &'static str,
        actual: usize,
        min: usize,
    },
    #[error("HWiNFO {section} count ({count}) exceeds maximum allowed ({max})")]
    CountOutOfBounds {
        section: &'static str,
        count: u32,
        max: u32,
    },
    #[error("HWiNFO {section} section offset/length arithmetic overflowed")]
    SectionOverflow { section: &'static str },
    #[error("HWiNFO shared memory size ({required} bytes) exceeds maximum allowed ({max} bytes)")]
    ExceedsMaxSize { required: usize, max: usize },
    #[error("HWiNFO shared memory buffer is truncated ({actual} bytes, need {required} bytes)")]
    TruncatedBuffer { actual: usize, required: usize },
    #[error("HWiNFO shared memory contained no supported CPU or GPU sensor readings")]
    NoSupportedSensors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HwinfoReadingType {
    None,
    Temperature,
    Voltage,
    Fan,
    Current,
    Power,
    Clock,
    Usage,
    Other,
}

impl HwinfoReadingType {
    fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Temperature,
            2 => Self::Voltage,
            3 => Self::Fan,
            4 => Self::Current,
            5 => Self::Power,
            6 => Self::Clock,
            7 => Self::Usage,
            8 => Self::Other,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct HwinfoHeader {
    sensor_section_offset: u32,
    sensor_element_size: u32,
    sensor_count: u32,
    reading_section_offset: u32,
    reading_element_size: u32,
    reading_count: u32,
}

#[derive(Debug, Clone, Copy)]
struct SectionLayout {
    offset: usize,
    element_size: usize,
    count: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct HwinfoSensorRecord {
    name: String,
}

#[derive(Debug, Clone)]
struct HwinfoReadingRecord {
    sensor_index: u32,
    reading_type: HwinfoReadingType,
    label: String,
    unit: String,
    value: f64,
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    let arr: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_le_bytes(arr))
}

fn read_f64_le(bytes: &[u8], offset: usize) -> Option<f64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    let arr: [u8; 8] = slice.try_into().ok()?;
    Some(f64::from_le_bytes(arr))
}

fn decode_hwinfo_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let raw = &bytes[..end];
    if let Ok(valid_utf8) = std::str::from_utf8(raw) {
        return valid_utf8.trim().to_string();
    }

    let mut out = String::with_capacity(raw.len());
    for &byte in raw {
        let ch = match byte {
            0x00..=0x7F => char::from(byte),
            0x80..=0x9F => CP1252_80_9F[usize::from(byte - 0x80)],
            0xA0..=0xFF => char::from(byte),
        };
        out.push(ch);
    }
    out.trim().to_string()
}

fn parse_header(bytes: &[u8]) -> Result<HwinfoHeader, HwinfoParseError> {
    if bytes.len() < HWINFO_HEADER_MIN_SIZE {
        return Err(HwinfoParseError::TruncatedHeader {
            actual: bytes.len(),
            required: HWINFO_HEADER_MIN_SIZE,
        });
    }

    let signature = read_u32_le(bytes, 0).ok_or(HwinfoParseError::TruncatedHeader {
        actual: bytes.len(),
        required: HWINFO_HEADER_MIN_SIZE,
    })?;
    if HWINFO_SIGNATURES_INACTIVE.contains(&signature) {
        return Err(HwinfoParseError::SharingOff);
    }
    if signature != HWINFO_SIGNATURE_ACTIVE {
        return Err(HwinfoParseError::InvalidSignature { found: signature });
    }

    let sensor_section_offset =
        read_u32_le(bytes, 20).ok_or(HwinfoParseError::TruncatedHeader {
            actual: bytes.len(),
            required: HWINFO_HEADER_MIN_SIZE,
        })?;
    let sensor_element_size = read_u32_le(bytes, 24).ok_or(HwinfoParseError::TruncatedHeader {
        actual: bytes.len(),
        required: HWINFO_HEADER_MIN_SIZE,
    })?;
    let sensor_count = read_u32_le(bytes, 28).ok_or(HwinfoParseError::TruncatedHeader {
        actual: bytes.len(),
        required: HWINFO_HEADER_MIN_SIZE,
    })?;
    let reading_section_offset =
        read_u32_le(bytes, 32).ok_or(HwinfoParseError::TruncatedHeader {
            actual: bytes.len(),
            required: HWINFO_HEADER_MIN_SIZE,
        })?;
    let reading_element_size = read_u32_le(bytes, 36).ok_or(HwinfoParseError::TruncatedHeader {
        actual: bytes.len(),
        required: HWINFO_HEADER_MIN_SIZE,
    })?;
    let reading_count = read_u32_le(bytes, 40).ok_or(HwinfoParseError::TruncatedHeader {
        actual: bytes.len(),
        required: HWINFO_HEADER_MIN_SIZE,
    })?;

    if sensor_count > MAX_HWINFO_SENSORS {
        return Err(HwinfoParseError::CountOutOfBounds {
            section: "sensor",
            count: sensor_count,
            max: MAX_HWINFO_SENSORS,
        });
    }
    if reading_count > MAX_HWINFO_READINGS {
        return Err(HwinfoParseError::CountOutOfBounds {
            section: "reading",
            count: reading_count,
            max: MAX_HWINFO_READINGS,
        });
    }

    Ok(HwinfoHeader {
        sensor_section_offset,
        sensor_element_size,
        sensor_count,
        reading_section_offset,
        reading_element_size,
        reading_count,
    })
}

fn checked_section_layout(
    offset: u32,
    element_size: u32,
    count: u32,
    min_element_size: usize,
    section: &'static str,
) -> Result<SectionLayout, HwinfoParseError> {
    let offset =
        usize::try_from(offset).map_err(|_| HwinfoParseError::SectionOverflow { section })?;
    let element_size =
        usize::try_from(element_size).map_err(|_| HwinfoParseError::SectionOverflow { section })?;
    let count =
        usize::try_from(count).map_err(|_| HwinfoParseError::SectionOverflow { section })?;

    if element_size < min_element_size {
        return Err(HwinfoParseError::ElementSizeTooSmall {
            section,
            actual: element_size,
            min: min_element_size,
        });
    }

    let byte_len = element_size
        .checked_mul(count)
        .ok_or(HwinfoParseError::SectionOverflow { section })?;
    let end = offset
        .checked_add(byte_len)
        .ok_or(HwinfoParseError::SectionOverflow { section })?;

    Ok(SectionLayout {
        offset,
        element_size,
        count,
        end,
    })
}

fn validate_layout(
    header: &HwinfoHeader,
) -> Result<(SectionLayout, SectionLayout, usize), HwinfoParseError> {
    let sensor = checked_section_layout(
        header.sensor_section_offset,
        header.sensor_element_size,
        header.sensor_count,
        HWINFO_SENSOR_ELEMENT_MIN_SIZE,
        "sensor",
    )?;
    let reading = checked_section_layout(
        header.reading_section_offset,
        header.reading_element_size,
        header.reading_count,
        HWINFO_READING_ELEMENT_MIN_SIZE,
        "reading",
    )?;

    let required_len = sensor.end.max(reading.end).max(HWINFO_HEADER_MIN_SIZE);
    if required_len > MAX_SHARED_MEMORY_BYTES {
        return Err(HwinfoParseError::ExceedsMaxSize {
            required: required_len,
            max: MAX_SHARED_MEMORY_BYTES,
        });
    }

    Ok((sensor, reading, required_len))
}

/// Validates an HWiNFO64 shared-memory header slice and returns the exact total
/// byte length required to map both sensor and reading sections.
///
/// Designed for `SharedMemoryReader::read_bounded`.
pub fn compute_hwinfo_required_len(header: &[u8]) -> Result<usize, SharedMemoryError> {
    parse_header(header)
        .and_then(|parsed| validate_layout(&parsed))
        .map(|(_, _, required_len)| required_len)
        .map_err(|err| match err {
            HwinfoParseError::SharingOff => SharedMemoryError::Inactive,
            other => SharedMemoryError::InvalidLayout(other.to_string()),
        })
}

/// Parses a copied HWiNFO64 shared-memory buffer into normalized CPU/GPU sensor readings.
///
/// Re-validates header offsets, element strides, counts, and total size against `bytes.len()`
/// using checked arithmetic to defend against concurrent torn reads or corrupt buffers.
pub fn parse_hwinfo_memory(bytes: &[u8]) -> Result<SensorReadingBundle, HwinfoParseError> {
    let header = parse_header(bytes)?;
    let (sensor_layout, reading_layout, required_len) = validate_layout(&header)?;

    if bytes.len() < required_len {
        return Err(HwinfoParseError::TruncatedBuffer {
            actual: bytes.len(),
            required: required_len,
        });
    }

    let mut sensors = Vec::with_capacity(sensor_layout.count);
    for idx in 0..sensor_layout.count {
        let stride = idx
            .checked_mul(sensor_layout.element_size)
            .ok_or(HwinfoParseError::SectionOverflow { section: "sensor" })?;
        let start = sensor_layout
            .offset
            .checked_add(stride)
            .ok_or(HwinfoParseError::SectionOverflow { section: "sensor" })?;
        let end = start
            .checked_add(HWINFO_SENSOR_ELEMENT_MIN_SIZE)
            .ok_or(HwinfoParseError::SectionOverflow { section: "sensor" })?;
        let elem = bytes
            .get(start..end)
            .ok_or(HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            })?;

        let orig_bytes = elem.get(8..8 + HWINFO_SENSORS_STRING_LEN).ok_or(
            HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            },
        )?;
        let user_bytes = elem.get(136..136 + HWINFO_SENSORS_STRING_LEN).ok_or(
            HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            },
        )?;

        let mut name = decode_hwinfo_string(orig_bytes);
        if name.is_empty() {
            name = decode_hwinfo_string(user_bytes);
        }
        sensors.push(HwinfoSensorRecord { name });
    }

    let mut readings = Vec::with_capacity(reading_layout.count);
    for idx in 0..reading_layout.count {
        let stride = idx
            .checked_mul(reading_layout.element_size)
            .ok_or(HwinfoParseError::SectionOverflow { section: "reading" })?;
        let start = reading_layout
            .offset
            .checked_add(stride)
            .ok_or(HwinfoParseError::SectionOverflow { section: "reading" })?;
        let end = start
            .checked_add(HWINFO_READING_ELEMENT_MIN_SIZE)
            .ok_or(HwinfoParseError::SectionOverflow { section: "reading" })?;
        let elem = bytes
            .get(start..end)
            .ok_or(HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            })?;

        let reading_type_raw = read_u32_le(elem, 0).ok_or(HwinfoParseError::TruncatedBuffer {
            actual: bytes.len(),
            required: end,
        })?;
        let sensor_index = read_u32_le(elem, 4).ok_or(HwinfoParseError::TruncatedBuffer {
            actual: bytes.len(),
            required: end,
        })?;
        let label_orig_bytes = elem.get(12..12 + HWINFO_SENSORS_STRING_LEN).ok_or(
            HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            },
        )?;
        let label_user_bytes = elem.get(140..140 + HWINFO_SENSORS_STRING_LEN).ok_or(
            HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            },
        )?;
        let unit_bytes = elem.get(268..268 + HWINFO_UNIT_STRING_LEN).ok_or(
            HwinfoParseError::TruncatedBuffer {
                actual: bytes.len(),
                required: end,
            },
        )?;
        let value = read_f64_le(elem, 284).ok_or(HwinfoParseError::TruncatedBuffer {
            actual: bytes.len(),
            required: end,
        })?;

        let mut label = decode_hwinfo_string(label_orig_bytes);
        if label.is_empty() {
            label = decode_hwinfo_string(label_user_bytes);
        }

        readings.push(HwinfoReadingRecord {
            sensor_index,
            reading_type: HwinfoReadingType::from_u32(reading_type_raw),
            label,
            unit: decode_hwinfo_string(unit_bytes),
            value,
        });
    }

    select_sensor_bundle(&sensors, &readings)
}

fn select_sensor_bundle(
    sensors: &[HwinfoSensorRecord],
    readings: &[HwinfoReadingRecord],
) -> Result<SensorReadingBundle, HwinfoParseError> {
    let mut bundle = SensorReadingBundle::default();
    let mut has_primary_gpu_usage = false;
    let gpu = select_gpu(sensors, readings);

    for reading in readings {
        let Ok(sensor_idx) = usize::try_from(reading.sensor_index) else {
            continue;
        };
        let Some(sensor) = sensors.get(sensor_idx) else {
            continue;
        };

        if !reading.value.is_finite() {
            continue;
        }
        let value_f32 = reading.value as f32;
        if !value_f32.is_finite() {
            continue;
        }

        let label = reading.label.to_ascii_lowercase();

        if is_cpu_sensor(&sensor.name) {
            match reading.reading_type {
                HwinfoReadingType::Temperature if is_celsius_unit(&reading.unit) => {
                    if is_package_label(&label) {
                        bundle.cpu_temperature_c = Some(value_f32);
                    } else if is_core_label(&label) {
                        bundle.cpu_core_temperatures_c.push(value_f32);
                    }
                }
                HwinfoReadingType::Power
                    if is_watt_unit(&reading.unit)
                        && value_f32 >= 0.0
                        && is_cpu_package_power_label(&label) =>
                {
                    bundle.cpu_power_watts = Some(value_f32);
                }
                _ => {}
            }
        } else if gpu.is_some_and(|gpu| gpu.device == GpuSensorName::parse(&sensor.name).device)
            && let Some(kind) = gpu_reading_kind(reading)
        {
            match kind {
                GpuReadingKind::Temperature => bundle.gpu_temperature_c = Some(value_f32),
                GpuReadingKind::Hotspot => bundle.gpu_hotspot_c = Some(value_f32),
                GpuReadingKind::Power => {
                    if value_f32 >= 0.0 {
                        bundle.gpu_power_watts = Some(value_f32);
                    }
                }
                GpuReadingKind::CoreClock => {
                    if let Some(mhz) = rounded_positive_u32(reading.value) {
                        bundle.gpu_core_clock_mhz = Some(mhz);
                    }
                }
                GpuReadingKind::MemoryClock => {
                    if let Some(mhz) = rounded_positive_u32(reading.value) {
                        bundle.gpu_memory_clock_mhz = Some(mhz);
                    }
                }
                GpuReadingKind::Fan => {
                    bundle.gpu_fan_percent = Some(value_f32.clamp(0.0, 100.0));
                }
                GpuReadingKind::Usage => {
                    let is_primary = !label.contains("d3d");
                    if is_primary || !has_primary_gpu_usage {
                        bundle.gpu_usage_percent = Some(value_f32.clamp(0.0, 100.0));
                        has_primary_gpu_usage |= is_primary;
                    }
                }
            }
        }
    }

    if bundle.cpu_temperature_c.is_none() {
        bundle.cpu_temperature_c = bundle
            .cpu_core_temperatures_c
            .iter()
            .copied()
            .reduce(f32::max);
    }
    if bundle.cpu_temperature_c.is_some() {
        bundle.cpu_temperature_source = TemperatureSource::Hwinfo;
    }
    if bundle.has_gpu_reading() {
        bundle.gpu_name = gpu.map(|gpu| gpu.name.to_string());
    }

    if bundle.has_supported_reading() {
        Ok(bundle)
    } else {
        Err(HwinfoParseError::NoSupportedSensors)
    }
}

/// Chooses the GPU to show. HWiNFO64 lists every GPU of the PC, also the one in the processor, and
/// readings from several of them would describe none.
///
/// NVIDIA comes first, because its readings complete the ones from the NVIDIA library. Then comes
/// the GPU with the most kinds of readings: a graphics card also has a hot spot or a fan.
fn select_gpu<'a>(
    sensors: &'a [HwinfoSensorRecord],
    readings: &[HwinfoReadingRecord],
) -> Option<GpuSensorName<'a>> {
    let mut gpus: Vec<(GpuSensorName<'a>, HashSet<GpuReadingKind>)> = Vec::new();
    for reading in readings {
        let Some(sensor) = usize::try_from(reading.sensor_index)
            .ok()
            .and_then(|index| sensors.get(index))
            .filter(|sensor| is_gpu_sensor(&sensor.name))
        else {
            continue;
        };
        let Some(kind) = gpu_reading_kind(reading) else {
            continue;
        };
        let name = GpuSensorName::parse(&sensor.name);
        match gpus.iter_mut().find(|(gpu, _)| gpu.device == name.device) {
            Some((_, kinds)) => {
                kinds.insert(kind);
            }
            None => gpus.push((name, HashSet::from([kind]))),
        }
    }
    // `max_by_key` returns the last of equal GPUs, and the first one is wanted.
    gpus.iter()
        .rev()
        .max_by_key(|(gpu, kinds)| (is_nvidia_gpu(gpu.name), kinds.len()))
        .map(|(gpu, _)| *gpu)
}

/// `GPU [#1]: NVIDIA GeForce RTX 4070`, where one device can have several sensors.
#[derive(Debug, Clone, Copy)]
struct GpuSensorName<'a> {
    device: &'a str,
    name: &'a str,
}

impl<'a> GpuSensorName<'a> {
    fn parse(raw: &'a str) -> Self {
        let trimmed = raw.trim();
        if trimmed
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("gpu [#"))
            && let Some((device, name)) = trimmed.split_once("]: ")
            && !name.trim().is_empty()
        {
            return Self {
                device,
                name: name.trim(),
            };
        }
        Self {
            device: trimmed,
            name: trimmed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum GpuReadingKind {
    Temperature,
    Hotspot,
    Power,
    CoreClock,
    MemoryClock,
    Fan,
    Usage,
}

/// Looks at the type, unit, and label only. The choice of a GPU must not change with its values.
fn gpu_reading_kind(reading: &HwinfoReadingRecord) -> Option<GpuReadingKind> {
    let label = reading.label.to_ascii_lowercase();
    match reading.reading_type {
        HwinfoReadingType::Temperature if is_celsius_unit(&reading.unit) => {
            if is_gpu_hotspot_label(&label) {
                Some(GpuReadingKind::Hotspot)
            } else {
                is_gpu_temperature_label(&label).then_some(GpuReadingKind::Temperature)
            }
        }
        HwinfoReadingType::Power if is_watt_unit(&reading.unit) => {
            is_gpu_power_label(&label).then_some(GpuReadingKind::Power)
        }
        HwinfoReadingType::Clock if is_megahertz_unit(&reading.unit) => {
            if is_gpu_memory_clock_label(&label) {
                Some(GpuReadingKind::MemoryClock)
            } else {
                is_gpu_core_clock_label(&label).then_some(GpuReadingKind::CoreClock)
            }
        }
        HwinfoReadingType::Fan if is_percent_unit(&reading.unit) => {
            label.contains("fan").then_some(GpuReadingKind::Fan)
        }
        HwinfoReadingType::Usage if is_percent_unit(&reading.unit) => {
            is_gpu_usage_label(&label).then_some(GpuReadingKind::Usage)
        }
        _ => None,
    }
}

fn is_nvidia_gpu(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["nvidia", "geforce", "rtx", "gtx"]
        .iter()
        .any(|term| name.contains(term))
}

fn is_cpu_sensor(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    (name.contains("cpu") || name.contains("processor")) && !name.contains("gpu")
}

fn is_gpu_sensor(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    !name.contains("cpu")
        && (name.contains("gpu")
            || name.contains("nvidia")
            || name.contains("radeon")
            || name.contains("geforce")
            || name.contains("rtx")
            || name.contains("gtx")
            || name.contains("intel arc"))
}

fn is_celsius_unit(unit: &str) -> bool {
    let unit = unit.trim().to_ascii_lowercase();
    unit == "c"
        || unit == "°c"
        || unit == "degc"
        || (unit.ends_with('c') && unit.chars().count() <= 2)
}

fn is_watt_unit(unit: &str) -> bool {
    let unit = unit.trim().to_ascii_lowercase();
    unit == "w" || unit == "watt" || unit == "watts"
}

fn is_megahertz_unit(unit: &str) -> bool {
    unit.trim().eq_ignore_ascii_case("mhz")
}

fn is_percent_unit(unit: &str) -> bool {
    let unit = unit.trim();
    unit == "%" || unit.eq_ignore_ascii_case("percent")
}

fn is_package_label(label: &str) -> bool {
    label.contains("cpu package")
        || label.contains("package")
        || label.contains("tctl/tdie")
        || label.contains("cpu die")
}

fn is_cpu_package_power_label(label: &str) -> bool {
    const EXCLUDED_CPU_POWER_LABEL_TERMS: [&str; 5] = [
        "ia cores",
        "gt cores",
        "uncore",
        "core power",
        "cores power",
    ];

    !EXCLUDED_CPU_POWER_LABEL_TERMS
        .iter()
        .any(|term| label.contains(term))
        && (label.contains("cpu package power")
            || label.contains("package power")
            || label.contains("cpu total power")
            || label.contains("total cpu power"))
}

fn is_gpu_temperature_label(label: &str) -> bool {
    label.contains("gpu temperature") || label == "temperature"
}

fn is_gpu_hotspot_label(label: &str) -> bool {
    label.contains("hot spot") || label.contains("hotspot")
}

fn is_gpu_power_label(label: &str) -> bool {
    label.contains("gpu power") || label.contains("board power") || label == "power"
}

fn is_gpu_core_clock_label(label: &str) -> bool {
    const OTHER_GPU_CLOCK_TERMS: [&str; 5] = ["memory", "soc", "video", "crossbar", "effective"];

    (label.contains("gpu") || label.contains("core") || label == "clock")
        && !OTHER_GPU_CLOCK_TERMS
            .iter()
            .any(|term| label.contains(term))
}

fn is_gpu_memory_clock_label(label: &str) -> bool {
    label.contains("memory") && label.contains("clock")
}

fn is_gpu_usage_label(label: &str) -> bool {
    const EXCLUDED_GPU_USAGE_TERMS: [&str; 7] = [
        "memory",
        "vram",
        "bus",
        "video",
        "encoder",
        "decoder",
        "frame buffer",
    ];

    if EXCLUDED_GPU_USAGE_TERMS
        .iter()
        .any(|term| label.contains(term))
    {
        return false;
    }

    label.contains("gpu core load")
        || label.contains("gpu utilization")
        || label.contains("gpu usage")
        || label.contains("gpu load")
        || label.contains("gpu busy")
        || label.contains("gpu d3d usage")
        || label == "core load"
        || label == "usage"
}

fn rounded_positive_u32(value: f64) -> Option<u32> {
    if value.is_finite() && value > 0.0 {
        let rounded = value.round();
        if rounded.is_finite() && rounded >= 1.0 {
            Some(rounded.min(f64::from(u32::MAX)) as u32)
        } else {
            None
        }
    } else {
        None
    }
}

fn is_core_label(label: &str) -> bool {
    const EXCLUDED_CORE_LABEL_TERMS: [&str; 15] = [
        "average", "avg", "max", "distance", "tjmax", "limit", "thermal", "ia cores", "gt cores",
        "uncore", "cache", "graphics", "vid", "voltage", "power",
    ];

    if EXCLUDED_CORE_LABEL_TERMS
        .iter()
        .any(|term| label.contains(term))
        || label.contains("clock")
    {
        return false;
    }

    label.match_indices("core").any(|(index, _)| {
        let Some(suffix) = label.get(index + "core".len()..) else {
            return false;
        };
        let next = suffix
            .chars()
            .find(|character| !is_core_number_separator(*character));
        matches!(next, Some(character) if character.is_ascii_digit())
    })
}

fn is_core_number_separator(character: char) -> bool {
    character.is_ascii_whitespace() || matches!(character, '#' | ':' | '-' | '_' | '[' | '(')
}

#[derive(Debug, Clone)]
struct AcpiZoneHistory {
    min_c: f32,
    max_c: f32,
    sample_count: u32,
    cpu_load_min: Option<f32>,
    cpu_load_max: Option<f32>,
    suppressed_frozen: bool,
}

impl AcpiZoneHistory {
    fn new(celsius: f32, cpu_load: Option<f32>) -> Self {
        Self {
            min_c: celsius,
            max_c: celsius,
            sample_count: 1,
            cpu_load_min: cpu_load,
            cpu_load_max: cpu_load,
            suppressed_frozen: false,
        }
    }

    fn record(&mut self, celsius: f32, cpu_load: Option<f32>) {
        self.min_c = self.min_c.min(celsius);
        self.max_c = self.max_c.max(celsius);
        self.sample_count = self.sample_count.saturating_add(1);

        if let Some(load) = cpu_load {
            self.cpu_load_min = Some(match self.cpu_load_min {
                Some(prev) => prev.min(load),
                None => load,
            });
            self.cpu_load_max = Some(match self.cpu_load_max {
                Some(prev) => prev.max(load),
                None => load,
            });
        }
    }

    fn temp_delta(&self) -> f32 {
        self.max_c - self.min_c
    }

    fn cpu_load_swing(&self) -> f32 {
        match (self.cpu_load_min, self.cpu_load_max) {
            (Some(lo), Some(hi)) => hi - lo,
            _ => 0.0,
        }
    }
}

/// Strictly filters Windows ACPI thermal zone readings to prevent desktop BIOS
/// dummy temperatures (`27.85°C` / `301 K`, `26.85°C`, `25.85°C`) and frozen
/// static zones from being presented as real CPU temperatures.
#[derive(Debug, Default)]
pub struct AcpiThermalFilter {
    zones: HashMap<String, AcpiZoneHistory>,
}

impl AcpiThermalFilter {
    pub fn new() -> Self {
        Self {
            zones: HashMap::new(),
        }
    }

    /// Evaluates a batch of ACPI thermal zone readings alongside current CPU load,
    /// returning the best plausible non-stub temperature in Celsius if one exists.
    pub fn evaluate(
        &mut self,
        readings: &[AcpiZoneReading],
        cpu_usage_percent: f32,
    ) -> Option<f32> {
        let valid_cpu_load = cpu_usage_percent
            .is_finite()
            .then(|| cpu_usage_percent.clamp(0.0, 100.0));

        let mut best: Option<(bool, f32)> = None;

        for reading in readings {
            let celsius = reading.celsius;
            if !celsius.is_finite()
                || !(ACPI_MIN_PLAUSIBLE_C..=ACPI_MAX_PLAUSIBLE_C).contains(&celsius)
            {
                continue;
            }

            let is_stub = is_acpi_bios_stub(celsius);

            let (suppressed_frozen, has_dynamic_variation) =
                if let Some(history) = self.zones.get_mut(&reading.instance_name) {
                    history.record(celsius, valid_cpu_load);
                    if !history.suppressed_frozen
                        && history.sample_count >= ACPI_FROZEN_MIN_SAMPLES
                        && history.temp_delta() < ACPI_FROZEN_MAX_TEMP_DELTA_C
                        && history.cpu_load_swing() >= ACPI_FROZEN_MIN_CPU_SWING_PERCENT
                    {
                        history.suppressed_frozen = true;
                    }
                    (
                        history.suppressed_frozen,
                        history.temp_delta() >= ACPI_DYNAMIC_VARIATION_THRESHOLD_C,
                    )
                } else if self.zones.len() < MAX_TRACKED_ACPI_ZONES {
                    self.zones.insert(
                        reading.instance_name.clone(),
                        AcpiZoneHistory::new(celsius, valid_cpu_load),
                    );
                    (false, false)
                } else {
                    (false, false)
                };

            if suppressed_frozen || (is_stub && !has_dynamic_variation) {
                continue;
            }

            let candidate = (is_preferred_acpi_instance(&reading.instance_name), celsius);
            let is_better = match best {
                None => true,
                Some(current) => compare_acpi_candidates(candidate, current) == Ordering::Greater,
            };
            if is_better {
                best = Some(candidate);
            }
        }

        best.map(|(_, temp)| temp)
    }
}

fn is_acpi_bios_stub(celsius: f32) -> bool {
    ACPI_BIOS_STUB_TEMPS_C
        .iter()
        .any(|&stub| (celsius - stub).abs() <= ACPI_BIOS_STUB_TOLERANCE_C)
}

fn is_preferred_acpi_instance(instance_name: &str) -> bool {
    let upper = instance_name.to_ascii_uppercase();
    upper.contains("CPU") || upper.contains("TZ0") || upper.contains("THRM")
}

fn compare_acpi_candidates(lhs: (bool, f32), rhs: (bool, f32)) -> Ordering {
    lhs.0.cmp(&rhs.0).then_with(|| lhs.1.total_cmp(&rhs.1))
}

/// Composable read-only sensor chain:
/// 1. HWiNFO64 Shared Memory (`Global\HWiNFO_SENS_SM2` -> `Local\HWiNFO_SENS_SM2`)
/// 2. Strictly filtered Win32 PDH ACPI Thermal Zone fallback (when enabled)
pub struct SensorChain {
    shm_reader: Box<dyn SharedMemoryReader>,
    acpi_reader: Option<Box<dyn AcpiThermalReader>>,
    acpi_filter: AcpiThermalFilter,
    shm_scratch: Vec<u8>,
    last_warning: Option<String>,
}

impl SensorChain {
    pub fn new_live() -> Self {
        let acpi = PdhAcpiThermalReader::new()
            .map(|reader| Box::new(reader) as Box<dyn AcpiThermalReader>);
        Self::with_readers(Box::new(Win32SharedMemoryReader), acpi)
    }

    pub fn with_readers(
        shm: Box<dyn SharedMemoryReader>,
        acpi: Option<Box<dyn AcpiThermalReader>>,
    ) -> Self {
        Self {
            shm_reader: shm,
            acpi_reader: acpi,
            acpi_filter: AcpiThermalFilter::new(),
            shm_scratch: Vec::new(),
            last_warning: None,
        }
    }

    pub fn poll(
        &mut self,
        sensors_enabled: bool,
        acpi_fallback_enabled: bool,
        cpu_usage_percent: f32,
    ) -> (Option<SensorReadingBundle>, SensorStatus) {
        if !sensors_enabled {
            if !self.shm_scratch.is_empty() || self.shm_scratch.capacity() > 0 {
                self.shm_scratch = Vec::new();
            }
            return (None, SensorStatus::Disabled);
        }

        match self.read_hwinfo_into_scratch() {
            Ok(()) => match parse_hwinfo_memory(&self.shm_scratch) {
                Ok(mut bundle) => {
                    self.last_warning = None;
                    if bundle.cpu_temperature_c.is_none()
                        && acpi_fallback_enabled
                        && let Some(celsius) = self.poll_acpi(cpu_usage_percent)
                    {
                        bundle.cpu_temperature_c = Some(celsius);
                        bundle.cpu_temperature_source = TemperatureSource::AcpiThermalZone;
                    }
                    (
                        Some(bundle),
                        SensorStatus::Running {
                            provider: SensorProviderKind::Hwinfo,
                            detail: HWINFO_RUNNING_DETAIL.to_string(),
                        },
                    )
                }
                Err(HwinfoParseError::SharingOff) => self.poll_without_hwinfo(
                    HWINFO_SHARING_OFF_REASON,
                    acpi_fallback_enabled,
                    cpu_usage_percent,
                ),
                Err(err) => {
                    if self.is_new_warning(err.to_string()) {
                        tracing::warn!(error = %err, "Failed to parse HWiNFO64 sensor data");
                    }
                    (
                        None,
                        SensorStatus::Error {
                            message: map_hwinfo_parse_error_message(&err).to_string(),
                        },
                    )
                }
            },
            Err(SharedMemoryError::NotFound) => self.poll_without_hwinfo(
                HWINFO_OFFLINE_REASON,
                acpi_fallback_enabled,
                cpu_usage_percent,
            ),
            Err(SharedMemoryError::Inactive) => self.poll_without_hwinfo(
                HWINFO_SHARING_OFF_REASON,
                acpi_fallback_enabled,
                cpu_usage_percent,
            ),
            Err(err) => {
                if self.shm_scratch.capacity() > 0 {
                    self.shm_scratch = Vec::new();
                }
                if self.is_new_warning(err.to_string()) {
                    tracing::warn!(error = %err, "Failed to read HWiNFO64 sensor data");
                }
                (
                    None,
                    SensorStatus::Error {
                        message: map_hwinfo_error_message(&err).to_string(),
                    },
                )
            }
        }
    }

    /// Reads the ACPI fallback if it is allowed, or says with `reason` why there are no sensors.
    fn poll_without_hwinfo(
        &mut self,
        reason: &str,
        acpi_fallback_enabled: bool,
        cpu_usage_percent: f32,
    ) -> (Option<SensorReadingBundle>, SensorStatus) {
        self.shm_scratch = Vec::new();
        self.last_warning = None;
        if acpi_fallback_enabled && let Some(celsius) = self.poll_acpi(cpu_usage_percent) {
            let bundle = SensorReadingBundle {
                cpu_temperature_c: Some(celsius),
                cpu_temperature_source: TemperatureSource::AcpiThermalZone,
                ..SensorReadingBundle::default()
            };
            return (
                Some(bundle),
                SensorStatus::Running {
                    provider: SensorProviderKind::AcpiThermalZone,
                    detail: ACPI_RUNNING_DETAIL.to_string(),
                },
            );
        }

        (
            None,
            SensorStatus::Degraded {
                reason: reason.to_string(),
            },
        )
    }

    /// The chain is polled about once a second, so a lasting problem is logged only once.
    fn is_new_warning(&mut self, warning: String) -> bool {
        if self.last_warning.as_ref() == Some(&warning) {
            return false;
        }
        self.last_warning = Some(warning);
        true
    }

    fn read_hwinfo_into_scratch(&mut self) -> Result<(), SharedMemoryError> {
        match self.shm_reader.read_bounded_into(
            HWINFO_GLOBAL_MAP_NAME,
            HWINFO_HEADER_MIN_SIZE,
            &compute_hwinfo_required_len,
            &mut self.shm_scratch,
        ) {
            Err(SharedMemoryError::NotFound) => self.shm_reader.read_bounded_into(
                HWINFO_LOCAL_MAP_NAME,
                HWINFO_HEADER_MIN_SIZE,
                &compute_hwinfo_required_len,
                &mut self.shm_scratch,
            ),
            other => other,
        }
    }

    fn poll_acpi(&mut self, cpu_usage_percent: f32) -> Option<f32> {
        let reader = self.acpi_reader.as_mut()?;
        let readings = reader.read_zones();
        self.acpi_filter.evaluate(&readings, cpu_usage_percent)
    }
}

fn map_hwinfo_parse_error_message(err: &HwinfoParseError) -> &'static str {
    match err {
        HwinfoParseError::NoSupportedSensors => {
            "HWiNFO64 did not report any supported CPU or GPU sensor readings."
        }
        HwinfoParseError::TruncatedHeader { .. }
        | HwinfoParseError::InvalidSignature { .. }
        | HwinfoParseError::SharingOff
        | HwinfoParseError::ElementSizeTooSmall { .. }
        | HwinfoParseError::CountOutOfBounds { .. }
        | HwinfoParseError::SectionOverflow { .. }
        | HwinfoParseError::ExceedsMaxSize { .. }
        | HwinfoParseError::TruncatedBuffer { .. } => {
            "HWiNFO64 sensor data is unreadable or uses an unsupported layout."
        }
    }
}

fn map_hwinfo_error_message(err: &SharedMemoryError) -> &'static str {
    match err {
        SharedMemoryError::AccessDenied => "Permission denied while reading HWiNFO64 sensor data.",
        SharedMemoryError::InvalidLayout(_) => {
            "HWiNFO64 sensor data is unreadable or uses an unsupported layout."
        }
        SharedMemoryError::OsError(_) => "Unable to read HWiNFO64 sensor data.",
        SharedMemoryError::NotFound | SharedMemoryError::Inactive => {
            "HWiNFO64 sensor data is currently unavailable."
        }
    }
}

/// Applies normalized sensor readings onto `CpuTelemetry` and optional `GpuTelemetry`.
///
/// - When `gpu` is `Some` (e.g., `GpuSource::Nvml`), preserves the existing source and any
///   populated NVML readings while filling missing fields such as hotspot temperature or power.
///   Readings of another GPU are left out.
/// - When `gpu` is `None` and the sensor bundle contains GPU readings, constructs a
///   `GpuTelemetry` tagged with `GpuSource::HwinfoOnly`.
pub fn apply_sensor_bundle(
    cpu: &mut CpuTelemetry,
    gpu: &mut Option<GpuTelemetry>,
    bundle: &SensorReadingBundle,
) {
    if let Some(temp) = bundle.cpu_temperature_c {
        cpu.temperature_c = Some(temp);
        cpu.temperature_source = bundle.cpu_temperature_source;
    }
    if !bundle.cpu_core_temperatures_c.is_empty() {
        cpu.core_temperatures_c = bundle.cpu_core_temperatures_c.clone();
    }
    if let Some(power) = bundle.cpu_power_watts {
        cpu.power_watts = Some(power);
    }

    if !bundle.has_gpu_reading() {
        return;
    }

    if let Some(existing_gpu) = gpu.as_mut() {
        // HWiNFO64 keeps the last values of a sleeping GPU, and they are not live.
        if existing_gpu.asleep {
            return;
        }
        if existing_gpu.source == GpuSource::Nvml
            && !bundle.gpu_name.as_deref().is_some_and(is_nvidia_gpu)
        {
            return;
        }
        if existing_gpu.usage_percent.is_none() {
            existing_gpu.usage_percent = bundle.gpu_usage_percent;
        }
        if existing_gpu.temperature_c.is_none() {
            existing_gpu.temperature_c = bundle.gpu_temperature_c;
        }
        if existing_gpu.hotspot_temperature_c.is_none() {
            existing_gpu.hotspot_temperature_c = bundle.gpu_hotspot_c;
        }
        if existing_gpu.fan_speed_percent.is_none() {
            existing_gpu.fan_speed_percent = bundle.gpu_fan_percent;
        }
        if existing_gpu.power_watts.is_none() {
            existing_gpu.power_watts = bundle.gpu_power_watts;
        }
        if existing_gpu.core_clock_mhz.is_none() {
            existing_gpu.core_clock_mhz = bundle.gpu_core_clock_mhz;
        }
        if existing_gpu.memory_clock_mhz.is_none() {
            existing_gpu.memory_clock_mhz = bundle.gpu_memory_clock_mhz;
        }
    } else {
        *gpu = Some(GpuTelemetry {
            name: bundle
                .gpu_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| "GPU (HWiNFO64)".to_string()),
            source: GpuSource::HwinfoOnly,
            asleep: false,
            usage_percent: bundle.gpu_usage_percent,
            memory_total_bytes: None,
            memory_used_bytes: None,
            temperature_c: bundle.gpu_temperature_c,
            hotspot_temperature_c: bundle.gpu_hotspot_c,
            fan_speed_percent: bundle.gpu_fan_percent,
            power_watts: bundle.gpu_power_watts,
            core_clock_mhz: bundle.gpu_core_clock_mhz,
            memory_clock_mhz: bundle.gpu_memory_clock_mhz,
        });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use proptest::prelude::*;

    use super::*;
    use crate::core::platform::monitor::MAX_SHARED_MEMORY_BYTES;

    #[derive(Clone)]
    struct TestSensorSpec<'a> {
        name_orig: &'a [u8],
    }

    #[derive(Clone)]
    struct TestReadingSpec<'a> {
        reading_type: u32,
        sensor_index: u32,
        label_orig: &'a [u8],
        unit: &'a [u8],
        value: f64,
    }

    fn write_padded_bytes(dst: &mut [u8], src: &[u8]) {
        let len = src.len().min(dst.len().saturating_sub(1));
        dst[..len].copy_from_slice(&src[..len]);
    }

    fn build_hwinfo_buffer(
        sensors: &[TestSensorSpec<'_>],
        readings: &[TestReadingSpec<'_>],
        sensor_stride_extra: usize,
        reading_stride_extra: usize,
    ) -> Vec<u8> {
        let sensor_size = HWINFO_SENSOR_ELEMENT_MIN_SIZE + sensor_stride_extra;
        let reading_size = HWINFO_READING_ELEMENT_MIN_SIZE + reading_stride_extra;
        let sensor_offset = HWINFO_HEADER_MIN_SIZE;
        let reading_offset = sensor_offset + sensors.len() * sensor_size;
        let total_len = reading_offset + readings.len() * reading_size;

        let mut buf = vec![0u8; total_len];
        buf[0..4].copy_from_slice(&HWINFO_SIGNATURE_ACTIVE.to_le_bytes());
        buf[4..8].copy_from_slice(&2u32.to_le_bytes());
        buf[8..12].copy_from_slice(&0u32.to_le_bytes());
        buf[12..20].copy_from_slice(&1_700_000_000i64.to_le_bytes());
        buf[20..24].copy_from_slice(&(sensor_offset as u32).to_le_bytes());
        buf[24..28].copy_from_slice(&(sensor_size as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&(sensors.len() as u32).to_le_bytes());
        buf[32..36].copy_from_slice(&(reading_offset as u32).to_le_bytes());
        buf[36..40].copy_from_slice(&(reading_size as u32).to_le_bytes());
        buf[40..44].copy_from_slice(&(readings.len() as u32).to_le_bytes());

        for (idx, sensor) in sensors.iter().enumerate() {
            let base = sensor_offset + idx * sensor_size;
            buf[base..base + 4].copy_from_slice(&(idx as u32 + 1).to_le_bytes());
            buf[base + 4..base + 8].copy_from_slice(&0u32.to_le_bytes());
            write_padded_bytes(&mut buf[base + 8..base + 136], sensor.name_orig);
        }

        for (idx, reading) in readings.iter().enumerate() {
            let base = reading_offset + idx * reading_size;
            buf[base..base + 4].copy_from_slice(&reading.reading_type.to_le_bytes());
            buf[base + 4..base + 8].copy_from_slice(&reading.sensor_index.to_le_bytes());
            buf[base + 8..base + 12].copy_from_slice(&(idx as u32 + 1).to_le_bytes());
            write_padded_bytes(&mut buf[base + 12..base + 140], reading.label_orig);
            write_padded_bytes(&mut buf[base + 268..base + 284], reading.unit);
            buf[base + 284..base + 292].copy_from_slice(&reading.value.to_le_bytes());
        }

        buf
    }

    struct MockSharedMemoryReader {
        responses: HashMap<String, Result<Vec<u8>, SharedMemoryError>>,
        queried_names: Arc<Mutex<Vec<String>>>,
    }

    impl MockSharedMemoryReader {
        fn new(
            responses: HashMap<String, Result<Vec<u8>, SharedMemoryError>>,
        ) -> (Self, Arc<Mutex<Vec<String>>>) {
            let queried_names = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    responses,
                    queried_names: Arc::clone(&queried_names),
                },
                queried_names,
            )
        }
    }

    impl SharedMemoryReader for MockSharedMemoryReader {
        fn read_bounded(
            &self,
            name: &str,
            header_len: usize,
            compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>,
        ) -> Result<Vec<u8>, SharedMemoryError> {
            self.queried_names.lock().unwrap().push(name.to_string());
            match self.responses.get(name) {
                Some(Ok(bytes)) => {
                    if bytes.len() < header_len {
                        return Err(SharedMemoryError::InvalidLayout(
                            "mock buffer shorter than header".to_string(),
                        ));
                    }
                    let req = compute_len(&bytes[..header_len])?;
                    if req > MAX_SHARED_MEMORY_BYTES {
                        return Err(SharedMemoryError::InvalidLayout(
                            "exceeds max shared memory bytes".to_string(),
                        ));
                    }
                    Ok(bytes.clone())
                }
                Some(Err(err)) => Err(err.clone()),
                None => Err(SharedMemoryError::NotFound),
            }
        }
    }

    struct MockAcpiThermalReader {
        readings: Vec<AcpiZoneReading>,
    }

    impl AcpiThermalReader for MockAcpiThermalReader {
        fn read_zones(&mut self) -> Vec<AcpiZoneReading> {
            self.readings.clone()
        }
    }

    fn sample_cpu() -> CpuTelemetry {
        CpuTelemetry {
            name: "AMD Ryzen 9 7950X".to_string(),
            usage_percent: 25.0,
            frequency_mhz: 4800,
            physical_cores: 16,
            logical_cores: 32,
            per_core_usage: vec![20.0, 30.0],
            temperature_c: None,
            temperature_source: TemperatureSource::None,
            core_temperatures_c: Vec::new(),
            power_watts: None,
        }
    }

    #[test]
    fn parse_hwinfo_memory_extracts_cpu_package_tctl_cores_power_and_gpu_metrics() {
        let sensors = vec![
            TestSensorSpec {
                name_orig: b"CPU [#0]: AMD Ryzen 9 7950X",
            },
            TestSensorSpec {
                name_orig: b"GPU [#0]: AMD Radeon RX 7900 XTX",
            },
        ];
        let readings = vec![
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"CPU (Tctl/Tdie)",
                unit: "°C".as_bytes(),
                value: 68.5,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core 0",
                unit: "°C".as_bytes(),
                value: 61.0,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core 1",
                unit: "°C".as_bytes(),
                value: 63.5,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core Max",
                unit: "°C".as_bytes(),
                value: 99.0,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core Average",
                unit: "°C".as_bytes(),
                value: 98.0,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core Distance to TjMAX",
                unit: "°C".as_bytes(),
                value: 30.0,
            },
            TestReadingSpec {
                reading_type: 5,
                sensor_index: 0,
                label_orig: b"CPU Package Power",
                unit: b"W",
                value: 54.25,
            },
            TestReadingSpec {
                reading_type: 5,
                sensor_index: 0,
                label_orig: b"IA Cores Power",
                unit: b"W",
                value: 99.0,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 1,
                label_orig: b"GPU Temperature",
                unit: "°C".as_bytes(),
                value: 58.0,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 1,
                label_orig: b"GPU Hot Spot Temperature",
                unit: "°C".as_bytes(),
                value: 73.5,
            },
            TestReadingSpec {
                reading_type: 5,
                sensor_index: 1,
                label_orig: b"GPU Power",
                unit: b"W",
                value: 215.5,
            },
            TestReadingSpec {
                reading_type: 6,
                sensor_index: 1,
                label_orig: b"GPU Clock",
                unit: b"MHz",
                value: 2450.4,
            },
            TestReadingSpec {
                reading_type: 6,
                sensor_index: 1,
                label_orig: b"GPU Memory Clock",
                unit: b"MHz",
                value: 2500.0,
            },
            TestReadingSpec {
                reading_type: 3,
                sensor_index: 1,
                label_orig: b"GPU Fan",
                unit: b"%",
                value: 42.0,
            },
            TestReadingSpec {
                reading_type: 3,
                sensor_index: 1,
                label_orig: b"GPU Fan",
                unit: b"RPM",
                value: 1650.0,
            },
            TestReadingSpec {
                reading_type: 7,
                sensor_index: 1,
                label_orig: b"GPU Core Load",
                unit: b"%",
                value: 77.0,
            },
        ];

        let buffer = build_hwinfo_buffer(&sensors, &readings, 0, 0);
        let required = compute_hwinfo_required_len(&buffer[..HWINFO_HEADER_MIN_SIZE]).unwrap();
        assert_eq!(required, buffer.len());

        let bundle = parse_hwinfo_memory(&buffer).unwrap();
        assert_eq!(bundle.cpu_temperature_c, Some(68.5));
        assert_eq!(bundle.cpu_temperature_source, TemperatureSource::Hwinfo);
        assert_eq!(bundle.cpu_core_temperatures_c, vec![61.0, 63.5]);
        assert_eq!(bundle.cpu_power_watts, Some(54.25));
        assert_eq!(bundle.gpu_name.as_deref(), Some("AMD Radeon RX 7900 XTX"));
        assert_eq!(bundle.gpu_temperature_c, Some(58.0));
        assert_eq!(bundle.gpu_hotspot_c, Some(73.5));
        assert_eq!(bundle.gpu_power_watts, Some(215.5));
        assert_eq!(bundle.gpu_core_clock_mhz, Some(2450));
        assert_eq!(bundle.gpu_memory_clock_mhz, Some(2500));
        assert_eq!(bundle.gpu_fan_percent, Some(42.0));
        assert_eq!(bundle.gpu_usage_percent, Some(77.0));
    }

    fn gpu_reading(
        sensor_index: u32,
        reading_type: u32,
        label_orig: &'static [u8],
        unit: &'static [u8],
        value: f64,
    ) -> TestReadingSpec<'static> {
        TestReadingSpec {
            reading_type,
            sensor_index,
            label_orig,
            unit,
            value,
        }
    }

    #[test]
    fn parse_hwinfo_memory_reads_the_graphics_card_and_not_the_gpu_in_the_processor() {
        for (card, in_processor) in [(0_u32, 1_u32), (1, 0)] {
            let mut sensors = [
                (
                    card,
                    format!("GPU [#{card}]: AMD Radeon RX 7800 XT").into_bytes(),
                ),
                (
                    in_processor,
                    format!("GPU [#{in_processor}]: AMD Radeon Graphics").into_bytes(),
                ),
            ];
            sensors.sort();
            let mut readings = vec![
                gpu_reading(card, 1, b"GPU Temperature", b"C", 66.0),
                gpu_reading(card, 1, b"GPU Hot Spot Temperature", b"C", 81.0),
                // A sleeping card reports no clock, and it is still the card to show.
                gpu_reading(card, 6, b"GPU Clock", b"MHz", 0.0),
                gpu_reading(card, 7, b"GPU Utilization", b"%", 98.0),
                gpu_reading(in_processor, 1, b"GPU Temperature", b"C", 41.0),
                gpu_reading(in_processor, 6, b"GPU Clock", b"MHz", 600.0),
                gpu_reading(in_processor, 7, b"GPU Utilization", b"%", 1.0),
            ];
            readings.sort_by_key(|reading| reading.sensor_index);
            let buffer = build_hwinfo_buffer(
                &sensors
                    .each_ref()
                    .map(|(_, name_orig)| TestSensorSpec { name_orig }),
                &readings,
                0,
                0,
            );

            let bundle = parse_hwinfo_memory(&buffer).unwrap();
            assert_eq!(bundle.gpu_name.as_deref(), Some("AMD Radeon RX 7800 XT"));
            assert_eq!(bundle.gpu_temperature_c, Some(66.0));
            assert_eq!(bundle.gpu_hotspot_c, Some(81.0));
            assert_eq!(bundle.gpu_usage_percent, Some(98.0));
            assert_eq!(bundle.gpu_core_clock_mhz, None);
        }
    }

    #[test]
    fn other_clocks_of_the_gpu_do_not_replace_its_core_clock() {
        let sensors = [TestSensorSpec {
            name_orig: b"GPU [#0]: AMD Radeon RX 7800 XT",
        }];
        let readings = [
            gpu_reading(0, 6, b"GPU Clock", b"MHz", 2430.0),
            gpu_reading(0, 6, b"GPU Memory Clock", b"MHz", 2425.0),
            gpu_reading(0, 6, b"GPU SOC Clock", b"MHz", 1200.0),
            gpu_reading(0, 6, b"GPU Video Clock", b"MHz", 1500.0),
            gpu_reading(0, 6, b"GPU Crossbar Clock", b"MHz", 1800.0),
            gpu_reading(0, 6, b"GPU Clock (Effective)", b"MHz", 310.0),
        ];
        let buffer = build_hwinfo_buffer(&sensors, &readings, 0, 0);
        let bundle = parse_hwinfo_memory(&buffer).unwrap();
        assert_eq!(bundle.gpu_core_clock_mhz, Some(2430));
        assert_eq!(bundle.gpu_memory_clock_mhz, Some(2425));
    }

    #[test]
    fn another_gpu_never_fills_the_gaps_of_the_nvidia_gpu() {
        let nvidia: &[u8] = b"GPU [#1]: NVIDIA GeForce RTX 4050 Laptop";
        let names: [&[u8]; 2] = [b"GPU [#0]: Intel UHD Graphics", nvidia];
        let readings = [
            gpu_reading(0, 5, b"GPU Power", b"W", 3.5),
            gpu_reading(0, 6, b"GPU Clock", b"MHz", 600.0),
            gpu_reading(0, 7, b"GPU D3D Usage", b"%", 24.0),
            gpu_reading(1, 1, b"GPU Hot Spot Temperature", b"C", 57.0),
        ];
        let mut without_load = GpuTelemetry {
            name: "NVIDIA GeForce RTX 4050 Laptop GPU".to_string(),
            source: GpuSource::Nvml,
            asleep: false,
            usage_percent: None,
            memory_total_bytes: None,
            memory_used_bytes: None,
            temperature_c: Some(48.0),
            hotspot_temperature_c: None,
            fan_speed_percent: None,
            power_watts: None,
            core_clock_mhz: None,
            memory_clock_mhz: None,
        };

        let sensors = names.map(|name_orig| TestSensorSpec { name_orig });
        let both = build_hwinfo_buffer(&sensors, &readings, 0, 0);
        let mut gpu = Some(without_load.clone());
        apply_sensor_bundle(
            &mut sample_cpu(),
            &mut gpu,
            &parse_hwinfo_memory(&both).unwrap(),
        );
        let enriched = gpu.unwrap();
        assert_eq!(enriched.hotspot_temperature_c, Some(57.0));
        without_load.hotspot_temperature_c = Some(57.0);
        assert_eq!(enriched, without_load);

        // The NVIDIA sensors can also be turned off in HWiNFO64.
        let intel_only = build_hwinfo_buffer(&sensors[..1], &readings[..3], 0, 0);
        without_load.hotspot_temperature_c = None;
        let mut gpu = Some(without_load.clone());
        apply_sensor_bundle(
            &mut sample_cpu(),
            &mut gpu,
            &parse_hwinfo_memory(&intel_only).unwrap(),
        );
        assert_eq!(gpu.unwrap(), without_load);
    }

    #[test]
    fn parse_hwinfo_memory_falls_back_to_hottest_core_when_package_missing() {
        let sensors = vec![TestSensorSpec {
            name_orig: b"Processor",
        }];
        let readings = vec![
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core 0",
                unit: b"C",
                value: 61.0,
            },
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"Core 1",
                unit: b"C",
                value: 64.0,
            },
        ];

        let buffer = build_hwinfo_buffer(&sensors, &readings, 0, 0);
        let bundle = parse_hwinfo_memory(&buffer).unwrap();
        assert_eq!(bundle.cpu_temperature_c, Some(64.0));
        assert_eq!(bundle.cpu_temperature_source, TemperatureSource::Hwinfo);
        assert_eq!(bundle.cpu_core_temperatures_c, vec![61.0, 64.0]);
    }

    #[test]
    fn parse_hwinfo_memory_supports_stride_padding_and_windows_1252_degree_unit() {
        let sensors = vec![TestSensorSpec {
            name_orig: b"CPU [#0]: Intel Core \x96 i7",
        }];
        let readings = vec![TestReadingSpec {
            reading_type: 1,
            sensor_index: 0,
            label_orig: b"CPU Package",
            unit: b"\xB0C",
            value: 72.5,
        }];

        let buffer = build_hwinfo_buffer(&sensors, &readings, 128, 144);
        let bundle = parse_hwinfo_memory(&buffer).unwrap();
        assert_eq!(bundle.cpu_temperature_c, Some(72.5));
        assert_eq!(bundle.cpu_temperature_source, TemperatureSource::Hwinfo);

        // Multi-byte UTF-8 GPU sensor name where byte index 6 is mid-codepoint must never panic.
        let utf8_gpu_buf = build_hwinfo_buffer(
            &[TestSensorSpec {
                name_orig: "🔥🔥GPU NVIDIA RTX".as_bytes(),
            }],
            &[TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"GPU Temperature",
                unit: b"\xB0C",
                value: 60.0,
            }],
            0,
            0,
        );
        let utf8_bundle = parse_hwinfo_memory(&utf8_gpu_buf).unwrap();
        assert_eq!(utf8_bundle.gpu_name.as_deref(), Some("🔥🔥GPU NVIDIA RTX"));
        assert_eq!(utf8_bundle.gpu_temperature_c, Some(60.0));
    }

    #[test]
    fn parse_hwinfo_memory_ignores_non_finite_reading_values() {
        let sensors = vec![TestSensorSpec {
            name_orig: b"CPU [#0]: AMD Ryzen",
        }];
        let readings = vec![
            TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"CPU Package",
                unit: b"C",
                value: f64::NAN,
            },
            TestReadingSpec {
                reading_type: 5,
                sensor_index: 0,
                label_orig: b"CPU Package Power",
                unit: b"W",
                value: f64::INFINITY,
            },
        ];

        let buffer = build_hwinfo_buffer(&sensors, &readings, 0, 0);
        assert_eq!(
            parse_hwinfo_memory(&buffer),
            Err(HwinfoParseError::NoSupportedSensors)
        );
    }

    #[test]
    fn parse_hwinfo_memory_rejects_invalid_signature_truncated_and_overflowed_headers() {
        // Too short
        assert!(matches!(
            parse_hwinfo_memory(&[0u8; 10]),
            Err(HwinfoParseError::TruncatedHeader { .. })
        ));

        // Invalid signature
        let mut bad_sig = vec![0u8; HWINFO_HEADER_MIN_SIZE];
        bad_sig[0..4].copy_from_slice(b"NOPE");
        assert!(matches!(
            parse_hwinfo_memory(&bad_sig),
            Err(HwinfoParseError::InvalidSignature { .. })
        ));
        assert!(matches!(
            compute_hwinfo_required_len(&bad_sig),
            Err(SharedMemoryError::InvalidLayout(_))
        ));

        // Sharing turned off, in either byte order
        for inactive in [b"DEAD", b"DAED"] {
            let mut header = vec![0u8; HWINFO_HEADER_MIN_SIZE];
            header[0..4].copy_from_slice(inactive);
            assert_eq!(
                parse_hwinfo_memory(&header),
                Err(HwinfoParseError::SharingOff)
            );
            assert_eq!(
                compute_hwinfo_required_len(&header),
                Err(SharedMemoryError::Inactive)
            );
        }

        // Element size too small
        let mut small_elem = vec![0u8; HWINFO_HEADER_MIN_SIZE];
        small_elem[0..4].copy_from_slice(&HWINFO_SIGNATURE_ACTIVE.to_le_bytes());
        small_elem[20..24].copy_from_slice(&(HWINFO_HEADER_MIN_SIZE as u32).to_le_bytes());
        small_elem[24..28].copy_from_slice(&16u32.to_le_bytes());
        small_elem[28..32].copy_from_slice(&1u32.to_le_bytes());
        assert!(matches!(
            parse_hwinfo_memory(&small_elem),
            Err(HwinfoParseError::ElementSizeTooSmall { .. })
        ));

        // Excessive count
        let mut huge_count = vec![0u8; HWINFO_HEADER_MIN_SIZE];
        huge_count[0..4].copy_from_slice(&HWINFO_SIGNATURE_ACTIVE.to_le_bytes());
        huge_count[20..24].copy_from_slice(&(HWINFO_HEADER_MIN_SIZE as u32).to_le_bytes());
        huge_count[24..28].copy_from_slice(&(HWINFO_SENSOR_ELEMENT_MIN_SIZE as u32).to_le_bytes());
        huge_count[28..32].copy_from_slice(&999u32.to_le_bytes());
        assert!(matches!(
            parse_hwinfo_memory(&huge_count),
            Err(HwinfoParseError::CountOutOfBounds { .. })
        ));

        // Overflowed section offset / >16MB size
        let mut overflow_hdr = vec![0u8; HWINFO_HEADER_MIN_SIZE];
        overflow_hdr[0..4].copy_from_slice(&HWINFO_SIGNATURE_ACTIVE.to_le_bytes());
        overflow_hdr[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        overflow_hdr[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        overflow_hdr[28..32].copy_from_slice(&512u32.to_le_bytes());
        overflow_hdr[32..36].copy_from_slice(&(HWINFO_HEADER_MIN_SIZE as u32).to_le_bytes());
        overflow_hdr[36..40]
            .copy_from_slice(&(HWINFO_READING_ELEMENT_MIN_SIZE as u32).to_le_bytes());
        overflow_hdr[40..44].copy_from_slice(&0u32.to_le_bytes());
        assert!(matches!(
            parse_hwinfo_memory(&overflow_hdr),
            Err(HwinfoParseError::SectionOverflow { .. } | HwinfoParseError::ExceedsMaxSize { .. })
        ));
        assert!(matches!(
            compute_hwinfo_required_len(&overflow_hdr),
            Err(SharedMemoryError::InvalidLayout(_))
        ));

        // Truncated body (torn read)
        let valid = build_hwinfo_buffer(
            &[TestSensorSpec { name_orig: b"CPU" }],
            &[TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"CPU Package",
                unit: b"C",
                value: 65.0,
            }],
            0,
            0,
        );
        let truncated = &valid[..valid.len() - 10];
        assert!(matches!(
            parse_hwinfo_memory(truncated),
            Err(HwinfoParseError::TruncatedBuffer { .. })
        ));
    }

    #[test]
    fn sensor_chain_falls_back_from_global_to_local_hwinfo_on_not_found() {
        let valid = build_hwinfo_buffer(
            &[TestSensorSpec {
                name_orig: b"CPU [#0]: AMD Ryzen",
            }],
            &[TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"CPU Package",
                unit: "°C".as_bytes(),
                value: 67.0,
            }],
            0,
            0,
        );
        let mut responses = HashMap::new();
        responses.insert(
            HWINFO_GLOBAL_MAP_NAME.to_string(),
            Err(SharedMemoryError::NotFound),
        );
        responses.insert(HWINFO_LOCAL_MAP_NAME.to_string(), Ok(valid));

        let (reader, queried) = MockSharedMemoryReader::new(responses);
        let mut chain = SensorChain::with_readers(Box::new(reader), None);

        let (bundle, status) = chain.poll(true, true, 25.0);
        let bundle = bundle.expect("expected HWiNFO bundle from Local fallback");
        assert_eq!(bundle.cpu_temperature_c, Some(67.0));
        assert_eq!(bundle.cpu_temperature_source, TemperatureSource::Hwinfo);
        assert_eq!(
            status,
            SensorStatus::Running {
                provider: SensorProviderKind::Hwinfo,
                detail: "Connected to HWiNFO64 shared memory".to_string(),
            }
        );
        assert_eq!(
            queried.lock().unwrap().as_slice(),
            &[
                HWINFO_GLOBAL_MAP_NAME.to_string(),
                HWINFO_LOCAL_MAP_NAME.to_string()
            ]
        );
    }

    #[test]
    fn sensor_chain_uses_acpi_and_names_the_reason_when_hwinfo_turned_sharing_off() {
        let mut header = vec![0u8; HWINFO_HEADER_MIN_SIZE];
        header[0..4].copy_from_slice(b"DEAD");
        // The marker can appear before the header is read, or while the rest is being copied.
        for response in [Err(SharedMemoryError::Inactive), Ok(header)] {
            let responses = HashMap::from([(HWINFO_GLOBAL_MAP_NAME.to_string(), response)]);
            let (reader, _) = MockSharedMemoryReader::new(responses);
            let acpi = MockAcpiThermalReader {
                readings: vec![AcpiZoneReading {
                    instance_name: r"\_TZ.TZ00".to_string(),
                    celsius: 52.5,
                }],
            };
            let mut chain = SensorChain::with_readers(Box::new(reader), Some(Box::new(acpi)));

            let (bundle, status) = chain.poll(true, true, 20.0);
            assert_eq!(bundle.and_then(|b| b.cpu_temperature_c), Some(52.5));
            assert!(matches!(
                status,
                SensorStatus::Running {
                    provider: SensorProviderKind::AcpiThermalZone,
                    ..
                }
            ));

            let (bundle, status) = chain.poll(true, false, 20.0);
            assert!(bundle.is_none());
            let SensorStatus::Degraded { reason } = status else {
                panic!("expected Degraded, got {status:?}");
            };
            assert!(reason.contains("12 hours"));
        }
    }

    #[test]
    fn sensor_chain_logs_a_lasting_problem_once_until_it_changes_or_ends() {
        let denied = HashMap::from([(
            HWINFO_GLOBAL_MAP_NAME.to_string(),
            Err(SharedMemoryError::AccessDenied),
        )]);
        let (reader, _) = MockSharedMemoryReader::new(denied);
        let mut chain = SensorChain::with_readers(Box::new(reader), None);
        let denied = SharedMemoryError::AccessDenied.to_string();

        chain.poll(true, false, 20.0);
        assert_eq!(chain.last_warning.as_ref(), Some(&denied));
        assert!(!chain.is_new_warning(denied.clone()));
        assert!(chain.is_new_warning("another problem".to_string()));
        assert!(chain.is_new_warning(denied.clone()));

        chain.poll_without_hwinfo(HWINFO_OFFLINE_REASON, false, 20.0);
        assert!(chain.is_new_warning(denied));
    }

    #[test]
    fn sensor_chain_status_precedence_disabled_acpi_degraded_and_error() {
        // 1. Disabled
        let (reader, queried) = MockSharedMemoryReader::new(HashMap::new());
        let mut chain = SensorChain::with_readers(Box::new(reader), None);
        let (bundle, status) = chain.poll(false, true, 15.0);
        assert!(bundle.is_none());
        assert_eq!(status, SensorStatus::Disabled);
        assert!(queried.lock().unwrap().is_empty());

        // 2. HWiNFO offline + ACPI fallback enabled with valid zone
        let (reader, _) = MockSharedMemoryReader::new(HashMap::new());
        let acpi = MockAcpiThermalReader {
            readings: vec![AcpiZoneReading {
                instance_name: r"\_TZ.TZ00".to_string(),
                celsius: 52.5,
            }],
        };
        let mut chain = SensorChain::with_readers(Box::new(reader), Some(Box::new(acpi)));
        let (bundle, status) = chain.poll(true, true, 20.0);
        let bundle = bundle.expect("expected ACPI fallback bundle");
        assert_eq!(bundle.cpu_temperature_c, Some(52.5));
        assert_eq!(
            bundle.cpu_temperature_source,
            TemperatureSource::AcpiThermalZone
        );
        assert_eq!(
            status,
            SensorStatus::Running {
                provider: SensorProviderKind::AcpiThermalZone,
                detail: "Using approximate ACPI thermal zone (start HWiNFO64 for exact per-core temperatures)".to_string(),
            }
        );

        // 3. HWiNFO offline + ACPI fallback disabled -> Degraded
        let (bundle, status) = chain.poll(true, false, 20.0);
        assert!(bundle.is_none());
        assert_eq!(
            status,
            SensorStatus::Degraded {
                reason: "HWiNFO64 shared memory is offline. Start HWiNFO64 with Shared Memory Support enabled for CPU temperatures.".to_string(),
            }
        );

        // 4. HWiNFO AccessDenied -> Error (no fallback to Local or ACPI)
        let mut err_responses = HashMap::new();
        err_responses.insert(
            HWINFO_GLOBAL_MAP_NAME.to_string(),
            Err(SharedMemoryError::AccessDenied),
        );
        let (reader, queried) = MockSharedMemoryReader::new(err_responses);
        let acpi = MockAcpiThermalReader {
            readings: vec![AcpiZoneReading {
                instance_name: r"\_TZ.TZ00".to_string(),
                celsius: 52.5,
            }],
        };
        let mut chain = SensorChain::with_readers(Box::new(reader), Some(Box::new(acpi)));
        let (bundle, status) = chain.poll(true, true, 20.0);
        assert!(bundle.is_none());
        assert_eq!(
            status,
            SensorStatus::Error {
                message: "Permission denied while reading HWiNFO64 sensor data.".to_string(),
            }
        );
        assert_eq!(
            queried.lock().unwrap().as_slice(),
            &[HWINFO_GLOBAL_MAP_NAME.to_string()]
        );

        // 4b. HWiNFO OsError / InvalidLayout scrub Win32 jargon from user-facing messages
        for (raw_err, expected_msg) in [
            (
                SharedMemoryError::OsError(
                    "OpenFileMappingW / MapViewOfFile failed (HRESULT 0x80070005)".to_string(),
                ),
                "Unable to read HWiNFO64 sensor data.",
            ),
            (
                SharedMemoryError::InvalidLayout(
                    "SHM header signature mismatch via PDH/ETW Job Object".to_string(),
                ),
                "HWiNFO64 sensor data is unreadable or uses an unsupported layout.",
            ),
        ] {
            let mut responses = HashMap::new();
            responses.insert(HWINFO_GLOBAL_MAP_NAME.to_string(), Err(raw_err));
            let (reader, _) = MockSharedMemoryReader::new(responses);
            let mut chain = SensorChain::with_readers(Box::new(reader), None);
            let (bundle, status) = chain.poll(true, true, 20.0);
            assert!(bundle.is_none());
            match status {
                SensorStatus::Error { message } => {
                    assert_eq!(message, expected_msg);
                    for forbidden in [
                        "OpenFileMappingW",
                        "MapViewOfFile",
                        "HRESULT",
                        "SHM",
                        "PDH",
                        "ETW",
                        "Job Object",
                    ] {
                        assert!(
                            !message.contains(forbidden),
                            "user-facing sensor error leaked jargon '{forbidden}': {message}"
                        );
                    }
                }
                other => panic!("expected SensorStatus::Error, got {other:?}"),
            }
        }

        // 5. HWiNFO GPU-only + ACPI fallback fills missing CPU temperature
        let gpu_only = build_hwinfo_buffer(
            &[TestSensorSpec {
                name_orig: b"GPU [#0]: NVIDIA GeForce RTX 4080",
            }],
            &[TestReadingSpec {
                reading_type: 1,
                sensor_index: 0,
                label_orig: b"GPU Temperature",
                unit: "°C".as_bytes(),
                value: 55.0,
            }],
            0,
            0,
        );
        let mut gpu_responses = HashMap::new();
        gpu_responses.insert(HWINFO_GLOBAL_MAP_NAME.to_string(), Ok(gpu_only));
        let (reader, _) = MockSharedMemoryReader::new(gpu_responses);
        let acpi = MockAcpiThermalReader {
            readings: vec![AcpiZoneReading {
                instance_name: r"\_TZ.TZ00".to_string(),
                celsius: 49.0,
            }],
        };
        let mut chain = SensorChain::with_readers(Box::new(reader), Some(Box::new(acpi)));
        let (bundle, status) = chain.poll(true, true, 25.0);
        let bundle = bundle.expect("expected HWiNFO GPU + ACPI CPU bundle");
        assert_eq!(bundle.gpu_temperature_c, Some(55.0));
        assert_eq!(bundle.cpu_temperature_c, Some(49.0));
        assert_eq!(
            bundle.cpu_temperature_source,
            TemperatureSource::AcpiThermalZone
        );
        assert_eq!(
            status,
            SensorStatus::Running {
                provider: SensorProviderKind::Hwinfo,
                detail: HWINFO_RUNNING_DETAIL.to_string(),
            }
        );
    }

    #[test]
    fn acpi_filter_accepts_plausible_laptop_zone_and_prefers_cpu_tz0() {
        let mut filter = AcpiThermalFilter::new();

        // Preferred TZ0 (48.5°C) beats generic zone (42.0°C)
        let readings = vec![
            AcpiZoneReading {
                instance_name: r"\_TZ.GEN1".to_string(),
                celsius: 42.0,
            },
            AcpiZoneReading {
                instance_name: r"\_TZ.TZ00".to_string(),
                celsius: 48.5,
            },
        ];
        assert_eq!(filter.evaluate(&readings, 25.0), Some(48.5));

        // Preferred CPU/THRM still beats higher generic zone
        let readings_lower_preferred = vec![
            AcpiZoneReading {
                instance_name: r"\_TZ.SYS1".to_string(),
                celsius: 55.0,
            },
            AcpiZoneReading {
                instance_name: r"\_TZ.THRM".to_string(),
                celsius: 47.0,
            },
        ];
        assert_eq!(filter.evaluate(&readings_lower_preferred, 25.0), Some(47.0));

        // Ties among preferred zones break by highest plausible temperature
        let readings_tie_preferred = vec![
            AcpiZoneReading {
                instance_name: r"\_TZ.TZ00".to_string(),
                celsius: 46.0,
            },
            AcpiZoneReading {
                instance_name: r"\_TZ.CPUZ".to_string(),
                celsius: 51.2,
            },
        ];
        assert_eq!(filter.evaluate(&readings_tie_preferred, 25.0), Some(51.2));

        // Ties among generic zones break by highest plausible temperature
        let readings_tie_generic = vec![
            AcpiZoneReading {
                instance_name: r"\_TZ.GEN1".to_string(),
                celsius: 40.0,
            },
            AcpiZoneReading {
                instance_name: r"\_TZ.GEN2".to_string(),
                celsius: 44.5,
            },
        ];
        assert_eq!(filter.evaluate(&readings_tie_generic, 25.0), Some(44.5));
    }

    #[test]
    fn acpi_filter_rejects_classic_desktop_bios_stub_values() {
        let mut filter = AcpiThermalFilter::new();

        let bad_readings = [
            27.85_f32,
            27.70,
            28.00,
            26.85,
            26.70,
            27.00,
            25.85,
            25.70,
            26.00,
            19.9,
            0.0,
            -5.0,
            115.1,
            150.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ];

        for (i, temp) in bad_readings.into_iter().enumerate() {
            let readings = vec![AcpiZoneReading {
                instance_name: format!(r"\_TZ.STUB{i}"),
                celsius: temp,
            }];
            assert_eq!(
                filter.evaluate(&readings, 20.0),
                None,
                "expected temperature {temp:?} to be rejected as stub/out-of-range"
            );
        }

        // Dynamic zone that observes >= 1.5°C variation is accepted even when visiting 27.85°C
        let mut dynamic_filter = AcpiThermalFilter::new();
        let zone = r"\_TZ.TZ00".to_string();
        assert_eq!(
            dynamic_filter.evaluate(
                &[AcpiZoneReading {
                    instance_name: zone.clone(),
                    celsius: 27.85
                }],
                10.0
            ),
            None
        );
        assert_eq!(
            dynamic_filter.evaluate(
                &[AcpiZoneReading {
                    instance_name: zone.clone(),
                    celsius: 29.5
                }],
                50.0
            ),
            Some(29.5)
        );
        assert_eq!(
            dynamic_filter.evaluate(
                &[AcpiZoneReading {
                    instance_name: zone,
                    celsius: 27.85
                }],
                10.0
            ),
            Some(27.85)
        );
    }

    #[test]
    fn acpi_filter_suppresses_frozen_zone_after_30_samples_with_cpu_load_swing() {
        let mut frozen_filter = AcpiThermalFilter::new();
        let frozen_zone = r"\_TZ.TZ00".to_string();

        for sample_idx in 1..=35 {
            let cpu_load = if sample_idx % 2 == 0 { 40.0 } else { 5.0 };
            let result = frozen_filter.evaluate(
                &[AcpiZoneReading {
                    instance_name: frozen_zone.clone(),
                    celsius: 42.0,
                }],
                cpu_load,
            );
            if sample_idx < 30 {
                assert_eq!(
                    result,
                    Some(42.0),
                    "expected sample {sample_idx} before threshold to be accepted"
                );
            } else {
                assert_eq!(
                    result, None,
                    "expected frozen zone sample {sample_idx} (>= 30) to be suppressed"
                );
            }
        }

        // Real dynamic sensor varying 42.0°C -> 45.2°C remains accepted across 35 samples
        let mut live_filter = AcpiThermalFilter::new();
        let live_zone = r"\_TZ.TZ00".to_string();
        for sample_idx in 1..=35 {
            let cpu_load = if sample_idx % 2 == 0 { 40.0 } else { 5.0 };
            let temp = 42.0 + ((sample_idx % 4) as f32) * 1.07;
            let result = live_filter.evaluate(
                &[AcpiZoneReading {
                    instance_name: live_zone.clone(),
                    celsius: temp,
                }],
                cpu_load,
            );
            assert_eq!(
                result,
                Some(temp),
                "expected varying sensor sample {sample_idx} to remain accepted"
            );
        }

        // Steady idle machine (CPU load swing < 15%) is not falsely suppressed
        let mut idle_filter = AcpiThermalFilter::new();
        let idle_zone = r"\_TZ.TZ00".to_string();
        for sample_idx in 1..=35 {
            let cpu_load = if sample_idx % 2 == 0 { 10.0 } else { 5.0 };
            let result = idle_filter.evaluate(
                &[AcpiZoneReading {
                    instance_name: idle_zone.clone(),
                    celsius: 42.0,
                }],
                cpu_load,
            );
            assert_eq!(result, Some(42.0));
        }
    }

    #[test]
    fn apply_sensor_bundle_creates_hwinfo_only_gpu_when_nvml_absent() {
        let bundle = SensorReadingBundle {
            cpu_temperature_c: Some(71.5),
            cpu_temperature_source: TemperatureSource::Hwinfo,
            cpu_core_temperatures_c: vec![65.0, 68.0],
            cpu_power_watts: Some(55.0),
            gpu_name: Some("AMD Radeon RX 7900 XTX".to_string()),
            gpu_temperature_c: Some(62.0),
            gpu_hotspot_c: Some(76.5),
            gpu_power_watts: Some(210.0),
            gpu_fan_percent: Some(45.0),
            gpu_core_clock_mhz: Some(2400),
            gpu_memory_clock_mhz: Some(2500),
            gpu_usage_percent: Some(82.0),
        };

        // Case 1: NVML absent -> creates GpuSource::HwinfoOnly
        let mut cpu = sample_cpu();
        let mut gpu: Option<GpuTelemetry> = None;
        apply_sensor_bundle(&mut cpu, &mut gpu, &bundle);

        assert_eq!(cpu.temperature_c, Some(71.5));
        assert_eq!(cpu.temperature_source, TemperatureSource::Hwinfo);
        assert_eq!(cpu.core_temperatures_c, vec![65.0, 68.0]);
        assert_eq!(cpu.power_watts, Some(55.0));

        let created_gpu = gpu.expect("expected HwinfoOnly GPU to be created");
        assert_eq!(created_gpu.source, GpuSource::HwinfoOnly);
        assert_eq!(created_gpu.name, "AMD Radeon RX 7900 XTX");
        assert_eq!(created_gpu.temperature_c, Some(62.0));
        assert_eq!(created_gpu.hotspot_temperature_c, Some(76.5));
        assert_eq!(created_gpu.power_watts, Some(210.0));
        assert_eq!(created_gpu.fan_speed_percent, Some(45.0));
        assert_eq!(created_gpu.core_clock_mhz, Some(2400));
        assert_eq!(created_gpu.memory_clock_mhz, Some(2500));
        assert_eq!(created_gpu.usage_percent, Some(82.0));

        // Case 2: NVML present -> preserves GpuSource::Nvml and existing fields, enriches missing
        let mut cpu2 = sample_cpu();
        let mut nvml_gpu = Some(GpuTelemetry {
            name: "NVIDIA GeForce RTX 4080".to_string(),
            source: GpuSource::Nvml,
            asleep: false,
            usage_percent: Some(33.0),
            memory_total_bytes: Some(17_179_869_184.0),
            memory_used_bytes: Some(4_294_967_296.0),
            temperature_c: Some(54.0),
            hotspot_temperature_c: None,
            fan_speed_percent: Some(30.0),
            power_watts: None,
            core_clock_mhz: None,
            memory_clock_mhz: Some(11200),
        });
        let bundle = SensorReadingBundle {
            gpu_name: Some("NVIDIA GeForce RTX 4080".to_string()),
            ..bundle
        };
        apply_sensor_bundle(&mut cpu2, &mut nvml_gpu, &bundle);

        let enriched = nvml_gpu.unwrap();
        assert_eq!(enriched.source, GpuSource::Nvml);
        assert_eq!(enriched.name, "NVIDIA GeForce RTX 4080");
        assert_eq!(enriched.usage_percent, Some(33.0));
        assert_eq!(enriched.temperature_c, Some(54.0));
        assert_eq!(enriched.hotspot_temperature_c, Some(76.5));
        assert_eq!(enriched.fan_speed_percent, Some(30.0));
        assert_eq!(enriched.power_watts, Some(210.0));
        assert_eq!(enriched.core_clock_mhz, Some(2400));
        assert_eq!(enriched.memory_clock_mhz, Some(11200));

        // Case 3: NVML GPU asleep -> leftover HWiNFO64 values are not shown as live
        let mut asleep_gpu = Some(GpuTelemetry {
            asleep: true,
            temperature_c: None,
            power_watts: None,
            ..enriched
        });
        apply_sensor_bundle(&mut sample_cpu(), &mut asleep_gpu, &bundle);
        let asleep_gpu = asleep_gpu.unwrap();
        assert_eq!(asleep_gpu.temperature_c, None);
        assert_eq!(asleep_gpu.power_watts, None);
    }

    #[test]
    fn new_live_sensor_chain_polls_cleanly_without_panicking() {
        let mut chain = SensorChain::new_live();
        let (bundle, status) = chain.poll(false, true, 10.0);
        assert!(bundle.is_none());
        assert_eq!(status, SensorStatus::Disabled);

        let (_bundle, _status) = chain.poll(true, true, 10.0);
    }

    proptest! {
        #[test]
        fn proptest_parse_hwinfo_memory_never_panics_on_arbitrary_bytes(
            bytes in prop::collection::vec(any::<u8>(), 0..4096)
        ) {
            let _ = compute_hwinfo_required_len(&bytes);
            if let Ok(bundle) = parse_hwinfo_memory(&bytes) {
                if let Some(t) = bundle.cpu_temperature_c {
                    prop_assert!(t.is_finite());
                }
                for &core_t in &bundle.cpu_core_temperatures_c {
                    prop_assert!(core_t.is_finite());
                }
                if let Some(p) = bundle.cpu_power_watts {
                    prop_assert!(p.is_finite());
                }
                if let Some(t) = bundle.gpu_temperature_c {
                    prop_assert!(t.is_finite());
                }
                if let Some(t) = bundle.gpu_hotspot_c {
                    prop_assert!(t.is_finite());
                }
                if let Some(p) = bundle.gpu_power_watts {
                    prop_assert!(p.is_finite());
                }
                if let Some(f) = bundle.gpu_fan_percent {
                    prop_assert!(f.is_finite());
                }
                if let Some(u) = bundle.gpu_usage_percent {
                    prop_assert!(u.is_finite());
                }
            }
        }

        #[test]
        fn proptest_parse_hwinfo_memory_never_panics_with_valid_signature(
            tail in prop::collection::vec(any::<u8>(), 0..4092)
        ) {
            let mut bytes = Vec::with_capacity(4 + tail.len());
            bytes.extend_from_slice(&HWINFO_SIGNATURE_ACTIVE.to_le_bytes());
            bytes.extend_from_slice(&tail);
            let req_res = compute_hwinfo_required_len(&bytes);
            if let Ok(req_len) = req_res {
                prop_assert!(req_len >= HWINFO_HEADER_MIN_SIZE);
            }
            if let Ok(bundle) = parse_hwinfo_memory(&bytes) {
                prop_assert!(req_res.is_ok(), "valid parsed buffer must have valid required_len");
                if let Ok(req_len) = req_res {
                    prop_assert!(bytes.len() >= req_len);
                }
                if let Some(t) = bundle.cpu_temperature_c {
                    prop_assert!(t.is_finite());
                }
                for &core_t in &bundle.cpu_core_temperatures_c {
                    prop_assert!(core_t.is_finite());
                }
                if let Some(p) = bundle.cpu_power_watts {
                    prop_assert!(p.is_finite());
                }
                if let Some(t) = bundle.gpu_temperature_c {
                    prop_assert!(t.is_finite());
                }
                if let Some(t) = bundle.gpu_hotspot_c {
                    prop_assert!(t.is_finite());
                }
                if let Some(p) = bundle.gpu_power_watts {
                    prop_assert!(p.is_finite());
                }
                if let Some(f) = bundle.gpu_fan_percent {
                    prop_assert!(f.is_finite());
                }
                if let Some(u) = bundle.gpu_usage_percent {
                    prop_assert!(u.is_finite());
                }
            }
        }
    }
}
