use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum TransportProtocol {
    Tcp,
    Udp,
}

impl TransportProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

impl ProcessPriority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::BelowNormal => "below_normal",
            Self::Normal => "normal",
            Self::AboveNormal => "above_normal",
            Self::High => "high",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Idle => "Low",
            Self::BelowNormal => "Below Normal",
            Self::Normal => "Normal",
            Self::AboveNormal => "Above Normal",
            Self::High => "High",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub creation_time: Option<String>,
    pub cpu_tenths: u16,
    pub memory_kb: u32,
    pub io_bytes_per_sec: f64,
    pub priority: Option<ProcessPriority>,
    pub protected: bool,
    pub protected_reason: Option<String>,
    pub access_limited: bool,
    pub tamed: bool,
    pub listening_ports: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PortBinding {
    pub protocol: TransportProtocol,
    pub local_addr: String,
    pub local_port: u16,
    pub state: String,
    pub pid: u32,
    pub process_name: String,
    pub exe_path: Option<String>,
    pub creation_time: Option<String>,
    pub protected: bool,
    pub protected_reason: Option<String>,
    pub access_limited: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ProcessesSnapshot {
    pub processes: Vec<ProcessInfo>,
    pub ports: Vec<PortBinding>,
    pub access_limited_count: u32,
    pub io_ready: bool,
    pub captured_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminateResult {
    pub pid: u32,
    pub process_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TameResult {
    pub target_name: String,
    pub tamed: bool,
    pub applied_count: u32,
    pub skipped_protected_count: u32,
    pub skipped_access_denied_count: u32,
    pub skipped_already_in_state_count: u32,
    pub failed_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LockAppType {
    Unknown,
    MainWindow,
    OtherWindow,
    Service,
    Explorer,
    Console,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileLockHolder {
    pub pid: u32,
    pub process_name: String,
    pub display_name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub creation_time: Option<String>,
    pub app_type: LockAppType,
    pub service_name: Option<String>,
    pub protected: bool,
    pub protected_reason: Option<String>,
    pub access_limited: bool,
    pub tamed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileLockReport {
    pub queried_paths: Vec<String>,
    pub registered_file_count: u32,
    pub discovered_file_count: u32,
    pub truncated: bool,
    pub reparse_skipped_count: u32,
    pub missing_paths: Vec<String>,
    pub has_directory_input: bool,
    pub holders: Vec<FileLockHolder>,
    pub captured_at: String,
}
