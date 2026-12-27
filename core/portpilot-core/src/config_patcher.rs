use crate::error::{PortPilotError, Result};
use crate::models::{PortMapping, PortRouteMode, TunCompatOptions};
use serde_yaml::{Mapping, Value};
use std::collections::HashSet;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

pub const MANAGED_BEGIN: &str = "// >>> PORTPILOT_MANAGED_BEGIN >>>";
pub const MANAGED_END: &str = "// <<< PORTPILOT_MANAGED_END <<<";

const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Checks whether a `Script.js` string currently contains a PortPilot managed block.
pub fn has_managed_block(script: &str) -> bool {
    script.contains(MANAGED_BEGIN) && script.contains(MANAGED_END)
}

/// Parses previously persisted PortPilot ports (and optional TUN compat options) from the
/// managed block inside Clash Verge Rev's `profiles/Script.js`. Used when a fresh portable
/// copy starts with an empty local `config.json` so it seamlessly adopts running ports.
pub fn parse_ports_from_script_js(script: &str) -> (Vec<PortMapping>, Option<TunCompatOptions>) {
    let Some(start) = script.find(MANAGED_BEGIN) else {
        return (Vec::new(), None);
    };
    let Some(end_rel) = script[start..].find(MANAGED_END) else {
        return (Vec::new(), None);
    };
    let block = &script[start..start + end_rel];

    #[derive(serde::Deserialize)]
    struct JsPortSpecOwned {
        port: u16,
        protocol: String,
        listen: String,
        #[serde(default)]
        udp: bool,
        #[serde(default)]
        route_mode: String,
        #[serde(default)]
        selected_node: String,
        #[serde(default)]
        auth_username: Option<String>,
        #[serde(default)]
        auth_password: Option<String>,
    }

    let mut ports = Vec::new();
    if let Some(json_slice) = extract_js_const_json(block, "const __ppPorts = ", ';') {
        if let Ok(specs) = serde_json::from_str::<Vec<JsPortSpecOwned>>(json_slice) {
            for s in specs {
                let protocol = match s.protocol.as_str() {
                    "http" => crate::models::PortProtocol::Http,
                    "socks" => crate::models::PortProtocol::Socks,
                    _ => crate::models::PortProtocol::Mixed,
                };
                let route_mode = if s.route_mode == "follow_rules" {
                    PortRouteMode::FollowRules
                } else {
                    PortRouteMode::FixedNode
                };
                ports.push(PortMapping {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: format!("端口 {}", s.port),
                    port: s.port,
                    protocol,
                    listen: if s.listen.is_empty() {
                        "127.0.0.1".to_string()
                    } else {
                        s.listen
                    },
                    enabled: true,
                    route_mode,
                    selected_node: s.selected_node,
                    udp: s.udp,
                    auth_username: s.auth_username,
                    auth_password: s.auth_password,
                    last_delay_ms: None,
                    last_tested_at: None,
                });
            }
        }
    }

    let tun_opts = extract_js_const_json(block, "const __ppTunOpts = ", ';')
        .and_then(|s| serde_json::from_str::<TunCompatOptions>(s).ok());

    ports.sort_by_key(|p| p.port);
    (ports, tun_opts)
}

