use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::AppState;

const MAX_HISTORY: usize = 100;
const MAX_ITERATIONS: usize = 10;

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub prompt: u64,
    pub completion: u64,
    pub total: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    pub id: String,
    pub role: String,   // "user" | "agent" | "system"
    pub text: String,
    pub time: u64,
    pub source: String, // "panel" | "telegram" | "system"
    #[serde(default)]
    pub tokens: Option<TokenUsage>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct AgentServiceInfo {
    pub id: String,
    pub name: String,
    pub url: String,
    pub allowed: bool,
}

pub struct AgentTask {
    pub text: String,
    pub source: String,
}

pub struct PendingConfirm {
    pub id: String,
    pub tx: mpsc::Sender<bool>,
}

#[derive(Default)]
pub struct AgentState {
    pub enabled: bool,
    pub tg_token: Option<String>,
    pub tg_chat_id: Option<i64>,
    pub api_base: Option<String>,
    pub api_key: Option<String>,
    pub model: Option<String>,
    pub poll_enabled: bool,
    pub services: Vec<AgentServiceInfo>,
    pub history: Vec<AgentMessage>,
    pub running: bool,
    pub workers_started: bool,
    pub tx_task: Option<mpsc::Sender<AgentTask>>,
    pub abort_flag: Arc<AtomicBool>,
    pub msg_seq: u64,
    pub eval_seq: u64,
    pub confirm_seq: u64,
    pub pending_evals: HashMap<String, (String, mpsc::Sender<Result<String, String>>)>,
    pub pending_confirm: Option<PendingConfirm>,
    pub last_order_snapshot: HashMap<String, HashSet<String>>,
    pub last_poll_status: Option<String>,
    pub history_loaded: bool,
    pub secrets_loaded: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AgentSecrets {
    #[serde(default)]
    pub tg_token: String,
    #[serde(default)]
    pub api_key: String,
}

fn load_secrets_from_store(app: &AppHandle) -> AgentSecrets {
    let cfg = crate::read_config_value(app);
    let Some(b64) = cfg.get("sodium.agentSecrets").and_then(|v| v.as_str()) else {
        return AgentSecrets::default();
    };
    let Some(blob) = crate::b64_decode(b64) else {
        return AgentSecrets::default();
    };
    let Ok(plain) = crate::dpapi_unprotect(&blob, None) else {
        return AgentSecrets::default();
    };
    serde_json::from_slice(&plain).unwrap_or_default()
}

fn save_secrets_to_store(app: &AppHandle, secrets: &AgentSecrets) -> Result<(), String> {
    let mut cfg = crate::read_config_value(app);
    if !cfg.is_object() {
        cfg = serde_json::json!({});
    }
    let obj = cfg.as_object_mut().expect("config object");
    if secrets.tg_token.is_empty() && secrets.api_key.is_empty() {
        obj.remove("sodium.agentSecrets");
    } else {
        let json = serde_json::to_vec(secrets).map_err(|e| e.to_string())?;
        let blob = crate::dpapi_protect(&json, None)?;
        obj.insert(
            "sodium.agentSecrets".to_string(),
            serde_json::Value::String(crate::b64_encode(&blob)),
        );
    }
    crate::write_config_value(app, &cfg)
}

fn ensure_secrets_loaded(app: &AppHandle) {
    let state = app.state::<AppState>();
    let already = state.agent.lock().unwrap().secrets_loaded;
    if already {
        return;
    }
    let sec = load_secrets_from_store(app);
    let mut ag = state.agent.lock().unwrap();
    if !ag.secrets_loaded {
        ag.secrets_loaded = true;
        if ag.tg_token.is_none() && !sec.tg_token.is_empty() {
            ag.tg_token = Some(sec.tg_token);
        }
        if ag.api_key.is_none() && !sec.api_key.is_empty() {
            ag.api_key = Some(sec.api_key);
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn history_file_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("agent_history.json"))
}

fn ensure_history_loaded(app: &AppHandle) {
    let state = app.state::<AppState>();
    let already = state.agent.lock().unwrap().history_loaded;
    if already {
        return;
    }
    let loaded: Vec<AgentMessage> = history_file_path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut ag = state.agent.lock().unwrap();
    if !ag.history_loaded {
        ag.history_loaded = true;
        if ag.history.is_empty() && !loaded.is_empty() {
            ag.history = loaded;
        }
    }
}

fn save_history_to_disk(app: &AppHandle, history: &[AgentMessage]) {
    let Some(path) = history_file_path(app) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(history) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn skills_dir(app: &AppHandle) -> Option<std::path::PathBuf> {
    let dir = app.path().app_data_dir().ok()?.join("agent_skills");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

fn valid_skill_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
}

fn list_skill_names(app: &AppHandle) -> Vec<String> {
    let Some(dir) = skills_dir(app) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().is_file() {
                if let Some(n) = e.file_name().to_str() {
                    names.push(n.to_string());
                }
            }
        }
    }
    names.sort();
    names
}

fn next_msg(
    state: &mut AgentState,
    role: &str,
    text: String,
    source: &str,
    tokens: Option<TokenUsage>,
) -> AgentMessage {
    state.msg_seq += 1;
    let msg = AgentMessage {
        id: format!("ag-{}-{}", now_ms(), state.msg_seq),
        role: role.to_string(),
        text,
        time: now_ms(),
        source: source.to_string(),
        tokens,
    };
    state.history.push(msg.clone());
    if state.history.len() > MAX_HISTORY {
        let excess = state.history.len() - MAX_HISTORY;
        state.history.drain(0..excess);
    }
    msg
}

fn emit_status(app: &AppHandle, status: &str, detail: &str) {
    #[derive(Clone, Serialize)]
    struct StatusPayload<'a> {
        status: &'a str,
        detail: &'a str,
    }
    let _ = app.emit_to(
        crate::UI_LABEL,
        "agent-status",
        StatusPayload { status, detail },
    );
}

// ============================================================================
// Native Windows WinHTTP client (zero extra crate downloads)
// ============================================================================

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_http_url(url: &str) -> Result<ParsedUrl, String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("URL harus diawali http:// atau https://".to_string());
    };
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err("Host URL kosong".to_string());
    }
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| "Port URL tidak valid".to_string())?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), if https { 443 } else { 80 })
    };
    Ok(ParsedUrl {
        https,
        host,
        port,
        path_and_query: path_and_query.to_string(),
    })
}

fn url_host(url: &str) -> Option<String> {
    parse_http_url(url)
        .ok()
        .map(|p| p.host.trim_start_matches("www.").to_lowercase())
}

#[cfg(windows)]
pub fn http_request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<(u16, Vec<u8>), String> {
    use windows::core::PCWSTR;
    use windows::Win32::Networking::WinHttp::{
        WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
        WinHttpQueryDataAvailable, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE,
    };

    struct HandleGuard(*mut core::ffi::c_void);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    let parsed = parse_http_url(url)?;
    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(Some(0)).collect() };

    let agent_w = to_wide("Sodium-Agent/1.0");
    let host_w = to_wide(&parsed.host);
    let method_w = to_wide(method);
    let path_w = to_wide(&parsed.path_and_query);

    unsafe {
        let session = WinHttpOpen(
            PCWSTR(agent_w.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen gagal".to_string());
        }
        let _session_g = HandleGuard(session);

        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

        let conn = WinHttpConnect(session, PCWSTR(host_w.as_ptr()), parsed.port, 0);
        if conn.is_null() {
            return Err("WinHttpConnect gagal".to_string());
        }
        let _conn_g = HandleGuard(conn);

        let flags = if parsed.https {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let req = WinHttpOpenRequest(
            conn,
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if req.is_null() {
            return Err("WinHttpOpenRequest gagal".to_string());
        }
        let _req_g = HandleGuard(req);

        let header_str: String = headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}\r\n"))
            .collect();
        let header_w = to_wide(&header_str);
        let header_slice = if headers.is_empty() {
            None
        } else {
            Some(&header_w[..header_w.len() - 1])
        };

        let body_ptr = body.map(|b| b.as_ptr() as *const core::ffi::c_void);
        let body_len = body.map(|b| b.len() as u32).unwrap_or(0);

        WinHttpSendRequest(req, header_slice, body_ptr, body_len, body_len, 0)
            .map_err(|e| format!("Koneksi gagal: {e}"))?;

        WinHttpReceiveResponse(req, std::ptr::null_mut())
            .map_err(|e| format!("Tidak ada respons: {e}"))?;

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut core::ffi::c_void),
            &mut status_len,
            std::ptr::null_mut(),
        )
        .map_err(|e| format!("Gagal membaca status HTTP: {e}"))?;

        let mut out = Vec::new();
        loop {
            let mut avail: u32 = 0;
            WinHttpQueryDataAvailable(req, &mut avail)
                .map_err(|e| format!("Gagal cek data HTTP: {e}"))?;
            if avail == 0 {
                break;
            }
            let mut buf = vec![0u8; avail as usize];
            let mut read: u32 = 0;
            WinHttpReadData(
                req,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                avail,
                &mut read,
            )
            .map_err(|e| format!("Gagal membaca body HTTP: {e}"))?;
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > 8 * 1024 * 1024 {
                return Err("Respons HTTP terlalu besar".to_string());
            }
        }

        Ok((status as u16, out))
    }
}

