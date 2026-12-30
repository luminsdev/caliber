//! Isolated Win32 Registry Run keys, StartupApproved, and MSIX AppModel startup FFI adapter.

#![allow(
    unsafe_code,
    reason = "Isolated Win32 Registry and Shell indirect-string FFI adapter for hygiene"
)]

use std::collections::HashMap;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_DWORD,
    REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_QWORD, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::core::{PCWSTR, PWSTR};

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::to_wide_null;

use super::{
    DEFAULT_DATA_BUF_BYTES, DEFAULT_NAME_BUF_UNITS, MAX_REG_DATA_BUF_BYTES, MAX_REG_NAME_BUF_UNITS,
    RawMsixStartupTask, RawMsixStateValue, RawRegistryStartupEntry, StartupApprovedScope,
    StartupSource, compare_msix_package_full_names, decode_reg_string, grow_reg_enum_buffers,
    indirect_resource_spec, package_family_from_full_name,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_WOW64_SUBKEY: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const STARTUP_APPROVED_RUN32_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32";
const STARTUP_APPROVED_FOLDER_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const MSIX_REPO_PACKAGES_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
const MSIX_SYSTEM_APP_DATA_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const MAX_ENUM_ENTRIES: u32 = 512;
const MAX_MSIX_PACKAGES: u32 = 1024;
const MAX_MSIX_TASKS_PER_PACKAGE: u32 = 32;
const MAX_MORE_DATA_RETRIES: usize = 10;

struct HKeyGuard(HKEY);

impl Drop for HKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was opened via `RegOpenKeyExW` and is closed once on drop.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

fn open_hkcu_run_write(action_label: &str) -> Result<HKeyGuard, AppError> {
    let wide_subkey = to_wide_null(RUN_SUBKEY);
    let mut hkey = HKEY::default();
    // A new Windows profile may not have the key yet.
    // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens or creates the current user's Run key
    // with `KEY_SET_VALUE`.
    let open_res = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            format!("Failed to open current-user Startup registry key for {action_label}."),
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }
    Ok(HKeyGuard(hkey))
}

fn enumerate_run_key(
    root: HKEY,
    subkey: &str,
    source: StartupSource,
    location_label: &str,
    out: &mut Vec<RawRegistryStartupEntry>,
) -> Result<(), AppError> {
    let wide_subkey = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is NUL-terminated UTF-16; `hkey` receives the opened handle on success.
    let open_res = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
        return Ok(());
    }
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            format!("Failed to open startup key '{location_label}'"),
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }

    let guard = HKeyGuard(hkey);

    let mut max_value_name_len: u32 = 0;
    let mut max_value_data_len: u32 = 0;
    // SAFETY: `guard.0` is an open `KEY_READ` handle; output pointers are valid stack locals.
    let info_res = unsafe {
        RegQueryInfoKeyW(
            guard.0,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut max_value_name_len),
            Some(&mut max_value_data_len),
            None,
            None,
        )
    };

    let initial_name_cap = if info_res == ERROR_SUCCESS {
        (max_value_name_len as usize)
            .saturating_add(1)
            .clamp(DEFAULT_NAME_BUF_UNITS, MAX_REG_NAME_BUF_UNITS)
    } else {
        DEFAULT_NAME_BUF_UNITS
    };
    let initial_data_cap = if info_res == ERROR_SUCCESS {
        (max_value_data_len as usize)
            .saturating_add(2)
            .clamp(DEFAULT_DATA_BUF_BYTES, MAX_REG_DATA_BUF_BYTES)
    } else {
        DEFAULT_DATA_BUF_BYTES
    };

    let mut name_buf = vec![0_u16; initial_name_cap];
    let mut data_buf = vec![0_u8; initial_data_cap];

    for index in 0..MAX_ENUM_ENTRIES {
        let mut status = ERROR_SUCCESS;
        let mut name_len: u32 = 0;
        let mut value_type: u32 = 0;
        let mut data_len: u32 = 0;

        for _attempt in 0..=MAX_MORE_DATA_RETRIES {
            name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
            value_type = 0;
            data_len = u32::try_from(data_buf.len()).unwrap_or(u32::MAX);

            // SAFETY: Buffers and length pointers are valid for the duration of `RegEnumValueW`.
            status = unsafe {
                RegEnumValueW(
                    guard.0,
                    index,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut value_type),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };

            if status == ERROR_MORE_DATA {
                if !grow_reg_enum_buffers(&mut name_buf, &mut data_buf, data_len) {
                    break;
                }
                continue;
            }
            break;
        }

        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != ERROR_SUCCESS {
            continue;
        }

        let reg_type = REG_VALUE_TYPE(value_type);
        if reg_type != REG_SZ && reg_type != REG_EXPAND_SZ {
            continue;
        }

        let name_units = (name_len as usize).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..name_units]);
        // Skip only the unnamed `(Default)` value; preserve whitespace-only value names.
        if name.is_empty() {
            continue;
        }
        let data_bytes = (data_len as usize).min(data_buf.len());
        let command = decode_reg_string(&data_buf[..data_bytes]);

        out.push(RawRegistryStartupEntry {
            source,
            name,
            command,
            location: location_label.to_string(),
            expand_env: reg_type == REG_EXPAND_SZ,
        });
    }

    Ok(())
}

