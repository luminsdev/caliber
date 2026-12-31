//! Deterministic, false-positive-resistant Live Always-On Boot-Tax attribution engine.
//!
//! Rolls up running process trees using the shared `core/process_tree.rs` 7 `OS_HOST_LAUNCHERS`
//! contract, matches startup entries through a strict 4-tier precedence chain, propagates
//! `access_limited` honestly under Standard User, and deduplicates shared roots.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use crate::core::platform::hygiene::{RawStartupProcess, RawStartupProcessBatch};
use crate::core::platform::strip_verbatim_prefix;
use crate::core::process_tree::{ProcessNode, build_effective_parents};
use crate::modules::hygiene::types::{
    StartupBootTaxSnapshot, StartupEntryFootprint, StartupRootFootprint,
};

/// Windows, shell, and script hosts that run whatever their command line says. Neither the name
/// nor the full path tells which startup entry started one, so they never match an entry.
/// Otherwise an entry that runs `C:\Windows\System32\cmd.exe` would claim every open terminal.
const SHARED_HOSTS: &[&str] = &[
    "explorer.exe",
    "svchost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "rundll32.exe",
    "regsvr32.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "msiexec.exe",
    "dllhost.exe",
    "taskhostw.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "sihost.exe",
    "services.exe",
    "wininit.exe",
    "winlogon.exe",
    "userinit.exe",
];

/// Many apps ship an updater with this name, so only its full path tells which app it belongs to.
const SQUIRREL_UPDATER: &str = "update.exe";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartupMatchHint {
    pub entry_id: String,
    pub package_root_prefix: Option<String>,
    pub exe_path: Option<String>,
    pub install_dir_prefix: Option<String>,
    pub target_exe_name: Option<String>,
    pub exe_name: Option<String>,
}

struct RolledUpRoot {
    root_pid: u32,
    root_name: String,
    root_name_lower: String,
    root_exe_path: Option<String>,
    process_count: u32,
    sum_memory_kb: u64,
    clamped_cpu_tenths: u32,
    access_limited: bool,
}

fn normalize_win_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let stripped = strip_verbatim_prefix(Path::new(trimmed));
    stripped.replace('/', "\\").to_ascii_lowercase()
}

fn normalize_dir_prefix(raw: &str) -> Option<String> {
    let norm = normalize_win_path(raw);
    let trimmed = norm.trim_end_matches('\\');
    if trimmed.is_empty() {
        None
    } else {
        Some(format!("{trimmed}\\"))
    }
}

fn expand_env_vars(raw: &str, env_lookup: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        if let Some(end) = after_start.find('%') {
            let var_name = &after_start[..end];
            if !var_name.is_empty()
                && let Some(val) = env_lookup(var_name)
            {
                out.push_str(&val);
                rest = &after_start[end + 1..];
                continue;
            }
            out.push('%');
            out.push_str(var_name);
            if end == 0 {
                out.push('%');
                rest = &after_start[1..];
            } else {
                // Keep the closing `%` available as a potential start of the next variable.
                rest = &after_start[end..];
            }
        } else {
            out.push('%');
            rest = after_start;
            break;
        }
    }
    out.push_str(rest);
    out
}

fn split_command_exe_and_args(command: &str) -> (String, String) {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }

    if let Some(after_quote) = trimmed.strip_prefix('"') {
        if let Some(close_idx) = after_quote.find('"') {
            let exe = after_quote[..close_idx].trim().to_string();
            let args = after_quote[close_idx + 1..].trim().to_string();
            return (exe, args);
        }
        return (after_quote.trim().to_string(), String::new());
    }

    // Support unquoted Windows paths containing spaces up to `.exe` boundary
    // (e.g., `C:\Program Files\UniKey\UniKeyNT.exe -min`).
    let lower = trimmed.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel_idx) = lower[search_from..].find(".exe") {
        let exe_end = search_from + rel_idx + 4;
        let next_char = trimmed[exe_end..].chars().next();
        if next_char.is_none() || next_char.is_some_and(char::is_whitespace) {
            let exe = trimmed[..exe_end].trim().to_string();
            let args = trimmed[exe_end..].trim().to_string();
            return (exe, args);
        }
        search_from = exe_end;
    }

    match trimmed.find(char::is_whitespace) {
        Some(idx) => (
            trimmed[..idx].trim().to_string(),
            trimmed[idx..].trim().to_string(),
        ),
        None => (trimmed.to_string(), String::new()),
    }
}

