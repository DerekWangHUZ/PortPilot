pub const APP_VERSION: &str = "0.26.1227.0";

pub mod clash_verge;
pub mod config_patcher;
pub mod engine;
pub mod error;
pub mod ffi;
pub mod mihomo_client;
pub mod models;
pub mod speedtest;
pub mod storage;
pub mod tun_compat;

#[cfg(test)]
mod tests {
    use crate::clash_verge::{find_next_available_port, TcpListenerOwner};
    use crate::config_patcher::{
        has_managed_block, patch_runtime_yaml, patch_script_js, strip_managed_block,
    };
    use crate::models::{
        AppConfig, DiagnosticSeverity, PortMapping, PortProtocol, PortRouteMode, TunCompatOptions,
    };
    use crate::storage::PortableStorage;
    use crate::tun_compat::analyze_tun_compatibility;
    use std::collections::HashMap;
    use tempfile::tempdir;

    fn sample_port(port: u16, node: &str, enabled: bool) -> PortMapping {
        PortMapping {
            id: format!("id-{}", port),
            name: format!("Port {}", port),
            port,
            protocol: PortProtocol::Mixed,
            listen: "127.0.0.1".to_string(),
            enabled,
            route_mode: PortRouteMode::FixedNode,
            selected_node: node.to_string(),
            udp: true,
            auth_username: None,
            auth_password: None,
            last_delay_ms: None,
            last_tested_at: None,
        }
    }

    #[test]
    fn script_js_patch_is_idempotent_and_preserves_user_code() {
        let user_script = "// My custom script\nfunction main(config, profileName) {\n  config.custom = 42;\n  return config;\n}\n";
        let ports = vec![sample_port(10001, "JP-01", true)];
        let tun = TunCompatOptions::default();

        let patched1 = patch_script_js(user_script, &ports, &tun, true).unwrap();
        assert!(has_managed_block(&patched1));
        assert!(patched1.contains("config.custom = 42;"));
        assert!(patched1.contains("portpilot-10001"));
        assert!(patched1.contains("PortPilot-10001"));

        // Second patch should replace cleanly without duplicating markers
        let patched2 = patch_script_js(&patched1, &ports, &tun, true).unwrap();
        assert_eq!(patched1, patched2);

        // Stripping restores exact user script
        let stripped = strip_managed_block(&patched2);
        assert!(!has_managed_block(&stripped));
        assert_eq!(stripped.trim(), user_script.trim());

        // Round-trip parsing recovers exact ports & TUN options from patched Script.js
        let (parsed_ports, parsed_tun) = crate::config_patcher::parse_ports_from_script_js(&patched1);
        assert_eq!(parsed_ports.len(), 1);
        assert_eq!(parsed_ports[0].port, 10001);
        assert_eq!(parsed_ports[0].selected_node, "JP-01");
        assert_eq!(parsed_ports[0].protocol, PortProtocol::Mixed);
        assert!(parsed_ports[0].enabled);
        assert!(parsed_tun.is_some());
    }

