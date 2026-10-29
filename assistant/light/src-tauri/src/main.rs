#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Preferences {
    anchor: Option<(i32, i32)>,
    #[serde(default = "default_top")]
    always_on_top: bool,
}
fn default_top() -> bool {
    true
}
struct Host {
    preferences: Mutex<Preferences>,
    panel: Mutex<bool>,
}

fn persist(window: &WebviewWindow) {
    let host = window.state::<Host>();
    if let (Ok(position), Ok(size)) = (window.outer_position(), window.outer_size()) {
        host.preferences.lock().unwrap().anchor = Some((
            position.x + size.width as i32,
            position.y + size.height as i32,
        ));
    }
    if let Ok(directory) = window.app_handle().path().app_config_dir() {
        if std::fs::create_dir_all(&directory).is_ok() {
            if let Ok(bytes) = serde_json::to_vec(&*host.preferences.lock().unwrap()) {
                let _ = std::fs::write(directory.join("window.json"), bytes);
            }
        }
    }
}

fn show(window: &WebviewWindow) {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.emit("light-visibility", true);
    if *window.state::<Host>().panel.lock().unwrap() {
        let _ = window.set_focus();
    }
}
fn hide(window: &WebviewWindow) {
    persist(window);
    let _ = window.emit("light-visibility", false);
    let _ = window.hide();
}

#[tauri::command]
fn set_panel(window: WebviewWindow, open: bool) -> Result<(), String> {
    let scale = window
        .scale_factor()
        .map_err(|_| "Cannot read display scale")?;
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .ok_or("No display available")?;
    let area = monitor.work_area();
    let old_size = window.outer_size().map_err(|_| "Cannot read window size")?;
    let position = window
        .outer_position()
        .map_err(|_| "Cannot read window position")?;
    let right = position.x + old_size.width as i32;
    let bottom = position.y + old_size.height as i32;
    let width = ((if open { 444.0 } else { 128.0 }) * scale).round() as u32;
    let height = ((if open { 760.0 } else { 150.0 }) * scale).round() as u32;
    let size = PhysicalSize::new(width.min(area.size.width), height.min(area.size.height));
    let x = (right - size.width as i32).clamp(
        area.position.x,
        area.position.x + area.size.width.saturating_sub(size.width) as i32,
    );
    let y = (bottom - size.height as i32).clamp(
        area.position.y,
        area.position.y + area.size.height.saturating_sub(size.height) as i32,
    );
    window.set_size(size).map_err(|_| "Cannot resize window")?;
    window
        .set_position(PhysicalPosition::new(x, y))
        .map_err(|_| "Cannot move window")?;
    window
        .set_focusable(open)
        .map_err(|_| "Cannot update window focus")?;
    *window.state::<Host>().panel.lock().unwrap() = open;
    show(&window);
    persist(&window);
    Ok(())
}

#[tauri::command]
fn hide_window(window: WebviewWindow) {
    hide(&window);
}
#[tauri::command]
fn drag_window(window: WebviewWindow) -> Result<(), String> {
    window
        .start_dragging()
        .map_err(|_| "Cannot drag window".into())
}
#[tauri::command]
fn get_top(window: WebviewWindow) -> bool {
    window
        .state::<Host>()
        .preferences
        .lock()
        .unwrap()
        .always_on_top
}
#[tauri::command]
fn toggle_top(window: WebviewWindow) -> Result<bool, String> {
    let enabled = !window
        .state::<Host>()
        .preferences
        .lock()
        .unwrap()
        .always_on_top;
    window
        .set_always_on_top(enabled)
        .map_err(|_| "Cannot update always-on-top")?;
    window
        .state::<Host>()
        .preferences
        .lock()
        .unwrap()
        .always_on_top = enabled;
    persist(&window);
    Ok(enabled)
}

fn safe_filename(value: &str) -> String {
    let value = value.rsplit(['/', '\\']).next().unwrap_or("download");
    let cleaned: String = value
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c))
        .take(180)
        .collect();
    let cleaned = cleaned.trim_matches([' ', '.']);
    if cleaned.is_empty() {
        "download".into()
    } else {
        cleaned.into()
    }
}