fn tokenize_args(args: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;

    for ch in args.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn extract_squirrel_target(args: &str) -> Option<String> {
    let tokens = tokenize_args(args);
    let mut idx = 0;
    let raw_target = loop {
        let token = tokens.get(idx)?;
        if token.eq_ignore_ascii_case("--processStart") {
            break tokens.get(idx + 1)?.as_str();
        }
        if let Some((flag, value)) = token.split_once('=')
            && flag.eq_ignore_ascii_case("--processStart")
            && !value.is_empty()
        {
            break value;
        }
        idx += 1;
    };

    let normalized = raw_target.trim().trim_matches('"').replace('/', "\\");
    let base = normalized.rsplit('\\').next().unwrap_or(&normalized).trim();
    if base.is_empty() {
        return None;
    }
    let lower = base.to_ascii_lowercase();
    if lower.ends_with(".exe") {
        Some(lower)
    } else {
        Some(format!("{lower}.exe"))
    }
}

pub fn parse_command_match_hint(
    entry_id: &str,
    command: &str,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> StartupMatchHint {
    let expanded = expand_env_vars(command, env_lookup);
    let (exe_raw, args) = split_command_exe_and_args(&expanded);
    if exe_raw.is_empty() {
        return StartupMatchHint {
            entry_id: entry_id.to_string(),
            ..Default::default()
        };
    }

    let norm_exe = normalize_win_path(&exe_raw);
    let has_path_context = norm_exe.contains('\\') || norm_exe.contains(':');
    let exe_name = norm_exe
        .rsplit('\\')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let exe_path = has_path_context.then(|| norm_exe.clone());

    let (install_dir_prefix, target_exe_name) = if exe_name.as_deref() == Some(SQUIRREL_UPDATER) {
        let parent_prefix = exe_path
            .as_deref()
            .and_then(|p| p.rsplit_once('\\'))
            .and_then(|(parent, _)| normalize_dir_prefix(parent));
        let target = extract_squirrel_target(&args);
        if parent_prefix.is_some() && target.is_some() {
            (parent_prefix, target)
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    StartupMatchHint {
        entry_id: entry_id.to_string(),
        package_root_prefix: None,
        exe_path,
        install_dir_prefix,
        target_exe_name,
        exe_name,
    }
}

pub fn build_msix_match_hint(
    entry_id: &str,
    package_root_folder: Option<&str>,
) -> StartupMatchHint {
    StartupMatchHint {
        entry_id: entry_id.to_string(),
        package_root_prefix: package_root_folder.and_then(normalize_dir_prefix),
        ..Default::default()
    }
}

pub fn build_folder_match_hint(
    entry_id: &str,
    file_path: &Path,
    resolved_target: Option<&Path>,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> StartupMatchHint {
    if let Some(target) = resolved_target {
        let target_str = target.to_string_lossy();
        if !target_str.trim().is_empty() {
            return parse_command_match_hint(entry_id, &target_str, env_lookup);
        }
    }

    let is_lnk = file_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
    if is_lnk {
        return StartupMatchHint {
            entry_id: entry_id.to_string(),
            ..Default::default()
        };
    }

    let path_str = file_path.to_string_lossy();
    parse_command_match_hint(entry_id, &path_str, env_lookup)
}

fn match_hint_to_roots(hint: &StartupMatchHint, roots: &[RolledUpRoot]) -> Vec<usize> {
    // Tier 1: MSIX PackageRootFolder prefix match.
    if let Some(ref prefix) = hint.package_root_prefix {
        let matched: Vec<usize> = roots
            .iter()
            .enumerate()
            .filter(|(_, root)| {
                root.root_exe_path
                    .as_deref()
                    .is_some_and(|path| path.starts_with(prefix.as_str()))
            })
            .map(|(idx, _)| idx)
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }

    if let Some(ref exe_name) = hint.exe_name
        && SHARED_HOSTS.contains(&exe_name.as_str())
    {
        return Vec::new();
    }

    // Tier 2: Exact executable path match.
    if let Some(ref target_path) = hint.exe_path {
        let matched: Vec<usize> = roots
            .iter()
            .enumerate()
            .filter(|(_, root)| root.root_exe_path.as_deref() == Some(target_path.as_str()))
            .map(|(idx, _)| idx)
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }

    // Tier 3: Squirrel install-dir prefix + `--processStart` target executable match.
    if let Some(ref install_prefix) = hint.install_dir_prefix {
        let matched: Vec<usize> = roots
            .iter()
            .enumerate()
            .filter(|(_, root)| {
                let in_install_dir = root
                    .root_exe_path
                    .as_deref()
                    .is_some_and(|path| path.starts_with(install_prefix.as_str()));
                if !in_install_dir {
                    return false;
                }
                match hint.target_exe_name.as_deref() {
                    Some(target_name) => root.root_name_lower == target_name,
                    None => true,
                }
            })
            .map(|(idx, _)| idx)
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }

    // Tier 4: Basename fallback.
    if let Some(ref exe_name) = hint.exe_name
        && exe_name != SQUIRREL_UPDATER
    {
        return roots
            .iter()
            .enumerate()
            .filter(|(_, root)| root.root_name_lower == *exe_name)
            .map(|(idx, _)| idx)
            .collect();
    }

    Vec::new()
}

pub fn compute_startup_boot_tax(
    hints: &[StartupMatchHint],
    batch: &RawStartupProcessBatch,
    captured_at: String,
) -> StartupBootTaxSnapshot {
    // Deduplicate processes by PID deterministically so output is invariant to process ordering.
    let mut by_pid: BTreeMap<u32, &RawStartupProcess> = BTreeMap::new();
    for proc in &batch.processes {
        by_pid.entry(proc.pid).or_insert(proc);
    }

    let nodes: Vec<ProcessNode<'_>> = by_pid
        .values()
        .map(|p| ProcessNode {
            pid: p.pid,
            parent_pid: p.parent_pid,
            name: &p.name,
            creation_time: p.creation_time,
        })
        .collect();
    let effective_parents = build_effective_parents(&nodes);

    let mut children_by_parent: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut root_pids: Vec<u32> = Vec::new();
    for (&pid, &parent) in &effective_parents {
        match parent {
            Some(ppid) => children_by_parent.entry(ppid).or_default().push(pid),
            None => root_pids.push(pid),
        }
    }

    let mut roots: Vec<RolledUpRoot> = Vec::with_capacity(root_pids.len());
    let mut root_idx_by_pid: HashMap<u32, usize> = HashMap::with_capacity(root_pids.len());

    for root_pid in root_pids {
        let Some(root_proc) = by_pid.get(&root_pid).copied() else {
            continue;
        };

        let mut process_count: u32 = 0;
        let mut sum_memory_kb: u64 = 0;
        let mut sum_cpu_tenths: u32 = 0;
        let mut access_limited = false;

        let mut stack = vec![root_pid];
        while let Some(pid) = stack.pop() {
            if let Some(proc) = by_pid.get(&pid).copied() {
                process_count = process_count.saturating_add(1);
                sum_memory_kb = sum_memory_kb.saturating_add(u64::from(proc.memory_kb));
                sum_cpu_tenths = sum_cpu_tenths.saturating_add(u32::from(proc.cpu_tenths));
                access_limited |= proc.access_limited;
            }
            if let Some(children) = children_by_parent.get(&pid) {
                stack.extend(children.iter().copied());
            }
        }

        let idx = roots.len();
        root_idx_by_pid.insert(root_pid, idx);
        roots.push(RolledUpRoot {
            root_pid,
            root_name: root_proc.name.clone(),
            root_name_lower: root_proc.name.trim().to_ascii_lowercase(),
            root_exe_path: root_proc.exe_path.as_deref().map(normalize_win_path),
            process_count,
            sum_memory_kb,
            clamped_cpu_tenths: sum_cpu_tenths.min(1000),
            access_limited,
        });
    }

    let mut footprints: Vec<StartupEntryFootprint> = Vec::new();
    let mut unique_root_pids: BTreeSet<u32> = BTreeSet::new();

    for hint in hints {
        let matched_indices = match_hint_to_roots(hint, &roots);
        if matched_indices.is_empty() {
            continue;
        }

        let mut matched_pids: Vec<u32> = matched_indices
            .iter()
            .map(|&idx| roots[idx].root_pid)
            .collect();
        matched_pids.sort_unstable();
        matched_pids.dedup();

        let mut primary_idx = matched_indices[0];
        let mut total_processes: u32 = 0;
        let mut total_memory_kb: u64 = 0;
        let mut total_cpu_tenths: u32 = 0;
        let mut access_limited = false;

        for &idx in &matched_indices {
            let root = &roots[idx];
            unique_root_pids.insert(root.root_pid);
            total_processes = total_processes.saturating_add(root.process_count);
            total_memory_kb = total_memory_kb.saturating_add(root.sum_memory_kb);
            total_cpu_tenths = total_cpu_tenths.saturating_add(root.clamped_cpu_tenths);
            access_limited |= root.access_limited;

            let best = &roots[primary_idx];
            if root.sum_memory_kb > best.sum_memory_kb
                || (root.sum_memory_kb == best.sum_memory_kb && root.root_pid < best.root_pid)
            {
                primary_idx = idx;
            }
        }

        let primary = &roots[primary_idx];
        footprints.push(StartupEntryFootprint {
            entry_id: hint.entry_id.clone(),
            primary_pid: primary.root_pid,
            primary_process_name: primary.root_name.clone(),
            matched_root_pids: matched_pids,
            process_count: total_processes,
            memory_bytes: (total_memory_kb.saturating_mul(1024)) as f64,
            cpu_usage_percent: (total_cpu_tenths.min(1000) as f32) / 10.0,
            access_limited,
        });
    }

    footprints.sort_by(|a, b| a.entry_id.cmp(&b.entry_id));

    let unique_roots: Vec<StartupRootFootprint> = unique_root_pids
        .into_iter()
        .filter_map(|pid| root_idx_by_pid.get(&pid).map(|&idx| &roots[idx]))
        .map(|root| StartupRootFootprint {
            pid: root.root_pid,
            memory_bytes: (root.sum_memory_kb.saturating_mul(1024)) as f64,
            cpu_usage_percent: (root.clamped_cpu_tenths.min(1000) as f32) / 10.0,
            access_limited: root.access_limited,
        })
        .collect();

    StartupBootTaxSnapshot {
        cpu_ready: batch.cpu_ready,
        footprints,
        unique_roots,
        captured_at,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use crate::core::platform::hygiene::{RawStartupProcess, RawStartupProcessBatch};

    use super::*;

    fn mock_env(key: &str) -> Option<String> {
        if key.eq_ignore_ascii_case("LOCALAPPDATA") {
            Some(r"C:\Users\Dev\AppData\Local".to_string())
        } else if key.eq_ignore_ascii_case("PROGRAMFILES") {
            Some(r"C:\Program Files".to_string())
        } else {
            None
        }
    }

    fn proc_entry(
        pid: u32,
        parent_pid: Option<u32>,
        name: &str,
        exe_path: Option<&str>,
        cpu_tenths: u16,
        memory_kb: u32,
        access_limited: bool,
    ) -> RawStartupProcess {
        RawStartupProcess {
            pid,
            parent_pid,
            name: name.to_string(),
            creation_time: None,
            exe_path: exe_path.map(str::to_string),
            cpu_tenths,
            memory_kb,
            access_limited,
        }
    }

    #[test]
    fn parse_command_match_hint_handles_quoted_unquoted_env_and_squirrel_process_start() {
        let quoted = parse_command_match_hint(
            "hkcu:myapp",
            r#""C:\Program Files\App\My App.exe" --minimized"#,
            &mock_env,
        );
        assert_eq!(
            quoted.exe_path.as_deref(),
            Some(r"c:\program files\app\my app.exe")
        );
        assert_eq!(quoted.exe_name.as_deref(), Some("my app.exe"));

        let unquoted_spaces = parse_command_match_hint(
            "hkcu:unikey",
            r"C:\Program Files\UniKey\UniKeyNT.exe -min",
            &mock_env,
        );
        assert_eq!(
            unquoted_spaces.exe_path.as_deref(),
            Some(r"c:\program files\unikey\unikeynt.exe")
        );
        assert_eq!(unquoted_spaces.exe_name.as_deref(), Some("unikeynt.exe"));

        let squirrel = parse_command_match_hint(
            "hkcu:discord",
            r"%LOCALAPPDATA%\Discord\Update.exe --processStart Discord.exe",
            &mock_env,
        );
        assert_eq!(
            squirrel.install_dir_prefix.as_deref(),
            Some(r"c:\users\dev\appdata\local\discord\")
        );
        assert_eq!(squirrel.target_exe_name.as_deref(), Some("discord.exe"));
    }

    #[test]
    fn rejects_generic_os_hosts_and_matches_squirrel_precisely() {
        let hints = vec![
            parse_command_match_hint("hkcu:cmdhelper", r"cmd.exe /c start helper.bat", &mock_env),
            parse_command_match_hint(
                "hkcu:discord",
                r"C:\Users\Dev\AppData\Local\Discord\Update.exe --processStart Discord.exe",
                &mock_env,
            ),
        ];

        let batch = RawStartupProcessBatch {
            cpu_ready: true,
            processes: vec![
                proc_entry(
                    100,
                    None,
                    "explorer.exe",
                    Some(r"C:\Windows\explorer.exe"),
                    5,
                    50_000,
                    false,
                ),
                proc_entry(
                    110,
                    Some(100),
                    "cmd.exe",
                    Some(r"C:\Windows\System32\cmd.exe"),
                    1,
                    4_000,
                    false,
                ),
                proc_entry(
                    111,
                    Some(100),
                    "pwsh.exe",
                    Some(r"C:\Program Files\PowerShell\7\pwsh.exe"),
                    2,
                    30_000,
                    false,
                ),
                proc_entry(
                    200,
                    Some(100),
                    "Discord.exe",
                    Some(r"C:\Users\Dev\AppData\Local\Discord\app-1.0.9175\Discord.exe"),
                    15,
                    120_000,
                    false,
                ),
                proc_entry(
                    201,
                    Some(200),
                    "Discord.exe",
                    Some(r"C:\Users\Dev\AppData\Local\Discord\app-1.0.9175\Discord.exe"),
                    10,
                    180_000,
                    false,
                ),
                proc_entry(
                    300,
                    Some(100),
                    "Update.exe",
                    Some(r"C:\Users\Dev\AppData\Local\OtherApp\Update.exe"),
                    20,
                    90_000,
                    false,
                ),
            ],
        };

        let snapshot = compute_startup_boot_tax(&hints, &batch, "2026-12-12T00:00:00Z".into());
        assert_eq!(snapshot.footprints.len(), 1);
        let discord = &snapshot.footprints[0];
        assert_eq!(discord.entry_id, "hkcu:discord");
        assert_eq!(discord.primary_pid, 200);
        assert_eq!(discord.matched_root_pids, vec![200]);
        assert_eq!(discord.process_count, 2);
        assert_eq!(discord.memory_bytes, (300_000_u64 * 1024) as f64);
        assert!((discord.cpu_usage_percent - 2.5).abs() < 0.01);
    }

    #[test]
    fn a_shell_host_named_by_its_full_path_does_not_claim_open_terminals() {
        let cmd = r"C:\Windows\System32\cmd.exe";
        let powershell = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
        let updater = r"C:\Apps\Tool\Update.exe";
        let hints = vec![
            parse_command_match_hint(
                "hkcu:helper",
                r"C:\Windows\System32\cmd.exe /c C:\Tools\helper.bat",
                &mock_env,
            ),
            build_folder_match_hint(
                "folder:script.lnk",
                Path::new(r"C:\Startup\script.lnk"),
                Some(Path::new(powershell)),
                &mock_env,
            ),
            parse_command_match_hint("hkcu:updater", updater, &mock_env),
        ];
        let batch = RawStartupProcessBatch {
            cpu_ready: true,
            processes: vec![
                proc_entry(110, None, "cmd.exe", Some(cmd), 40, 900_000, false),
                proc_entry(
                    120,
                    None,
                    "powershell.exe",
                    Some(powershell),
                    5,
                    80_000,
                    false,
                ),
                proc_entry(130, None, "Update.exe", Some(updater), 1, 9_000, false),
            ],
        };

        let snapshot = compute_startup_boot_tax(&hints, &batch, "2026-12-12T00:00:00Z".into());

        // The full path of an updater names one app, so that entry keeps its reading.
        let matched: Vec<&str> = snapshot
            .footprints
            .iter()
            .map(|footprint| footprint.entry_id.as_str())
            .collect();
        assert_eq!(matched, ["hkcu:updater"]);
        assert_eq!(snapshot.unique_roots.len(), 1);
    }

    #[test]
    fn msix_package_root_prefix_rolls_up_webview_children_via_os_host_launchers() {
        let hints = vec![build_msix_match_hint(
            "msix:msteams_8wekyb3d8bbwe/teamsstartuptask",
            Some(r"C:\Program Files\WindowsApps\MSTeams_26260"),
        )];

        let batch = RawStartupProcessBatch {
            cpu_ready: true,
            processes: vec![
                proc_entry(
                    100,
                    None,
                    "explorer.exe",
                    Some(r"C:\Windows\explorer.exe"),
                    10,
                    80_000,
                    false,
                ),
                proc_entry(
                    200,
                    Some(100),
                    "ms-teams.exe",
                    Some(r"C:\Program Files\WindowsApps\MSTeams_26260\ms-teams.exe"),
                    12,
                    120 * 1024,
                    false,
                ),
                proc_entry(
                    201,
                    Some(200),
                    "msedgewebview2.exe",
                    Some(
                        r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\msedgewebview2.exe",
                    ),
                    8,
                    280 * 1024,
                    false,
                ),
            ],
        };

        let snapshot = compute_startup_boot_tax(&hints, &batch, "2026-12-12T00:00:00Z".into());
        assert_eq!(snapshot.footprints.len(), 1);
        let teams = &snapshot.footprints[0];
        assert_eq!(teams.primary_pid, 200);
        assert_eq!(teams.process_count, 2);
        assert_eq!(teams.memory_bytes, (400_u64 * 1024 * 1024) as f64);
        assert!((teams.cpu_usage_percent - 2.0).abs() < 0.01);
        assert!(!teams.access_limited);
    }

    #[test]
    fn deduplicates_unique_roots_when_two_startup_entries_match_same_process_tree() {
        let pkg_root =
            r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.313.0.0_x64__zpdnekdrzrea0";
        let hints = vec![
            build_msix_match_hint(
                "msix:spotifyab.spotifymusic_zpdnekdrzrea0/spotify",
                Some(pkg_root),
            ),
            build_msix_match_hint(
                "msix:spotifyab.spotifymusic_zpdnekdrzrea0/spotifylauncher",
                Some(pkg_root),
            ),
        ];

        let batch = RawStartupProcessBatch {
            cpu_ready: true,
            processes: vec![proc_entry(
                500,
                None,
                "Spotify.exe",
                Some(
                    r"C:\Program Files\WindowsApps\SpotifyAB.SpotifyMusic_1.313.0.0_x64__zpdnekdrzrea0\Spotify.exe",
                ),
                15,
                300 * 1024,
                false,
            )],
        };

        let snapshot = compute_startup_boot_tax(&hints, &batch, "2026-12-12T00:00:00Z".into());
        assert_eq!(snapshot.footprints.len(), 2);
        assert_eq!(snapshot.footprints[0].matched_root_pids, vec![500]);
        assert_eq!(snapshot.footprints[1].matched_root_pids, vec![500]);
        assert_eq!(snapshot.unique_roots.len(), 1);
        assert_eq!(snapshot.unique_roots[0].pid, 500);
        assert_eq!(
            snapshot.unique_roots[0].memory_bytes,
            (300_u64 * 1024 * 1024) as f64
        );
    }

    #[test]
    fn propagates_access_limited_for_elevated_processes_without_faking_zero() {
        let hints = vec![
            parse_command_match_hint(
                "hklm:securityhealth",
                r"C:\Windows\System32\SecurityHealthSystray.exe",
                &mock_env,
            ),
            parse_command_match_hint("hkcu:mixedapp", r"C:\Apps\MixedApp.exe", &mock_env),
        ];

        let batch = RawStartupProcessBatch {
            cpu_ready: true,
            processes: vec![
                proc_entry(400, None, "SecurityHealthSystray.exe", None, 0, 0, true),
                proc_entry(
                    500,
                    None,
                    "MixedApp.exe",
                    Some(r"C:\Apps\MixedApp.exe"),
                    5,
                    100 * 1024,
                    false,
                ),
                proc_entry(501, Some(500), "MixedHelper.exe", None, 0, 0, true),
            ],
        };

        let snapshot = compute_startup_boot_tax(&hints, &batch, "2026-12-12T00:00:00Z".into());
        let sec = snapshot
            .footprints
            .iter()
            .find(|f| f.entry_id == "hklm:securityhealth")
            .unwrap();
        assert!(sec.access_limited);
        assert_eq!(sec.memory_bytes, 0.0);
        assert!(
            snapshot
                .unique_roots
                .iter()
                .find(|r| r.pid == 400)
                .unwrap()
                .access_limited
        );

        let mixed = snapshot
            .footprints
            .iter()
            .find(|f| f.entry_id == "hkcu:mixedapp")
            .unwrap();
        assert!(mixed.access_limited);
        assert_eq!(mixed.memory_bytes, (100_u64 * 1024 * 1024) as f64);
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: None,
            cases: 64,
            ..ProptestConfig::default()
        })]

        #[test]
        fn boot_tax_rollup_is_process_order_invariant(
            perm in Just(vec![0_usize, 1, 2, 3, 4]).prop_shuffle(),
        ) {
            let hints = vec![
                build_msix_match_hint("msix:app_pub/task", Some(r"C:\Program Files\WindowsApps\App_1")),
                parse_command_match_hint("hkcu:tool", r"C:\Tools\Tool.exe", &mock_env),
            ];
            let base = vec![
                proc_entry(10, None, "explorer.exe", Some(r"C:\Windows\explorer.exe"), 2, 40_000, false),
                proc_entry(20, Some(10), "App.exe", Some(r"C:\Program Files\WindowsApps\App_1\App.exe"), 10, 100_000, false),
                proc_entry(21, Some(20), "AppChild.exe", Some(r"C:\Windows\System32\child.exe"), 5, 50_000, false),
                proc_entry(30, Some(10), "Tool.exe", Some(r"C:\Tools\Tool.exe"), 4, 25_000, false),
                proc_entry(31, Some(30), "ToolWorker.exe", Some(r"C:\Tools\ToolWorker.exe"), 6, 15_000, false),
            ];
            let shuffled: Vec<RawStartupProcess> = perm.into_iter().map(|i| base[i].clone()).collect();

            let s1 = compute_startup_boot_tax(
                &hints,
                &RawStartupProcessBatch { cpu_ready: true, processes: base },
                "2026-12-12T00:00:00Z".into(),
            );
            let s2 = compute_startup_boot_tax(
                &hints,
                &RawStartupProcessBatch { cpu_ready: true, processes: shuffled },
                "2026-12-12T00:00:00Z".into(),
            );

            prop_assert_eq!(s1.footprints.len(), 2);
            prop_assert_eq!(s1, s2);
        }
    }
}