fn startup_approved_key_location(scope: StartupApprovedScope) -> (HKEY, &'static str) {
    match scope {
        StartupApprovedScope::HkcuRun => (HKEY_CURRENT_USER, STARTUP_APPROVED_RUN_SUBKEY),
        StartupApprovedScope::HkcuStartupFolder => {
            (HKEY_CURRENT_USER, STARTUP_APPROVED_FOLDER_SUBKEY)
        }
        StartupApprovedScope::HklmRun => (HKEY_LOCAL_MACHINE, STARTUP_APPROVED_RUN_SUBKEY),
        StartupApprovedScope::HklmRun32 => (HKEY_LOCAL_MACHINE, STARTUP_APPROVED_RUN32_SUBKEY),
        StartupApprovedScope::HklmStartupFolder => {
            (HKEY_LOCAL_MACHINE, STARTUP_APPROVED_FOLDER_SUBKEY)
        }
    }
}

fn validate_registry_key_segment(segment: &str, label: &str) -> Result<(), AppError> {
    if segment.is_empty()
        || segment.contains('\\')
        || segment.contains('/')
        || segment.contains('\0')
    {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            format!("Invalid startup {label}."),
        ));
    }
    Ok(())
}

fn enumerate_subkey_names(
    root: HKEY,
    subkey: &str,
    max_entries: u32,
) -> Result<Vec<String>, AppError> {
    let wide_subkey = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens key read-only.
    let open_res = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
        return Ok(Vec::new());
    }
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to open Windows startup registry key.",
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }
    let guard = HKeyGuard(hkey);

    let mut names = Vec::new();
    let mut name_buf = vec![0_u16; DEFAULT_NAME_BUF_UNITS];

    for index in 0..max_entries {
        let mut status = ERROR_SUCCESS;
        let mut name_len: u32 = 0;

        for _attempt in 0..=MAX_MORE_DATA_RETRIES {
            name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
            // SAFETY: `guard.0` is an open `KEY_READ` handle and `name_buf` is writable for `name_len` code units.
            status = unsafe {
                RegEnumKeyExW(
                    guard.0,
                    index,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if status == ERROR_MORE_DATA {
                if name_buf.len() >= MAX_REG_NAME_BUF_UNITS {
                    break;
                }
                let next = name_buf.len().saturating_mul(2).min(MAX_REG_NAME_BUF_UNITS);
                name_buf.resize(next, 0);
                continue;
            }
            break;
        }

        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != ERROR_SUCCESS {
            continue;
        }
        let units = (name_len as usize).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..units]);
        if !name.is_empty() {
            names.push(name);
        }
    }

    Ok(names)
}

