pub mod commands;
pub mod config;
pub mod core;
pub mod models;
pub mod state;
pub mod storage;
pub mod windows;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewWindowBuilder, WindowEvent};

use crate::core::telemetry::spawn_telemetry_worker;
use crate::state::AppState;
use crate::windows::autostart;

const TRAY_ID: &str = "wingate-tray";
const TRAY_ICON_ACTIVE: &[u8] = include_bytes!("../icons/tray-active.png");
const TRAY_ICON_PAUSED: &[u8] = include_bytes!("../icons/tray-paused.png");

fn load_tray_icon(enabled: bool) -> Option<tauri::image::Image<'static>> {
    let bytes = if enabled {
        TRAY_ICON_ACTIVE
    } else {
        TRAY_ICON_PAUSED
    };
    tauri::image::Image::from_bytes(bytes).ok()
}

pub fn trigger_clean_exit(app: AppHandle, state: Arc<AppState>) {
    if state.exit_pending.swap(true, Ordering::SeqCst) { return; }
    std::thread::spawn(move || {
        match state.shutdown_all_processes_and_save_history() {
            Ok(()) => {
                state.append_log("已恢复网络并回收 WinGate 代理进程，退出");
                app.exit(0);
            }
            Err(err) => {
                state.exit_pending.store(false, Ordering::SeqCst);
                let message = format!("退出未完成：{err}");
                state.append_log(&message);
                show_or_recreate_main_window(&app);
                let _ = app.emit("wingate://exit-error", message);
            }
        }
    });
}

/// 精简清晰的 4 项托盘右键菜单（普通人一眼看懂）
fn build_tray_menu(app: &AppHandle, state: &AppState) -> tauri::Result<Menu<tauri::Wry>> {
    let enabled = *state.enabled.lock().unwrap();
    let is_takeover = state.force_takeover.lock().unwrap().enabled;

    let toggle_label = if is_takeover {
        "关闭全局网络接管"
    } else if enabled {
        "暂停网络代理"
    } else {
        "开启全局网络接管"
    };

    let open_item = MenuItem::with_id(app, "tray_open", "打开主界面", true, None::<&str>)?;
    let toggle_item = MenuItem::with_id(app, "tray_toggle", toggle_label, true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let rescue_item =
        MenuItem::with_id(app, "tray_rescue", "一键恢复默认网络", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(
        app,
        "tray_quit",
        "彻底退出（结束全部进程）",
        true,
        None::<&str>,
    )?;

    Menu::with_items(
        app,
        &[
            &open_item,
            &toggle_item,
            &sep1,
            &rescue_item,
            &sep2,
            &quit_item,
        ],
    )
}

/// 状态变更时同步刷新托盘文案与图标
pub fn refresh_tray_menu(app: &AppHandle, state: &AppState) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = build_tray_menu(app, state) {
            let _ = tray.set_menu(Some(menu));
        }
        let enabled = *state.enabled.lock().unwrap();
        let is_takeover = state.force_takeover.lock().unwrap().enabled;
        let tooltip = if is_takeover {
            "WinGate · 全局接管中"
        } else if enabled {
            "WinGate · 代理运行中"
        } else {
            "WinGate · 后台监控流量中"
        };
        let _ = tray.set_tooltip(Some(tooltip));
        if let Some(icon) = load_tray_icon(enabled || is_takeover) {
            let _ = tray.set_icon(Some(icon));
        }
    }
}

