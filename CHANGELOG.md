# Changelog

本文件记录 **PortPilot** 的各版本主要变更。

---

## [0.26.1227.0] - 2026-12-27

### Fixed
- **Clash Verge Rev v2.6 Service 模式 `SAFE_PATHS` 兼容性修复**：将 Mihomo 热重载改为内联 YAML `payload` 请求（`PUT /configs?force=true` 携带 `{"path":"","payload":"..."}`），彻底解决服务模式下 `verge-mihomo` 拒绝加载 `SAFE_PATHS` 之外路径（400 Bad Request）的问题，同时继续同步持久化 `profiles/Script.js` 与 `clash-verge.yaml`。
- **Service 模式 `SYSTEM` 进程端口归属识别修复**：新增基于 `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)` 的无提权全系统进程名枚举，准确识别以 `SYSTEM` 权限运行的 `verge-mihomo.exe`，修复端口被误报为外部进程冲突及「监听中端口」统计为 0 的问题。
- **全新便携目录自动接管运行中端口**：首次在空 `data/` 目录下启动时，自动从 Clash Verge Rev 的 `profiles/Script.js` 托管块解析并接管已有运行中端口（同步 Mihomo 实时选中节点），避免出现「列表显示尚未配置但新建端口顺延跳过」的割裂体验。
- **便携打包脚本同步更新**：`scripts/package-portable.ps1` 改用独立临时暂存目录防文件锁冲突，并在生成 ZIP 后自动同步更新同名解压目录（保留已有 `data/` 配置）。

### Improved
- **端口映射卡片双行 Fluent 布局优化**：上行展示开关、监听地址、协议/状态/延迟徽章与操作按钮，下行展示宽幅节点选择器（`320px`）与备注/路由模式，彻底消除窄窗口下的状态徽章与节点名称裁切。
- 精简端口状态徽章文案（`监听中` / `未监听` / `待同步` / `已停用` / `节点偏移` / `节点失效`）。

---

## [0.26.1226.0] - 2026-12-26

### Added
- 首个完整版本发布（Rust 核心引擎 + 原生 C++/WinRT WinUI 3 桌面端，扁平根目录便携版 ZIP）。
- 多端口独立映射管理（新建/批量创建/编辑/删除、独立开关、固定节点 / `DIRECT` / `REJECT` / 跟随分流规则、热切换节点不中断其他端口）。
- 双模式测速（Mihomo 节点并发测速 + 经由本地端口的端到端 HTTP/SOCKS5 连通性探测）。
- 实时连接与流量监控、分流规则查看（含命中统计）、TUN 兼容诊断与一键托管修复、快照备份与一键回滚、运行记录与三视图日志。
- Windows App SDK 1.7 官方 `TitleBar` + `Mica` 材质 + `NavigationView` Fluent 2 应用壳，内置多分辨率应用图标，严格不常驻、不托盘、不服务化。