fn query_reg_string_value(hkey: HKEY, value_name: &str) -> Option<String> {
    let wide_name = to_wide_null(value_name);
    let mut value_type = REG_VALUE_TYPE::default();
    let mut data_len: u32 = 0;
    // SAFETY: `hkey` is an open `KEY_READ` handle; first call probes required byte size.
    let probe = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            None,
            Some(&mut data_len),
        )
    };
    if probe != ERROR_SUCCESS || data_len == 0 {
        return None;
    }
    if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
        return None;
    }
    let len = (data_len as usize).min(MAX_REG_DATA_BUF_BYTES);
    let mut buf = vec![0_u8; len];
    let mut out_len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: `buf` is writable for `out_len` bytes.
    let read_res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            Some(buf.as_mut_ptr()),
            Some(&mut out_len),
        )
    };
    if read_res != ERROR_SUCCESS {
        return None;
    }
    let actual = (out_len as usize).min(buf.len());
    let decoded = decode_reg_string(&buf[..actual]);
    let trimmed = decoded.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn query_msix_state_from_handle(hkey: HKEY) -> Option<RawMsixStateValue> {
    let wide_name = to_wide_null("State");
    let mut value_type = REG_VALUE_TYPE::default();
    let mut data_buf = [0_u8; 16];
    let mut data_len = u32::try_from(data_buf.len()).unwrap_or(16);
    // SAFETY: `hkey` is an open `KEY_READ` handle and `data_buf` is a valid stack buffer.
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            None,
            Some(&mut value_type),
            Some(data_buf.as_mut_ptr()),
            Some(&mut data_len),
        )
    };
    if res == ERROR_FILE_NOT_FOUND {
        return None;
    }
    if res == ERROR_MORE_DATA {
        return Some(RawMsixStateValue::Other);
    }
    if res != ERROR_SUCCESS {
        return None;
    }
    if value_type == REG_DWORD && data_len == 4 {
        let val = u32::from_le_bytes([data_buf[0], data_buf[1], data_buf[2], data_buf[3]]);
        Some(RawMsixStateValue::Dword(val))
    } else {
        Some(RawMsixStateValue::Other)
    }
}

fn resolve_indirect_string(spec: &str) -> Option<String> {
    let wide_spec = to_wide_null(spec);
    let mut out_buf = [0_u16; 256];
    // SAFETY: `wide_spec` is NUL-terminated UTF-16 and `out_buf` is a bounded 256-unit writable slice.
    unsafe { SHLoadIndirectString(PCWSTR(wide_spec.as_ptr()), &mut out_buf, None) }.ok()?;
    let end = out_buf
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(out_buf.len());
    let resolved = String::from_utf16_lossy(&out_buf[..end]);
    let trimmed = resolved.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

struct InstalledPackageMeta {
    package_full_name: String,
    display_name: Option<String>,
    package_root_folder: Option<String>,
}

pub(super) fn list_registry_run_entries() -> Result<Vec<RawRegistryStartupEntry>, AppError> {
    let mut entries = Vec::new();
    enumerate_run_key(
        HKEY_CURRENT_USER,
        RUN_SUBKEY,
        StartupSource::HkcuRun,
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
        &mut entries,
    )?;
    enumerate_run_key(
        HKEY_LOCAL_MACHINE,
        RUN_SUBKEY,
        StartupSource::HklmRun,
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run",
        &mut entries,
    )?;
    enumerate_run_key(
        HKEY_LOCAL_MACHINE,
        RUN_WOW64_SUBKEY,
        StartupSource::HklmRunWow64,
        r"HKLM\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        &mut entries,
    )?;
    Ok(entries)
}

pub(super) fn set_hkcu_run_value(
    name: &str,
    command: &str,
    expand_env: bool,
) -> Result<(), AppError> {
    let guard = open_hkcu_run_write("writing")?;

    let wide_name = to_wide_null(name);
    let wide_val = to_wide_null(command);
    let byte_slice: &[u8] = {
        // SAFETY: `wide_val` is a valid contiguous `Vec<u16>`, and `u8` has alignment 1.
        unsafe {
            std::slice::from_raw_parts(
                wide_val.as_ptr().cast::<u8>(),
                wide_val.len() * std::mem::size_of::<u16>(),
            )
        }
    };

    let value_type = if expand_env { REG_EXPAND_SZ } else { REG_SZ };

    // SAFETY: `guard.0` is an open HKCU key; `wide_name` and `byte_slice` are valid UTF-16 buffers.
    let set_res = unsafe {
        RegSetValueExW(
            guard.0,
            PCWSTR(wide_name.as_ptr()),
            Some(0),
            value_type,
            Some(byte_slice),
        )
    };
    if set_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            format!("Failed to save startup entry '{name}'."),
        )
        .with_detail(format!("win32_error={}", set_res.0)));
    }
    Ok(())
}

pub(super) fn delete_hkcu_run_value(name: &str) -> Result<(), AppError> {
    let guard = open_hkcu_run_write("editing")?;

    let wide_name = to_wide_null(name);
    // SAFETY: `guard.0` is open for `KEY_SET_VALUE` and `wide_name` is NUL-terminated UTF-16.
    let del_res = unsafe { RegDeleteValueW(guard.0, PCWSTR(wide_name.as_ptr())) };
    if del_res == ERROR_FILE_NOT_FOUND {
        return Err(AppError::user(
            ErrorCode::RegistryError,
            format!("Startup entry '{name}' was not found."),
        )
        .with_detail(format!("win32_error={}", del_res.0)));
    }
    if del_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            format!("Failed to remove startup entry '{name}'."),
        )
        .with_detail(format!("win32_error={}", del_res.0)));
    }
    Ok(())
}

