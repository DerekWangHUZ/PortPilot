PortPilot (Windows x64 Portable)
==================================

面向 Clash Verge Rev 用户的本地代理端口管理工具（Rust + WinUI 3）。

使用说明：
1. 确保 Clash Verge Rev 正在运行（支持服务模式与边车模式，自动发现 Named Pipe）。
2. 直接双击运行本目录中的 PortPilot.exe（绿色便携，无需安装，无需 .NET 运行时）。
3. 在「端口映射」页新建或批量创建本地代理端口，每个端口可独立开关、独立选择节点、独立测速与端到端连通检测。
4. 关闭 PortPilot 窗口后，本程序进程立即完全退出（无托盘、无常驻、无后台服务），已开启的端口继续由 Clash Verge Rev 的 verge-mihomo 内核维持监听。
5. 所有配置、自动快照备份、运行记录与日志均保存在本目录的 data\ 文件夹中；如需恢复 Clash Verge Rev 原状，可在「备份与回滚」页一键回滚或点击「清理全部注入」。
