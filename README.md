# WinGate

WinGate 是 Windows 10 / 11 x64 上的网络管理工具。你可以让 Edge 等指定软件走本地宽带，让其余软件继续使用原来的代理，也可以在首页查看网站看到的公网 IP 和归属地。

## 直接运行

打开仓库里的 `WinGate-App` 文件夹，双击 **WinGate.exe**，按 Windows 的管理员权限提示启动。复制到其他位置时，请一起复制同级的 `resources` 文件夹。设置、订阅和流量记录保存在 EXE 旁边的 `data` 文件夹，迁移现有配置时一并复制即可。

## 只让 Edge 或指定软件走本地

1. 打开首页「网络总览」，找到「指定软件走本地网络」。
2. 打开 Microsoft Edge 旁边的开关。要添加其他程序，点「添加其他软件」，选择正在运行的程序或它的 EXE 文件。
3. 点「用我正在使用的 Edge 查 IP」，在打开的页面查看「My IP」和归属地。切换开关后刷新页面，让浏览器发起新请求。

| 你的操作 | 对网络的影响 |
| --- | --- |
| 打开一个软件的开关 | 该软件的新连接走本地宽带或 Wi-Fi。 |
| 关闭一个软件的开关 | 该软件恢复原线路，其他已开启的软件继续直连。自定义软件仍保留在名单里。 |
| 关闭名单总开关，或关闭最后一个软件 | WinGate 先恢复 Windows 的原网络入口，再停止名单专用的后台代理。单独开启的「电脑代理」仍由它自己的开关控制。 |

## 一键直连

如果希望使用 Windows 系统代理的软件一起走本地，在「网络总览」开启「一键直连」。它会暂停 WinGate 的代理和虚拟网卡接管，并关闭当前用户默认连接的手动代理、自动配置脚本和自动发现。关闭开关时，WinGate 会尝试恢复切换前的设置。其他 VPN 或软件内部设置的代理由对应软件控制。

## 导出诊断日志

需要排查断网或代理切换时，在「软件设置」点「导出诊断日志」，选择位置并保存为 TXT。重启后仍能导出近期记录，文件中可能包含 IP 地址、网卡名称和本机路径。

## 从源码构建 EXE

查找某个功能对应的代码，可以从[开发导航](AGENTS.md)开始。

源码 ZIP 面向开发者，包含前后端代码、依赖锁文件和构建所需的运行资源。解压后，在包含本 README 和 `package.json` 的目录打开 PowerShell。

准备 Windows x64、Node.js 与 npm、Rust 的 MSVC 工具链、Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载及 Windows SDK。桌面界面运行时需要 Microsoft Edge WebView2。

```powershell
npm ci
npm run tauri -- build --no-bundle
```

生成的文件是 `src-tauri/target/release/wingate.exe`。想单独放到一个文件夹里运行时，把这个 EXE 和整个 `src-tauri/resources` 文件夹复制过去，让 EXE 和 `resources` 同级即可。

| 开发操作 | 命令 |
| --- | --- |
| 启动桌面开发环境 | `npm run tauri -- dev` |
| 检查 TypeScript 并构建前端 | `npm run build` |
| 运行后端常规测试 | `cargo test --locked --manifest-path src-tauri/Cargo.toml` |

界面代码在 `src/`，Windows 网络管理和其他 Rust 代码在 `src-tauri/src/`。构建资源位于 `src-tauri/resources/`，其中包括负责分流的 `mihomo.exe`、虚拟网卡组件和 IP、域名规则数据。