pub(super) fn read_startup_approved(
    scope: StartupApprovedScope,
) -> Result<HashMap<String, Vec<u8>>, AppError> {
    let (root, subkey) = startup_approved_key_location(scope);
    let wide_subkey = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens StartupApproved key read-only.
    let open_res = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_res == ERROR_FILE_NOT_FOUND || open_res == ERROR_ACCESS_DENIED {
        return Ok(HashMap::new());
    }
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to read Windows startup approval state.",
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }
    let guard = HKeyGuard(hkey);

    let mut map = HashMap::new();
    let mut name_buf = vec![0_u16; DEFAULT_NAME_BUF_UNITS];
    let mut data_buf = vec![0_u8; 64];

    for index in 0..MAX_ENUM_ENTRIES {
        let mut status = ERROR_SUCCESS;
        let mut name_len: u32 = 0;
        let mut value_type: u32 = 0;
        let mut data_len: u32 = 0;

        for _attempt in 0..=MAX_MORE_DATA_RETRIES {
            name_len = u32::try_from(name_buf.len()).unwrap_or(u32::MAX);
            value_type = 0;
            data_len = u32::try_from(data_buf.len()).unwrap_or(u32::MAX);

            // SAFETY: Buffers and length pointers are valid for the duration of `RegEnumValueW`.
            status = unsafe {
                RegEnumValueW(
                    guard.0,
                    index,
                    Some(PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    Some(&mut value_type),
                    Some(data_buf.as_mut_ptr()),
                    Some(&mut data_len),
                )
            };

            if status == ERROR_MORE_DATA {
                if !grow_reg_enum_buffers(&mut name_buf, &mut data_buf, data_len) {
                    break;
                }
                continue;
            }
            break;
        }

        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        if status != ERROR_SUCCESS || REG_VALUE_TYPE(value_type) != REG_BINARY {
            continue;
        }

        let name_units = (name_len as usize).min(name_buf.len());
        let name = String::from_utf16_lossy(&name_buf[..name_units]);
        if name.is_empty() {
            continue;
        }
        let actual_len = (data_len as usize).min(data_buf.len());
        map.insert(name.to_ascii_lowercase(), data_buf[..actual_len].to_vec());
    }

    Ok(map)
}

pub(super) fn write_hkcu_startup_approved(
    scope: StartupApprovedScope,
    value_name: &str,
    bytes: &[u8],
) -> Result<(), AppError> {
    let subkey = match scope {
        StartupApprovedScope::HkcuRun => STARTUP_APPROVED_RUN_SUBKEY,
        StartupApprovedScope::HkcuStartupFolder => STARTUP_APPROVED_FOLDER_SUBKEY,
        StartupApprovedScope::HklmRun
        | StartupApprovedScope::HklmRun32
        | StartupApprovedScope::HklmStartupFolder => {
            return Err(AppError::permission(
                "System-wide startup entries cannot be modified in Standard User mode.",
            ));
        }
    };

    let wide_subkey = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens or creates the current user's
    // StartupApproved subkey with `KEY_SET_VALUE`.
    let create_res = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if create_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to open current-user Startup approval registry key.",
        )
        .with_detail(format!("win32_error={}", create_res.0)));
    }
    let guard = HKeyGuard(hkey);

    let wide_name = to_wide_null(value_name);
    // SAFETY: `guard.0` is an open HKCU key; `wide_name` is NUL-terminated UTF-16 and
    // `bytes` is a valid `REG_BINARY` slice.
    let set_res = unsafe {
        RegSetValueExW(
            guard.0,
            PCWSTR(wide_name.as_ptr()),
            Some(0),
            REG_BINARY,
            Some(bytes),
        )
    };
    if set_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            format!("Failed to update startup approval state for '{value_name}'."),
        )
        .with_detail(format!("win32_error={}", set_res.0)));
    }
    Ok(())
}