#[tauri::command]
async fn save_download(
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<bool, String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) if bytes.len() <= 20 * 1024 * 1024 => bytes.clone(),
        _ => return Err("Download exceeds the 20 MiB client limit".into()),
    };
    let filename = request
        .headers()
        .get("x-jarvis-filename")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("download");
    let filename =
        safe_filename(&percent_encoding::percent_decode_str(filename).decode_utf8_lossy());
    tauri::async_runtime::spawn_blocking(move || {
        let Some(file) = app
            .dialog()
            .file()
            .set_title("Save Jarvis file")
            .set_file_name(filename)
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = file
            .into_path()
            .map_err(|_| "Choose a local file location".to_string())?;
        std::fs::write(path, bytes)
            .map_err(|_| "Could not save file at the selected location".to_string())?;
        Ok(true)
    })
    .await
    .map_err(|_| "File save was interrupted".to_string())?
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                show(&window);
                let _ = window.emit("light-open-panel", ());
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            set_panel,
            hide_window,
            drag_window,
            get_top,
            toggle_top,
            save_download
        ])
        .setup(|app| {
            let preferences = app
                .path()
                .app_config_dir()
                .ok()
                .and_then(|p| std::fs::read(p.join("window.json")).ok())
                .and_then(|v| serde_json::from_slice::<Preferences>(&v).ok())
                .unwrap_or(Preferences {
                    anchor: None,
                    always_on_top: true,
                });
            let saved_anchor = preferences.anchor;
            let top = preferences.always_on_top;
            app.manage(Host {
                preferences: Mutex::new(preferences),
                panel: Mutex::new(false),
            });
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("Jarvis Light")
            .inner_size(128.0, 150.0)
            .transparent(true)
            .decorations(false)
            .shadow(false)
            .resizable(false)
            .always_on_top(top)
            .skip_taskbar(true)
            .focused(false)
            .focusable(false)
            .visible(false)
            .use_https_scheme(true)
            .drag_and_drop(false)
            .on_navigation(|url| {
                url.scheme() == "https" && url.host_str() == Some("tauri.localhost")
            })
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .build()?;
            if let Some(monitor) = window.primary_monitor()? {
                let area = monitor.work_area();
                let size = window.outer_size()?;
                let (mut right, mut bottom) = saved_anchor.unwrap_or((
                    area.position.x + area.size.width as i32 - 24,
                    area.position.y + area.size.height as i32 - 24,
                ));
                let on_screen = window.available_monitors()?.iter().any(|m| {
                    let a = m.work_area();
                    right > a.position.x + 64
                        && bottom > a.position.y + 64
                        && right <= a.position.x + a.size.width as i32
                        && bottom <= a.position.y + a.size.height as i32
                });
                if !on_screen {
                    right = area.position.x + area.size.width as i32 - 24;
                    bottom = area.position.y + area.size.height as i32 - 24;
                }
                window.set_position(PhysicalPosition::new(
                    right - size.width as i32,
                    bottom - size.height as i32,
                ))?;
            }
            let open = MenuItem::with_id(app, "open", "Open chat", true, None::<&str>)?;
            let hide_item = MenuItem::with_id(app, "hide", "Hide", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Jarvis Light", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &hide_item, &quit])?;
            TrayIconBuilder::new()
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Jarvis Light")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| {
                    if let Some(window) = app.get_webview_window("main") {
                        match event.id.as_ref() {
                            "open" => {
                                show(&window);
                                let _ = window.emit("light-open-panel", ());
                            }
                            "hide" => hide(&window),
                            "quit" => {
                                persist(&window);
                                app.exit(0);
                            }
                            _ => {}
                        }
                    }
                })
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        if let Some(window) = tray.app_handle().get_webview_window("main") {
                            show(&window);
                            let _ = window.emit("light-open-panel", ());
                        }
                    }
                })
                .build(app)?;
            window.on_window_event({
                let window = window.clone();
                move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        hide(&window);
                    }
                    WindowEvent::Resized(_) => {
                        if window.is_minimized().unwrap_or(false) {
                            hide(&window);
                        }
                    }
                    _ => {}
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("Could not start Jarvis Light");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_names_cannot_supply_paths() {
        assert_eq!(safe_filename("../../hello.txt"), "hello.txt");
        assert_eq!(safe_filename("C:\\Users\\test\\notes.md"), "notes.md");
        assert_eq!(safe_filename("../"), "download");
        assert_eq!(safe_filename("a:b?.txt"), "ab.txt");
    }
}
