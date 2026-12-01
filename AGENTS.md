# WinGate 开发导航

这是项目的源码索引。日常使用和首次构建步骤见 [README](README.md)。开发时先在下表找到功能，再沿对应入口追踪。

## 按功能找文件

| 要改什么 | 界面入口 | 后端或关键逻辑 |
| --- | --- | --- |
| 首页布局、侧栏与页签 | [首页](src/pages/HomePage.tsx)、[窗口布局](src/layout/AppShell.tsx)、[导航文案](src/layout/navigation.ts) | 窗口与托盘生命周期在 [lib.rs](src-tauri/src/lib.rs) |
| Edge、微信、自定义软件的直连开关 | [DirectWhitelistCard.tsx](src/components/DirectWhitelistCard.tsx) | [state.rs](src-tauri/src/state.rs) 中的 `apply_app_routes`、`save_policy_settings`、`stop_gateway_inner`，进程规则由 [synthesizer.rs](src-tauri/src/config/synthesizer.rs) 生成 |
| 电脑代理、一键直连、恢复原网络 | [电脑代理卡片](src/components/ForceTakeoverCard.tsx)、[首页](src/pages/HomePage.tsx)、[恢复网络页](src/pages/RecoveryPage.tsx) | [state.rs](src-tauri/src/state.rs) 的 `start_takeover_locked`、`set_direct_with`、`run_network_rescue`，Windows 代理读写在 [sysproxy.rs](src-tauri/src/windows/sysproxy.rs) |
| IP、归属地、WebRTC 检测 | [NetworkAuditPage.tsx](src/pages/NetworkAuditPage.tsx)、[WebRTC 检测](src/utils/webrtcCheck.ts) | [出口和 DNS 探测](src-tauri/src/windows/security.rs)、[归属地查询](src-tauri/src/windows/geo.rs) |
| 软件流量、网卡、端口及实际线路 | [DevicesPage.tsx](src/pages/DevicesPage.tsx)、[直连卡片](src/components/DirectWhitelistCard.tsx) | [Windows 采样](src-tauri/src/windows/netmon.rs)、[遥测和核心守护](src-tauri/src/core/telemetry.rs)、[mihomo 控制接口](src-tauri/src/core/mihomo.rs) |
| 订阅、节点与规则生成 | [SubscriptionsPage.tsx](src/pages/SubscriptionsPage.tsx)、[导入弹窗](src/components/SubscriptionModal.tsx) | [订阅解析](src-tauri/src/config/parser.rs)、[配置生成](src-tauri/src/config/synthesizer.rs) |
| 设置持久化与开机启动 | [SettingsPage.tsx](src/pages/SettingsPage.tsx) | [设置模型](src-tauri/src/models.rs)、[SQLite 读写](src-tauri/src/storage/db.rs)、[Windows 自启动](src-tauri/src/windows/autostart.rs) |
| 导出诊断日志 | [SettingsPage.tsx](src/pages/SettingsPage.tsx) 的 `exportLog` | [commands.rs](src-tauri/src/commands.rs) 的 `export_diagnostic_log` 打开保存对话框，[logs.rs](src-tauri/src/storage/logs.rs) 负责写入、轮换和导出 |

## 从一个按钮追到 Windows

界面通常经 [Zustand 状态](src/stores/useAppStore.ts) 或直接经 [Tauri API](src/api/tauri.ts) 调用 Rust。[commands.rs](src-tauri/src/commands.rs) 实现命令，[lib.rs](src-tauri/src/lib.rs) 的 `generate_handler!` 注册命令。新增跨端字段时对照 [TypeScript 类型](src/types/index.ts) 和 [Rust 模型](src-tauri/src/models.rs)。

## 运行与验证

| 目标 | 在仓库根目录执行 |
| --- | --- |
| 安装锁定的前端依赖 | `npm ci` |
| 检查 TypeScript 与前端构建 | `npm run build` |
| 全部常规后端测试 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml` |
| 只测日志轮换和导出 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml storage::logs::tests` |
| 生成可直接运行的 EXE | `npm run tauri -- build --no-bundle` |

现有的 Windows 分流实机测试叫 `live_app_switch_releases_owned_core_and_restores_network`，位于 [state.rs](src-tauri/src/state.rs)。它会临时切换真实 Windows 代理，默认跳过，普通构建和日志测试均可独立执行。

仓库中的便携版在 `WinGate-App/`。其中的 `data/` 保存用户设置、订阅和运行日志。源码 ZIP 从 Git 中的开发文件生成，带上 `src-tauri/resources/` 用于重建应用。新增功能或移动入口时，同步更新本索引对应行。