#[cfg(not(windows))]
pub fn http_request(
    _method: &str,
    _url: &str,
    _headers: &[(&str, &str)],
    _body: Option<&[u8]>,
    _timeout_ms: i32,
) -> Result<(u16, Vec<u8>), String> {
    Err("WinHTTP hanya tersedia di Windows".to_string())
}

fn http_get_json_with_headers(
    url: &str,
    headers: &[(&str, &str)],
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let mut all_headers = vec![
        ("Accept", "application/json"),
        ("Accept-Encoding", "identity"),
    ];
    all_headers.extend_from_slice(headers);
    let (status, bytes) = http_request("GET", url, &all_headers, None, timeout_ms)?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
        let preview: String = String::from_utf8_lossy(&bytes).chars().take(160).collect();
        format!("JSON tidak valid ({status}): {e} | isi: {preview}")
    })?;
    if status >= 400 {
        let desc = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .or_else(|| val.get("description").and_then(|v| v.as_str()))
            .unwrap_or("HTTP error");
        return Err(format!("HTTP {status}: {desc}"));
    }
    Ok(val)
}

fn http_get_json(url: &str, timeout_ms: i32) -> Result<serde_json::Value, String> {
    http_get_json_with_headers(url, &[], timeout_ms)
}

fn http_post_json(
    url: &str,
    headers: &[(&str, &str)],
    payload: &serde_json::Value,
    timeout_ms: i32,
) -> Result<serde_json::Value, String> {
    let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let mut all_headers = vec![
        ("Content-Type", "application/json"),
        ("Accept", "application/json"),
        ("Accept-Encoding", "identity"),
    ];
    all_headers.extend_from_slice(headers);
    let (status, bytes) = http_request("POST", url, &all_headers, Some(&body), timeout_ms)?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
        let preview: String = String::from_utf8_lossy(&bytes).chars().take(160).collect();
        format!("JSON tidak valid ({status}): {e} | isi: {preview}")
    })?;
    if status >= 400 {
        let desc = val
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .or_else(|| val.get("description").and_then(|v| v.as_str()))
            .unwrap_or("HTTP error");
        return Err(format!("HTTP {status}: {desc}"));
    }
    Ok(val)
}

// ============================================================================
// Telegram Bot API helpers
// ============================================================================

fn tg_get_me(token: &str) -> Result<String, String> {
    let url = format!("https://api.telegram.org/bot{token}/getMe");
    let val = http_get_json(&url, 15_000)?;
    if !val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err("Token bot Telegram ditolak".to_string());
    }
    let username = val
        .get("result")
        .and_then(|r| r.get("username"))
        .and_then(|u| u.as_str())
        .unwrap_or("bot");
    Ok(format!("@{username}"))
}

pub fn tg_send_message(token: &str, chat_id: i64, text: &str) -> Result<(), String> {
    let url = format!("https://api.telegram.org/bot{token}/sendMessage");
    // Telegram batas 4096 karakter per pesan
    let chunk: String = text.chars().take(4000).collect();
    let payload = serde_json::json!({
        "chat_id": chat_id,
        "text": chunk,
    });
    let val = http_post_json(&url, &[], &payload, 15_000)?;
    if !val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        return Err("Gagal mengirim pesan Telegram".to_string());
    }
    Ok(())
}

pub fn tg_send_multipart(
    token: &str,
    endpoint: &str, // "sendDocument" | "sendPhoto"
    field_name: &str, // "document" | "photo"
    chat_id: i64,
    filename: &str,
    bytes: &[u8],
    caption: Option<&str>,
) -> Result<(), String> {
    let boundary = "----SodiumAgentBoundary987654321";
    let mut body = Vec::with_capacity(bytes.len() + 512);
    let push_str = |b: &mut Vec<u8>, s: &str| b.extend_from_slice(s.as_bytes());

    push_str(&mut body, &format!("--{boundary}\r\n"));
    push_str(
        &mut body,
        "Content-Disposition: form-data; name=\"chat_id\"\r\n\r\n",
    );
    push_str(&mut body, &format!("{chat_id}\r\n"));

    if let Some(cap) = caption {
        if !cap.trim().is_empty() {
            let short_cap: String = cap.chars().take(900).collect();
            push_str(&mut body, &format!("--{boundary}\r\n"));
            push_str(
                &mut body,
                "Content-Disposition: form-data; name=\"caption\"\r\n\r\n",
            );
            push_str(&mut body, &format!("{short_cap}\r\n"));
        }
    }

    push_str(&mut body, &format!("--{boundary}\r\n"));
    push_str(
        &mut body,
        &format!(
            "Content-Disposition: form-data; name=\"{field_name}\"; filename=\"{filename}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        ),
    );
    body.extend_from_slice(bytes);
    push_str(&mut body, &format!("\r\n--{boundary}--\r\n"));

    let url = format!("https://api.telegram.org/bot{token}/{endpoint}");
    let ct = format!("multipart/form-data; boundary={boundary}");
    let headers = [("Content-Type", ct.as_str())];
    let (status, resp) = http_request("POST", &url, &headers, Some(&body), 30_000)?;
    if status >= 400 {
        let preview: String = String::from_utf8_lossy(&resp).chars().take(160).collect();
        return Err(format!("Telegram {endpoint} gagal ({status}): {preview}"));
    }
    Ok(())
}

#[cfg(windows)]
fn capture_webview_png(app: &AppHandle, service_id: &str) -> Result<Vec<u8>, String> {
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
    use webview2_com::CapturePreviewCompletedHandler;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};

    let svc = find_allowed_service(app, service_id)?;
    let wv = crate::ensure_service_webview(app, &svc.id, &svc.url)?;

    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, String>>();
    wv.with_webview(move |platform_wv| {
        let res = (|| unsafe {
            let core = platform_wv
                .controller()
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2 gagal: {e}"))?;
            let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true)
                .map_err(|e| format!("CreateStreamOnHGlobal gagal: {e}"))?;
            let stream_clone = stream.clone();
            let tx_cb = tx.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |hr| {
                let r = (|| {
                    hr.map_err(|e| format!("CapturePreview gagal: {e}"))?;
                    let mut stat = STATSTG::default();
                    stream_clone
                        .Stat(&mut stat, STATFLAG_NONAME)
                        .map_err(|e| format!("IStream Stat gagal: {e}"))?;
                    let size = stat.cbSize as usize;
                    stream_clone
                        .Seek(0, STREAM_SEEK_SET, None)
                        .map_err(|e| format!("IStream Seek gagal: {e}"))?;
                    let mut buf = vec![0u8; size];
                    let mut read: u32 = 0;
                    let _ = stream_clone.Read(
                        buf.as_mut_ptr() as *mut core::ffi::c_void,
                        size as u32,
                        Some(&mut read),
                    );
                    buf.truncate(read as usize);
                    Ok(buf)
                })();
                let _ = tx_cb.send(r);
                Ok(())
            }));
            core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &handler,
            )
            .map_err(|e| format!("CapturePreview call gagal: {e}"))?;
            Ok::<(), String>(())
        })();
        if let Err(e) = res {
            let _ = tx.send(Err(e));
        }
    })
    .map_err(|e| format!("with_webview gagal: {e}"))?;

    rx.recv_timeout(Duration::from_secs(15))
        .map_err(|_| "Timeout mengambil screenshot".to_string())?
}

#[cfg(not(windows))]
fn capture_webview_png(_app: &AppHandle, _service_id: &str) -> Result<Vec<u8>, String> {
    Err("Screenshot hanya tersedia di Windows".to_string())
}

// ============================================================================
// Browser Controller (eval JS + WebMessage result bridge)
// ============================================================================

const MAX_EVAL_RESULT_BYTES: usize = 64 * 1024;

pub fn handle_eval_result(state: &AppState, sender_service_id: &str, v: &serde_json::Value) {
    let Some(req_id) = v.get("reqId").and_then(|x| x.as_str()) else {
        return;
    };
    let tx = {
        let mut ag = state.agent.lock().unwrap();
        let matches_sender = ag
            .pending_evals
            .get(req_id)
            .is_some_and(|(expected_id, _)| expected_id == sender_service_id);
        if !matches_sender {
            return;
        }
        ag.pending_evals.remove(req_id).map(|(_, sender)| sender)
    };
    let Some(sender) = tx else {
        return;
    };
    let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
    if ok {
        let data = match v.get("data") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        if data.len() > MAX_EVAL_RESULT_BYTES {
            let _ = sender.send(Err("Hasil eval melebihi batas 64 KB dan ditolak.".to_string()));
        } else {
            let _ = sender.send(Ok(data));
        }
    } else {
        let err = v
            .get("err")
            .and_then(|x| x.as_str())
            .unwrap_or("JS eval gagal")
            .to_string();
        let _ = sender.send(Err(err));
    }
}

