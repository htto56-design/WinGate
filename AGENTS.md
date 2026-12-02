# WinGate 开发导航

这是项目的源码索引。日常使用和首次构建步骤见 [README](README.md)。开发时先在下表找到功能，再沿对应入口追踪。

## 按功能找文件

| 要改什么 | 界面入口 | 后端或关键逻辑 |
| --- | --- | --- |
| 首页布局、独立 TUN 开关、代理来源与双虚拟网卡态势 | [首页](src/pages/HomePage.tsx)、[代理与直连双栏看板](src/components/TrafficSplitBoard.tsx)、[窗口布局](src/layout/AppShell.tsx)、[导航文案](src/layout/navigation.ts) | 窗口与托盘生命周期在 [lib.rs](src-tauri/src/lib.rs)；代理来源、`v2rayN` 虚拟网卡归属与 `WinGateTakeover` 状态检测在 [netmon.rs](src-tauri/src/windows/netmon.rs) 与 [telemetry.rs](src-tauri/src/core/telemetry.rs)；首页提供「独立 TUN 模式」与「一键直连」双联开关（命令 `set_home_tun`），单行横排三项态势卡片 |
| 后台扫描、延伸进程组退出/直连、卸载微软小组件 | [后台管理页](src/pages/BackgroundAppsPage.tsx)、[Zustand 状态](src/stores/useAppStore.ts) | [procman.rs](src-tauri/src/windows/procman.rs) 基于 Session 0 与硬性免杀白名单（含 `TranslucentTB`、`EarTrumpet`、网易 UU 远程 `GameViewer` 全套服务及衍生子进程树）做内核级防误杀保护、两轮动态退出复检、彻底卸载微软小组件 (`uninstall_windows_widgets`)；[state.rs](src-tauri/src/state.rs) 中的 `set_background_group_direct` |
| 首页常用软件直连（Edge、微信、QQ、WorkBuddy、WPS、豆包、豆包工作、Qoder）与自定义 `.exe` | [DirectWhitelistCard.tsx](src/components/DirectWhitelistCard.tsx)、[家族映射工具](src/utils/appFamilies.ts)、[行内状态与选程序控件](src/components/AppRouteInlineStatus.tsx) | [state.rs](src-tauri/src/state.rs) 中的 `apply_app_routes`、`effective_family_routes`、`save_policy_settings`、`has_direct_rules`、`stop_gateway_inner`，进程名、`PROCESS-PATH-REGEX` 与 `direct-nameserver` 规则由 [synthesizer.rs](src-tauri/src/config/synthesizer.rs) 生成 |
| 指定软件强制走代理（ChatGPT/Codex、Chrome、Antigravity、正在走代理实况列表及自定义 `.exe`） | [ForceTakeoverCard.tsx](src/components/ForceTakeoverCard.tsx)、[FamilyRoutes.tsx](src/components/FamilyRoutes.tsx) | [models.rs](src-tauri/src/models.rs) 中的 `default_family_routes`，[db.rs](src-tauri/src/storage/db.rs) 中的 `family_routes_defaults_v2`/`v3` 迁移，[commands.rs](src-tauri/src/commands.rs) 中的 `apply_proxy_routes` 与 `pick_route_executable`，以及 [state.rs](src-tauri/src/state.rs) 的 `start_takeover_locked` / `toggle_force_takeover` |
| 后台代理崩溃后自动恢复 | [首页的当前上网方式](src/pages/HomePage.tsx) | [核心守护](src-tauri/src/core/telemetry.rs) 检查子进程，[recover_crashed_core](src-tauri/src/state.rs) 重启或释放入口，[restore_on_stop](src-tauri/src/windows/sysproxy.rs) 恢复 Windows 设置。测试名以 `core_crash_` 开头。 |
| IP、归属地、WebRTC 检测（精确到秒刷新时间） | [NetworkAuditPage.tsx](src/pages/NetworkAuditPage.tsx)、[WebRTC 检测](src/utils/webrtcCheck.ts) | [出口和 DNS 探测](src-tauri/src/windows/security.rs)、[归属地查询](src-tauri/src/windows/geo.rs) |
| 软件流量、近 30 天月度汇总、三态分流开关（强制本地/代理/不管） | [DevicesPage.tsx](src/pages/DevicesPage.tsx)、[三态开关](src/components/AppRouteModeControl.tsx)、[右侧详情](src/layout/RightInspector.tsx) | [Windows 采样](src-tauri/src/windows/netmon.rs)、[遥测和核心守护](src-tauri/src/core/telemetry.rs)（30 天记录在 [db.rs](src-tauri/src/storage/db.rs)）、[mihomo 控制接口](src-tauri/src/core/mihomo.rs) |
| 订阅、隔离三指标测速与节点预选 | [SubscriptionsPage.tsx](src/pages/SubscriptionsPage.tsx)、[nodeMeasurements.ts](src/stores/nodeMeasurements.ts)、[导入弹窗](src/components/SubscriptionModal.tsx)、[右侧详情](src/layout/RightInspector.tsx) | [订阅解析](src-tauri/src/config/parser.rs)、[隔离测速模块](src-tauri/src/core/node_test.rs)（`measure_node` / `cancel_node_test`，支持 TCP / 真连接延迟 / 峰值下载 MB/s 与进度事件 `node-test-progress`，绑定物理网卡并过滤环回地址且不切换首页 TUN）、[配置生成](src-tauri/src/config/synthesizer.rs) 及 `apply_preferred_selected_node` 预选同步 |
| 设置持久化与开机启动 | [SettingsPage.tsx](src/pages/SettingsPage.tsx) | [设置模型](src-tauri/src/models.rs)、[SQLite 读写](src-tauri/src/storage/db.rs)、[Windows 自启动](src-tauri/src/windows/autostart.rs) |
| 一键直连与网络恢复 | [首页](src/pages/HomePage.tsx)、[恢复网络页](src/pages/RecoveryPage.tsx) | [state.rs](src-tauri/src/state.rs) 的 `set_direct_with`、`run_network_rescue`，Windows 代理读写在 [sysproxy.rs](src-tauri/src/windows/sysproxy.rs) |
| 备份软件分流、手动检查规则库 | [设置页](src/pages/SettingsPage.tsx) | [备份校验与恢复](src-tauri/src/storage/backup.rs)、[规则文件比对](src-tauri/src/storage/rule_files.rs)，命令入口在 [commands.rs](src-tauri/src/commands.rs) |
| 错误报错查看与诊断日志导出 | [日志面板](src/components/DiagnosticLogsPanel.tsx)、[SettingsPage.tsx](src/pages/SettingsPage.tsx)、[DevicesPage.tsx](src/pages/DevicesPage.tsx) | [commands.rs](src-tauri/src/commands.rs) 的 `diagnostic_logs_read`、`export_diagnostic_log` 与 [logs.rs](src-tauri/src/storage/logs.rs) 负责 `wingate.previous.log` / `wingate.log` 轮换及 `startup-error.log` 合并导出；`set_home_tun` 切换与 `measure_node` 隔离测速的运行/报错日志同样统一写入并纳入导出 |

