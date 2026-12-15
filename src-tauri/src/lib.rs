// Kru Uji Dev: spike alat uji orkestrasi kru Muse.
// Pola webview dari Sodium main 28d6f8fa (v0.19.2): satu window,
// webview UI anak, panel anak dengan folder profil sendiri,
// jembatan WebMessageReceived. Sodium utama tidak diubah.
//
// Pagar: perintah ke halaman hanya untuk origin muse.ai
// (diperiksa di Rust dan lagi di probe). Isi halaman selalu
// data, hanya diteruskan ke UI sebagai laporan. Tidak ada
// persetujuan otomatis.

use std::collections::HashSet;
use std::sync::Mutex;
use tauri::webview::{NewWindowResponse, PermissionKind, PermissionResponse, WebviewBuilder};
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WindowEvent};

const UI_LABEL: &str = "ui";
const CONTROL_W: f64 = 380.0;
const PANELS: [&str; 2] = ["kru-1", "kru-2"];
const PROBE_SCRIPT: &str = include_str!("probe.js");

#[derive(Default)]
struct AppState {
    started: Mutex<HashSet<String>>,
    bridge_attached: Mutex<HashSet<String>>,
}

fn panel_label(panel: &str) -> String {
    format!("panel-{panel}")
}

fn valid_panel(panel: &str) -> bool {
    PANELS.contains(&panel)
}

fn origin_allowed(url: &tauri::Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some("muse.ai")
}

fn parse_proxy(raw: &str) -> Result<Option<tauri::Url>, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(None);
    }
    let url = tauri::Url::parse(raw).map_err(|e| format!("alamat proxy tidak terbaca: {e}"))?;
    if url.scheme() != "http" && url.scheme() != "socks5" {
        return Err("proxy harus diawali http:// atau socks5://".to_string());
    }
    if url.host_str().is_none() || url.port().is_none() {
        return Err("proxy harus memuat host dan port, contoh socks5://127.0.0.1:40000".to_string());
    }
    Ok(Some(url))
}

fn layout(app: &tauri::AppHandle) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    let Ok(size) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let w = size.width as f64 / scale;
    let h = size.height as f64 / scale;
    if let Some(ui) = app.get_webview(UI_LABEL) {
        let _ = ui.set_position(LogicalPosition::new(0.0, 0.0));
        let _ = ui.set_size(LogicalSize::new(w, h));
    }
    let half = ((w - CONTROL_W).max(200.0)) / 2.0;
    for (i, panel) in PANELS.iter().enumerate() {
        if let Some(wv) = app.get_webview(&panel_label(panel)) {
            let _ = wv.set_position(LogicalPosition::new(CONTROL_W + half * i as f64, 0.0));
            let _ = wv.set_size(LogicalSize::new(half, h));
        }
    }
}

