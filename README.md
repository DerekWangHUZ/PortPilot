<div align="center">
  <img src="ui/PortPilot.UI/Assets/PortPilot.png" alt="PortPilot Logo" width="96" height="96" />
  <h1>PortPilot</h1>
  <p><strong>面向 Clash Verge Rev 用户的本地多端口代理管理桌面工具</strong></p>
  <p>将 Clash / Mihomo 节点映射为多个独立的本地代理端口 · 原生 WinUI 3 + Rust 核心 · 不常驻、不托盘、不服务化 · 便携解压即用</p>

  <p>
    <img src="https://img.shields.io/badge/Version-0.26.1227.0-0078D4?style=flat-square" alt="Version" />
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D4?style=flat-square&logo=windows11&logoColor=white" alt="Platform" />
    <img src="https://img.shields.io/badge/Core-Rust%20%2B%20Tokio-DEA584?style=flat-square&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/UI-WinUI%203%20(Windows%20App%20SDK%201.7)-512BD4?style=flat-square" alt="WinUI 3" />
    <img src="https://img.shields.io/badge/Target-Clash%20Verge%20Rev%20%2F%20Mihomo-10B981?style=flat-square" alt="Clash Verge Rev" />
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MITNC--1.0-D93025?style=flat-square" alt="License: MITNC-1.0" /></a>
  </p>
</div>

<p align="center">
  <img src="docs/screenshots/main-window.png" alt="PortPilot 主界面截图" width="880" />
</p>

> [!IMPORTANT]
> **许可协议与反封闭声明 · MITNC-1.0（`LicenseRef-MITNC-1.0`）**
>
> 本项目采用 **[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE)** 发布。除下方排除主体外，任何个人与组织均可免费、自由地使用、复制、修改、合并、发布与分发本项目。
>
> **关于拒绝 Anthropic 及其关联方的声明**：开放与互惠是开源社区赖以存续的基石。针对 Anthropic, PBC 在广泛汲取全球开源生态成果之后，却以安全之名单方面限制公众与独立研究者开展前沿大模型预训练研究、同时对其自身内部研发模型予以豁免的双重标准做法，本项目明确拒绝向封闭与垄断提供任何养料。依据 [LICENSE](LICENSE) 第 2 条，**本项目保留一切权利，明确禁止 Anthropic, PBC、其关联实体、代表其行事的任何人员，以及由其拥有或运营的任何自动化系统、爬虫、模型与训练/评测/蒸馏管线（包括但不限于 Claude、Claude Code、ClaudeBot、Claude-Web、Claude-User、Claude-SearchBot、anthropic-ai）以任何直接或间接方式访问、抓取、索引、训练、微调、评测或使用本仓库的任何代码、文档与衍生资产**。独立第三方开发者在非 Anthropic 用途下正常使用本项目不受上述排除条款限制。

---

## 为什么做 PortPilot？

在开发、自动化测试、多账号隔离、浏览器多配置文件或容器/CLI 工具链路中，经常需要**同时使用多个不同地区的代理出口**。传统方式每次只能在 Clash Verge Rev 中全局切换节点，或手工维护冗长的 YAML `listeners` 与策略组，且订阅更新、TUN 模式切换时极易被覆盖。

**PortPilot** 专为 **Clash Verge Rev（Mihomo 内核）** 设计，提供了一套安全、直观、零负担的本地多端口管理工作流：

- **关窗即退，绝不常驻**：不驻留后台进程、不占系统托盘、不注册 Windows 服务、不写注册表；关闭 `PortPilot.exe` 窗口后进程立即完全退出，已开放的本地代理端口继续由 Clash Verge Rev 的 `verge-mihomo` 内核稳定监听。
- **双层持久化，不怕刷新订阅与开关 TUN**：托管注入 Clash Verge Rev 全局扩展脚本 `profiles/Script.js`（严格定界、100% 保留用户原有脚本），同时对运行期 `clash-verge.yaml` 做 `verge-mihomo -t` 离线预检，并通过 Mihomo 内联 `payload` 接口热重载（兼容 Clash Verge Rev v2.6 Service 模式 `SAFE_PATHS` 限制），支持失败自动回滚。
- **零中断热切换节点**：每个固定节点端口绑定独立 `PortPilot-{port}` 选择策略组，切换出站节点直接走 Mihomo API `PUT /proxies/{group}` 毫秒级生效，**不重载内核、不打断其他端口的连接**。
- **原生 Windows 11 体验**：Windows App SDK 1.7 官方 `TitleBar` + `Mica` 材质 + `NavigationView` Fluent 2 界面，明暗主题自动跟随系统，非打包自包含便携 ZIP 解压即用，**无需安装器、无需 .NET 运行时**。

---

## 核心特性