/// 打开主窗口（关闭时只是隐藏，这里瞬间恢复，不再销毁重建 WebView）
pub fn show_or_recreate_main_window(app: &AppHandle) {
    if let Some(state) = app.try_state::<Arc<AppState>>() {
        state.window_visible.store(true, Ordering::SeqCst);
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        return;
    }

    if let Some(win_cfg) = app.config().app.windows.first() {
        if let Ok(win) = WebviewWindowBuilder::from_config(app, win_cfg).and_then(|b| b.build()) {
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init();

    // 单实例保护：防止用户重复双击启动多个实例导致数据库锁死或界面报错
    if !autostart::try_acquire_single_instance() {
        return;
    }

    // WebView2 便携加固：不走系统代理，并将用户数据目录放在同级 data/webview2 下
    if let Ok(paths) = crate::state::AppPaths::resolve(None) {
        let wv_dir = paths.data_dir.join("webview2");
        let _ = std::fs::create_dir_all(&wv_dir);
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &wv_dir);
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--no-proxy-server");

        let data_dir = paths.data_dir.clone();
        std::panic::set_hook(Box::new(move |info| {
            crate::storage::logs::write_crash_log(
                &data_dir,
                &format!("WinGate 异常中断: {info}"),
            );
        }));
    }

    let silent_launch = std::env::args().any(|a| a == "--silent");

    let app = tauri::Builder::default()
        .manage(crate::core::node_test::TestControl::default())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let resource_hint = app.path().resource_dir().ok();
            let state = Arc::new(
                AppState::initialize(resource_hint).expect("初始化 WinGate 控制平面失败"),
            );
            app.manage(state.clone());

            // 后台线程异步加载离线归属库并同步默认开机自启/托盘偏好，确保窗口秒开不卡顿
            let bg_state = state.clone();
            std::thread::spawn(move || {
                bg_state.run_background_init();
            });

            // 静默自启动时直接收进右下角托盘，不弹主窗口打扰
            if silent_launch {
                state.window_visible.store(false, Ordering::SeqCst);
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                }
            }

            let menu = build_tray_menu(app.handle(), &state)?;
            let mut tray_builder = TrayIconBuilder::with_id(TRAY_ID)
                .menu(&menu)
                .tooltip("WinGate · 后台监控流量中")
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_or_recreate_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| {
                    let state = app.state::<Arc<AppState>>().inner().clone();
                    let handle = app.clone();
                    match event.id().as_ref() {
                        "tray_open" => {
                            show_or_recreate_main_window(&handle);
                        }
                        "tray_toggle" => {
                            tauri::async_runtime::spawn(async move {
                                let is_takeover = state.force_takeover.lock().unwrap().enabled;
                                let enabled = *state.enabled.lock().unwrap();
                                if is_takeover {
                                    let _ = state
                                        .toggle_force_takeover(false, None, None, None)
                                        .await;
                                } else if enabled {
                                    let _ = state.stop_gateway().await;
                                } else if state
                                    .toggle_force_takeover(true, None, None, None)
                                    .await
                                    .is_err()
                                {
                                    show_or_recreate_main_window(&handle);
                                }
                                refresh_tray_menu(&handle, &state);
                                let _ = handle
                                    .emit("wingate://state-changed", state.gateway_snapshot());
                            });
                        }
                        "tray_rescue" => {
                            tauri::async_runtime::spawn(async move {
                                let report = state.run_network_rescue().await;
                                refresh_tray_menu(&handle, &state);
                                let _ = handle.emit("wingate://rescue-done", &report);
                                let _ = handle
                                    .emit("wingate://state-changed", state.gateway_snapshot());
                            });
                        }
                        "tray_quit" => {
                            trigger_clean_exit(handle, state);
                        }
                        _ => {}
                    }
                });

            if let Some(icon) =
                load_tray_icon(false).or_else(|| app.default_window_icon().cloned())
            {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            let resume = state.clone();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                match resume.resume_app_routes().await {
                    Ok(true) => {
                        refresh_tray_menu(&handle, &resume);
                        let _ = handle.emit("wingate://state-changed", resume.gateway_snapshot());
                    }
                    Err(err) => resume.append_log(&format!("恢复直连名单失败：{err}")),
                    Ok(false) => {}
                }
            });
            spawn_telemetry_worker(app.handle().clone(), state);

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(true) = event {
                if let Some(state) = window.app_handle().try_state::<Arc<AppState>>() {
                    state.window_visible.store(true, Ordering::SeqCst);
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<Arc<AppState>>().inner().clone();
                let minimize_to_tray = state.settings.lock().unwrap().minimize_to_tray;
                // 永远只隐藏窗口，绝不在托盘运行时销毁 WebView2（销毁会导致界面卡死无法关闭）
                api.prevent_close();
                if minimize_to_tray {
                    let _ = window.hide();
                    state.window_visible.store(false, Ordering::SeqCst);
                } else {
                    trigger_clean_exit(window.app_handle().clone(), state);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_bootstrap,
            commands::diagnostic_logs_read,
            commands::export_diagnostic_log,
            commands::export_app_routes,
            commands::restore_app_routes,
            commands::rule_file_status,
            commands::app_quit_all,
            commands::gateway_toggle,
            commands::direct_toggle,
            commands::gateway_set_mode,
            commands::subscription_import,
            commands::subscription_refresh,
            commands::subscription_select,
            commands::subscription_delete,
            commands::subscription_set_auto_update,
            crate::core::node_test::measure_node,
            crate::core::node_test::cancel_node_test,
            commands::set_home_tun,
            commands::proxy_test_all,
            commands::proxy_test_one,
            commands::proxy_select,
            commands::proxy_auto_fastest,
            commands::rule_quick_fix,
            commands::network_rescue_all,
            commands::network_health_check,
            commands::network_env_inspect,
            commands::ip_geo_lookup,
            commands::force_takeover_status,
            commands::force_takeover_toggle,
            commands::apply_app_routes,
            commands::apply_proxy_routes,
            commands::pick_route_executable,
            commands::open_edge_ip_check,
            commands::ports_list,
            commands::crash_banner_dismiss,
            commands::settings_update,
            commands::telemetry_snapshot,
            commands::background_processes_scan,
            commands::background_processes_terminate,
            commands::background_group_set_direct,
            commands::background_widgets_uninstall,
        ])
        .build(tauri::generate_context!())
        .expect("构建 WinGate 桌面应用失败");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let state = app_handle.state::<Arc<AppState>>();
            if !state.is_explicit_exit() {
                api.prevent_exit();
            }
        }
    });
}