pub(super) fn delete_hkcu_startup_approved(
    scope: StartupApprovedScope,
    value_name: &str,
) -> Result<(), AppError> {
    let subkey = match scope {
        StartupApprovedScope::HkcuRun => STARTUP_APPROVED_RUN_SUBKEY,
        StartupApprovedScope::HkcuStartupFolder => STARTUP_APPROVED_FOLDER_SUBKEY,
        StartupApprovedScope::HklmRun
        | StartupApprovedScope::HklmRun32
        | StartupApprovedScope::HklmStartupFolder => {
            return Err(AppError::permission(
                "System-wide startup entries cannot be modified in Standard User mode.",
            ));
        }
    };

    let wide_subkey = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is NUL-terminated UTF-16; opens current user's StartupApproved key.
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_res == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to open current-user Startup approval registry key.",
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }
    let guard = HKeyGuard(hkey);

    let wide_name = to_wide_null(value_name);
    // SAFETY: `guard.0` is open with `KEY_SET_VALUE` and `wide_name` is NUL-terminated UTF-16.
    let del_res = unsafe { RegDeleteValueW(guard.0, PCWSTR(wide_name.as_ptr())) };
    if del_res == ERROR_SUCCESS || del_res == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(AppError::internal(
            ErrorCode::RegistryError,
            format!("Failed to remove startup approval state for '{value_name}'."),
        )
        .with_detail(format!("win32_error={}", del_res.0)))
    }
}

pub(super) fn list_msix_startup_tasks() -> Result<Vec<RawMsixStartupTask>, AppError> {
    let package_names = enumerate_subkey_names(
        HKEY_CURRENT_USER,
        MSIX_REPO_PACKAGES_SUBKEY,
        MAX_MSIX_PACKAGES,
    )?;

    let mut installed: HashMap<String, InstalledPackageMeta> = HashMap::new();
    for full_name in package_names {
        let Some(family) = package_family_from_full_name(&full_name) else {
            continue;
        };
        let family_key = family.to_ascii_lowercase();
        if let Some(existing) = installed.get(&family_key)
            && compare_msix_package_full_names(&existing.package_full_name, &full_name)
                != std::cmp::Ordering::Less
        {
            continue;
        }

        let pkg_subkey = format!(r"{MSIX_REPO_PACKAGES_SUBKEY}\{full_name}");
        let wide_pkg = to_wide_null(&pkg_subkey);
        let mut pkg_hkey = HKEY::default();
        // SAFETY: `wide_pkg` is NUL-terminated UTF-16; opens package metadata key read-only.
        let open_res = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(wide_pkg.as_ptr()),
                Some(0),
                KEY_READ,
                &mut pkg_hkey,
            )
        };
        let (display_name, package_root_folder) = if open_res == ERROR_SUCCESS {
            let pkg_guard = HKeyGuard(pkg_hkey);
            (
                query_reg_string_value(pkg_guard.0, "DisplayName"),
                query_reg_string_value(pkg_guard.0, "PackageRootFolder"),
            )
        } else {
            (None, None)
        };

        installed.insert(
            family_key,
            InstalledPackageMeta {
                package_full_name: full_name,
                display_name,
                package_root_folder,
            },
        );
    }

    let system_app_families = enumerate_subkey_names(
        HKEY_CURRENT_USER,
        MSIX_SYSTEM_APP_DATA_SUBKEY,
        MAX_MSIX_PACKAGES,
    )?;

    let mut tasks = Vec::new();
    for family in system_app_families {
        let family_key = family.to_ascii_lowercase();
        let Some(meta) = installed.get(&family_key) else {
            continue;
        };

        let family_subkey = format!(r"{MSIX_SYSTEM_APP_DATA_SUBKEY}\{family}");
        let task_ids = enumerate_subkey_names(
            HKEY_CURRENT_USER,
            &family_subkey,
            MAX_MSIX_TASKS_PER_PACKAGE,
        )?;

        for task_id in task_ids {
            let task_subkey = format!(r"{family_subkey}\{task_id}");
            let wide_task = to_wide_null(&task_subkey);
            let mut task_hkey = HKEY::default();
            // SAFETY: `wide_task` is NUL-terminated UTF-16; opens task subkey read-only.
            let open_res = unsafe {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(wide_task.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut task_hkey,
                )
            };
            if open_res != ERROR_SUCCESS {
                continue;
            }
            let task_guard = HKeyGuard(task_hkey);
            let Some(state) = query_msix_state_from_handle(task_guard.0) else {
                continue;
            };

            let resolved_display_name = meta.display_name.as_deref().and_then(|raw_name| {
                if raw_name.starts_with("ms-resource:") || raw_name.starts_with("@{") {
                    let spec = indirect_resource_spec(&meta.package_full_name, raw_name);
                    resolve_indirect_string(&spec)
                } else {
                    Some(raw_name.to_string())
                }
            });

            tasks.push(RawMsixStartupTask {
                package_family_name: family.clone(),
                task_id,
                state,
                package_full_name: Some(meta.package_full_name.clone()),
                display_name: resolved_display_name,
                package_root_folder: meta.package_root_folder.clone(),
            });
        }
    }

    Ok(tasks)
}

