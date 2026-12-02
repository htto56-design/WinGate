# WinGate

**只开 WinGate 使用代理**。在「我的线路」导入节点分享链接或订阅，退出 v2rayN，在首页直接打开 **「独立 TUN 模式」** 开关（或在代理来源选择「独立代理」后开启）。首页出现「WinGateTakeover · 运行中」表示虚拟网卡已就绪。已设为直连的软件继续走本地宽带，其余公网流量默认使用选定节点。在「我的线路」点「测 TCP / 测真连接 / 测下载」均使用临时隔离内核完成，不会自动切换全机网络或开启首页 TUN；预选节点后开启独立 TUN 或订阅代理会自动切到你选定的节点。点击关闭代理或关闭「独立 TUN 模式」会释放 WinGate 的网卡并恢复原有网络设置。

如果希望继续由 v2rayN 提供节点，选择「软件组分流」，保留 v2rayN 的本机代理端口并关闭它的 TUN。两种方式的区别在于由哪个软件连接节点。

在「后台管理」退出软件时，WinGate 会核对所选进程的启动时间。复检会报告可识别的新启动实例，退出操作只针对最初选中的实例。

选择本机端口作为上游代理时，WinGate 会先通过该端口尝试访问百度和 Cloudflare 的 HTTPS 检测地址，至少一处成功后才切换 Windows 网络入口。名单暂停时，单独开启一个软件或一组软件只启用本次选择；直接打开名单总开关则恢复整组选择。

WinGate 是 Windows 10 / 11 x64 上的网络管理工具。你可以让 Edge 等指定软件走本地宽带，让其余软件继续使用原来的代理，也可以在首页查看网站看到的公网 IP 和归属地。

## 直接运行

打开仓库里的 `WinGate-App` 文件夹，双击 **WinGate.exe**，按 Windows 的管理员权限提示启动。复制到其他位置时，请一起复制同级的 `resources` 文件夹。设置、订阅和流量记录保存在 EXE 旁边的 `data` 文件夹，迁移现有配置时一并复制即可。

## 首页代理来源、双虚拟网卡态势与分流对照

1. 首页顶部去掉多余大标题后直接展示一句白话状态，并将 **代理来源**（如 `v2rayN (Xray)（127.0.0.1:10808）`）、**外部虚拟网卡**（如 `v2rayN 的虚拟网卡（singbox_tun）` 是否开启）以及 **WinGate 虚拟网卡（`WinGateTakeover`）** 单行横排。
2. IP 归属地卡片采用紧凑两栏设计，分离归属地与 IP 徽章并精确显示 `HH:mm:ss` 刷新时间。
3. 左栏「指定软件强制走代理」新增 **「正在走代理的软件」** 实时列表与强制代理名单双滑动区（各约 3 行可滑动），默认启用 **ChatGPT 与 Codex**（含桌面端、Codex CLI、沙盒服务与内置 Node）、**Google Chrome**（含目录 Helper/更新服务）以及 **Antigravity**（含 `language_server` 与 `.gemini` 插件工具），并支持添加任意 `.exe`。
4. 右栏「常用软件走本地直连」在首页仅精简展示 8 个常用软件：**Microsoft Edge（含更新及目录 helper，并与 Chrome 完全隔离不互抢）**、**微信**、**QQ 与 TIM**、**WorkBuddy（含 AI/沙盒目录）**、**WPS Office（含全套延伸组件）**、**豆包**、**豆包工作 (`DoubaoWork`)**、**Qoder（含 Qoder CN 及插件）**。
5. 左侧「流量明细」新增逐软件三态分流开关（**强制本地 / 强制代理 / 不管**）、**近 30 天（一个月）流量月度汇总**以及 **日志与报错**排查导出面板。

| 你的操作 | 对网络的影响 |
| --- | --- |
| 关闭 v2rayN 的 TUN 并点「开启强制代理」 | WinGate 自建虚拟网卡接管选中走代理的软件（含不走系统代理的桌面端）经 `10808` 等端口转发，未选与直连名单软件走本地宽带。 |
| 打开「常用软件走本地直连」任一开关 | 该软件及其关联延伸子进程直接通过本地物理宽带或 Wi-Fi 联网。 |
| 关闭最后一个直连开关或名单总开关 | 若此时仅由直连名单借用系统代理入口，WinGate 会自动恢复原 Windows 代理设置并停止临时监听进程。 |

> **若 v2rayN 等其他代理软件开启着 TUN 虚拟网卡：**
> 原虚拟网卡正在接管整机流量时，Windows 系统代理入口仅能覆盖遵循系统代理的程序；如需在关闭原软件 TUN 后仍单独让 ChatGPT/Codex、Chrome、Antigravity 走代理、WPS 等走宽带，请在原软件关闭 TUN（保留 `10808` 本地端口），然后在首页「指定软件强制走代理」点击「开启强制代理」即可。

## 关闭 v2rayN 的 TUN 后，单独让软件走代理

