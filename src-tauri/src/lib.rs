pub mod commands;
pub mod process;
pub mod services;
pub mod settings;
pub mod state;

use crate::services::{bridge, remote, sillytavern};
use crate::state::{AppState, BridgeStatus, ServerStatus, TrayMenuRefs, TunnelStatus};
use std::sync::atomic::Ordering;
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WindowEvent};
use tauri_plugin_opener::OpenerExt;

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn setup_tray(app: &AppHandle, state: &AppState) -> tauri::Result<()> {
    let status_item = MenuItemBuilder::with_id("status", "SillyTavern: Stopped")
        .enabled(false)
        .build(app)?;
    let show_item = MenuItemBuilder::with_id("show", "Show Launcher").build(app)?;
    let open_browser_item = MenuItemBuilder::with_id("open_browser", "Open in Browser")
        .enabled(false)
        .build(app)?;
    let start_item = MenuItemBuilder::with_id("start_st", "Start SillyTavern").build(app)?;
    let stop_item = MenuItemBuilder::with_id("stop_st", "Stop SillyTavern")
        .enabled(false)
        .build(app)?;
    let restart_item = MenuItemBuilder::with_id("restart_st", "Restart SillyTavern")
        .enabled(false)
        .build(app)?;
    let bridge_item =
        MenuItemBuilder::with_id("toggle_bridge", "Start Antigravity Bridge").build(app)?;
    let tunnel_item = MenuItemBuilder::with_id("toggle_tunnel", "Start Remote Tunnel").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "Quit Launcher").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&status_item)
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&show_item)
        .item(&open_browser_item)
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&start_item)
        .item(&stop_item)
        .item(&restart_item)
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&bridge_item)
        .item(&tunnel_item)
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&quit_item)
        .build()?;

    if let Ok(mut guard) = state.tray_refs.lock() {
        *guard = Some(TrayMenuRefs {
            status_item,
            open_browser_item,
            start_item,
            stop_item,
            restart_item,
            bridge_item,
            tunnel_item,
        });
    }

    let mut tray_builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("SillyTavern Launcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let state = app.state::<AppState>().inner().clone_arc_state();
            match event.id().as_ref() {
                "show" => show_main_window(app),
                "open_browser" => {
                    if let ServerStatus::Running { url, .. } = state.get_server_status() {
                        let _ = app.opener().open_url(url, None::<&str>);
                    }
                }
                "start_st" => {
                    let app_c = app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(err) = sillytavern::start_server(&app_c, &state, false).await {
                            state.emit_log(&app_c, "sillytavern", "stderr", &err);
                        }
                    });
                }
                "stop_st" => {
                    let app_c = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = sillytavern::stop_server(&app_c, &state).await;
                    });
                }
                "restart_st" => {
                    let app_c = app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Err(err) = sillytavern::restart_server(&app_c, &state).await {
                            state.emit_log(&app_c, "sillytavern", "stderr", &err);
                        }
                    });
                }
                "toggle_bridge" => {
                    let app_c = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let active = matches!(
                            state.get_bridge_status(),
                            BridgeStatus::Starting | BridgeStatus::Running { .. }
                        );
                        if active {
                            let _ = bridge::stop_bridge(&app_c, &state).await;
                        } else if let Err(err) = bridge::start_bridge(&app_c, &state).await {
                            state.emit_log(&app_c, "bridge", "stderr", &err);
                        }
                    });
                }
                "toggle_tunnel" => {
                    let app_c = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let active = matches!(
                            state.get_tunnel_status(),
                            TunnelStatus::Running { .. }
                                | TunnelStatus::Starting
                                | TunnelStatus::Downloading { .. }
                        );
                        if active {
                            let _ = remote::stop_tunnel(&app_c, &state).await;
                        } else if let Err(err) = remote::start_tunnel(&app_c, &state).await {
                            state.emit_log(&app_c, "tunnel", "stderr", &err);
                        }
                    });
                }
                "quit" => {
                    state.is_quitting.store(true, Ordering::SeqCst);
                    state.shutdown_children_sync();
                    app.exit(0);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        tray_builder = tray_builder.icon(icon.clone());
    }

    tray_builder.build(app)?;
    state.refresh_tray_state();
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::initialize();
    let state_for_run = app_state.clone_arc_state();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(app_state)
        .setup(|app| {
            let state = app.state::<AppState>().inner().clone_arc_state();
            setup_tray(app.handle(), &state)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.app_handle().state::<AppState>();
                let should_minimize = state.get_settings().minimize_to_tray
                    && state.is_any_service_active()
                    && !state.is_quitting.load(Ordering::SeqCst);

                if should_minimize {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    state.is_quitting.store(true, Ordering::SeqCst);
                    state.shutdown_children_sync();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_boot_info,
            commands::update_settings,
            commands::update_bridge_settings,
            commands::set_sillytavern_path,
            commands::reset_sillytavern_path,
            commands::inspect_installation,
            commands::install_sillytavern,
            commands::start_server,
            commands::stop_server,
            commands::restart_server,
            commands::open_st_in_browser,
            commands::open_external_url,
            commands::open_folder_path,
            commands::get_console_logs,
            commands::clear_console_logs,
            commands::check_st_updates,
            commands::update_sillytavern,
            commands::list_branches,
            commands::switch_branch,
            commands::resolve_git_conflicts,
            commands::check_dependencies,
            commands::install_or_upgrade_dependency,
            commands::check_gui_release,
            commands::start_tunnel,
            commands::stop_tunnel,
            commands::get_tailscale_status,
            commands::load_config,
            commands::save_visual_config,
            commands::save_raw_config,
            commands::get_ssl_status,
            commands::generate_ssl_cert,
            commands::delete_ssl_cert,
            commands::list_user_accounts,
            commands::list_backups,
            commands::create_backup,
            commands::restore_backup,
            commands::delete_backup,
            commands::open_backups_folder,
            commands::inspect_port,
            commands::kill_port_process,
            commands::reinstall_node_modules,
            commands::clear_npm_cache,
            commands::get_diagnostics_summary,
            commands::get_agy_status,
            commands::install_agy_cli,
            commands::login_agy_cli,
            commands::start_bridge,
            commands::stop_bridge,
            commands::test_bridge_completion,
            commands::cancel_bridge_generation,
            commands::get_bridge_requests,
            commands::clear_bridge_requests,
            commands::add_st_connection_profile,
            commands::get_setup_preflight,
            commands::run_guided_setup,
            commands::cancel_guided_setup,
            commands::install_portable_dependency,
            commands::install_missing_dependencies,
            commands::remove_portable_runtime,
            commands::quit_application,
        ])
        .build(tauri::generate_context!())
        .expect("error while building SillyTavern Launcher GUI");

    app.run(move |_app_handle, event| {
        if let RunEvent::ExitRequested { .. } | RunEvent::Exit = event {
            state_for_run.shutdown_children_sync();
        }
    });
}