## 从一个按钮追到 Windows

首页「独立 TUN 模式」从 [HomePage.tsx](src/pages/HomePage.tsx) 经 `setHomeTun` 进入 [commands.rs](src-tauri/src/commands.rs) 与 [state.rs](src-tauri/src/state.rs) 的 `set_home_tun` → `start_takeover_locked`（`wingate_sub`）或平滑升级 `list_owns_core()`；左栏「指定软件强制走代理」从 [ForceTakeoverCard.tsx](src/components/ForceTakeoverCard.tsx) 进入 `start_takeover_locked`，同时检查控制接口和 `WinGateTakeover` 网卡。「我的线路」批量与单节点 TCP / 真连接 / 下载测速则从 [SubscriptionsPage.tsx](src/pages/SubscriptionsPage.tsx) 与 [RightInspector.tsx](src/layout/RightInspector.tsx) 经 [nodeMeasurements.ts](src/stores/nodeMeasurements.ts) 调用 [node_test.rs](src-tauri/src/core/node_test.rs)，通过隔离临时 `mihomo` 实例运行，不切换全机网络与首页独立 TUN。VLESS 分享链接的传输与 REALITY 参数在 [parser.rs](src-tauri/src/config/parser.rs) 解析。

界面通常经 [Zustand 状态](src/stores/useAppStore.ts) 或直接经 [Tauri API](src/api/tauri.ts) 调用 Rust。[commands.rs](src-tauri/src/commands.rs) 实现命令，[lib.rs](src-tauri/src/lib.rs) 的 `generate_handler!` 注册命令并注册崩溃日志钩子。新增跨端字段时对照 [TypeScript 类型](src/types/index.ts) 和 [Rust 模型](src-tauri/src/models.rs)。

## 运行与验证

| 目标 | 在仓库根目录执行 |
| --- | --- |
| 安装锁定的前端依赖 | `npm ci` |
| 检查 TypeScript 与前端构建 | `npm run build` |
| 全部常规后端测试（含 `mihomo -t` 校验） | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml` |
| 只测日志轮换、崩溃日志与合并导出 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml storage::logs::tests` |
| 动态杀进程与两轮残留复检实测 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml windows::procman::tests -- --nocapture` |
| 宿主机关闭系统代理下实机分流与还原测试 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml live_direct_switch_works_when_system_proxy_disabled_and_restores_cleanly -- --ignored --nocapture` |
| 原系统代理分流往返实机测试 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml live_app_switch_releases_owned_core_and_restores_network -- --ignored --nocapture` |
| 只测隔离节点测速（含真实 `mihomo` 环回验证） | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml core::node_test::tests -- --nocapture` |
| 生成可直接运行的 EXE | `npm run tauri -- build --no-bundle` |

`live_app_switch_releases_owned_core_and_restores_network` 与 `live_direct_switch_works_when_system_proxy_disabled_and_restores_cleanly` 位于 [state.rs](src-tauri/src/state.rs)，会在宿主机上临时启动核心并自动完整还原 Windows 代理状态，默认跳过。

仓库中的便携版位于 `WinGate-App/`：其中的 `data/` 保存用户设置、订阅、数据库及运行/崩溃日志（更新 EXE 时注意保留 `data/wingate.db`）；构建产出 `src-tauri/target/release/wingate.exe` 搭配 `src-tauri/resources/` 即可更新便携版。新增功能或移动入口时，同步更新本索引对应行。