1. 保持 v2rayN 运行，关闭它的 TUN，并确认本机端口（常见为 `10808`）。
2. 在首页左栏「指定软件强制走代理」确认 **ChatGPT 与 Codex**、**Google Chrome**、**Antigravity** 或你手动添加的程序开关已打开，点右上角「开启强制代理」。
3. WinGate 会自建虚拟网卡 `WinGateTakeover`，把已选软件及关联后台组件强行转发到 v2rayN 本地端口，同时让右栏本地直连软件（如 Edge、微信、QQ、WorkBuddy、WPS）与其余普通程序直接走宽带。
4. 点击「关闭代理」即可停止 `WinGateTakeover` 虚拟网卡并恢复原 Windows 代理设置。

## 软件分流备份与规则库检查

在「设置 → 软件分流备份」保存或恢复 JSON 文件。备份包含名单总开关、Edge 等常用软件开关、自定义及已暂停程序和后台软件目录规则。恢复前会请你确认，应用后运行中的分流也会更新。订阅、代理端口和流量历史单独保存在本机。

「设置 → IP 与域名规则库」显示三个数据文件的本地修改日期。点击「检查更新」会获取 MetaCubeX 的 GitHub 发布信息，并在本机核对 SHA-256。两份内容有差异时会标明，检查不会下载或替换规则文件。

## 后台管理（不重要延伸后台治理）

在左侧导航栏打开「后台管理」，WinGate 会实时扫描本机正在运行的后台软件并按家族自动归组（例如将 WPS 延伸后台、电脑小组件、软件升级驻留等自动合为一组），并提供两组快捷控制：

- **一键走本地网络**：整组加入本地宽带直连规则，同时自动涵盖该软件及其延伸子进程所在目录，无需逐一添加 EXE。
- **一键退出并动态复检**：安全结束同家族不重要延伸进程后自动执行两轮复检，核对是否存在残留或自动拉起；内置内核级锁定保护名单，严禁退出 Windows 系统关键组件、笔记本热键驱动、`TranslucentTB`、`EarTrumpet`、网易 UU 远程（`GameViewer` 全家桶及衍生子进程）、WinGate 自身及本机代理核心。

## 后台代理中断时

WinGate 检测到自己的后台代理进程意外停止时，会尝试重启，最多三次。连续失败后，WinGate 会暂停代理，恢复原来的 Windows 网络设置；如果原来的本机代理端口也已关闭，会切回直连。如果你已经手动换到了其他代理，WinGate 会保留当前设置。首页「当前上网方式」会显示恢复结果，诊断日志会记录尝试过程。

## 一键直连

如果希望使用 Windows 系统代理的软件一起走本地，在「网络总览」开启「一键直连」。它会暂停 WinGate 的代理和虚拟网卡接管，并关闭当前用户默认连接的手动代理、自动配置脚本和自动发现。关闭开关时，WinGate 会尝试恢复切换前的设置。其他 VPN 或软件内部设置的代理由对应软件控制。

## 查看日志报错与导出诊断日志

需要排查断网、分流、独立 TUN 切换、节点隔离测速失败或异常闪退时，可在左侧 **「流量明细 → 日志与报错」** 直接检索最近 `[ERROR]` 报错与崩溃记录，也可以在 **「流量明细 → 日志与报错」** 或 **「软件设置」** 点击「导出诊断日志」保存为 TXT。导出的文本会自动合并历史日志（`wingate.previous.log`）、当前运行日志（`wingate.log`，含 `set_home_tun` 与 `measure_node` 记录）以及异常崩溃记录（`startup-error.log`），重启后仍完整保留；文件中不包含数据库密码配置，但可能包含 IP 地址、网卡名称和本机路径。

## 从源码构建 EXE

查找某个功能对应的代码，可以从 [开发导航](AGENTS.md) 开始。

直接在包含本 README 与 `package.json` 的仓库根目录打开 PowerShell，准备 Windows x64、Node.js 与 npm、Rust MSVC 工具链、Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载及 Windows SDK（桌面界面依赖 Microsoft Edge WebView2）。

```powershell
npm ci
npm run tauri -- build --no-bundle
```

生成的可执行文件位于 `src-tauri/target/release/wingate.exe`。部署或更新便携目录 `WinGate-App/` 时，用新版 EXE 替换 `WinGate-App/WinGate.exe` 并保证同级 `resources/` 与 `src-tauri/resources/` 一致即可；切勿删除或覆盖原有的 `WinGate-App/data/wingate.db` 用户数据文件。

| 开发操作 | 命令 |
| --- | --- |
| 启动桌面开发环境 | `npm run tauri -- dev` |
| 检查 TypeScript 并构建前端 | `npm run build` |
| 运行后端全量常规测试 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml` |
| 运行本机分流实测与还原测试 | `cargo test --locked --lib --manifest-path src-tauri/Cargo.toml live_direct_switch_works_when_system_proxy_disabled_and_restores_cleanly -- --ignored --nocapture` |

界面代码在 `src/`，Windows 网络管理和其他 Rust 代码在 `src-tauri/src/`。构建资源位于 `src-tauri/resources/`，其中包括负责分流的 `mihomo.exe`、虚拟网卡组件和 IP、域名规则数据。