#[cfg(target_os = "windows")]
fn attach_bridge(app: &tauri::AppHandle, wv: &tauri::Webview, panel: &str) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
    use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
    use windows::core::PWSTR;

    let label = panel_label(panel);
    {
        let state = app.state::<AppState>();
        if !state.bridge_attached.lock().unwrap().insert(label.clone()) {
            return;
        }
    }
    let app = app.clone();
    let panel = panel.to_string();
    let _ = wv.with_webview(move |platform| {
        let controller = platform.controller();
        let core: ICoreWebView2 = match unsafe { controller.CoreWebView2() } {
            Ok(c) => c,
            Err(_) => {
                let state = app.state::<AppState>();
                state.bridge_attached.lock().unwrap().remove(&label);
                return;
            }
        };
        let handler_app = app.clone();
        let handler_panel = panel.clone();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut raw = PWSTR::null();
            if unsafe { args.TryGetWebMessageAsString(&mut raw) }.is_err() {
                return Ok(());
            }
            let text = take_pwstr(raw);
            handle_probe_message(&handler_app, &handler_panel, &text);
            Ok(())
        }));
        let mut token = Default::default();
        if unsafe { core.add_WebMessageReceived(&handler, &mut token) }.is_err() {
            let state = app.state::<AppState>();
            state.bridge_attached.lock().unwrap().remove(&label);
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn attach_bridge(_app: &tauri::AppHandle, _wv: &tauri::Webview, _panel: &str) {}

fn handle_probe_message(app: &tauri::AppHandle, panel: &str, text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    if value.get("v").and_then(|v| v.as_u64()) != Some(1) {
        return;
    }
    let Some(kind) = value.get("t").and_then(|t| t.as_str()) else {
        return;
    };
    if !matches!(
        kind,
        "hello" | "status" | "extract" | "send-result" | "send-verified" | "new-chat"
            | "diagnostics"
    ) {
        return;
    }
    let data = value.get("d").cloned().unwrap_or(serde_json::Value::Null);
    let _ = app.emit_to(
        UI_LABEL,
        "probe-report",
        serde_json::json!({ "panel": panel, "kind": kind, "data": data }),
    );
}

#[tauri::command]
async fn start_panel(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    panel: String,
    proxy: String,
) -> Result<(), String> {
    if !valid_panel(&panel) {
        return Err(format!("panel tidak dikenal: {panel}"));
    }
    if app.get_webview(&panel_label(&panel)).is_some() {
        return Err("panel sudah berjalan, tutup dulu sebelum mulai lagi".to_string());
    }
    let proxy_url = parse_proxy(&proxy)?;
    let window = app
        .get_window("main")
        .ok_or_else(|| "jendela utama tidak ditemukan".to_string())?;
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("profiles")
        .join(&panel);
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let url = tauri::Url::parse("https://muse.ai/").map_err(|e| e.to_string())?;
    let app_for_links = app.clone();
    let panel_for_links = panel.clone();
    let app_for_load = app.clone();
    let panel_for_load = panel.clone();
    let mut builder = WebviewBuilder::new(panel_label(&panel), WebviewUrl::External(url))
        .data_directory(data_dir)
        .disable_drag_drop_handler()
        .initialization_script(PROBE_SCRIPT)
        .on_new_window(move |u, _features| {
            let _ = app_for_links.emit_to(
                UI_LABEL,
                "panel-link",
                serde_json::json!({ "panel": panel_for_links, "url": u.to_string() }),
            );
            NewWindowResponse::Deny
        })
        .on_page_load(move |wv, payload| {
            let current = wv.url().map(|u| u.to_string()).unwrap_or_default();
            let _ = app_for_load.emit_to(
                UI_LABEL,
                "panel-url",
                serde_json::json!({
                    "panel": panel_for_load,
                    "url": current,
                    "event": format!("{:?}", payload.event()),
                }),
            );
        })
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Notifications => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        });
    if let Some(proxy_url) = proxy_url {
        builder = builder.proxy_url(proxy_url);
    }
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let w = size.width as f64 / scale;
    let h = size.height as f64 / scale;
    let half = ((w - CONTROL_W).max(200.0)) / 2.0;
    let index = PANELS.iter().position(|p| *p == panel).unwrap_or(0) as f64;
    let wv = window
        .add_child(
            builder,
            LogicalPosition::new(CONTROL_W + half * index, 0.0),
            LogicalSize::new(half, h),
        )
        .map_err(|e| e.to_string())?;
    attach_bridge(&app, &wv, &panel);
    state.started.lock().unwrap().insert(panel);
    layout(&app);
    Ok(())
}

#[tauri::command]
async fn stop_panel(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    panel: String,
) -> Result<(), String> {
    if !valid_panel(&panel) {
        return Err(format!("panel tidak dikenal: {panel}"));
    }
    if let Some(wv) = app.get_webview(&panel_label(&panel)) {
        wv.close().map_err(|e| e.to_string())?;
    }
    state.started.lock().unwrap().remove(&panel);
    state
        .bridge_attached
        .lock()
        .unwrap()
        .remove(&panel_label(&panel));
    Ok(())
}

#[tauri::command]
async fn panel_navigate(app: tauri::AppHandle, panel: String, url: String) -> Result<(), String> {
    if !valid_panel(&panel) {
        return Err(format!("panel tidak dikenal: {panel}"));
    }
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    if !origin_allowed(&parsed) {
        return Err("navigasi uji hanya ke https://muse.ai".to_string());
    }
    let wv = app
        .get_webview(&panel_label(&panel))
        .ok_or_else(|| "panel belum berjalan".to_string())?;
    wv.navigate(parsed).map_err(|e| e.to_string())
}