    #[test]
    fn runtime_yaml_patch_adds_listeners_groups_and_tun_compat() {
        let yaml = r#"
mode: rule
mixed-port: 7897
tun:
  enable: true
  auto-detect-interface: false
  strict-route: true
proxies:
  - name: JP-01
    type: ss
  - name: US-02
    type: vless
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - JP-01
      - US-02
  - name: PortPilot-9999
    type: select
    proxies:
      - JP-01
listeners:
  - name: user-custom
    type: http
    port: 8888
    listen: 127.0.0.1
  - name: portpilot-9999
    type: mixed
    port: 9999
    listen: 127.0.0.1
"#;
        let mut p1 = sample_port(10001, "US-02", true);
        p1.listen = "0.0.0.0".to_string();
        let p2 = sample_port(10002, "JP-01", false);
        let tun_opts = TunCompatOptions {
            ensure_sniffer_for_fake_ip: true,
            ensure_auto_detect_interface: true,
            relax_strict_route_for_lan: true,
            route_exclude_addresses: vec!["192.168.0.0/16".to_string()],
        };

        let out = patch_runtime_yaml(yaml, &[p1, p2], &tun_opts, true).unwrap();
        let doc: serde_yaml::Value = serde_yaml::from_str(&out).unwrap();

        // Listeners: user-custom kept, old portpilot-9999 removed, new portpilot-10001 added, disabled 10002 omitted
        let listeners = doc["listeners"].as_sequence().unwrap();
        assert_eq!(listeners.len(), 2);
        assert_eq!(listeners[0]["name"].as_str(), Some("user-custom"));
        assert_eq!(listeners[1]["name"].as_str(), Some("portpilot-10001"));
        assert_eq!(listeners[1]["proxy"].as_str(), Some("PortPilot-10001"));

        // Proxy groups: PROXY kept, old PortPilot-9999 removed, new PortPilot-10001 has US-02 first & hidden=true
        let groups = doc["proxy-groups"].as_sequence().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1]["name"].as_str(), Some("PortPilot-10001"));
        assert_eq!(groups[1]["hidden"].as_bool(), Some(true));
        assert_eq!(groups[1]["proxies"][0].as_str(), Some("US-02"));

        // TUN compat applied
        assert_eq!(doc["tun"]["auto-detect-interface"].as_bool(), Some(true));
        assert_eq!(doc["tun"]["strict-route"].as_bool(), Some(false));
        assert_eq!(doc["sniffer"]["enable"].as_bool(), Some(true));
        let excl = doc["tun"]["route-exclude-address"].as_sequence().unwrap();
        assert_eq!(excl[0].as_str(), Some("192.168.0.0/16"));
    }

    #[test]
    fn tun_diagnostics_detects_conflicts() {
        let live_cfg = serde_json::json!({
            "tun": {
                "enable": true,
                "stack": "Mips",
                "auto-route": true,
                "strict-route": true,
                "auto-detect-interface": false,
                "dns-hijack": ["any:53"]
            },
            "sniffing": false
        });
        let yaml = "dns:\n  enhanced-mode: fake-ip\n";
        let mut p = sample_port(10001, "JP-01", true);
        p.listen = "0.0.0.0".to_string();

        let diag = analyze_tun_compatibility(&live_cfg, &[p], true, false, Some(yaml));
        assert!(diag.tun_enabled);
        assert!(diag
            .items
            .iter()
            .any(|i| i.code == "auto_detect_interface" && matches!(i.severity, DiagnosticSeverity::Error)));
        assert!(diag
            .items
            .iter()
            .any(|i| i.code == "fake_ip_sniffer" && matches!(i.severity, DiagnosticSeverity::Warning)));
        assert!(diag
            .items
            .iter()
            .any(|i| i.code == "strict_route_lan" && matches!(i.severity, DiagnosticSeverity::Warning)));
        assert!(diag
            .items
            .iter()
            .any(|i| i.code == "script_persistence" && matches!(i.severity, DiagnosticSeverity::Warning)));
    }

    #[test]
    fn portable_storage_config_backups_and_history_roundtrip() {
        let tmp = tempdir().unwrap();
        let storage = PortableStorage::resolve(Some(tmp.path().to_str().unwrap())).unwrap();
        let mut cfg = AppConfig::default();
        cfg.ports.push(sample_port(10001, "JP-01", true));
        storage.save_config(&cfg).unwrap();

        let loaded = storage.load_config().unwrap();
        assert_eq!(loaded.ports.len(), 1);
        assert_eq!(loaded.ports[0].port, 10001);

        let fake_script = tmp.path().join("Script.js");
        std::fs::write(&fake_script, "function main(c){return c;}").unwrap();
        let b1 = storage
            .create_backup("test 1", &cfg, Some(&fake_script), None, 2)
            .unwrap();
        assert!(b1.has_script_bak);
        let list = storage.list_backups().unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn next_available_port_skips_used_reserved_and_os_ports() {
        let mut os_map = HashMap::new();
        os_map.insert(
            10002,
            TcpListenerOwner {
                port: 10002,
                pid: 1234,
                process_name: "node.exe".to_string(),
            },
        );
        let next = find_next_available_port(10001, &[10001], &[10003], &os_map);
        assert_eq!(next, Some(10004));
    }
}