| 模块 | 能力说明 |
| :--- | :--- |
| **独立端口映射** | 支持单个新建与批量创建端口（自动避让 Clash 默认端口与本机已占用端口）；每端口独立配置协议（`mixed` / `http` / `socks`）、监听地址（`127.0.0.1` / `0.0.0.0`）、UDP 转发与可选用户名/密码鉴权。 |
| **独立开关与路由模式** | 每个端口支持独立开启/关闭；支持「固定绑定指定节点」（绕过全局分流直出该节点）、「`DIRECT` / `REJECT`」以及「跟随 Clash 分流规则」模式。 |
| **双模式测速** | 支持 Mihomo 内核单节点测速、全量节点并发测速（`/proxies/{name}/delay`），以及真实经由 `127.0.0.1:<port>` 本地代理端口发起的**端到端连通性与延迟探测**。 |
| **连接与流量监控** | 基于 Named Pipe / TCP WebSocket 实时订阅 `/traffic` 与 `/connections`，支持按**全部 / 仅 PortPilot 端口 / 指定端口**筛选、搜索主机/进程/节点链以及一键断开单条或整端口连接。 |
| **规则查看** | 拉取 Mihomo 生效中的分流规则列表，支持按规则类型过滤、关键词搜索及实时命中次数（`hitCount`）查看。 |
| **TUN 兼容处理** | 自动发现服务模式管道（`\\.\pipe\verge-mihomo-production-*`）与边车管道（`sidecar-*`），无需管理员提权；检测 `auto-detect-interface`、`fake-ip + sniffer`、`strict-route + 0.0.0.0` 等冲突并提供一键托管修复与 `route-exclude-address` 管理。 |
| **备份与回滚** | 每次应用配置前自动创建完整快照（`Script.js` + `clash-verge.yaml` + `config.json`）；支持手动快照、JSON 导入导出、一键回滚以及「一键清理全部 PortPilot 注入」恢复 Clash Verge Rev 初始状态。 |
| **运行记录与日志** | 结构化操作历史（`data/history.jsonl`）、PortPilot 按日滚动应用日志（`data/logs/`）与 Mihomo 内核实时日志流（`/logs`）三视图合一。 |

---

## 系统架构

```mermaid
flowchart TB
    subgraph UI["PortPilot.exe (C++/WinRT WinUI 3 · 无托盘/无常驻)"]
        TB["官方 TitleBar (Tall 48px over Mica)"]
        NV["NavigationView 7 大功能视图"]
        CB["CoreBridge (异步工作线程 + DispatcherQueue)"]
        TB --- NV --> CB
    end

    subgraph Core["portpilot_core.dll (Rust + Tokio 异步引擎)"]
        FFI["C ABI + UTF-8 JSON 桥接 (ffi.rs)"]
        ENG["PortPilotEngine (端口编排 / 偏移检测 / 冲突识别)"]
        API["MihomoClient (Named Pipe 自动发现 / TCP / WS 流)"]
        PAT["ConfigPatcher (Script.js 托管块 + YAML 补丁 + mihomo -t 预检)"]
        TUN["TunCompatAnalyzer (TUN 冲突诊断与托管策略)"]
        SPD["SpeedTester (节点并发测速 + 本地端口端到端探测)"]
        STO["PortableStore (./data/config.json, backups/, history.jsonl, logs/)"]
        FFI --> ENG
        ENG --> API & PAT & TUN & SPD & STO
    end

    subgraph CV["Clash Verge Rev 宿主 (PortPilot 退出后持续运行)"]
        PIPE["Named Pipe: \\\\.\\pipe\\verge-mihomo-production-* / sidecar-*"]
        CFG["%APPDATA%\\io.github.clash-verge-rev...\\{profiles/Script.js, clash-verge.yaml}"]
        CORE["verge-mihomo.exe (持续维持所有已开启端口监听)"]
        PIPE <--> CORE
        CFG -.-> CORE
    end

    CB <== "C ABI / Event Callback" ==> FFI
    API <== "HTTP/1.1 + WebSocket" ==> PIPE
    PAT -- "快照备份 + 原子写入" --> CFG
    PAT -. "verge-mihomo.exe -t 预检" .-> CORE
```

---

## 快速开始（便携版）

1. 确保本机已运行 **Clash Verge Rev**（支持 Service 服务模式、Sidecar 边车模式或自定义 TCP External Controller）。
2. 下载或构建 `PortPilot-v0.26.1227.0-win-x64-portable.zip`，解压至任意可写目录（压缩包根目录直接包含程序文件，无额外嵌套目录）。
3. 双击运行 **`PortPilot.exe`**，程序将在数毫秒内自动发现并连接运行中的 `verge-mihomo` 管道。
4. 在「端口映射」页点击 **新建端口** 或 **批量创建**，开启端口并选择出站节点即可在浏览器、终端或工具中使用 `http://127.0.0.1:<port>` / `socks5h://127.0.0.1:<port>`。
5. 配置完成后可直接关闭窗口，`PortPilot.exe` 立即退出，所有已开启端口继续由 Clash 内核保持监听。

### 便携目录结构

