# WinGate

Windows 10 / 11 桌面网络管理工具。可以查看流量、使用代理线路、检查网络和恢复上网设置。界面使用 React，桌面端使用 Tauri 2 和 Rust。

## 直接运行

在 Windows x64 电脑上克隆仓库，打开 `WinGate-App` 文件夹并双击 `WinGate.exe`。请保留同级的 `resources` 文件夹。程序会向 Windows 请求管理员权限，并在本机的 `data` 目录保存设置、订阅和流量历史。

## 一键直连

在「网络总览」开启「一键直连」会暂停 WinGate 的订阅代理和虚拟网卡接管，并关闭当前用户默认 Windows 网络连接的手动代理、自动配置脚本和自动发现。关闭开关会尝试恢复切换前的设置与 WinGate 线路。其他 VPN 和应用自己配置的代理需要在相应软件中关闭。

## 开发

- `npm ci` 安装前端依赖。
- `npm run tauri -- dev` 启动开发环境。
- `cargo test --locked --manifest-path src-tauri/Cargo.toml` 运行后端测试。
- `npm run tauri -- build --no-bundle` 构建桌面 EXE。

前端位于 `src/`，Rust 后端位于 `src-tauri/src/`，运行资源位于 `src-tauri/resources/`。