#[tauri::command]
async fn probe_command(
    app: tauri::AppHandle,
    panel: String,
    command: serde_json::Value,
) -> Result<(), String> {
    if !valid_panel(&panel) {
        return Err(format!("panel tidak dikenal: {panel}"));
    }
    let cmd = command
        .get("cmd")
        .and_then(|c| c.as_str())
        .unwrap_or_default();
    if !matches!(cmd, "scan" | "extract" | "send" | "new-chat" | "diagnostics") {
        return Err(format!("perintah probe tidak dikenal: {cmd}"));
    }
    let wv = app
        .get_webview(&panel_label(&panel))
        .ok_or_else(|| "panel belum berjalan".to_string())?;
    let current = wv.url().map_err(|e| e.to_string())?;
    if !origin_allowed(&current) {
        return Err(format!(
            "perintah ditolak, panel sedang di luar muse.ai: {}",
            current.host_str().unwrap_or("tidak diketahui")
        ));
    }
    let json = serde_json::to_string(&command).map_err(|e| e.to_string())?;
    let script = format!(
        "window.__kruUjiCmd && window.__kruUjiCmd({})",
        serde_json::to_string(&json).map_err(|e| e.to_string())?
    );
    wv.eval(script).map_err(|e| e.to_string())
}

#[tauri::command]
fn export_log(app: tauri::AppHandle, content: String) -> Result<String, String> {
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("kru-uji-log-{stamp}.md"));
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn app_info(app: tauri::AppHandle) -> serde_json::Value {
    let data = app
        .path()
        .app_data_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    serde_json::json!({
        "name": "Kru Uji Dev",
        "version": env!("CARGO_PKG_VERSION"),
        "identifier": "id.kruuji.dev",
        "dataDir": data,
    })
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .setup(|app| {
            let window = tauri::window::WindowBuilder::new(app, "main")
                .title("Kru Uji Dev")
                .inner_size(1400.0, 850.0)
                .min_inner_size(900.0, 600.0)
                .build()?;
            let size = window.inner_size()?;
            let scale = window.scale_factor().unwrap_or(1.0);
            let ui_builder = WebviewBuilder::new(UI_LABEL, WebviewUrl::App("index.html".into()));
            window.add_child(
                ui_builder,
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(size.width as f64 / scale, size.height as f64 / scale),
            )?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, WindowEvent::Resized(_)) {
                layout(&window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            start_panel,
            stop_panel,
            panel_navigate,
            probe_command,
            export_log,
            app_info
        ])
        .build(tauri::generate_context!())
        .expect("gagal membangun Kru Uji Dev")
        .run(|_app, _event| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_kosong_berarti_langsung() {
        assert!(parse_proxy("").unwrap().is_none());
        assert!(parse_proxy("   ").unwrap().is_none());
    }

    #[test]
    fn proxy_socks5_dan_http_diterima() {
        assert!(parse_proxy("socks5://127.0.0.1:40000").unwrap().is_some());
        assert!(parse_proxy("http://127.0.0.1:8080").unwrap().is_some());
    }

    #[test]
    fn proxy_tanpa_port_atau_skema_lain_ditolak() {
        assert!(parse_proxy("socks5://127.0.0.1").is_err());
        assert!(parse_proxy("https://127.0.0.1:443").is_err());
        assert!(parse_proxy("bukan alamat").is_err());
    }

    #[test]
    fn origin_hanya_muse_ai_https() {
        assert!(origin_allowed(
            &tauri::Url::parse("https://muse.ai/chat/abc").unwrap()
        ));
        assert!(!origin_allowed(
            &tauri::Url::parse("http://muse.ai/").unwrap()
        ));
        assert!(!origin_allowed(
            &tauri::Url::parse("https://www.muse.ai/").unwrap()
        ));
        assert!(!origin_allowed(
            &tauri::Url::parse("https://muse.ai.evil.example/").unwrap()
        ));
    }

    #[test]
    fn panel_hanya_dua() {
        assert!(valid_panel("kru-1"));
        assert!(valid_panel("kru-2"));
        assert!(!valid_panel("kru-3"));
        assert!(!valid_panel("../kru-1"));
    }
}
