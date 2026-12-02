# WinGate

在「后台管理」退出软件时，WinGate 会核对所选进程的启动时间。复检会报告可识别的新启动实例，退出操作只针对最初选中的实例。

选择本机端口作为上游代理时，WinGate 会先通过该端口尝试访问百度和 Cloudflare 的 HTTPS 检测地址，至少一处成功后才切换 Windows 网络入口。名单暂停时，单独开启一个软件或一组软件只启用本次选择；直接打开名单总开关则恢复整组选择。

WinGate 是 Windows 10 / 11 x64 上的网络管理工具。你可以让 Edge 等指定软件走本地宽带，让其余软件继续使用原来的代理，也可以在首页查看网站看到的公网 IP 和归属地。

## 直接运行

打开仓库里的 `WinGate-App` 文件夹，双击 **WinGate.exe**，按 Windows 的管理员权限提示启动。复制到其他位置时，请一起复制同级的 `resources` 文件夹。设置、订阅和流量记录保存在 EXE 旁边的 `data` 文件夹，迁移现有配置时一并复制即可。

## 常用软件走本地直连与流量分流对照

1. 打开首页「网络总览」，在「常用软件走本地直连」卡片中直接控制 **Microsoft Edge、微信、QQ、WorkBuddy** 四个常用开关（其余后台程序的明细不在首页铺开，可在左侧「后台管理」单独管理）。
2. 首页下方「正在走代理」与「正在走本地直连」双栏看板及蓝绿速率曲线会实时分开展示两边各自的网速、连接数和具体软件。
3. 点「用 Edge 验证出口 IP」，可在打开的页面核对「My IP」和归属地。

| 你的操作 | 对网络的影响 |
| --- | --- |
| 打开一个软件的开关 | 该软件的新连接走本地宽带或 Wi-Fi。 |
| 关闭一个软件的开关 | 该软件恢复原线路，其他已开启的软件继续直连。自定义软件仍保留在名单里。 |
| 关闭名单总开关，或关闭最后一个软件 | WinGate 先恢复 Windows 的原网络入口，再停止名单专用的后台代理。单独开启的「电脑代理」仍由它自己的开关控制。 |

名单暂停时，单独打开 Edge 或添加一个程序，只会启用这一个软件。要恢复之前整组选择，直接打开名单总开关。

> **若其他代理软件开启了虚拟网卡整机接管（如 `v2rayN` TUN）：**
> 仅依赖 Windows 系统代理入口时，Edge 等浏览器可由 WinGate 分流走本地宽带；但像微信、QQ、WorkBuddy、WPS 等不走系统代理的桌面软件或子进程仍会被外部虚拟网卡截获。如需所有软件 100% 强制走本地宽带，请先在原代理软件关闭虚拟网卡模式（保留如 `10808` 代理端口），再在首页「电脑代理」点击开启代理即可。

## 后台管理（不重要延伸后台治理）

在左侧导航栏打开「后台管理」，WinGate 会实时扫描本机正在运行的后台软件并按家族自动归组（例如将 WPS 延伸后台、电脑小组件、软件升级驻留等自动合为一组），并提供两组快捷控制：

- **一键走本地网络**：整组加入本地宽带直连规则，同时自动涵盖该软件及其延伸子进程所在目录，无需逐一添加 EXE。
- **一键退出并动态复检**：安全结束同家族不重要延伸进程后自动执行两轮复检，核对是否存在残留或自动拉起；内置内核级锁定保护名单，严禁退出 Windows 系统关键组件、笔记本热键驱动、`TranslucentTB`、`EarTrumpet`、网易 UU 远程（`GameViewer` 全家桶及衍生子进程）、WinGate 自身及本机代理核心。

## 后台代理中断时

WinGate 检测到自己的后台代理进程意外停止时，会尝试重启，最多三次。连续失败后，WinGate 会暂停代理，恢复原来的 Windows 网络设置；如果原来的本机代理端口也已关闭，会切回直连。如果你已经手动换到了其他代理，WinGate 会保留当前设置。首页「当前上网方式」会显示恢复结果，诊断日志会记录尝试过程。

## 一键直连

如果希望使用 Windows 系统代理的软件一起走本地，在「网络总览」开启「一键直连」。它会暂停 WinGate 的代理和虚拟网卡接管，并关闭当前用户默认连接的手动代理、自动配置脚本和自动发现。关闭开关时，WinGate 会尝试恢复切换前的设置。其他 VPN 或软件内部设置的代理由对应软件控制。

## 导出诊断日志

需要排查断网、分流或异常闪退时，在「软件设置」点击「导出诊断日志」，选择位置即可保存为 TXT。导出的文本会自动合并历史日志（`wingate.previous.log`）、当前运行日志（`wingate.log`）以及异常崩溃记录（`startup-error.log`），重启后仍完整保留；文件中不包含数据库密码配置，但可能包含 IP 地址、网卡名称和本机路径。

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
