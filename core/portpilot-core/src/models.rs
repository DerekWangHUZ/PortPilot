use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PortProtocol {
    Mixed,
    Http,
    Socks,
}

impl Default for PortProtocol {
    fn default() -> Self {
        Self::Mixed
    }
}

impl PortProtocol {
    pub fn as_mihomo_type(&self) -> &'static str {
        match self {
            Self::Mixed => "mixed",
            Self::Http => "http",
            Self::Socks => "socks",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PortRouteMode {
    /// Pin this port to a dedicated PortPilot-{port} select group (bypass global rules).
    FixedNode,
    /// Omit listener.proxy so traffic entering this port follows Clash rules.
    FollowRules,
}

impl Default for PortRouteMode {
    fn default() -> Self {
        Self::FixedNode
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortMapping {
    pub id: String,
    pub name: String,
    pub port: u16,
    #[serde(default)]
    pub protocol: PortProtocol,
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub route_mode: PortRouteMode,
    #[serde(default)]
    pub selected_node: String,
    #[serde(default)]
    pub udp: bool,
    #[serde(default)]
    pub auth_username: Option<String>,
    #[serde(default)]
    pub auth_password: Option<String>,
    #[serde(default)]
    pub last_delay_ms: Option<u32>,
    #[serde(default)]
    pub last_tested_at: Option<String>,
}

fn default_listen() -> String {
    "127.0.0.1".to_string()
}

fn default_true() -> bool {
    true
}

impl PortMapping {
    pub fn listener_name(&self) -> String {
        format!("portpilot-{}", self.port)
    }

    pub fn group_name(&self) -> String {
        format!("PortPilot-{}", self.port)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PortRuntimeStatus {
    pub id: String,
    pub port: u16,
    pub listening: bool,
    pub owned_by_mihomo: bool,
    pub conflict_pid: Option<u32>,
    pub conflict_process: Option<String>,
    pub live_selected_node: Option<String>,
    pub node_missing: bool,
    pub drift_detected: bool,
    pub status_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortWithStatus {
    pub mapping: PortMapping,
    pub runtime: PortRuntimeStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyNodeInfo {
    pub name: String,
    pub proxy_type: String,
    pub udp: bool,
    pub delay_ms: Option<u32>,
    pub alive: bool,
    pub is_group: bool,
    pub hidden: bool,
    pub now: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleEntry {
    pub index: usize,
    pub rule_type: String,
    pub payload: String,
    pub proxy: String,
    pub hit_count: u64,
    pub miss_count: u64,
    pub disabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ConnectionMetadata {
    #[serde(default)]
    pub network: String,
    #[serde(default, rename = "type")]
    pub conn_type: String,
    #[serde(default, rename = "sourceIP")]
    pub source_ip: String,
    #[serde(default, rename = "destinationIP")]
    pub destination_ip: String,
    #[serde(default, rename = "sourcePort")]
    pub source_port: String,
    #[serde(default, rename = "destinationPort")]
    pub destination_port: String,
    #[serde(default, rename = "inboundName")]
    pub inbound_name: String,
    #[serde(default, rename = "inboundPort")]
    pub inbound_port: String,
    #[serde(default)]
    pub host: String,
    #[serde(default, rename = "process")]
    pub process: String,
    #[serde(default, rename = "processPath")]
    pub process_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionItem {
    pub id: String,
    pub metadata: ConnectionMetadata,
    pub upload: u64,
    pub download: u64,
    pub start: String,
    pub chains: Vec<String>,
    pub rule: String,
    #[serde(default, rename = "rulePayload")]
    pub rule_payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ConnectionsSnapshot {
    #[serde(rename = "downloadTotal")]
    pub download_total: u64,
    #[serde(rename = "uploadTotal")]
    pub upload_total: u64,
    #[serde(default)]
    pub connections: Vec<ConnectionItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TrafficTick {
    pub up: u64,
    pub down: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreLogEvent {
    #[serde(rename = "type")]
    pub level: String,
    pub payload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerMode {
    Auto,
    NamedPipe,
    Tcp,
}

impl Default for ControllerMode {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunCompatOptions {
    /// Ensure sniffer.enable & override-destination are set when TUN + Fake-IP is active.
    #[serde(default = "default_true")]
    pub ensure_sniffer_for_fake_ip: bool,
    /// Ensure tun.auto-detect-interface = true when TUN is active.
    #[serde(default = "default_true")]
    pub ensure_auto_detect_interface: bool,
    /// Disable tun.strict-route when LAN (0.0.0.0) listeners are enabled.
    #[serde(default)]
    pub relax_strict_route_for_lan: bool,
    /// Additional CIDRs injected into tun.route-exclude-address.
    #[serde(default)]
    pub route_exclude_addresses: Vec<String>,
}

impl Default for TunCompatOptions {
    fn default() -> Self {
        Self {
            ensure_sniffer_for_fake_ip: true,
            ensure_auto_detect_interface: true,
            relax_strict_route_for_lan: false,
            route_exclude_addresses: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub clash_verge_data_dir: Option<String>,
    #[serde(default)]
    pub mihomo_exe_path: Option<String>,
    #[serde(default)]
    pub controller_mode: ControllerMode,
    #[serde(default)]
    pub custom_pipe_name: Option<String>,
    #[serde(default)]
    pub custom_tcp_addr: Option<String>,
    #[serde(default)]
    pub custom_secret: Option<String>,
    #[serde(default = "default_test_url")]
    pub speedtest_url: String,
    #[serde(default = "default_test_timeout")]
    pub speedtest_timeout_ms: u32,
    #[serde(default = "default_true")]
    pub hide_groups_in_clash_verge: bool,
    #[serde(default = "default_max_backups")]
    pub max_backups: usize,
    #[serde(default = "default_start_port")]
    pub default_start_port: u16,
    #[serde(default)]
    pub tun_compat: TunCompatOptions,
}

fn default_test_url() -> String {
    "https://www.gstatic.com/generate_204".to_string()
}

fn default_test_timeout() -> u32 {
    5000
}

fn default_max_backups() -> usize {
    30
}

fn default_start_port() -> u16 {
    10001
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            clash_verge_data_dir: None,
            mihomo_exe_path: None,
            controller_mode: ControllerMode::Auto,
            custom_pipe_name: None,
            custom_tcp_addr: None,
            custom_secret: None,
            speedtest_url: default_test_url(),
            speedtest_timeout_ms: default_test_timeout(),
            hide_groups_in_clash_verge: true,
            max_backups: default_max_backups(),
            default_start_port: default_start_port(),
            tun_compat: TunCompatOptions::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub settings: AppSettings,
    #[serde(default)]
    pub ports: Vec<PortMapping>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            settings: AppSettings::default(),
            ports: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CoreStatus {
    pub connected: bool,
    pub mihomo_version: Option<String>,
    pub transport_kind: String,
    pub transport_endpoint: String,
    pub clash_verge_mode: String,
    pub clash_verge_data_dir: String,
    pub mihomo_exe_path: Option<String>,
    pub tun_enabled: bool,
    pub mixed_port: u16,
    pub mode: String,
    pub data_dir: String,
    pub portable_mode: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunDiagnosticItem {
    pub code: String,
    pub title: String,
    pub severity: DiagnosticSeverity,
    pub detail: String,
    pub recommendation: String,
    pub auto_fixable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TunDiagnostics {
    pub tun_enabled: bool,
    pub stack: String,
    pub auto_route: bool,
    pub strict_route: bool,
    pub auto_detect_interface: bool,
    pub dns_hijack: Vec<String>,
    pub dns_enhanced_mode: String,
    pub sniffer_enabled: bool,
    pub service_pipe_active: bool,
    pub script_managed_block_present: bool,
    pub route_exclude_addresses: Vec<String>,
    pub items: Vec<TunDiagnosticItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSnapshotMeta {
    pub id: String,
    pub created_at: String,
    pub reason: String,
    pub enabled_port_count: usize,
    pub total_port_count: usize,
    pub has_script_bak: bool,
    pub has_runtime_yaml_bak: bool,
    pub has_config_bak: bool,
    pub script_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp: String,
    pub action: String,
    pub target: String,
    pub success: bool,
    pub duration_ms: u64,
    pub summary: String,
    #[serde(default)]
    pub details: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedtestResult {
    pub target: String,
    pub kind: String, // "node" or "port_e2e"
    pub delay_ms: Option<u32>,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyResult {
    pub applied: bool,
    pub rolled_back: bool,
    pub backup_id: Option<String>,
    pub validation_output: String,
    pub enabled_ports: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FfiResponse<T: Serialize> {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl<T: Serialize> FfiResponse<T> {
    pub fn success(data: T) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(msg.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamEvent {
    pub kind: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardSummary {
    pub core: CoreStatus,
    pub ports: Vec<PortWithStatus>,
    pub proxy_count: usize,
    pub enabled_count: usize,
    pub listening_count: usize,
    pub drift_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchPortCreateRequest {
    pub start_port: u16,
    pub count: usize,
    #[serde(default)]
    pub protocol: PortProtocol,
    #[serde(default = "default_listen")]
    pub listen: String,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortConnectivityCheck {
    pub port: u16,
    pub protocol: PortProtocol,
    pub selected_node: String,
    pub reachable: bool,
    pub delay_ms: Option<u32>,
    pub http_status: Option<u16>,
    pub error: Option<String>,
}

pub type DelayMap = HashMap<String, Option<u32>>;