fn extract_js_const_json<'a>(block: &'a str, prefix: &str, terminator: char) -> Option<&'a str> {
    let idx = block.find(prefix)?;
    let rest = &block[idx + prefix.len()..];
    // Find the matching closing delimiter (] or }) followed by `;`
    let first = rest.chars().next()?;
    let close = match first {
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escape = false;
    for (i, ch) in rest.char_indices() {
        if in_str {
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            c if c == first => depth += 1,
            c if c == close => {
                depth -= 1;
                if depth == 0 {
                    let after = &rest[i + ch.len_utf8()..];
                    if after.trim_start().starts_with(terminator) {
                        return Some(&rest[..=i]);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Removes any existing PortPilot managed block from `Script.js`, preserving user code verbatim.
pub fn strip_managed_block(script: &str) -> String {
    if let Some(start) = script.find(MANAGED_BEGIN) {
        if let Some(end_rel) = script[start..].find(MANAGED_END) {
            let end = start + end_rel + MANAGED_END.len();
            let before = script[..start].trim_end_matches(['\r', '\n']);
            let after = script[end..].trim_start_matches(['\r', '\n']);
            return if after.is_empty() {
                if before.is_empty() {
                    String::new()
                } else {
                    format!("{}\n", before)
                }
            } else if before.is_empty() {
                format!("{}\n", after)
            } else {
                format!("{}\n\n{}\n", before, after)
            };
        }
    }
    script.to_string()
}

/// Injects or updates the PortPilot managed block in Clash Verge Rev's `profiles/Script.js`.
/// Preserves all user-defined JS code outside the managed markers.
pub fn patch_script_js(
    original_script: &str,
    ports: &[PortMapping],
    tun_opts: &TunCompatOptions,
    hide_groups: bool,
) -> Result<String> {
    let cleaned = strip_managed_block(original_script);
    let base = if cleaned.trim().is_empty() {
        "// Define main function (script entry)\n\nfunction main(config, profileName) {\n  return config;\n}\n"
            .to_string()
    } else {
        cleaned
    };

    let enabled_ports: Vec<&PortMapping> = ports.iter().filter(|p| p.enabled).collect();
    if enabled_ports.is_empty() && tun_opts.route_exclude_addresses.is_empty() && !tun_opts.relax_strict_route_for_lan {
        return Ok(base);
    }

    #[derive(serde::Serialize)]
    struct JsPortSpec<'a> {
        port: u16,
        name: String,
        group: String,
        protocol: &'a str,
        listen: &'a str,
        udp: bool,
        route_mode: &'a str,
        selected_node: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        auth_username: Option<&'a str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        auth_password: Option<&'a str>,
    }

    let specs: Vec<JsPortSpec<'_>> = enabled_ports
        .iter()
        .map(|p| JsPortSpec {
            port: p.port,
            name: p.listener_name(),
            group: p.group_name(),
            protocol: p.protocol.as_mihomo_type(),
            listen: &p.listen,
            udp: p.udp,
            route_mode: match p.route_mode {
                PortRouteMode::FixedNode => "fixed_node",
                PortRouteMode::FollowRules => "follow_rules",
            },
            selected_node: &p.selected_node,
            auth_username: p.auth_username.as_deref().filter(|s| !s.is_empty()),
            auth_password: p.auth_password.as_deref().filter(|s| !s.is_empty()),
        })
        .collect();

    let ports_json = serde_json::to_string_pretty(&specs)?;
    let tun_json = serde_json::to_string_pretty(tun_opts)?;

    let block = format!(
        r#"{begin}
// Auto-generated by PortPilot. Do not edit inside these markers.
;(function () {{
  const __ppUserMain = typeof main === "function" ? main : function (c) {{ return c; }};
  const __ppPorts = {ports_json};
  const __ppTunOpts = {tun_json};
  const __ppHideGroups = {hide_groups};

  main = function (config, profileName) {{
    config = __ppUserMain(config, profileName) || config;
    if (!config || typeof config !== "object") return config;

    const proxyNames = [];
    const seen = new Set();
    if (Array.isArray(config.proxies)) {{
      for (const p of config.proxies) {{
        if (p && typeof p.name === "string" && p.name && !seen.has(p.name)) {{
          seen.add(p.name);
          proxyNames.push(p.name);
        }}
      }}
    }}

    if (!Array.isArray(config["proxy-groups"])) {{
      config["proxy-groups"] = [];
    }}
    config["proxy-groups"] = config["proxy-groups"].filter(
      (g) => !(g && typeof g.name === "string" && g.name.startsWith("PortPilot-"))
    );

    if (!Array.isArray(config.listeners)) {{
      config.listeners = [];
    }}
    config.listeners = config.listeners.filter(
      (l) => !(l && typeof l.name === "string" && l.name.startsWith("portpilot-"))
    );

    let hasLanPort = false;
    for (const spec of __ppPorts) {{
      if (spec.listen === "0.0.0.0" || spec.listen === "::") {{
        hasLanPort = true;
      }}
      const listener = {{
        name: spec.name,
        type: spec.protocol,
        port: spec.port,
        listen: spec.listen,
        udp: !!spec.udp
      }};
      if (spec.auth_username && spec.auth_password) {{
        listener.users = [{{ username: spec.auth_username, password: spec.auth_password }}];
      }}
      if (spec.route_mode === "fixed_node") {{
        const groupProxies = [];
        const groupSeen = new Set();
        const pushUnique = (n) => {{
          if (n && !groupSeen.has(n)) {{
            groupSeen.add(n);
            groupProxies.push(n);
          }}
        }};
        if (spec.selected_node === "DIRECT" || spec.selected_node === "REJECT" || seen.has(spec.selected_node)) {{
          pushUnique(spec.selected_node);
        }}
        for (const n of proxyNames) pushUnique(n);
        pushUnique("DIRECT");
        pushUnique("REJECT");

        config["proxy-groups"].push({{
          name: spec.group,
          type: "select",
          hidden: __ppHideGroups,
          proxies: groupProxies
        }});
        listener.proxy = spec.group;
      }}
      config.listeners.push(listener);
    }}

    if (config.tun && config.tun.enable) {{
      if (__ppTunOpts.ensure_auto_detect_interface) {{
        config.tun["auto-detect-interface"] = true;
      }}
      if (__ppTunOpts.relax_strict_route_for_lan && hasLanPort) {{
        config.tun["strict-route"] = false;
      }}
      if (Array.isArray(__ppTunOpts.route_exclude_addresses) && __ppTunOpts.route_exclude_addresses.length > 0) {{
        const existing = Array.isArray(config.tun["route-exclude-address"])
          ? config.tun["route-exclude-address"].slice()
          : [];
        for (const cidr of __ppTunOpts.route_exclude_addresses) {{
          if (cidr && !existing.includes(cidr)) existing.push(cidr);
        }}
        config.tun["route-exclude-address"] = existing;
      }}
      if (__ppTunOpts.ensure_sniffer_for_fake_ip) {{
        if (!config.sniffer || typeof config.sniffer !== "object") {{
          config.sniffer = {{}};
        }}
        config.sniffer.enable = true;
        config.sniffer["override-destination"] = true;
      }}
    }}

    return config;
  }};
}})();
{end}
"#,
        begin = MANAGED_BEGIN,
        end = MANAGED_END,
        ports_json = ports_json,
        tun_json = tun_json,
        hide_groups = if hide_groups { "true" } else { "false" }
    );

    Ok(format!("{}\n\n{}", base.trim_end(), block))
}

/// Applies the exact same PortPilot listener, select-group, and TUN compatibility patch
/// directly onto a Clash Verge Rev runtime YAML (`clash-verge.yaml`) so it can be validated
/// with `verge-mihomo -t` and hot-reloaded immediately.
pub fn patch_runtime_yaml(
    original_yaml: &str,
    ports: &[PortMapping],
    tun_opts: &TunCompatOptions,
    hide_groups: bool,
) -> Result<String> {
    let mut doc: Value = serde_yaml::from_str(original_yaml)?;
    let root = doc
        .as_mapping_mut()
        .ok_or_else(|| PortPilotError::InvalidInput("clash-verge.yaml 根节点不是有效的 YAML Mapping".to_string()))?;

    // Collect available proxy names from `proxies`
    let mut proxy_names: Vec<String> = Vec::new();
    let mut proxy_set: HashSet<String> = HashSet::new();
    if let Some(proxies) = root.get(Value::String("proxies".into())).and_then(|v| v.as_sequence()) {
        for p in proxies {
            if let Some(name) = p.get("name").and_then(|v| v.as_str()) {
                if proxy_set.insert(name.to_string()) {
                    proxy_names.push(name.to_string());
                }
            }
        }
    }

    // Filter out previous PortPilot-* proxy-groups
    let pg_key = Value::String("proxy-groups".into());
    let mut groups: Vec<Value> = root
        .get(&pg_key)
        .and_then(|v| v.as_sequence())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|g| {
            !g.get("name")
                .and_then(|v| v.as_str())
                .map(|n| n.starts_with("PortPilot-"))
                .unwrap_or(false)
        })
        .collect();

    // Filter out previous portpilot-* listeners
    let listeners_key = Value::String("listeners".into());
    let mut listeners: Vec<Value> = root
        .get(&listeners_key)
        .and_then(|v| v.as_sequence())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|l| {
            !l.get("name")
                .and_then(|v| v.as_str())
                .map(|n| n.starts_with("portpilot-"))
                .unwrap_or(false)
        })
        .collect();

    let mut has_lan_port = false;
    for p in ports.iter().filter(|p| p.enabled) {
        if p.listen == "0.0.0.0" || p.listen == "::" {
            has_lan_port = true;
        }

        let mut listener = Mapping::new();
        listener.insert(Value::String("name".into()), Value::String(p.listener_name()));
        listener.insert(
            Value::String("type".into()),
            Value::String(p.protocol.as_mihomo_type().to_string()),
        );
        listener.insert(Value::String("port".into()), Value::Number(p.port.into()));
        listener.insert(Value::String("listen".into()), Value::String(p.listen.clone()));
        listener.insert(Value::String("udp".into()), Value::Bool(p.udp));

        if let (Some(user), Some(pass)) = (&p.auth_username, &p.auth_password) {
            if !user.is_empty() && !pass.is_empty() {
                let mut u = Mapping::new();
                u.insert(Value::String("username".into()), Value::String(user.clone()));
                u.insert(Value::String("password".into()), Value::String(pass.clone()));
                listener.insert(
                    Value::String("users".into()),
                    Value::Sequence(vec![Value::Mapping(u)]),
                );
            }
        }

        if p.route_mode == PortRouteMode::FixedNode {
            let mut group_proxies: Vec<Value> = Vec::new();
            let mut seen = HashSet::new();
            let mut push_unique = |name: &str| {
                if !name.is_empty() && seen.insert(name.to_string()) {
                    group_proxies.push(Value::String(name.to_string()));
                }
            };

            if p.selected_node == "DIRECT"
                || p.selected_node == "REJECT"
                || proxy_set.contains(&p.selected_node)
            {
                push_unique(&p.selected_node);
            }
            for n in &proxy_names {
                push_unique(n);
            }
            push_unique("DIRECT");
            push_unique("REJECT");

            let mut group = Mapping::new();
            group.insert(Value::String("name".into()), Value::String(p.group_name()));
            group.insert(Value::String("type".into()), Value::String("select".into()));
            group.insert(Value::String("hidden".into()), Value::Bool(hide_groups));
            group.insert(Value::String("proxies".into()), Value::Sequence(group_proxies));
            groups.push(Value::Mapping(group));

            listener.insert(Value::String("proxy".into()), Value::String(p.group_name()));
        }

        listeners.push(Value::Mapping(listener));
    }

    root.insert(pg_key, Value::Sequence(groups));
    if listeners.is_empty() {
        root.remove(&listeners_key);
    } else {
        root.insert(listeners_key, Value::Sequence(listeners));
    }

    // Apply TUN compatibility adjustments when TUN is enabled in runtime YAML
    let tun_key = Value::String("tun".into());
    let tun_enabled = root
        .get(&tun_key)
        .and_then(|v| v.get("enable"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if tun_enabled {
        if let Some(tun_map) = root.get_mut(&tun_key).and_then(|v| v.as_mapping_mut()) {
            if tun_opts.ensure_auto_detect_interface {
                tun_map.insert(
                    Value::String("auto-detect-interface".into()),
                    Value::Bool(true),
                );
            }
            if tun_opts.relax_strict_route_for_lan && has_lan_port {
                tun_map.insert(Value::String("strict-route".into()), Value::Bool(false));
            }
            if !tun_opts.route_exclude_addresses.is_empty() {
                let key = Value::String("route-exclude-address".into());
                let mut existing: Vec<Value> = tun_map
                    .get(&key)
                    .and_then(|v| v.as_sequence())
                    .cloned()
                    .unwrap_or_default();
                for cidr in &tun_opts.route_exclude_addresses {
                    let trimmed = cidr.trim();
                    if !trimmed.is_empty()
                        && !existing.iter().any(|v| v.as_str() == Some(trimmed))
                    {
                        existing.push(Value::String(trimmed.to_string()));
                    }
                }
                tun_map.insert(key, Value::Sequence(existing));
            }
        }

        if tun_opts.ensure_sniffer_for_fake_ip {
            let sniffer_key = Value::String("sniffer".into());
            let entry = root
                .entry(sniffer_key)
                .or_insert_with(|| Value::Mapping(Mapping::new()));
            if let Some(sniffer_map) = entry.as_mapping_mut() {
                sniffer_map.insert(Value::String("enable".into()), Value::Bool(true));
                sniffer_map.insert(
                    Value::String("override-destination".into()),
                    Value::Bool(true),
                );
            }
        }
    }

    Ok(serde_yaml::to_string(&doc)?)
}

/// Runs `verge-mihomo.exe -t -d <cv_dir> -f <check_yaml_path>` to validate the generated config
/// before applying it live.
pub fn validate_with_mihomo(
    mihomo_exe: &Path,
    cv_data_dir: &Path,
    check_yaml_path: &Path,
) -> Result<String> {
    let output = Command::new(mihomo_exe)
        .arg("-t")
        .arg("-d")
        .arg(cv_data_dir)
        .arg("-f")
        .arg(check_yaml_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| {
            PortPilotError::ValidationFailed(format!(
                "无法启动 {} 进行配置预检: {}",
                mihomo_exe.display(),
                e
            ))
        })?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{}\n{}", stdout.trim(), stderr.trim()).trim().to_string();

    if !output.status.success() {
        return Err(PortPilotError::ValidationFailed(format!(
            "Mihomo 配置预检失败 (exit {:?}): {}",
            output.status.code(),
            combined
        )));
    }

    Ok(combined)
}
