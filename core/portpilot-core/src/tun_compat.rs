use crate::models::{DiagnosticSeverity, PortMapping, TunDiagnosticItem, TunDiagnostics};
use serde_json::Value;

/// Analyzes Mihomo's live `/configs` JSON, Clash Verge's Script.js managed state,
/// active pipe mode, and PortPilot's configured ports to produce TUN compatibility diagnostics.
pub fn analyze_tun_compatibility(
    live_configs: &Value,
    ports: &[PortMapping],
    service_pipe_active: bool,
    script_managed_block_present: bool,
    runtime_yaml_raw: Option<&str>,
) -> TunDiagnostics {
    let tun = live_configs.get("tun");
    let tun_enabled = tun
        .and_then(|t| t.get("enable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let stack = tun
        .and_then(|t| t.get("stack"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let auto_route = tun
        .and_then(|t| t.get("auto-route"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let strict_route = tun
        .and_then(|t| t.get("strict-route"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let auto_detect_interface = tun
        .and_then(|t| t.get("auto-detect-interface"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let dns_hijack: Vec<String> = tun
        .and_then(|t| t.get("dns-hijack"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let sniffer_enabled = live_configs
        .get("sniffing")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Extract dns.enhanced-mode and tun.route-exclude-address from runtime YAML if available
    let mut dns_enhanced_mode = String::from("unknown");
    let mut route_exclude_addresses: Vec<String> = Vec::new();
    if let Some(yaml_str) = runtime_yaml_raw {
        if let Ok(doc) = serde_yaml::from_str::<serde_yaml::Value>(yaml_str) {
            if let Some(mode) = doc
                .get("dns")
                .and_then(|d| d.get("enhanced-mode"))
                .and_then(|v| v.as_str())
            {
                dns_enhanced_mode = mode.to_string();
            }
            if let Some(arr) = doc
                .get("tun")
                .and_then(|t| t.get("route-exclude-address"))
                .and_then(|v| v.as_sequence())
            {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        route_exclude_addresses.push(s.to_string());
                    }
                }
            }
        }
    }

    let enabled_ports: Vec<&PortMapping> = ports.iter().filter(|p| p.enabled).collect();
    let has_lan_port = enabled_ports
        .iter()
        .any(|p| p.listen == "0.0.0.0" || p.listen == "::");

    let mut items = Vec::new();

    // 1. TUN overall status
    items.push(TunDiagnosticItem {
        code: "tun_status".to_string(),
        title: if tun_enabled {
            format!("TUN 模式运行中 (stack: {})", stack)
        } else {
            "TUN 模式当前未开启".to_string()
        },
        severity: DiagnosticSeverity::Ok,
        detail: if tun_enabled {
            "本地回环 127.0.0.1:<port> 代理端口与 TUN 可共存，经由 PortPilot 端口的流量会直连对应绑定节点。".to_string()
        } else {
            "当前为普通代理模式，开启 TUN 后 PortPilot 将自动兼容服务模式管道与托管脚本。".to_string()
        },
        recommendation: "如需验证某端口在 TUN 模式下确实走绑定节点，可在端口列表点击「端到端检测」。".to_string(),
        auto_fixable: false,
    });

    // 2. Service mode pipe resilience
    items.push(TunDiagnosticItem {
        code: "pipe_mode".to_string(),
        title: if service_pipe_active {
            "已连接服务模式 Named Pipe".to_string()
        } else {
            "当前使用 Sidecar / TCP 控制通道".to_string()
        },
        severity: if tun_enabled && !service_pipe_active {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Ok
        },
        detail: if service_pipe_active {
            "普通用户权限即可直接与 clash-verge-service 托管的 verge-mihomo 通信，无需管理员提权。".to_string()
        } else if tun_enabled {
            "检测到 TUN 已启用但未通过服务模式管道连接，若切换服务模式请点击重连。".to_string()
        } else {
            "当前通信通道正常，开启 TUN 切换至服务模式后 PortPilot 会自动发现新管道。".to_string()
        },
        recommendation: "保持控制器模式为「自动发现」即可无缝切换 Service / Sidecar 管道。".to_string(),
        auto_fixable: false,
    });

    // 3. Persistence across TUN toggles (Script.js managed block)
    if !enabled_ports.is_empty() {
        items.push(TunDiagnosticItem {
            code: "script_persistence".to_string(),
            title: if script_managed_block_present {
                "Script.js 持久化托管块已就绪".to_string()
            } else {
                "Script.js 尚未写入托管块".to_string()
            },
            severity: if script_managed_block_present {
                DiagnosticSeverity::Ok
            } else {
                DiagnosticSeverity::Warning
            },
            detail: if script_managed_block_present {
                "在 Clash Verge Rev 中开关 TUN、刷新订阅或重启核心时，所有 PortPilot 端口都会自动保留。".to_string()
            } else {
                "若直接在 Clash Verge Rev 开关 TUN，可能导致当前端口映射被覆盖丢失。".to_string()
            },
            recommendation: "点击「立即同步应用」将当前端口配置写入全局扩展脚本 Script.js。".to_string(),
            auto_fixable: !script_managed_block_present,
        });
    }

    // 4. auto-detect-interface check
    if tun_enabled && !auto_detect_interface {
        items.push(TunDiagnosticItem {
            code: "auto_detect_interface".to_string(),
            title: "TUN 未开启 auto-detect-interface".to_string(),
            severity: DiagnosticSeverity::Error,
            detail: "关闭 auto-detect-interface 可能导致 Mihomo 端口出站流量回流进 TUN 虚拟网卡，引发代理死循环或断网。".to_string(),
            recommendation: "勾选「自动确保 auto-detect-interface」并点击一键应用修复。".to_string(),
            auto_fixable: true,
        });
    }

    // 5. Fake-IP + Sniffer check
    if tun_enabled && dns_enhanced_mode.eq_ignore_ascii_case("fake-ip") && !sniffer_enabled {
        items.push(TunDiagnosticItem {
            code: "fake_ip_sniffer".to_string(),
            title: "Fake-IP 模式下未启用域名嗅探 (sniffer)".to_string(),
            severity: DiagnosticSeverity::Warning,
            detail: "部分本地客户端在 TUN + Fake-IP 下会先做本地 DNS 解析并向本地代理端口发送 198.18.0.x 虚假 IP，未开启 sniffer 可能导致目标无法还原。".to_string(),
            recommendation: "勾选「Fake-IP 模式下自动补齐 sniffer 嗅探」并应用，同时建议客户端优先使用 socks5h:// 或 HTTP 代理。".to_string(),
            auto_fixable: true,
        });
    }

    // 6. strict-route + LAN listener check
    if tun_enabled && strict_route && has_lan_port {
        items.push(TunDiagnosticItem {
            code: "strict_route_lan".to_string(),
            title: "strict-route 与局域网监听端口 (0.0.0.0) 可能冲突".to_string(),
            severity: DiagnosticSeverity::Warning,
            detail: "检测到存在监听 0.0.0.0 的端口且 TUN 开启了 strict-route，局域网设备访问或回包可能被严格路由规则拦截。".to_string(),
            recommendation: "可开启「存在 LAN 端口时放宽 strict-route」或在 route-exclude-address 中排除局域网网段。".to_string(),
            auto_fixable: true,
        });
    }

    TunDiagnostics {
        tun_enabled,
        stack,
        auto_route,
        strict_route,
        auto_detect_interface,
        dns_hijack,
        dns_enhanced_mode,
        sniffer_enabled,
        service_pipe_active,
        script_managed_block_present,
        route_exclude_addresses,
        items,
    }
}