fn find_allowed_service(app: &AppHandle, service_id: &str) -> Result<AgentServiceInfo, String> {
    let state = app.state::<AppState>();
    let ag = state.agent.lock().unwrap();
    let svc = ag
        .services
        .iter()
        .find(|s| s.id == service_id)
        .cloned()
        .ok_or_else(|| format!("Layanan '{service_id}' tidak ditemukan"))?;
    if !svc.allowed {
        return Err(format!(
            "Akses agent untuk layanan '{}' belum diizinkan di Pengaturan → Agent",
            svc.name
        ));
    }
    Ok(svc)
}

fn eval_service_js(
    app: &AppHandle,
    service_id: &str,
    js_body: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    let svc = find_allowed_service(app, service_id)?;
    let wv = crate::ensure_service_webview(app, &svc.id, &svc.url)?;

    let (req_id, rx) = {
        let state = app.state::<AppState>();
        let mut ag = state.agent.lock().unwrap();
        ag.eval_seq += 1;
        let nonce = crate::random_token()
            .map(|b| crate::b64_encode(&b))
            .unwrap_or_else(|_| format!("{}-{}", now_ms(), ag.eval_seq));
        let id = format!("ag-eval-{nonce}");
        let (tx, rx) = mpsc::channel();
        ag.pending_evals.insert(id.clone(), (svc.id.clone(), tx));
        (id, rx)
    };

    let req_json = serde_json::to_string(&req_id).unwrap();
    let wrapped = format!(
        "(async function(){{try{{const __res=await (async function(){{{js_body}}})();window.chrome.webview.postMessage(JSON.stringify({{v:1,t:'agent_res',reqId:{req_json},ok:true,data:typeof __res==='string'?__res:JSON.stringify(__res??'')}}));}}catch(__e){{window.chrome.webview.postMessage(JSON.stringify({{v:1,t:'agent_res',reqId:{req_json},ok:false,err:String(__e&&__e.message||__e)}}));}}}})();"
    );

    if let Err(e) = wv.eval(&wrapped) {
        let state = app.state::<AppState>();
        state.agent.lock().unwrap().pending_evals.remove(&req_id);
        return Err(format!("Gagal menjalankan skrip di webview: {e}"));
    }

    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(res) => res,
        Err(_) => {
            let state = app.state::<AppState>();
            state.agent.lock().unwrap().pending_evals.remove(&req_id);
            Err("Timeout menunggu respons halaman".to_string())
        }
    }
}

// ============================================================================
// Two-Path Confirmation (Panel Agent + Telegram)
// ============================================================================

fn ask_confirmation(app: &AppHandle, description: &str, details: &str) -> bool {
    let (confirm_id, rx, tg_token, tg_chat_id) = {
        let state = app.state::<AppState>();
        let mut ag = state.agent.lock().unwrap();
        ag.confirm_seq += 1;
        let id = format!("ag-cfm-{}", ag.confirm_seq);
        let (tx, rx) = mpsc::channel();
        ag.pending_confirm = Some(PendingConfirm { id: id.clone(), tx });
        (id, rx, ag.tg_token.clone(), ag.tg_chat_id)
    };

    #[derive(Clone, Serialize)]
    struct ConfirmPayload<'a> {
        id: &'a str,
        description: &'a str,
        details: &'a str,
    }
    let _ = app.emit_to(
        crate::UI_LABEL,
        "agent-confirm",
        ConfirmPayload {
            id: &confirm_id,
            description,
            details,
        },
    );

    if let (Some(tok), Some(cid)) = (tg_token, tg_chat_id) {
        let tg_msg = if details.is_empty() {
            format!(
                "⚠️ Konfirmasi diperlukan:\n{}\n\nBalas YA untuk lanjut atau TIDAK untuk batal (60 detik).",
                description
            )
        } else {
            format!(
                "⚠️ Konfirmasi diperlukan:\n{}\n{}\n\nBalas YA untuk lanjut atau TIDAK untuk batal (60 detik).",
                description, details
            )
        };
        let _ = tg_send_message(&tok, cid, &tg_msg);
    }

    let approved = rx
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or(false);

    let state = app.state::<AppState>();
    let mut ag = state.agent.lock().unwrap();
    if ag
        .pending_confirm
        .as_ref()
        .is_some_and(|p| p.id == confirm_id)
    {
        ag.pending_confirm = None;
    }
    approved
}

// ============================================================================
// OpenAI-Compatible AI Client & Tool Loop
// ============================================================================

fn normalize_api_base(base: &str) -> String {
    base.trim().trim_end_matches('/').to_string()
}

fn classify_platform(url: &str) -> &'static str {
    let lower = url.to_lowercase();
    if lower.contains("shopee.co.id") {
        "Shopee"
    } else if lower.contains("tokopedia.com") {
        "Tokopedia"
    } else if lower.contains("whatsapp.com") {
        "WhatsApp"
    } else if lower.contains("telegram.org") {
        "Telegram"
    } else {
        "Web"
    }
}

fn build_system_prompt(app: &AppHandle, services: &[AgentServiceInfo]) -> String {
    let allowed: Vec<&AgentServiceInfo> = services.iter().filter(|s| s.allowed).collect();
    let mut svc_lines = String::new();
    if allowed.is_empty() {
        svc_lines.push_str("- (Belum ada layanan yang diizinkan di Pengaturan → Agent)\n");
    } else {
        for s in allowed {
            svc_lines.push_str(&format!(
                "- id: \"{}\" | nama: \"{}\" | platform: {} | url: {}\n",
                s.id,
                s.name,
                classify_platform(&s.url),
                s.url
            ));
        }
    }
    let skills = list_skill_names(app);
    let skill_line = if skills.is_empty() {
        "(Belum ada file skill)".to_string()
    } else {
        skills.join(", ")
    };
    format!(
        "Kamu adalah asisten AI pengelola toko online di dalam aplikasi Sodium.\n\
         Jawab dalam bahasa Indonesia yang ringkas, jelas, dan jujur.\n\n\
         Layanan yang boleh kamu akses saat ini:\n{svc_lines}\n\
         File Skill / SOP yang tersedia: {skill_line}\n\
         Panduan URL umum:\n\
         - Shopee Seller: pesanan = https://seller.shopee.co.id/portal/sale/order | chat = https://seller.shopee.co.id/portal/chat | produk = https://seller.shopee.co.id/portal/product/list/all\n\
         - Tokopedia / TikTok Shop Seller: pesanan = https://seller-id.tokopedia.com/order | chat = https://seller-id.tokopedia.com/chat | produk = https://seller-id.tokopedia.com/product/manage\n\n\
         Aturan:\n\
         1. Jika ada skill/SOP yang relevan (misalnya untuk create resi), panggil `read_skill` terlebih dahulu untuk mengikuti instruksinya.\n\
         2. Gunakan `scrape_structured` untuk membaca pesanan atau chat Shopee/Tokopedia, atau `scrape_text` untuk halaman umum.\n\
         3. Jangan pernah mengarang data pesanan/stok/chat; laporkan sesuai hasil scrape.\n\
         4. Aksi yang mengubah data (click / type_text) akan meminta konfirmasi pengguna secara otomatis."
    )
}

