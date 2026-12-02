# WinGate 开发导航

这是项目的源码索引。日常使用和首次构建步骤见 [README](README.md)。开发时先在下表找到功能，再沿对应入口追踪。

## 按功能找文件

| 要改什么 | 界面入口 | 后端或关键逻辑 |
| --- | --- | --- |
| 首页布局、侧栏与页签 | [首页](src/pages/HomePage.tsx)、[代理与直连双栏看板](src/components/TrafficSplitBoard.tsx)、[窗口布局](src/layout/AppShell.tsx)、[导航文案](src/layout/navigation.ts) | 窗口与托盘生命周期在 [lib.rs](src-tauri/src/lib.rs) |
| 后台扫描、延伸进程组退出/直连、卸载微软小组件 | [后台管理页](src/pages/BackgroundAppsPage.tsx)、[Zustand 状态](src/stores/useAppStore.ts) | [procman.rs](src-tauri/src/windows/procman.rs) 基于 Session 0 与硬性免杀白名单（含 `TranslucentTB`、`EarTrumpet`、网易 UU 远程 `GameViewer` 全套服务及衍生子进程树）做内核级防误杀保护、两轮动态退出复检、彻底卸载微软小组件 (`uninstall_windows_widgets`)；[state.rs](src-tauri/src/state.rs) 中的 `set_background_group_direct` |
| 首页四项常用软件直连开关（Edge、微信、QQ、WorkBuddy） | [DirectWhitelistCard.tsx](src/components/DirectWhitelistCard.tsx) | [state.rs](src-tauri/src/state.rs) 中的 `apply_app_routes`、`save_policy_settings`、`stop_gateway_inner`，进程名、`PROCESS-PATH-REGEX` 与 `direct-nameserver` 规则由 [synthesizer.rs](src-tauri/src/config/synthesizer.rs) 生成，外部虚拟网卡冲突识别 (`conflict_tun_name` / `bypassed_by_tun`) 与代理/直连流量拆分在 [netmon.rs](src-tauri/src/windows/netmon.rs) 与 [telemetry.rs](src-tauri/src/core/telemetry.rs) |
| 电脑代理、一键直连、恢复原网络 | [电脑代理卡片](src/components/ForceTakeoverCard.tsx)、[首页](src/pages/HomePage.tsx)、[恢复网络页](src/pages/RecoveryPage.tsx) | [state.rs](src-tauri/src/state.rs) 的 `start_takeover_locked`、`set_direct_with`、`run_network_rescue`，Windows 代理读写在 [sysproxy.rs](src-tauri/src/windows/sysproxy.rs) |
| 后台代理崩溃后自动恢复 | [首页的当前上网方式](src/pages/HomePage.tsx) | [核心守护](src-tauri/src/core/telemetry.rs) 检查子进程，[recover_crashed_core](src-tauri/src/state.rs) 重启或释放入口，[restore_on_stop](src-tauri/src/windows/sysproxy.rs) 恢复 Windows 设置。测试名以 `core_crash_` 开头。 |
| IP、归属地、WebRTC 检测 | [NetworkAuditPage.tsx](src/pages/NetworkAuditPage.tsx)、[WebRTC 检测](src/utils/webrtcCheck.ts) | [出口和 DNS 探测](src-tauri/src/windows/security.rs)、[归属地查询](src-tauri/src/windows/geo.rs) |
| 软件流量、网卡、端口及实际线路 | [DevicesPage.tsx](src/pages/DevicesPage.tsx)、[直连卡片](src/components/DirectWhitelistCard.tsx) | [Windows 采样](src-tauri/src/windows/netmon.rs)、[遥测和核心守护](src-tauri/src/core/telemetry.rs)、[mihomo 控制接口](src-tauri/src/core/mihomo.rs) |
| 订阅、节点与规则生成 | [SubscriptionsPage.tsx](src/pages/SubscriptionsPage.tsx)、[导入弹窗](src/components/SubscriptionModal.tsx) | [订阅解析](src-tauri/src/config/parser.rs)、[配置生成](src-tauri/src/config/synthesizer.rs) |
| 设置持久化与开机启动 | [SettingsPage.tsx](src/pages/SettingsPage.tsx) | [设置模型](src-tauri/src/models.rs)、[SQLite 读写](src-tauri/src/storage/db.rs)、[Windows 自启动](src-tauri/src/windows/autostart.rs) |
| 软件组代理或直连（v2rayN 关闭 TUN） | [代理方式](src/components/ForceTakeoverCard.tsx)、[整组选路](src/components/FamilyRoutes.tsx) | [软件组与规则优先级](src-tauri/src/config/synthesizer.rs)、[接管及恢复](src-tauri/src/state.rs)，按组选择保存在设置与分流备份中。 |
| 备份软件分流、手动检查规则库 | [设置页](src/pages/SettingsPage.tsx) | [备份校验与恢复](src-tauri/src/storage/backup.rs)、[规则文件比对](src-tauri/src/storage/rule_files.rs)，命令入口在 [commands.rs](src-tauri/src/commands.rs) |
| 导出诊断日志 | [SettingsPage.tsx](src/pages/SettingsPage.tsx) 的 `exportLog` | [commands.rs](src-tauri/src/commands.rs) 的 `export_diagnostic_log` 打开保存对话框，[logs.rs](src-tauri/src/storage/logs.rs) 负责 `wingate.previous.log` / `wingate.log` 轮换写入与崩溃记录 `startup-error.log` 合并导出 |

## 从一个按钮追到 Windows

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
| 生成可直接运行的 EXE | `npm run tauri -- build --no-bundle` |

`live_app_switch_releases_owned_core_and_restores_network` 与 `live_direct_switch_works_when_system_proxy_disabled_and_restores_cleanly` 位于 [state.rs](src-tauri/src/state.rs)，会在宿主机上临时启动核心并自动完整还原 Windows 代理状态，默认跳过。

仓库中的便携版位于 `WinGate-App/`：其中的 `data/` 保存用户设置、订阅、数据库及运行/崩溃日志（更新 EXE 时注意保留 `data/wingate.db`）；构建产出 `src-tauri/target/release/wingate.exe` 搭配 `src-tauri/resources/` 即可更新便携版。新增功能或移动入口时，同步更新本索引对应行。