pub(super) fn read_msix_startup_state(
    package_family_name: &str,
    task_id: &str,
) -> Result<Option<RawMsixStateValue>, AppError> {
    validate_registry_key_segment(package_family_name, "package family name")?;
    validate_registry_key_segment(task_id, "task identifier")?;

    let subkey = format!(r"{MSIX_SYSTEM_APP_DATA_SUBKEY}\{package_family_name}\{task_id}");
    let wide_subkey = to_wide_null(&subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is validated and NUL-terminated UTF-16; opens read-only.
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_res == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if open_res == ERROR_ACCESS_DENIED {
        return Err(AppError::permission(
            "Access denied reading Windows App startup state.",
        ));
    }
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to read Windows App startup state.",
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }
    let guard = HKeyGuard(hkey);
    Ok(query_msix_state_from_handle(guard.0))
}

pub(super) fn write_msix_startup_state(
    package_family_name: &str,
    task_id: &str,
    state: u32,
    last_disabled_unix_secs: Option<u64>,
    user_enabled_once: Option<u32>,
) -> Result<(), AppError> {
    validate_registry_key_segment(package_family_name, "package family name")?;
    validate_registry_key_segment(task_id, "task identifier")?;

    let subkey = format!(r"{MSIX_SYSTEM_APP_DATA_SUBKEY}\{package_family_name}\{task_id}");
    let wide_subkey = to_wide_null(&subkey);
    let mut hkey = HKEY::default();
    // SAFETY: `wide_subkey` is validated and NUL-terminated UTF-16; opens existing task key for writing.
    let open_res = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_res == ERROR_ACCESS_DENIED {
        return Err(AppError::permission(
            "Windows denied modifying this app's startup state. Manage it in Windows Startup Settings.",
        ));
    }
    if open_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to open Windows App startup state for writing.",
        )
        .with_detail(format!("win32_error={}", open_res.0)));
    }
    let guard = HKeyGuard(hkey);

    let state_bytes = state.to_le_bytes();
    let wide_state = to_wide_null("State");
    // SAFETY: `guard.0` is open with `KEY_SET_VALUE`; `state_bytes` is a 4-byte `REG_DWORD`.
    let state_res = unsafe {
        RegSetValueExW(
            guard.0,
            PCWSTR(wide_state.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&state_bytes),
        )
    };
    if state_res != ERROR_SUCCESS {
        return Err(AppError::internal(
            ErrorCode::RegistryError,
            "Failed to update Windows App startup state.",
        )
        .with_detail(format!("win32_error={}", state_res.0)));
    }

    if let Some(ts_secs) = last_disabled_unix_secs {
        let qword_bytes = ts_secs.to_le_bytes();
        let wide_ts = to_wide_null("LastDisabledTime");
        // SAFETY: `guard.0` is open with `KEY_SET_VALUE`; `qword_bytes` is an 8-byte `REG_QWORD`.
        let ts_res = unsafe {
            RegSetValueExW(
                guard.0,
                PCWSTR(wide_ts.as_ptr()),
                Some(0),
                REG_QWORD,
                Some(&qword_bytes),
            )
        };
        if ts_res != ERROR_SUCCESS {
            tracing::warn!(
                package = package_family_name,
                task = task_id,
                win32_error = ts_res.0,
                "Failed to update MSIX LastDisabledTime value"
            );
        }
    }

    if let Some(flag) = user_enabled_once {
        let flag_bytes = flag.to_le_bytes();
        let wide_flag = to_wide_null("UserEnabledStartupOnce");
        // SAFETY: `guard.0` is open with `KEY_SET_VALUE`; `flag_bytes` is a 4-byte `REG_DWORD`.
        let flag_res = unsafe {
            RegSetValueExW(
                guard.0,
                PCWSTR(wide_flag.as_ptr()),
                Some(0),
                REG_DWORD,
                Some(&flag_bytes),
            )
        };
        if flag_res != ERROR_SUCCESS {
            tracing::warn!(
                package = package_family_name,
                task = task_id,
                win32_error = flag_res.0,
                "Failed to update MSIX UserEnabledStartupOnce value"
            );
        }
    }

    Ok(())
}