fn agent_tools_schema() -> serde_json::Value {
    serde_json::json!([
        {
            "type": "function",
            "function": {
                "name": "get_current_url",
                "description": "Ambil URL dan judul halaman yang sedang terbuka di webview layanan.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string", "description": "ID layanan Sodium" }
                    },
                    "required": ["service_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "scrape_text",
                "description": "Ambil teks yang terlihat di halaman webview layanan (DOM scraper).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string", "description": "ID layanan Sodium" },
                        "selector": { "type": "string", "description": "CSS selector opsional; kosong = seluruh body" }
                    },
                    "required": ["service_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "scrape_structured",
                "description": "Jalankan scraper terstruktur khusus Shopee Seller atau Tokopedia Seller.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string", "description": "ID layanan Sodium" },
                        "scraper": {
                            "type": "string",
                            "enum": ["shopee_orders", "shopee_chat", "shopee_products", "tokopedia_orders", "tokopedia_chat", "tokopedia_products", "generic"],
                            "description": "Nama scraper terstruktur"
                        }
                    },
                    "required": ["service_id", "scraper"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "navigate",
                "description": "Arahkan webview layanan ke URL tertentu (harus satu domain dengan layanan).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string" },
                        "url": { "type": "string" }
                    },
                    "required": ["service_id", "url"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "wait_for_element",
                "description": "Tunggu CSS selector muncul di halaman (maks 10 detik).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string" },
                        "selector": { "type": "string" }
                    },
                    "required": ["service_id", "selector"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "click",
                "description": "Klik elemen berdasarkan CSS selector (meminta konfirmasi user terlebih dahulu).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string" },
                        "selector": { "type": "string" },
                        "description": { "type": "string", "description": "Penjelasan singkat apa yang diklik" }
                    },
                    "required": ["service_id", "selector", "description"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "type_text",
                "description": "Isi teks ke elemen input/textarea (meminta konfirmasi user terlebih dahulu).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string" },
                        "selector": { "type": "string" },
                        "text": { "type": "string" },
                        "description": { "type": "string", "description": "Penjelasan singkat teks apa yang diisi" }
                    },
                    "required": ["service_id", "selector", "text", "description"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_skills",
                "description": "Lihat daftar file skill / SOP / template yang tersedia di Sodium.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_skill",
                "description": "Baca isi file skill / SOP / template (maks 16 KB).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "filename": { "type": "string", "description": "Nama file dari list_skills" }
                    },
                    "required": ["filename"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Buat file laporan/CSV/teks di folder Unduhan (Downloads). Pengiriman ke Telegram opsional (default false, butuh konfirmasi user).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "filename": { "type": "string", "description": "Nama file (mis. pesanan_hari_ini.csv)" },
                        "content": { "type": "string", "description": "Isi file teks/CSV/JSON/MD" },
                        "send_to_telegram": { "type": "boolean", "description": "Kirim file ke Telegram juga (default false; meminta konfirmasi user)" }
                    },
                    "required": ["filename", "content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "capture_screenshot",
                "description": "Ambil screenshot halaman webview layanan sebagai PNG dan simpan ke Downloads. Pengiriman ke Telegram opsional (default false, butuh konfirmasi user).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string" },
                        "caption": { "type": "string", "description": "Keterangan gambar opsional" },
                        "send_to_telegram": { "type": "boolean", "description": "Kirim gambar ke Telegram (default false; meminta konfirmasi user)" }
                    },
                    "required": ["service_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "print_page",
                "description": "Buka dialog cetak (print) untuk halaman layanan yang sedang aktif (meminta konfirmasi user).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "service_id": { "type": "string" },
                        "description": { "type": "string", "description": "Apa yang ingin dicetak (mis. Cetak resi pesanan)" }
                    },
                    "required": ["service_id"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "request_confirm",
                "description": "Minta konfirmasi pengguna sebelum melanjutkan aksi penting.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action_description": { "type": "string" },
                        "details": { "type": "string" }
                    },
                    "required": ["action_description"]
                }
            }
        }
    ])
}

fn structured_scraper_js(scraper: &str) -> &'static str {
    match scraper {
        "shopee_orders" => r#"
            const items = [];
            let cards = document.querySelectorAll('[class*="order-item"],[class*="order-card"],.order-list-item');
            if (!cards.length) cards = document.querySelectorAll('[data-testid*="order"]');
            cards.forEach((c, idx) => {
              if (idx >= 30) return;
              const q = (s) => c.querySelector(s)?.textContent?.trim() || '';
              items.push({
                orderId: q('[class*="order-id"],[class*="order-sn"],[data-testid*="order-id"]'),
                buyer: q('[class*="buyer"],[class*="username"],[data-testid*="buyer"]'),
                status: q('[class*="status"],[data-testid*="status"]'),
                total: q('[class*="total"],[class*="price"],[data-testid*="total"]'),
                product: q('[class*="product-name"],[class*="item-name"]'),
                text: (c.innerText || '').trim().slice(0, 260)
              });
            });
            if (!items.length) {
              document.querySelectorAll('[role="row"],[role="listitem"]').forEach((r, idx) => {
                if (idx >= 25) return;
                const t = (r.innerText || '').trim();
                if (t) items.push({ text: t.slice(0, 260) });
              });
            }
            return JSON.stringify({ url: location.href, scraper: 'shopee_orders', count: items.length, orders: items }).slice(0, 12000);
        "#,
        "shopee_chat" => r#"
            const chats = [];
            let rows = document.querySelectorAll('[class*="conversation-item"],[class*="chat-item"],[class*="session-item"]');
            if (!rows.length) rows = document.querySelectorAll('[data-testid*="chat"],[data-testid*="conversation"]');
            if (!rows.length) rows = document.querySelectorAll('[role="listitem"],[role="row"]');
            rows.forEach((r, idx) => {
              if (idx >= 30) return;
              const q = (s) => r.querySelector(s)?.textContent?.trim() || '';
              const t = (r.innerText || '').trim();
              if (!t) return;
              chats.push({
                buyer: q('[class*="name"],[class*="user"],[class*="title"]'),
                preview: q('[class*="message"],[class*="preview"],[class*="content"]'),
                unread: q('[class*="unread"],[class*="badge"]'),
                text: t.slice(0, 220)
              });
            });
            return JSON.stringify({ url: location.href, scraper: 'shopee_chat', count: chats.length, chats }).slice(0, 12000);
        "#,
        "shopee_products" => r#"
            const products = [];
            let rows = document.querySelectorAll('[class*="product-item"],[class*="product-list-item"],.product-row,tr');
            if (!rows.length) rows = document.querySelectorAll('[role="row"],[role="listitem"]');
            rows.forEach((r, idx) => {
              if (idx >= 35) return;
              const q = (s) => r.querySelector(s)?.textContent?.trim() || '';
              const t = (r.innerText || '').trim();
              if (!t) return;
              products.push({
                name: q('[class*="product-name"],[class*="name"]'),
                sku: q('[class*="sku"]'),
                price: q('[class*="price"]'),
                stock: q('[class*="stock"]'),
                text: t.slice(0, 240)
              });
            });
            return JSON.stringify({ url: location.href, scraper: 'shopee_products', count: products.length, products }).slice(0, 12000);
        "#,
        "tokopedia_orders" => r#"
            const items = [];
            let cards = document.querySelectorAll('[data-testid*="orderCard"],[data-testid*="order-card"],[data-testid*="order"]');
            if (!cards.length) cards = document.querySelectorAll('[class*="order-card"],[class*="orderItem"]');
            cards.forEach((c, idx) => {
              if (idx >= 30) return;
              const q = (s) => c.querySelector(s)?.textContent?.trim() || '';
              items.push({
                orderId: q('[data-testid*="order-id"],[data-testid*="invoice"],[class*="invoice"]'),
                buyer: q('[data-testid*="buyer"],[class*="buyer"]'),
                status: q('[data-testid*="status"],[class*="status"]'),
                total: q('[data-testid*="total"],[class*="total"],[class*="price"]'),
                text: (c.innerText || '').trim().slice(0, 260)
              });
            });
            if (!items.length) {
              document.querySelectorAll('[role="row"],[role="listitem"]').forEach((r, idx) => {
                if (idx >= 25) return;
                const t = (r.innerText || '').trim();
                if (t) items.push({ text: t.slice(0, 260) });
              });
            }
            return JSON.stringify({ url: location.href, scraper: 'tokopedia_orders', count: items.length, orders: items }).slice(0, 12000);
        "#,
        "tokopedia_chat" => r#"
            const chats = [];
            let rows = document.querySelectorAll('[data-testid*="chatItem"],[data-testid*="chat-item"],[data-testid*="conversation"]');
            if (!rows.length) rows = document.querySelectorAll('[class*="chat-item"],[class*="chatItem"]');
            if (!rows.length) rows = document.querySelectorAll('[role="listitem"],[role="row"]');
            rows.forEach((r, idx) => {
              if (idx >= 30) return;
              const t = (r.innerText || '').trim();
              if (!t) return;
              chats.push({ text: t.slice(0, 220) });
            });
            return JSON.stringify({ url: location.href, scraper: 'tokopedia_chat', count: chats.length, chats }).slice(0, 12000);
        "#,
        "tokopedia_products" => r#"
            const products = [];
            let rows = document.querySelectorAll('[data-testid*="product"],[class*="product-card"],tr');
            if (!rows.length) rows = document.querySelectorAll('[role="row"],[role="listitem"]');
            rows.forEach((r, idx) => {
              if (idx >= 35) return;
              const q = (s) => r.querySelector(s)?.textContent?.trim() || '';
              const t = (r.innerText || '').trim();
              if (!t) return;
              products.push({
                name: q('[data-testid*="productName"],[class*="name"]'),
                sku: q('[data-testid*="sku"],[class*="sku"]'),
                price: q('[data-testid*="price"],[class*="price"]'),
                stock: q('[data-testid*="stock"],[class*="stock"]'),
                text: t.slice(0, 240)
              });
            });
            return JSON.stringify({ url: location.href, scraper: 'tokopedia_products', count: products.length, products }).slice(0, 12000);
        "#,
        _ => r#"
            const lines = [];
            document.querySelectorAll('h1,h2,h3,a,button,[role="row"],[role="listitem"]').forEach((el, idx) => {
              if (idx >= 80) return;
              const t = (el.getAttribute('aria-label') || el.innerText || '').trim();
              if (t) lines.push({ tag: el.tagName.toLowerCase(), text: t.slice(0, 200) });
            });
            return JSON.stringify({ url: location.href, scraper: 'generic', items: lines }).slice(0, 12000);
        "#,
    }
}