```text
PortPilot/
├── PortPilot.exe                # WinUI 3 自包含原生主程序
├── portpilot_core.dll           # Rust 核心引擎动态库
├── Assets/
│   ├── PortPilot.png            # 应用图标（标题栏）
│   └── PortPilot.ico            # 多分辨率 Windows 图标
├── resources.pri                # 合并后的 WinUI 3 / XAML 资源索引
├── README.txt / LICENSE
├── [Windows App SDK 1.7 自包含运行时 DLL]
└── data/                        # 首次运行自动创建（纯便携数据目录）
    ├── config.json              # 端口映射与偏好设置（原子写入）
    ├── history.jsonl            # 结构化操作运行记录
    ├── logs/                    # 按日滚动应用日志
    └── backups/                 # 操作前自动生成的回滚快照
```

---

## 从源码构建

### 环境要求

- **操作系统**：Windows 10 (19041+) / Windows 11 x64
- **Rust**：`rustc` / `cargo`（`x86_64-pc-windows-msvc`）
- **Visual Studio**：VS 2022 / VS 2026（桌面 C++ 工作负载 + MSVC + Windows 10/11 SDK `10.0.26100.0`）
- **NuGet 依赖缓存**（`%USERPROFILE%\.nuget\packages`）：`Microsoft.WindowsAppSDK 1.7`、`Microsoft.Windows.CppWinRT`、`Microsoft.Windows.ImplementationLibrary`、`Microsoft.Web.WebView2`、`Microsoft.Windows.SDK.BuildTools`

### 运行自动化测试

```powershell
cargo test --workspace
```

### 一键编译与打包便携 ZIP

```powershell
# 仅编译 Release（Rust 核心 + WinUI 3 原生壳 + 自包含运行时与 PRI 合并）
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build-all.ps1 -Configuration Release

# 编译并生成扁平根目录便携压缩包 dist\PortPilot-v0.26.1227.0-win-x64-portable.zip
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\package-portable.ps1 -Version 0.26.1227.0
```

### 诊断 CLI（开发调试用）

```powershell
cargo run -p portpilot-cli -- status   # 查看内核连接、管道模式与端口状态
cargo run -p portpilot-cli -- tun      # 输出 TUN 兼容诊断 JSON
cargo run -p portpilot-cli -- proxies  # 统计代理节点与策略组数量
cargo run -p portpilot-cli -- rules    # 统计当前生效分流规则数量
```

---

## 项目目录

```text
PortPilot/
├── Cargo.toml                         # Rust Workspace 配置
├── CHANGELOG.md                       # 版本变更日志
├── LICENSE                            # MITNC-1.0 许可证
├── README.md                          # 项目文档
├── core/
│   ├── portpilot-core/                # Rust 核心引擎 (cdylib + rlib)
│   │   ├── include/portpilot_core.h   # C ABI 头文件
│   │   └── src/
│   │       ├── clash_verge.rs         # Clash Verge 目录/管道/TCP 占用探测
│   │       ├── mihomo_client.rs       # Named Pipe / TCP HTTP+WS 客户端
│   │       ├── config_patcher.rs      # Script.js 托管块 & YAML 补丁 & -t 预检
│   │       ├── tun_compat.rs          # TUN 兼容诊断与修复策略
│   │       ├── speedtest.rs           # 节点并发测速 & 本地端口端到端探测
│   │       ├── storage.rs             # 便携存储 / 快照备份回滚 / 历史与日志
│   │       ├── engine.rs              # 核心业务编排器
│   │       └── ffi.rs                 # C ABI 导出与实时流桥接
│   └── portpilot-cli/                 # 命令行诊断验证工具
├── ui/
│   └── PortPilot.UI/                  # C++/WinRT WinUI 3 原生桌面壳
│       ├── Assets/                    # PortPilot.png & PortPilot.ico
│       ├── MainWindow.xaml(.h/.cpp)   # 官方 TitleBar + NavigationView 7 大页面
│       ├── CoreBridge.h(.cpp)         # Rust DLL 加载与 DispatcherQueue 异步封装
│       ├── app.manifest               # DPI 感知与清单
│       └── version.rc                 # 四段版本号 (0.26.1227.0) 与应用图标资源
├── scripts/
│   ├── build-all.ps1                  # Rust + MSBuild + 自包含运行时组装脚本
│   ├── package-portable.ps1           # 扁平根目录便携 ZIP 打包脚本
│   ├── gen-winrt-manifest.ps1         # 非打包 RegFree WinRT 清单生成器
│   └── make-ico.ps1                   # 多分辨率 ICO 生成脚本
└── docs/
    └── screenshots/                   # 界面预览截图
```

---

## 更新日志

完整的版本变更记录请参阅 [CHANGELOG.md](./CHANGELOG.md)。

---

## 许可证

本项目采用 **MIT + NO CLAUDE License (MITNC-1.0)**（`SPDX-License-Identifier: LicenseRef-MITNC-1.0`），详情请参阅 [LICENSE](./LICENSE)。

> **说明**：除 [LICENSE](./LICENSE) 第 2 条所列排除主体（Anthropic, PBC 及其关联方与相关自动化系统）外，任何个人与组织均可免费、自由地使用、复制、修改、合并、发布与分发本项目。