fn execute_tool(app: &AppHandle, name: &str, args: &serde_json::Value) -> String {
    let svc_id = args
        .get("service_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    match name {
        "get_current_url" => {
            emit_status(app, "thinking", &format!("Mengecek URL {svc_id}…"));
            match eval_service_js(
                app,
                svc_id,
                "return JSON.stringify({url:location.href,title:document.title});",
                10_000,
            ) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "scrape_text" => {
            emit_status(app, "thinking", &format!("Membaca halaman {svc_id}…"));
            let sel_json = serde_json::to_string(
                args.get("selector").and_then(|v| v.as_str()).unwrap_or(""),
            )
            .unwrap();
            let js = format!(
                "const sel={sel_json};\
                 const root=sel?document.querySelector(sel):document.body;\
                 if(!root) return JSON.stringify({{error:'Selector tidak ditemukan'}});\
                 const skip=new Set(['SCRIPT','STYLE','NOSCRIPT','SVG','PATH']);\
                 const lines=[]; const seen=new Set();\
                 const walk=(el)=>{{\
                   if(!el||skip.has(el.tagName)) return;\
                   const st=window.getComputedStyle(el);\
                   if(st.display==='none'||st.visibility==='hidden') return;\
                   let own='';\
                   for(const n of el.childNodes){{if(n.nodeType===3) own+=n.textContent;}}\
                   own=own.replace(/\\s+/g,' ').trim();\
                   const aria=(el.getAttribute&&el.getAttribute('aria-label')||'').replace(/\\s+/g,' ').trim();\
                   const t=aria||own;\
                   if(t&&!seen.has(t)){{seen.add(t);lines.push(t);}}\
                   for(const c of el.children) walk(c);\
                 }};\
                 walk(root);\
                 const joined=lines.join('\\n').slice(0,9000);\
                 return JSON.stringify({{url:location.href,title:document.title,text:joined}});"
            );
            match eval_service_js(app, svc_id, &js, 15_000) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "scrape_structured" => {
            let scraper = args
                .get("scraper")
                .and_then(|v| v.as_str())
                .unwrap_or("generic");
            emit_status(app, "thinking", &format!("Menjalankan {scraper} di {svc_id}…"));
            match eval_service_js(app, svc_id, structured_scraper_js(scraper), 15_000) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "navigate" => {
            let target_url = args.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let Ok(svc) = find_allowed_service(app, svc_id) else {
                return "ERROR: Layanan tidak diizinkan".to_string();
            };
            let base_host = url_host(&svc.url).unwrap_or_default();
            let next_host = url_host(target_url).unwrap_or_default();
            if next_host.is_empty()
                || (!next_host.ends_with(&base_host) && !base_host.ends_with(&next_host))
            {
                return format!(
                    "ERROR: Navigasi ditolak — URL tujuan ({next_host}) di luar domain layanan ({base_host})"
                );
            }
            emit_status(app, "thinking", &format!("Membuka {target_url}…"));
            let url_json = serde_json::to_string(target_url).unwrap();
            let js = format!("window.location.href={url_json}; return 'navigating';");
            match eval_service_js(app, svc_id, &js, 10_000) {
                Ok(r) => {
                    std::thread::sleep(Duration::from_millis(2000));
                    r
                }
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "wait_for_element" => {
            let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("");
            let sel_json = serde_json::to_string(sel).unwrap();
            emit_status(app, "thinking", &format!("Menunggu elemen di {svc_id}…"));
            let js = format!(
                "const sel={sel_json};\
                 const end=Date.now()+10000;\
                 while(Date.now()<end){{\
                   if(document.querySelector(sel)) return 'found';\
                   await new Promise(r=>setTimeout(r,300));\
                 }}\
                 return 'timeout';"
            );
            match eval_service_js(app, svc_id, &js, 12_000) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "click" => {
            let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("");
            let desc = args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("Klik elemen di halaman");
            emit_status(app, "thinking", "Menunggu konfirmasi pengguna…");
            if !ask_confirmation(app, desc, &format!("Layanan: {svc_id}\nSelector: {sel}")) {
                return "CANCELLED: Pengguna membatalkan aksi.".to_string();
            }
            let sel_json = serde_json::to_string(sel).unwrap();
            let js = format!(
                "const el=document.querySelector({sel_json});\
                 if(!el) return 'ERROR: Elemen tidak ditemukan';\
                 el.click(); return 'clicked';"
            );
            match eval_service_js(app, svc_id, &js, 10_000) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "type_text" => {
            let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("");
            let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let desc = args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("Isi teks di halaman");
            emit_status(app, "thinking", "Menunggu konfirmasi pengguna…");
            if !ask_confirmation(
                app,
                desc,
                &format!("Layanan: {svc_id}\nIsi teks: \"{text}\""),
            ) {
                return "CANCELLED: Pengguna membatalkan aksi.".to_string();
            }
            let sel_json = serde_json::to_string(sel).unwrap();
            let txt_json = serde_json::to_string(text).unwrap();
            let js = format!(
                "const el=document.querySelector({sel_json});\
                 if(!el) return 'ERROR: Input tidak ditemukan';\
                 el.focus();\
                 const proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;\
                 const setter=Object.getOwnPropertyDescriptor(proto,'value')?.set;\
                 if(setter) setter.call(el,{txt_json}); else el.value={txt_json};\
                 el.dispatchEvent(new Event('input',{{bubbles:true}}));\
                 el.dispatchEvent(new Event('change',{{bubbles:true}}));\
                 return 'typed';"
            );
            match eval_service_js(app, svc_id, &js, 10_000) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "list_skills" => {
            let names = list_skill_names(app);
            serde_json::to_string(&names).unwrap_or_else(|_| "[]".to_string())
        }
        "read_skill" => {
            let fname = args.get("filename").and_then(|v| v.as_str()).unwrap_or("");
            if !valid_skill_name(fname) {
                return "ERROR: Nama file skill tidak valid".to_string();
            }
            let Some(dir) = skills_dir(app) else {
                return "ERROR: Folder skill tidak tersedia".to_string();
            };
            match std::fs::read_to_string(dir.join(fname)) {
                Ok(text) => text.chars().take(16_000).collect(),
                Err(e) => format!("ERROR: Gagal membaca skill '{fname}': {e}"),
            }
        }
        "write_file" => {
            let fname = args.get("filename").and_then(|v| v.as_str()).unwrap_or("");
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let send_tg = args
                .get("send_to_telegram")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !valid_skill_name(fname) {
                return "ERROR: Nama file tidak valid".to_string();
            }
            let dl_dir = app.state::<AppState>().download_dir.lock().unwrap().clone();
            let out_dir = if dl_dir.as_os_str().is_empty() {
                app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir())
            } else {
                dl_dir
            };
            let _ = std::fs::create_dir_all(&out_dir);
            let target = out_dir.join(fname);
            if let Err(e) = std::fs::write(&target, content.as_bytes()) {
                return format!("ERROR: Gagal menulis file: {e}");
            }
            let mut tg_note = String::new();
            if send_tg {
                emit_status(app, "thinking", "Menunggu konfirmasi kirim file ke Telegram…");
                if !ask_confirmation(
                    app,
                    &format!("Kirim file '{fname}' ke Telegram?"),
                    &format!("Ukuran: {} bytes", content.len()),
                ) {
                    tg_note = " (pengiriman Telegram dibatalkan pengguna)".to_string();
                } else {
                    let st = app.state::<AppState>();
                    let (tok, cid) = {
                        let ag = st.agent.lock().unwrap();
                        (ag.tg_token.clone(), ag.tg_chat_id)
                    };
                    if let (Some(t), Some(c)) = (tok, cid) {
                        match tg_send_multipart(&t, "sendDocument", "document", c, fname, content.as_bytes(), Some(fname)) {
                            Ok(_) => tg_note = " & terkirim ke Telegram".to_string(),
                            Err(e) => tg_note = format!(" (gagal kirim Telegram: {e})"),
                        }
                    }
                }
            }
            format!("File tersimpan di: {}{tg_note}", target.display())
        }
        "capture_screenshot" => {
            let caption = args.get("caption").and_then(|v| v.as_str());
            let send_tg = args
                .get("send_to_telegram")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            emit_status(app, "thinking", &format!("Mengambil screenshot {svc_id}…"));
            match capture_webview_png(app, svc_id) {
                Ok(png) => {
                    let fname = format!("sodium_{svc_id}_{}.png", now_ms());
                    let dl_dir = app.state::<AppState>().download_dir.lock().unwrap().clone();
                    let out_dir = if dl_dir.as_os_str().is_empty() {
                        app.path().download_dir().unwrap_or_else(|_| std::env::temp_dir())
                    } else {
                        dl_dir
                    };
                    let _ = std::fs::create_dir_all(&out_dir);
                    let target = out_dir.join(&fname);
                    let _ = std::fs::write(&target, &png);
                    let mut tg_note = String::new();
                    if send_tg {
                        emit_status(app, "thinking", "Menunggu konfirmasi kirim screenshot ke Telegram…");
                        if !ask_confirmation(
                            app,
                            &format!("Kirim screenshot layanan '{svc_id}' ke Telegram?"),
                            caption.unwrap_or(""),
                        ) {
                            tg_note = " (pengiriman Telegram dibatalkan pengguna)".to_string();
                        } else {
                            let st = app.state::<AppState>();
                            let (tok, cid) = {
                                let ag = st.agent.lock().unwrap();
                                (ag.tg_token.clone(), ag.tg_chat_id)
                            };
                            if let (Some(t), Some(c)) = (tok, cid) {
                                match tg_send_multipart(&t, "sendPhoto", "photo", c, &fname, &png, caption) {
                                    Ok(_) => tg_note = " & terkirim ke Telegram".to_string(),
                                    Err(e) => tg_note = format!(" (gagal kirim Telegram: {e})"),
                                }
                            }
                        }
                    }
                    format!("Screenshot tersimpan di: {} ({} bytes){tg_note}", target.display(), png.len())
                }
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "print_page" => {
            let desc = args
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("Buka dialog cetak (print) halaman");
            emit_status(app, "thinking", "Menunggu konfirmasi cetak…");
            if !ask_confirmation(app, desc, &format!("Layanan: {svc_id}")) {
                return "CANCELLED: Pengguna membatalkan cetak.".to_string();
            }
            match eval_service_js(app, svc_id, "window.print(); return 'print_opened';", 10_000) {
                Ok(r) => r,
                Err(e) => format!("ERROR: {e}"),
            }
        }
        "request_confirm" => {
            let desc = args
                .get("action_description")
                .and_then(|v| v.as_str())
                .unwrap_or("Lanjutkan aksi?");
            let details = args.get("details").and_then(|v| v.as_str()).unwrap_or("");
            emit_status(app, "thinking", "Menunggu konfirmasi pengguna…");
            if ask_confirmation(app, desc, details) {
                "APPROVED".to_string()
            } else {
                "CANCELLED".to_string()
            }
        }
        _ => format!("ERROR: Tool '{name}' tidak dikenal"),
    }
}

fn run_ai_task(
    app: &AppHandle,
    user_text: &str,
    recent_history: &[AgentMessage],
    api_base: &str,
    api_key: &str,
    model: &str,
    services: &[AgentServiceInfo],
    abort_flag: &Arc<AtomicBool>,
) -> (String, Option<TokenUsage>) {
    let base = normalize_api_base(api_base);
    let url = if base.ends_with("/chat/completions") {
        base
    } else {
        format!("{base}/chat/completions")
    };
    let auth_header = if api_key.is_empty() {
        None
    } else {
        Some(format!("Bearer {api_key}"))
    };

    let mut messages = vec![
        serde_json::json!({ "role": "system", "content": build_system_prompt(app, services) }),
    ];
    // Sertakan hingga 6 pesan percakapan sebelumnya agar AI ingat konteks
    let skip_last = recent_history.len().saturating_sub(7);
    let end = recent_history.len().saturating_sub(1); // pesan user terbaru sudah masuk di user_text
    for m in &recent_history[skip_last..end] {
        let r = if m.role == "user" { "user" } else { "assistant" };
        let clipped: String = m.text.chars().take(1500).collect();
        messages.push(serde_json::json!({ "role": r, "content": clipped }));
    }
    messages.push(serde_json::json!({ "role": "user", "content": user_text }));
    let tools = agent_tools_schema();
    let mut usage_sum = TokenUsage::default();
    let usage_opt = |u: &TokenUsage| -> Option<TokenUsage> {
        if u.total > 0 { Some(u.clone()) } else { None }
    };

    for _step in 0..MAX_ITERATIONS {
        if abort_flag.load(Ordering::SeqCst) {
            return ("Tugas dihentikan oleh pengguna.".to_string(), usage_opt(&usage_sum));
        }
        emit_status(app, "thinking", "Menghubungi AI…");

        let payload = serde_json::json!({
            "model": model,
            "messages": messages,
            "tools": tools,
            "tool_choice": "auto",
            "stream": false,
            "max_tokens": 2048,
        });
        let mut headers = Vec::new();
        if let Some(ref ah) = auth_header {
            headers.push(("Authorization", ah.as_str()));
        }

        let resp = match http_post_json(&url, &headers, &payload, 60_000) {
            Ok(v) => v,
            Err(e) => return (format!("Gagal memanggil AI: {e}"), usage_opt(&usage_sum)),
        };

        if let Some(u) = resp.get("usage") {
            let p = u.get("prompt_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let c = u.get("completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let t = u.get("total_tokens").and_then(|v| v.as_u64()).unwrap_or(p + c);
            usage_sum.prompt += p;
            usage_sum.completion += c;
            usage_sum.total += t;
        }

        let Some(choice) = resp.get("choices").and_then(|c| c.get(0)) else {
            return ("Respons AI tidak memiliki choices.".to_string(), usage_opt(&usage_sum));
        };
        let Some(msg) = choice.get("message") else {
            return ("Respons AI tidak memiliki message.".to_string(), usage_opt(&usage_sum));
        };

        if let Some(tool_calls) = msg.get("tool_calls").and_then(|t| t.as_array()) {
            if !tool_calls.is_empty() {
                messages.push(msg.clone());
                for tc in tool_calls {
                    if abort_flag.load(Ordering::SeqCst) {
                        return ("Tugas dihentikan oleh pengguna.".to_string(), usage_opt(&usage_sum));
                    }
                    let tc_id = tc.get("id").and_then(|x| x.as_str()).unwrap_or("");
                    let fn_obj = tc.get("function");
                    let fn_name = fn_obj
                        .and_then(|f| f.get("name"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    let args_str = fn_obj
                        .and_then(|f| f.get("arguments"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("{}");
                    let args_val: serde_json::Value =
                        serde_json::from_str(args_str).unwrap_or_else(|_| serde_json::json!({}));

                    let result = execute_tool(app, fn_name, &args_val);
                    messages.push(serde_json::json!({
                        "role": "tool",
                        "tool_call_id": tc_id,
                        "content": result,
                    }));
                }
                continue;
            }
        }

        let content = msg
            .get("content")
            .and_then(|c| c.as_str())
            .unwrap_or("(Tidak ada jawaban teks dari AI)");
        return (content.to_string(), usage_opt(&usage_sum));
    }

    ("Batas maksimum 10 langkah tercapai.".to_string(), usage_opt(&usage_sum))
}

// ============================================================================
// Worker Threads (Agent Core + Telegram Long-Poller)
// ============================================================================

pub fn ensure_workers_started(app: &AppHandle) {
    ensure_history_loaded(app);
    ensure_secrets_loaded(app);
    let state = app.state::<AppState>();
    let mut ag = state.agent.lock().unwrap();
    if ag.workers_started {
        return;
    }
    let (tx, rx) = mpsc::channel::<AgentTask>();
    ag.tx_task = Some(tx);
    ag.workers_started = true;
    drop(ag);

    spawn_agent_worker(app.clone(), rx);
    spawn_telegram_poller(app.clone());
    spawn_order_poller(app.clone());
}

fn spawn_agent_worker(app: AppHandle, rx: mpsc::Receiver<AgentTask>) {
    std::thread::spawn(move || {
        while let Ok(task) = rx.recv() {
            ensure_history_loaded(&app);
            let state = app.state::<AppState>();
            let (abort_flag, api_base, api_key, model, services, recent_history) = {
                let mut ag = state.agent.lock().unwrap();
                ag.abort_flag.store(false, Ordering::SeqCst);
                ag.running = true;
                let user_msg = next_msg(&mut ag, "user", task.text.clone(), &task.source, None);
                save_history_to_disk(&app, &ag.history);
                let _ = app.emit_to(crate::UI_LABEL, "agent-message", &user_msg);
                (
                    ag.abort_flag.clone(),
                    ag.api_base.clone(),
                    ag.api_key.clone(),
                    ag.model.clone(),
                    ag.services.clone(),
                    ag.history.clone(),
                )
            };

            emit_status(&app, "thinking", "Memproses perintah…");

            let trimmed = task.text.trim();
            let (reply_text, token_usage) = if trimmed.eq_ignore_ascii_case("ping") || trimmed == "/start" {
                ("pong! Sodium Agent aktif dan terhubung.".to_string(), None)
            } else if let (Some(base), Some(mdl)) = (api_base.as_deref(), model.as_deref()) {
                run_ai_task(
                    &app,
                    trimmed,
                    &recent_history,
                    base,
                    api_key.as_deref().unwrap_or(""),
                    mdl,
                    &services,
                    &abort_flag,
                )
            } else {
                ("API Base URL atau Model AI belum diatur di Pengaturan → Agent.".to_string(), None)
            };

            let (tg_token, tg_chat_id) = {
                let mut ag = state.agent.lock().unwrap();
                ag.running = false;
                let agent_msg = next_msg(&mut ag, "agent", reply_text.clone(), "agent", token_usage.clone());
                save_history_to_disk(&app, &ag.history);
                let _ = app.emit_to(crate::UI_LABEL, "agent-message", &agent_msg);
                (ag.tg_token.clone(), ag.tg_chat_id)
            };

            emit_status(&app, "idle", "Menunggu perintah");

            if let (Some(tok), Some(cid)) = (tg_token, tg_chat_id) {
                let tg_text = if let Some(ref u) = token_usage {
                    format!("{reply_text}\n\n📊 {} token ({} in / {} out)", u.total, u.prompt, u.completion)
                } else {
                    reply_text.clone()
                };
                let _ = tg_send_message(&tok, cid, &tg_text);
            }
        }
    });
}

fn spawn_telegram_poller(app: AppHandle) {
    std::thread::spawn(move || {
        let mut offset: i64 = 0;
        loop {
            let (enabled, token, allowed_chat_id, tx) = {
                let state = app.state::<AppState>();
                let ag = state.agent.lock().unwrap();
                (
                    ag.enabled,
                    ag.tg_token.clone(),
                    ag.tg_chat_id,
                    ag.tx_task.clone(),
                )
            };

            if !enabled || token.is_none() || allowed_chat_id.is_none() {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }

            let tok = token.unwrap();
            let cid = allowed_chat_id.unwrap();
            let url = format!(
                "https://api.telegram.org/bot{tok}/getUpdates?offset={offset}&timeout=20"
            );

            match http_get_json(&url, 30_000) {
                Ok(val) => {
                    if let Some(arr) = val.get("result").and_then(|r| r.as_array()) {
                        for upd in arr {
                            if let Some(uid) = upd.get("update_id").and_then(|v| v.as_i64()) {
                                if uid >= offset {
                                    offset = uid + 1;
                                }
                            }
                            let Some(msg) = upd.get("message") else {
                                continue;
                            };
                            let msg_chat_id = msg
                                .get("chat")
                                .and_then(|c| c.get("id"))
                                .and_then(|v| v.as_i64());
                            if msg_chat_id != Some(cid) {
                                continue;
                            }
                            if let Some(text) = msg.get("text").and_then(|t| t.as_str()) {
                                let upper = text.trim().to_uppercase();
                                // Jika sedang ada konfirmasi aktif, YA/TIDAK langsung menjawabnya
                                let handled_confirm = {
                                    let state = app.state::<AppState>();
                                    let mut ag = state.agent.lock().unwrap();
                                    if ag.pending_confirm.is_some() {
                                        if matches!(upper.as_str(), "YA" | "Y" | "YES" | "OK" | "LANJUT") {
                                            if let Some(p) = ag.pending_confirm.take() {
                                                let _ = p.tx.send(true);
                                            }
                                            true
                                        } else if matches!(upper.as_str(), "TIDAK" | "NO" | "N" | "BATAL" | "CANCEL") {
                                            if let Some(p) = ag.pending_confirm.take() {
                                                let _ = p.tx.send(false);
                                            }
                                            true
                                        } else {
                                            false
                                        }
                                    } else {
                                        false
                                    }
                                };
                                if handled_confirm {
                                    continue;
                                }
                                if let Some(ref sender) = tx {
                                    let _ = sender.send(AgentTask {
                                        text: text.to_string(),
                                        source: "telegram".to_string(),
                                    });
                                }
                            }
                        }
                    }
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_secs(5));
                }
            }
        }
    });
}

fn extract_order_keys(json_str: &str) -> Vec<(String, String)> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return Vec::new();
    };
    let Some(orders) = val.get("orders").and_then(|o| o.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for o in orders {
        let oid = o
            .get("orderId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let text = o
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let key = if !oid.is_empty() {
            oid.clone()
        } else if !text.is_empty() {
            text.chars().take(80).collect()
        } else {
            continue;
        };
        let summary = if !oid.is_empty() {
            let buyer = o.get("buyer").and_then(|v| v.as_str()).unwrap_or("");
            let total = o.get("total").and_then(|v| v.as_str()).unwrap_or("");
            format!("{oid} {} {}", buyer, total).trim().to_string()
        } else {
            text.chars().take(100).collect()
        };
        out.push((key, summary));
    }
    out
}

fn spawn_order_poller(app: AppHandle) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(600));
            let (enabled, poll_on, locked, services, tg_token, tg_chat_id) = {
                let state = app.state::<AppState>();
                let locked = *state.app_locked.lock().unwrap();
                let ag = state.agent.lock().unwrap();
                (
                    ag.enabled,
                    ag.poll_enabled,
                    locked,
                    ag.services.clone(),
                    ag.tg_token.clone(),
                    ag.tg_chat_id,
                )
            };
            if !enabled || !poll_on || locked {
                continue;
            }
            let mut total_new = 0usize;
            for svc in services {
                if !svc.allowed {
                    continue;
                }
                let plat = classify_platform(&svc.url);
                if plat != "Shopee" && plat != "Tokopedia" {
                    continue;
                }
                // Hanya cek webview yang sudah hidup agar tidak membebani RAM
                if app.get_webview(&crate::label_for(&svc.id)).is_none() {
                    continue;
                }
                let Ok(url_json) = eval_service_js(
                    &app,
                    &svc.id,
                    "return location.href;",
                    8_000,
                ) else {
                    continue;
                };
                if !url_json.to_lowercase().contains("order") {
                    continue;
                }
                let scraper = if plat == "Shopee" {
                    "shopee_orders"
                } else {
                    "tokopedia_orders"
                };
                let Ok(res) = eval_service_js(
                    &app,
                    &svc.id,
                    structured_scraper_js(scraper),
                    12_000,
                ) else {
                    continue;
                };
                let entries = extract_order_keys(&res);
                if entries.is_empty() {
                    continue;
                }
                let new_items: Vec<String> = {
                    let state = app.state::<AppState>();
                    let mut ag = state.agent.lock().unwrap();
                    let first_time = !ag.last_order_snapshot.contains_key(&svc.id);
                    let seen = ag.last_order_snapshot.entry(svc.id.clone()).or_default();
                    let mut added = Vec::new();
                    for (k, summary) in &entries {
                        if seen.insert(k.clone()) && !first_time {
                            added.push(summary.clone());
                        }
                    }
                    added
                };
                if !new_items.is_empty() {
                    total_new += new_items.len();
                    let msg_text = format!(
                        "🔔 {} pesanan baru di {}:\n{}",
                        new_items.len(),
                        svc.name,
                        new_items
                            .iter()
                            .take(5)
                            .map(|s| format!("• {s}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    );
                    let state = app.state::<AppState>();
                    let agent_msg = {
                        let mut ag = state.agent.lock().unwrap();
                        next_msg(&mut ag, "agent", msg_text.clone(), "system", None)
                    };
                    let _ = app.emit_to(crate::UI_LABEL, "agent-message", &agent_msg);
                    if let (Some(ref tok), Some(cid)) = (&tg_token, tg_chat_id) {
                        let _ = tg_send_message(tok, cid, &msg_text);
                    }
                }
            }
            let status_text = format!("Polling terakhir: baru saja · {total_new} pesanan baru");
            {
                let state = app.state::<AppState>();
                state.agent.lock().unwrap().last_poll_status = Some(status_text.clone());
            }
            let _ = app.emit_to(crate::UI_LABEL, "agent-poll-status", status_text);
        }
    });
}

// ============================================================================
// Tauri Commands
// ============================================================================

#[tauri::command]
pub fn agent_set_config(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    tg_token: Option<String>,
    tg_chat_id: Option<String>,
    api_base: Option<String>,
    api_key: Option<String>,
    model: Option<String>,
    poll_enabled: Option<bool>,
    services: Option<Vec<AgentServiceInfo>>,
) -> Result<(), String> {
    let clean = |opt: Option<String>| -> Option<String> {
        opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    };
    let cid = clean(tg_chat_id).and_then(|s| s.parse::<i64>().ok());
    {
        let mut ag = state.agent.lock().unwrap();
        ag.enabled = enabled;
        ag.tg_token = clean(tg_token);
        ag.tg_chat_id = cid;
        ag.api_base = clean(api_base);
        ag.api_key = clean(api_key);
        ag.model = clean(model);
        ag.poll_enabled = poll_enabled.unwrap_or(true);
        if let Some(svcs) = services {
            ag.services = svcs;
        }
    }
    ensure_workers_started(&app);
    Ok(())
}

#[tauri::command]
pub async fn agent_fetch_models(api_base: String, api_key: String) -> Result<Vec<String>, String> {
    let base = normalize_api_base(&api_base);
    if base.is_empty() {
        return Err("API Base URL masih kosong.".to_string());
    }
    let url = if base.ends_with("/models") {
        base
    } else {
        format!("{base}/models")
    };
    let key = api_key.trim().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let auth = if key.is_empty() {
            None
        } else {
            Some(format!("Bearer {key}"))
        };
        let mut headers = Vec::new();
        if let Some(ref a) = auth {
            headers.push(("Authorization", a.as_str()));
        }
        let val = http_get_json_with_headers(&url, &headers, 15_000)?;
        let arr = val
            .get("data")
            .and_then(|d| d.as_array())
            .or_else(|| val.as_array())
            .ok_or_else(|| "Format respons /models tidak dikenali".to_string())?;
        let mut models: Vec<String> = arr
            .iter()
            .filter_map(|item| item.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .filter(|id| {
                let l = id.to_lowercase();
                !l.contains("embedding")
                    && !l.contains("whisper")
                    && !l.contains("tts")
                    && !l.contains("dall-e")
                    && !l.contains("moderation")
            })
            .collect();
        models.sort();
        models.dedup();
        if models.is_empty() {
            return Err("Tidak ada model chat ditemukan di endpoint ini.".to_string());
        }
        Ok(models)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn agent_confirm(state: State<'_, AppState>, id: String, approved: bool) {
    let mut ag = state.agent.lock().unwrap();
    if ag.pending_confirm.as_ref().is_some_and(|p| p.id == id) {
        if let Some(p) = ag.pending_confirm.take() {
            let _ = p.tx.send(approved);
        }
    }
}

#[tauri::command]
pub fn agent_test_telegram(token: String) -> Result<String, String> {
    let tok = token.trim();
    if tok.is_empty() {
        return Err("Token bot Telegram masih kosong.".to_string());
    }
    tg_get_me(tok)
}

#[tauri::command]
pub fn agent_test_telegram_send(token: String, chat_id: String) -> Result<String, String> {
    let tok = token.trim();
    if tok.is_empty() {
        return Err("Token bot Telegram masih kosong.".to_string());
    }
    let bot = tg_get_me(tok)?;
    let cid = chat_id
        .trim()
        .parse::<i64>()
        .map_err(|_| "Chat ID harus berupa angka (klik Ambil otomatis jika belum punya).".to_string())?;
    tg_send_message(
        tok,
        cid,
        "✅ Sodium Agent terhubung! Bot siap menerima perintah Anda.",
    )?;
    Ok(bot)
}

#[derive(Serialize)]
pub struct DetectedChat {
    pub chat_id: String,
    pub label: String,
}

#[tauri::command]
pub async fn agent_detect_chat_id(token: String) -> Result<DetectedChat, String> {
    let tok = token.trim().to_string();
    if tok.is_empty() {
        return Err("Masukkan Token bot Telegram lebih dulu.".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _ = tg_get_me(&tok)?;
        let init_url = format!("https://api.telegram.org/bot{tok}/getUpdates?limit=1&offset=-1");
        if let Ok(val) = http_get_json(&init_url, 10_000) {
            if let Some(arr) = val.get("result").and_then(|r| r.as_array()) {
                if let Some(last) = arr.last() {
                    if let Some(chat) = last.get("message").and_then(|m| m.get("chat")) {
                        if let Some(cid) = chat.get("id").and_then(|v| v.as_i64()) {
                            let label = chat
                                .get("username")
                                .and_then(|u| u.as_str())
                                .map(|u| format!("@{u}"))
                                .or_else(|| {
                                    chat.get("first_name")
                                        .and_then(|f| f.as_str())
                                        .map(|s| s.to_string())
                                })
                                .unwrap_or_else(|| cid.to_string());
                            return Ok(DetectedChat {
                                chat_id: cid.to_string(),
                                label,
                            });
                        }
                    }
                }
            }
        }
        let poll_url = format!("https://api.telegram.org/bot{tok}/getUpdates?timeout=25");
        let val = http_get_json(&poll_url, 30_000)?;
        if let Some(arr) = val.get("result").and_then(|r| r.as_array()) {
            if let Some(last) = arr.last() {
                if let Some(chat) = last.get("message").and_then(|m| m.get("chat")) {
                    if let Some(cid) = chat.get("id").and_then(|v| v.as_i64()) {
                        let label = chat
                            .get("username")
                            .and_then(|u| u.as_str())
                            .map(|u| format!("@{u}"))
                            .or_else(|| {
                                chat.get("first_name")
                                    .and_then(|f| f.as_str())
                                    .map(|s| s.to_string())
                            })
                            .unwrap_or_else(|| cid.to_string());
                        return Ok(DetectedChat {
                            chat_id: cid.to_string(),
                            label,
                        });
                    }
                }
            }
        }
        Err("Belum ada pesan masuk. Buka bot di Telegram lalu kirim /start, kemudian coba lagi.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn agent_send(app: AppHandle, state: State<'_, AppState>, text: String) -> Result<(), String> {
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Ok(());
    }
    ensure_workers_started(&app);
    let tx = {
        let ag = state.agent.lock().unwrap();
        if !ag.enabled {
            return Err("Sodium Agent belum diaktifkan. Nyalakan di Pengaturan → Agent.".to_string());
        }
        ag.tx_task.clone()
    };
    if let Some(sender) = tx {
        sender
            .send(AgentTask {
                text: trimmed,
                source: "panel".to_string(),
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn agent_abort(state: State<'_, AppState>) {
    let mut ag = state.agent.lock().unwrap();
    ag.abort_flag.store(true, Ordering::SeqCst);
    if let Some(p) = ag.pending_confirm.take() {
        let _ = p.tx.send(false);
    }
}

#[tauri::command]
pub fn agent_history(app: AppHandle, state: State<'_, AppState>) -> Vec<AgentMessage> {
    ensure_history_loaded(&app);
    state.agent.lock().unwrap().history.clone()
}

#[tauri::command]
pub fn agent_clear_history(app: AppHandle, state: State<'_, AppState>) {
    let mut ag = state.agent.lock().unwrap();
    ag.history.clear();
    save_history_to_disk(&app, &ag.history);
}

#[derive(Serialize)]
pub struct SkillInfo {
    pub name: String,
    pub size: u64,
}

#[tauri::command]
pub fn agent_list_skills(app: AppHandle) -> Vec<SkillInfo> {
    let Some(dir) = skills_dir(&app) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                if let Some(name) = e.file_name().to_str() {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    out.push(SkillInfo {
                        name: name.to_string(),
                        size,
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[tauri::command]
pub fn agent_add_skill_file(app: AppHandle) -> Result<Option<String>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Skill & Data", &["md", "txt", "csv", "json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size > 512 * 1024 {
        return Err("File terlalu besar (maks 512 KB).".to_string());
    }
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Nama file tidak valid".to_string())?
        .to_string();
    if !valid_skill_name(&fname) {
        return Err("Nama file hanya boleh huruf, angka, spasi, '-', '_', '.'".to_string());
    }
    let dir = skills_dir(&app).ok_or_else(|| "Folder skill tidak tersedia".to_string())?;
    std::fs::copy(&path, dir.join(&fname)).map_err(|e| e.to_string())?;
    Ok(Some(fname))
}

#[tauri::command]
pub fn agent_save_skill(app: AppHandle, name: String, content: String) -> Result<String, String> {
    let mut clean = name.trim().to_string();
    if clean.is_empty() {
        return Err("Nama skill tidak boleh kosong.".to_string());
    }
    if !clean.contains('.') {
        clean.push_str(".md");
    }
    if !valid_skill_name(&clean) {
        return Err("Nama skill hanya boleh huruf, angka, spasi, '-', '_', '.'".to_string());
    }
    if content.len() > 512 * 1024 {
        return Err("Isi skill terlalu panjang.".to_string());
    }
    let dir = skills_dir(&app).ok_or_else(|| "Folder skill tidak tersedia".to_string())?;
    std::fs::write(dir.join(&clean), content).map_err(|e| e.to_string())?;
    Ok(clean)
}

#[tauri::command]
pub fn agent_delete_skill(app: AppHandle, name: String) -> Result<(), String> {
    if !valid_skill_name(&name) {
        return Err("Nama skill tidak valid".to_string());
    }
    let dir = skills_dir(&app).ok_or_else(|| "Folder skill tidak tersedia".to_string())?;
    let p = dir.join(&name);
    if p.exists() {
        std::fs::remove_file(p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn agent_load_secrets(app: AppHandle, state: State<'_, AppState>) -> AgentSecrets {
    ensure_secrets_loaded(&app);
    let ag = state.agent.lock().unwrap();
    AgentSecrets {
        tg_token: ag.tg_token.clone().unwrap_or_default(),
        api_key: ag.api_key.clone().unwrap_or_default(),
    }
}

#[tauri::command]
pub fn agent_save_secrets(
    app: AppHandle,
    state: State<'_, AppState>,
    tg_token: String,
    api_key: String,
) -> Result<(), String> {
    let sec = AgentSecrets {
        tg_token: tg_token.trim().to_string(),
        api_key: api_key.trim().to_string(),
    };
    save_secrets_to_store(&app, &sec)?;
    let mut ag = state.agent.lock().unwrap();
    ag.secrets_loaded = true;
    ag.tg_token = if sec.tg_token.is_empty() {
        None
    } else {
        Some(sec.tg_token)
    };
    ag.api_key = if sec.api_key.is_empty() {
        None
    } else {
        Some(sec.api_key)
    };
    Ok(())
}
