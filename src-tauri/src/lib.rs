use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::webview::{
    DownloadEvent, NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse,
    WebviewBuilder,
};
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WindowEvent};

mod autostart;

/// Width of the sidebar rendered by Sodium's own UI
/// (ui/index.html): 76 normally, 60 with the extra-small
/// icon size (tahap 6). The UI pushes the live value
/// through set_sidebar_width; sidebar_w normalizes it.
const SIDEBAR_W: f64 = 76.0;
const SIDEBAR_W_SMALL: f64 = 60.0;
fn sidebar_w(state: &AppState) -> f64 {
    if (*state.sidebar_w.lock().unwrap() - SIDEBAR_W_SMALL).abs() < 0.5 {
        SIDEBAR_W_SMALL
    } else {
        SIDEBAR_W
    }
}
#[tauri::command]
fn set_sidebar_width(app: tauri::AppHandle, state: State<'_, AppState>, width: f64) {
    let next = if (width - SIDEBAR_W_SMALL).abs() < 0.5 { SIDEBAR_W_SMALL } else { SIDEBAR_W };
    let changed = {
        let mut slot = state.sidebar_w.lock().unwrap();
        let changed = (*slot - next).abs() >= 0.5;
        *slot = next;
        changed
    };
    if changed {
        if let Some(window) = state.main_window.lock().unwrap().clone() {
            layout_services(&app, &state, &window);
        }
    }
}

/// Height of the top bar rendered by Sodium's own UI (ui/index.html):
/// active service name, zoom controls and the "Hidup bareng" setting.
const TOPBAR_H: f64 = 44.0;

/// Width of the right rail (Info, Notifikasi, Unduhan, Senyap,
/// Pengaturan, Kunci) rendered by Sodium's own UI.
const RIGHT_RAIL_W: f64 = 52.0;

/// Height of the chrome frame below the service area
/// (Dev 0.28.1, varian A): the native service webview
/// stops 6 logical px above the window bottom so it
/// never sits flush against the Windows taskbar. The
/// UI paints the strip in the theme chrome colour;
/// maximized windows keep the same frame.
const BOTTOM_FRAME_H: f64 = 6.0;

/// Height of the link bar the UI shows above the link popup.
const LINKBAR_H: f64 = 40.0;

/// Label of the link-popup webview. Deliberately not "service-"-prefixed:
/// it is not a service (no eviction, no profile-per-service rules).
const POPUP_LABEL: &str = "link-popup";

/// Label of the webview that renders Sodium's own UI inside the main window.
const UI_LABEL: &str = "ui";

/// Width of the divider strip between the two panes in split
/// view (v0.9.0). The strip is rendered by Sodium's own UI in the
/// gap the layout leaves between the main and companion webviews.
const DIVIDER_W: f64 = 6.0;

/// Minimum logical width of either pane in split view. The split
/// ratio is clamped against the current content width so neither
/// pane can be dragged (or restored) below this.
const MIN_PANE_W: f64 = 400.0;

/// Height of the companion header strip the UI renders at the
/// top of the right pane in split view (v0.9.1): the companion
/// webview starts this far below the pane top and is shorter
/// by the same amount, so the strip (companion name + Ganti /
/// Tutup buttons) is never covered by the native webview.
const COMPANION_STRIP_H: f64 = 32.0;

/// Startup log (base v0.19.9 Dev stage 1): callers only enqueue
/// an allowlisted stage name. One writer thread owns all file
/// IO, so setup, window events, and UI invokes never wait on
/// disk. Lines carry timestamps and stage names only: no
/// config, PIN, token, cookie, service name, or URL.
enum StartupLogMsg {
    Init(PathBuf),
    Line(String),
}

static STARTUP_LOG_TX: OnceLock<mpsc::SyncSender<StartupLogMsg>> = OnceLock::new();
static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static MAIN_HEARTBEAT_MS: AtomicU64 = AtomicU64::new(0);
static HEARTBEAT_STALE: AtomicBool = AtomicBool::new(false);
static FIRST_FOCUSED_LOGGED: AtomicBool = AtomicBool::new(false);
static FIRST_RESIZED_LOGGED: AtomicBool = AtomicBool::new(false);

fn process_start() -> Instant {
    *PROCESS_START.get_or_init(Instant::now)
}

fn elapsed_ms() -> u64 {
    process_start().elapsed().as_millis() as u64
}

fn startup_log_line(stage: &str, detail_ms: Option<u64>) -> String {
    match detail_ms {
        Some(ms) => format!(
            "t_ms={} mono_ms={} stage={} detail_ms={}\n",
            unix_ms(),
            elapsed_ms(),
            stage,
            ms
        ),
        None => format!(
            "t_ms={} mono_ms={} stage={}\n",
            unix_ms(),
            elapsed_ms(),
            stage
        ),
    }
}

fn startup_log(stage: &'static str) {
    startup_log_detail(stage, None);
}

fn startup_log_metric(stage: &'static str, value: u64) {
    startup_log_detail(stage, Some(value));
}
fn startup_log_detail(stage: &'static str, detail_ms: Option<u64>) {
    let tx = STARTUP_LOG_TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<StartupLogMsg>(512);
        let _ = std::thread::Builder::new()
            .name("sodium-startup-log".to_string())
            .spawn(move || startup_log_writer(rx));
        tx
    });
    let _ = tx.try_send(StartupLogMsg::Line(startup_log_line(stage, detail_ms)));
}

fn startup_log_init(dir: PathBuf) {
    startup_log("startup_log_init");
    if let Some(tx) = STARTUP_LOG_TX.get() {
        let _ = tx.try_send(StartupLogMsg::Init(dir));
    }
}

fn path_is_symlink(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    // Windows junctions and other reparse points are not
    // always reported as symlinks by file_type. The reparse
    // attribute is the durable-data refusal signal.
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn file_has_multiple_links(file: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct ByHandleFileInformation {
        file_attributes: u32,
        creation_time: [u32; 2],
        last_access_time: [u32; 2],
        last_write_time: [u32; 2],
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }
    extern "system" {
        fn GetFileInformationByHandle(
            handle: *mut core::ffi::c_void,
            info: *mut ByHandleFileInformation,
        ) -> i32;
    }
    let mut info = ByHandleFileInformation::default();
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0 };
    ok && info.number_of_links > 1
}

#[cfg(not(windows))]
fn file_has_multiple_links(_file: &std::fs::File) -> bool {
    false
}

fn open_startup_log(dir: &Path) -> Option<(std::fs::File, u64)> {
    if std::fs::create_dir_all(dir).is_err() {
        return None;
    }
    let path = dir.join("startup.log");
    let old = dir.join("startup.log.old");
    if path_is_symlink(&path) {
        return None;
    }
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size > 256 * 1024 {
        if path_is_symlink(&old) {
            // Never follow a planted link. Bound the live log
            // by truncating the regular file itself.
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(&path);
        } else {
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&path, &old);
        }
    }
    if path_is_symlink(&path) {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    // A hard link is not a symlink: appending would write into
    // the other name too. Refuse; the writer retries later.
    if file_has_multiple_links(&file) {
        return None;
    }
    let existing = file.metadata().map(|m| m.len()).unwrap_or(0);
    Some((file, existing))
}

fn startup_log_writer(rx: mpsc::Receiver<StartupLogMsg>) {
    let mut pending: VecDeque<String> = VecDeque::new();
    let mut file: Option<std::fs::File> = None;
    let mut dir: Option<PathBuf> = None;
    let mut last_open_try: Option<Instant> = None;
    let mut written_since_rotate: u64 = 0;
    while let Ok(msg) = rx.recv() {
        let mut msgs = vec![msg];
        while let Ok(m) = rx.try_recv() {
            msgs.push(m);
        }
        for msg in msgs {
            match msg {
                StartupLogMsg::Init(d) => dir = Some(d),
                StartupLogMsg::Line(line) => {
                    if pending.len() >= 512 {
                        pending.pop_front();
                    }
                    pending.push_back(line);
                }
            }
        }
        if file.is_none() {
            if let Some(d) = dir.as_ref() {
                let retry_ok = last_open_try
                    .map(|t| t.elapsed() >= Duration::from_secs(5))
                    .unwrap_or(true);
                if retry_ok {
                    last_open_try = Some(Instant::now());
                    if let Some((opened, existing)) = open_startup_log(d) {
                        file = Some(opened);
                        // Count bytes already in the file, or a
                        // near-cap log grows another full cap
                        // before the in-run rotation fires.
                        written_since_rotate = existing;
                        pending.push_back(startup_log_line("startup_log_ready", None));
                    }
                }
            }
        }
        if let Some(f) = file.as_mut() {
            let mut ok = true;
            while let Some(line) = pending.pop_front() {
                if f.write_all(line.as_bytes()).is_err() {
                    pending.push_front(line);
                    ok = false;
                    break;
                }
                written_since_rotate += line.len() as u64;
            }
            if ok {
                ok = f.flush().is_ok() && f.sync_data().is_ok();
            }
            if !ok {
                file = None;
                last_open_try = Some(Instant::now());
            } else if written_since_rotate > 256 * 1024 {
                // Rotate during a long run too, not only at open.
                file = None;
                last_open_try = None;
            }
        }
    }
}

fn touch_main_heartbeat() {
    MAIN_HEARTBEAT_MS.store(elapsed_ms(), Ordering::Relaxed);
}

fn spawn_heartbeat_watchdog() {
    let _ = std::thread::Builder::new()
        .name("sodium-heartbeat".to_string())
        .spawn(|| loop {
            std::thread::sleep(Duration::from_secs(1));
            let last = MAIN_HEARTBEAT_MS.load(Ordering::Relaxed);
            let stale_ms = elapsed_ms().saturating_sub(last);
            if stale_ms > 5_000 {
                if !HEARTBEAT_STALE.swap(true, Ordering::Relaxed) {
                    startup_log_detail("main_heartbeat_stale", Some(stale_ms));
                }
            } else if HEARTBEAT_STALE.swap(false, Ordering::Relaxed) {
                startup_log_detail("main_heartbeat_recovered", Some(stale_ms));
            }
        });
}

#[tauri::command]
fn startup_log_stage(stage: String) {
    match stage.as_str() {
        "ui_init" => startup_log("ui_init"),
        "ui_render" => startup_log("ui_render"),
        "ui_config_done" => startup_log("ui_config_done"),
        "ui_lock_done" => startup_log("ui_lock_done"),
        "ui_restore_done" => startup_log("ui_restore_done"),
        "shell_first_frame" => startup_log("shell_first_frame"),
        "shell_ready" => startup_log("shell_ready"),
        "service_queue_start" => startup_log("service_queue_start"),
        "service_first_ready" => startup_log("service_first_ready"),
        "service_queue_done" => startup_log("service_queue_done"),
        "phase_shell" => startup_log("phase_shell"),
        "phase_config_lock" => startup_log("phase_config_lock"),
        "phase_render" => startup_log("phase_render"),
        "phase_active" => startup_log("phase_active"),
        "phase_pinned" => startup_log("phase_pinned"),
        "phase_background" => startup_log("phase_background"),
        _ => {}
    }
    touch_main_heartbeat();
}

/// Refuse symlink or reparse-point files for durable app data.
/// The app data directory itself may be the user's junction
/// between Dev and standard data; files inside it may not be
/// links planted to redirect a write elsewhere.
fn refuse_symlink(path: &Path) -> Result<(), String> {
    if path_is_symlink(path) {
        Err("berkas data adalah tautan dan ditolak".to_string())
    } else {
        Ok(())
    }
}

fn sync_dir(dir: &Path) {
    // Best effort: flush the directory entry after rename so a
    // power loss does not resurrect the old name. Windows needs
    // FILE_FLAG_BACKUP_SEMANTICS to open a directory handle.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if let Ok(f) = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0200_0000)
            .open(dir)
        {
            let _ = f.sync_all();
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(f) = std::fs::File::open(dir) {
            let _ = f.sync_all();
        }
    }
}

const DATA_MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Read a durable data file with a hard cap from the handle
/// itself, refusing links. Missing is None. A file that grows
/// past the cap between metadata and read is still refused:
/// the take limit, not the metadata, is the bound.
fn read_capped_file(path: &Path, cap: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read;
    refuse_symlink(path)?;
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > cap {
        return Err("berkas data tidak valid atau terlalu besar".to_string());
    }
    let mut bytes = Vec::new();
    std::io::Read::by_ref(&mut file)
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > cap {
        return Err("berkas data tidak valid atau terlalu besar".to_string());
    }
    Ok(Some(bytes))
}

fn write_atomic(path: &Path, bytes: &[u8], backup: bool) -> Result<(), String> {
    let dir = path.parent().ok_or("folder data tidak valid")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    refuse_symlink(path)?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("nama berkas data tidak valid")?;
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "{}.{}.{}",
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed),
        elapsed_ms()
    );
    let tmp = dir.join(format!("{file_name}.{unique}.tmp"));
    let write_new = |target: &Path, data: &[u8]| -> Result<(), String> {
        // create_new refuses an existing symlink or hard link
        // planted at the temp name instead of following it.
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)
            .map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        f.flush().map_err(|e| e.to_string())?;
        f.sync_data().map_err(|e| e.to_string())
    };
    if backup && path.exists() {
        let bak = dir.join(format!("{file_name}.bak"));
        let bak_tmp = dir.join(format!("{file_name}.{unique}.bak.tmp"));
        refuse_symlink(&bak)?;
        let previous = read_capped_file(path, DATA_MAX_BYTES)?
            .ok_or("berkas data hilang saat dicadangkan")?;
        if let Err(e) = write_new(&bak_tmp, &previous) {
            let _ = std::fs::remove_file(&bak_tmp);
            return Err(e);
        }
        refuse_symlink(&bak)?;
        std::fs::rename(&bak_tmp, &bak).map_err(|e| e.to_string())?;
        sync_dir(dir);
    }
    if let Err(e) = write_new(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    refuse_symlink(path)?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    sync_dir(dir);
    Ok(())
}

const CONFIG_MAX_BYTES: u64 = 16 * 1024 * 1024;
const KNOWN_CFG_KEYS: &[&str] = &[
    "sodium.services",
    "sodium.pinned",
    "sodium.disabled",
    "sodium.groups",
    "sodium.showNames",
    "sodium.lastActive",
    "sodium.onboarded",
    "sodium.zoom",
    "sodium.zoomByService",
    "sodium.maxAlive",
    "sodium.downloads",
    "sodium.dlSeenAt",
    "sodium.lastUpdateCheck",
    "sodium.iconSize",
    "sodium.ytAdblock",
    "sodium.ytAdblockInfo",
    "sodium.splitRatio",
    "sodium.splitCompanion",
    "sodium.splitOn",
    "sodium.notifSeenAt",
    "sodium.inboxPinned",
    "sodium.drawerWidth",
    "sodium.mute",
    "sodium.lockAuto",
    "sodium.lockTrigger",
    "sodium.theme",
    "sodium.customTheme",
    "sodium.newYearStickers",
    "sodium.newYearEffects",
    "sodium.quickShortcut",
    "sodium.language",
    "sodium.windowOpenMode",
];

fn read_config_file(path: &Path) -> Result<Option<serde_json::Value>, String> {
    let Some(bytes) = read_capped_file(path, CONFIG_MAX_BYTES)
        .map_err(|_| "config.json tidak valid atau terlalu besar".to_string())?
    else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes).map_err(|_| "config.json rusak".to_string())?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "config.json rusak".to_string())?;
    if !value.is_object() {
        return Err("config.json rusak".to_string());
    }
    Ok(Some(value))
}

/// Preserve settings written by a newer Sodium build. Known
/// v0.19.9 keys follow the incoming snapshot, including
/// deletion. Unknown top-level and data keys are carried
/// verbatim. A lock key in an incoming UI snapshot is never
/// trusted; only the on-disk credential survives.
fn merge_preserving_foreign_config(
    existing: Option<&serde_json::Value>,
    incoming: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut incoming = incoming;
    let obj = incoming.as_object_mut().ok_or("config tidak valid")?;
    obj.remove("sodium.lock");
    if let Some(data) = obj.get_mut("data").and_then(|v| v.as_object_mut()) {
        data.remove("sodium.lock");
    }
    if let Some(existing_obj) = existing.and_then(|v| v.as_object()) {
        // Never downgrade the on-disk schema or revision: a
        // stale UI snapshot must not rewind a newer config.
        // A non-numeric schema/rev on disk belongs to a build
        // this one does not understand: carry it verbatim
        // instead of letting a stale snapshot delete or
        // overwrite it. Numeric disk values win when higher;
        // a non-numeric incoming value never wins.
        if let Some(existing_schema) = existing_obj.get("schemaVersion") {
            let incoming_schema = obj.get("schemaVersion").and_then(|v| v.as_u64());
            let keep_disk = match (existing_schema.as_u64(), incoming_schema) {
                (Some(disk), Some(incoming)) => disk > incoming,
                (Some(_), None) => true,
                (None, _) => true,
            };
            if keep_disk {
                obj.insert("schemaVersion".to_string(), existing_schema.clone());
            }
        }
        if let Some(existing_rev) = existing_obj.get("rev") {
            let incoming_rev = obj
                .get("rev")
                .and_then(|v| v.as_f64())
                .filter(|v| v.is_finite());
            let disk_rev = existing_rev.as_f64().filter(|v| v.is_finite());
            let keep_disk = match (disk_rev, incoming_rev) {
                (Some(disk), Some(incoming)) => disk > incoming,
                (Some(_), None) => true,
                (None, _) => true,
            };
            if keep_disk {
                obj.insert("rev".to_string(), existing_rev.clone());
            }
        }
        for (key, value) in existing_obj {
            if key == "sodium.lock" {
                obj.insert(key.clone(), value.clone());
            } else if !matches!(key.as_str(), "schemaVersion" | "rev" | "data") {
                // Foreign top-level keys belong to the disk
                // copy; an incoming snapshot never overwrites
                // or deletes them.
                obj.insert(key.clone(), value.clone());
            }
        }
        if let Some(existing_data) = existing_obj.get("data").and_then(|v| v.as_object()) {
            let data = obj
                .entry("data".to_string())
                .or_insert_with(|| serde_json::json!({}));
            if let Some(data_obj) = data.as_object_mut() {
                for (key, value) in existing_data {
                    if key != "sodium.lock" && !KNOWN_CFG_KEYS.contains(&key.as_str()) {
                        data_obj.insert(key.clone(), value.clone());
                    }
                }
            }
        }
    }
    Ok(incoming)
}

fn serialize_config_capped(value: &serde_json::Value) -> Result<String, String> {
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    // Merge can combine a near-cap incoming snapshot with
    // near-cap foreign keys from disk. Writing that result
    // would create a config the next load refuses as
    // oversize, including its lock credential.
    if text.len() as u64 > CONFIG_MAX_BYTES {
        return Err("config hasil gabungan terlalu besar".to_string());
    }
    Ok(text)
}

#[derive(Default)]
struct AppState {
    /// Labels of alive service webviews, most-recently-used first.
    alive_mru: Mutex<Vec<String>>,
    /// Service ids the user pinned: exempt from eviction (e.g. WhatsApp,
    /// so its notifications keep working).
    pinned: Mutex<HashSet<String>>,
    /// User setting: how many non-pinned service webviews may be alive at
    /// the same time. 1 = lightest (default). 0 = unlimited (Ferdium-like,
    /// RAM grows with every service opened).
    max_alive: Mutex<usize>,
    /// Browser-style page zoom per service (service id -> scale,
    /// 1.0 = 100%). Each service remembers its own zoom; services without
    /// an entry use 100%.
    zoom: Mutex<HashMap<String, f64>>,
    /// Per-service notification permission policy (service id ->
    /// "allow" | "default" | "deny"), pushed by the UI at startup
    /// and whenever a service's setting changes. Services without
    /// an entry are treated as "allow". Read on every permission
    /// request by the handler on the service webview itself (see
    /// create_service_webview).
    notif_policy: Mutex<HashMap<String, String>>,
    /// Per-service microphone/camera permission policy (service id ->
    /// "allow" | "default" | "deny"), pushed by the UI exactly like
    /// notif_policy (startup, edit saves, config import, the
    /// first-open permission dialog). Services without an entry are
    /// treated as "allow". Read on every permission request by the
    /// handler on the service webview itself (see
    /// create_service_webview).
    media_policy: Mutex<HashMap<String, String>>,
    /// Global quiet switch (v0.13.0, Mode Senyap): while true,
    /// the service webviews' permission handler answers Deny to
    /// EVERY notification request, ahead of the per-service
    /// notif_policy (which is left untouched underneath, so
    /// unmuting restores each service's exact previous
    /// behaviour). The UI owns the schedule/duration model and
    /// pushes only this one effective bool — at startup, on
    /// every settings change, and on a periodic re-evaluation
    /// tick (see set_global_mute).
    global_mute: Mutex<bool>,
    /// App lock (v0.15.0, Kunci Aplikasi PIN): whether a PIN
    /// credential exists. The credential itself — two DPAPI
    /// blobs — lives in config.json under the top-level
    /// "sodium.lock" key and is managed ONLY by the lock
    /// commands below (never by the UI's CFG_KEYS mirror,
    /// never exported). This flag is the cheap in-memory copy
    /// the tray menu and the idle watcher consult; it is read
    /// from the store in setup and kept current by every lock
    /// command that creates or removes the credential.
    lock_configured: Mutex<bool>,
    /// Auto-lock delay in minutes (0 = off), pushed by the UI
    /// at startup and on every change of the setting — the
    /// same push pattern as the mute bool. The idle watcher
    /// thread reads it together with lock_configured.
    lock_idle_minutes: Mutex<u32>,
    /// Whether the app is locked right now, pushed by the UI
    /// whenever it enters or leaves the locked state, so the
    /// idle watcher does not re-fire the lock event at a UI
    /// that is already showing the lock screen.
    app_locked: Mutex<bool>,
    /// Newest UI lock generation applied to app_locked.
    /// A set_app_locked call carrying an older generation
    /// is rejected, so a slow unlock retry can never
    /// overwrite a newer relock (or vice versa).
    app_locked_gen: Mutex<u64>,
    /// Page notifications recorded by the bridge script
    /// (v0.10.0), surfaced by the v0.11.0 notification panel.
    /// Mirrored to notifications.json in the app data dir
    /// (debounced, see schedule_persist_notifications) and
    /// loaded back at startup, so the panel survives restarts.
    /// Capped at 200 in handle_bridge_message.
    page_notifications: Mutex<Vec<PageNotification>>,
    /// Generation counter for debouncing notification-store
    /// writes: a burst of incoming notifications schedules
    /// several writes, only the newest one touches the disk.
    /// Same pattern as the split gate's gate_gen.
    notif_save_gen: std::sync::atomic::AtomicU64,
    /// Whether the single notification-persist debounce worker
    /// is currently running (see schedule_persist_notifications):
    /// a burst of notifications arms one worker thread, not one
    /// thread per entry. Same pattern as gate_check_worker.
    notif_save_worker: std::sync::atomic::AtomicBool,
    /// Serializes notification-store file writes: snapshot and
    /// atomic rename happen under this lock, so a debounced
    /// writer can never land an older snapshot after a delete
    /// or clear already persisted the newer store.
    notif_persist_lock: Mutex<()>,
    /// Dev 0.27.0: encrypted history could not be read or
    /// migrated. Persisting is blocked so a damaged store is
    /// never overwritten silently and no new body is saved.
    notif_store_blocked: std::sync::atomic::AtomicBool,
    /// Stage name behind the blocked flag, so the UI banner
    /// can say plaintext is left behind vs encrypted unreadable.
    notif_store_blocked_reason: Mutex<String>,
    /// Serializes notification store load so a failed load
    /// can retry in the same session without double merge.
    notif_load_lock: Mutex<()>,
    /// Load generation: Clear bumps it under the same load
    /// lock, so a retry-load result captured before a Clear
    /// is stale and must be discarded, never merged back
    /// (history resurrecting after Clear).
    notif_load_gen: std::sync::atomic::AtomicU64,
    /// Bridge liveness per service id (v0.10.1): how many RAW
    /// WebMessageReceived callbacks the service's webview has
    /// produced, and when the last one arrived. The counter is
    /// bumped at the very top of the handler closure, before
    /// the message is extracted or parsed — it measures
    /// CONTACT, so a bridge whose script sends garbage still
    /// counts as alive, while a handler that never fires (or
    /// a script that never runs) stays at zero. No UI reads
    /// this yet — it is the liveness foundation the v0.11.0
    /// notification panel will surface.
    bridge_contacts: Mutex<HashMap<String, BridgeContact>>,
    /// Labels of service webviews whose bridge handler is
    /// registered — or claimed for registration (v0.14.1).
    /// attach_bridge claims a label synchronously, before
    /// its with_webview closure is queued, and releases the
    /// claim inside the closure when registration actually
    /// fails. (v0.10.1 marked the label inside the closure,
    /// after add_WebMessageReceived returned Ok; the show
    /// paths' ensure_bridge_attached ran before the queued
    /// closure and attached a second handler — the
    /// duplicate-notification bug v0.14.1 fixes. See
    /// attach_bridge.) switch_service and
    /// split_set_companion consult this set and re-attach
    /// when a live webview is missing from it, so a failed
    /// registration at creation time is retried instead of
    /// permanent. Cleared in clear_bridge_state, with the
    /// rest of the per-webview bridge state.
    bridge_attached: Mutex<HashSet<String>>,
    /// Label of the service webview currently shown. Alive service
    /// webviews are stacked native controls, so exactly one may
    /// occupy the service area at a time: this one. The rest are
    /// parked off-screen (see park_webview).
    active: Mutex<Option<String>>,
    /// Whether the link popup is currently open over the active service.
    link_open: Mutex<bool>,
    /// Service id the link popup currently belongs to (v0.19.7):
    /// updated on every open_link_popup, read by the popup's
    /// permission handler so mic/camera requests in the popup
    /// (a call window, say) answer from that service's media
    /// policy. None means no known source service, and the
    /// handler then leaves media requests to the WebView2
    /// default instead of allowing them.
    popup_source: Mutex<Option<String>>,
    /// Split view (v0.9.0): whether split mode is on. The layout
    /// shows the two panes only while this is on AND the double
    /// gate passes (see gate_ok).
    split_mode: Mutex<bool>,
    /// Label of the companion (right-pane) service webview, if one
    /// is chosen. Kept across split exit/re-enter and gate
    /// collapses — leaving split parks the companion, it never
    /// closes it — and cleared only when the UI picks another
    /// companion (or none) or the webview is destroyed.
    companion: Mutex<Option<String>>,
    /// True while the UI's companion picker is open in "replace"
    /// mode over an existing companion (v0.9.1): the layout parks
    /// the companion webview (parking, not hiding, so its page
    /// keeps running) while the user picks another service for
    /// the right pane. Reset by every command that ends the
    /// pick — choosing or clearing the companion, swapping the
    /// panes, entering or leaving split — and by a gate
    /// collapse, so the flag can never strand the companion
    /// off-screen.
    companion_picking: Mutex<bool>,
    /// Split ratio: the main pane's share of the width available
    /// to the two panes (0.5 = even). Pushed by the UI (which
    /// persists it) and by the divider drag session; the layout
    /// clamps it against the current content width.
    split_ratio: Mutex<f64>,
    /// Whether the split double gate currently passes: the
    /// monitor the window sits on offers >= 1920 logical px of
    /// width AND the window's inner width is >= 1600 logical px.
    /// Recomputed (debounced) on resize/move/scale changes; the
    /// UI learns about changes through the "split-gate" event.
    gate_ok: Mutex<bool>,
    /// Generation counter for debouncing gate rechecks: a burst
    /// of move/resize events schedules several checks, only the
    /// newest one actually recomputes.
    gate_gen: std::sync::atomic::AtomicU64,
    /// Whether the single gate-recheck debounce worker is
    /// currently running (see schedule_gate_check): a burst of
    /// move/resize events arms one worker thread, not one thread
    /// per event. Same pattern as notif_save_worker.
    gate_check_worker: std::sync::atomic::AtomicBool,
    /// True while service webviews are hidden because the app
    /// is locked (see set_services_visible). The layout pass
    /// reads it so a resize or split change while locked
    /// cannot flash the services back over the lock screen.
    /// Modal panels do NOT hide anymore (v0.19.2): they park
    /// the panes, see services_parked. The link popup keeps
    /// its own link_open hide.
    services_hidden: Mutex<bool>,
    /// True while a modal panel owns the screen (v0.19.2,
    /// see set_services_parked). The panes park off-screen
    /// still shown at their final size, geometry frozen, so
    /// closing the modal is a pure move back: no black first
    /// frame from a hide/show cycle and no page reflow in
    /// front of the user. Parked background services are not
    /// touched at all, so their pages keep running exactly
    /// as park_webview intends. Hide (lock, popup) wins over
    /// park whenever both are set.
    services_parked: Mutex<bool>,
    /// Whether the right-side drawer strip is occupied
    /// (v0.11.1 as inbox_open; generalized in v0.14.0 when the
    /// downloads drawer joined the notification drawer; the
    /// pinned notification panel joined in v0.19.0). The layout
    /// shrinks the active service by the drawer's width, so the
    /// drawer PUSHES the service instead of covering it; in
    /// split mode both panes share the width that remains, so
    /// a pinned drawer never parks the companion. Set only
    /// through set_drawer_open; the UI's drawer state machine
    /// calls it whenever the strip is taken or freed, and once
    /// with `false` at startup, so the flag cannot outlive a
    /// drawer — a UI reload resets it. One flag for both
    /// drawers: the UI never shows two at once.
    drawer_open: Mutex<bool>,
    /// Shared drawer strip width preference (280-360), pushed
    /// by the UI from sodium.drawerWidth and owned by the
    /// drawer drag session while it runs.
    drawer_w: Mutex<f64>,
    /// True while a drawer resize drag session is polling.
    drawer_dragging: std::sync::atomic::AtomicBool,
    /// Width at drawer drag start, restored on cancel.
    drawer_drag_start_w: Mutex<f64>,
    /// Set by drawer_drag_stop(cancel=true); the polling
    /// thread restores drawer_drag_start_w before ending.
    drawer_drag_cancel: std::sync::atomic::AtomicBool,
    /// True while a divider drag session is polling the cursor.
    split_dragging: std::sync::atomic::AtomicBool,
    /// Folder the Save As dialog starts in: the user's Downloads folder
    /// at first, then the last folder a download was saved to.
    download_dir: std::sync::Arc<Mutex<std::path::PathBuf>>,
    /// Live download operations the v0.14.0 observer is
    /// tracking, by observer-minted id ("dl-<n>"). The stored
    /// COM handle is what the Batal / Jeda / Lanjut commands
    /// call, and an entry's mere presence is the eviction
    /// protection: a service with an entry naming it as source
    /// cannot be evicted (the operation dies with its webview).
    /// Entries leave the map when the download reaches a
    /// terminal state the user cannot resume from, when the UI
    /// forgets the row, or when the source webview is destroyed
    /// (clear_download_state). Paused and resumable-interrupted
    /// downloads keep their entry — and their protection.
    dl_ops: Mutex<HashMap<String, DlOp>>,
    /// Mint for download-observer ids.
    dl_seq: std::sync::atomic::AtomicU64,
    /// Labels of webviews whose download observer registration
    /// actually succeeded (v0.14.0), the download twin of
    /// bridge_attached: attach_download_observer marks a label
    /// only when add_DownloadStarting returns Ok, and a
    /// destroyed webview's label is cleared with the rest of
    /// its per-webview state, so a re-created webview is
    /// observed again.
    dl_observed: Mutex<HashSet<String>>,
    /// True while the link popup was asked to close but is
    /// being kept alive (hidden) because one of its downloads
    /// is still in flight (v0.16.1): a DownloadOperation dies
    /// with its webview — the same reason a downloading
    /// service cannot be evicted — so destroying the popup
    /// would orphan the download mid-flight. The popup is
    /// closed for real when its last tracked download leaves
    /// dl_ops (see settle_popup_close).
    popup_close_deferred: std::sync::atomic::AtomicBool,
    /// The main window, created in the setup hook as a plain `tauri::Window`
    /// (not a WebviewWindow) because only `Window` can host child webviews
    /// via `add_child`.
    main_window: Mutex<Option<tauri::Window>>,
    /// True once the tray icon exists; only then may closing the
    /// window mean hiding it (otherwise the app would be stranded).
    tray_ok: std::sync::atomic::AtomicBool,
    /// True once a graceful shutdown has begun: further exit
    /// requests are no longer intercepted, so the exit scheduled by
    /// begin_graceful_shutdown can actually proceed.
    shutting_down: std::sync::atomic::AtomicBool,
    /// The active YouTube adblock script: the newest copy the UI
    /// downloaded from the repo, or the bundled fallback. Injected
    /// into YouTube service webviews when they are created.
    adblock_script: Mutex<String>,
    /// Whether the YouTube adblock is switched on (UI setting,
    /// pushed to Rust at startup and whenever the switch flips).
    adblock_enabled: Mutex<bool>,
    /// Service lifecycle serialization (v0.16.3): held for the
    /// whole body of the five lifecycle commands (switch_service,
    /// start_service_hidden, split_set_companion, close_service,
    /// close_webview) so their check-then-create / destroy
    /// sequences cannot interleave — two concurrent switches to
    /// the same service used to both pass the "not alive" check
    /// and both build a webview under one label, the second
    /// build failing up into the UI. The command bodies contain
    /// no .await, so the guard never crosses a suspension point.
    /// All five commands are async (v0.16.4) even though their
    /// bodies never await: a synchronous Tauri command runs on
    /// the main thread, and webview creation proxies to the main
    /// thread and blocks the caller until it completes — a sync
    /// close_service/close_webview waiting on this lock on the
    /// main thread would deadlock against a switch that holds
    /// the lock while its webview build waits for that same main
    /// thread. Internal helpers (evict_*, layout,
    /// create_service_webview, clear_*_state) must NEVER take
    /// this lock: they run under it.
    lifecycle: Mutex<()>,
    /// Config-write serialization (S27, v0.17.2): save_config
    /// (the UI mirror) and write_lock_store (the lock store)
    /// both write config.json through the same
    /// config.json.tmp — this lock makes the write-rename
    /// atomic across the two paths. Held only around file IO,
    /// never across an .await (both callers are sync).
    config_lock: Mutex<()>,
    /// Profile generation per service id (v0.16.3): bumped by
    /// create_service_webview BEFORE the profile folder is
    /// (re)created. close_service's background profile-delete
    /// retry captures the generation when the close runs and
    /// abandons its loop when the generation has moved — the
    /// service was created again under the same id (same
    /// catalog slug, same folder) and the folder now belongs
    /// to a live new incarnation whose session must not be
    /// deleted under it.
    profile_gen: Mutex<HashMap<String, u64>>,
    /// Labels of service webviews whose crash/nav watchers
    /// (ProcessFailed + HistoryChanged + SourceChanged,
    /// v0.18.3) are registered or claimed — the same
    /// exactly-once claim discipline as bridge_attached.
    /// Cleared with the rest of the per-webview state in
    /// clear_crash_state, so a re-created webview is watched
    /// again.
    watchers_attached: Mutex<HashSet<String>>,
    /// Labels of services currently marked crashed (v0.18.3):
    /// their one automatic recovery is spent (or the renderer
    /// is unresponsive), so layout_services parks the native
    /// webview and the UI shows its recovery panel / rail
    /// marker instead. The UI learns through "service-crashed"
    /// and "service-recovered".
    crashed: Mutex<HashSet<String>>,
    /// Per-service crash bookkeeping by id (v0.18.3): the
    /// one-automatic-recovery budget and the unresponsive
    /// event counter. See CrashState.
    crash_state: Mutex<HashMap<String, CrashState>>,
    /// Last URL each service webview was created with, by id
    /// (v0.18.3). Browser-process crash recovery and the
    /// manual reload recreate the webview from this without
    /// a UI round trip; the profile folder is the same, so
    /// the session survives. Removed only when the service
    /// itself is deleted (close_service).
    service_urls: Mutex<HashMap<String, String>>,
    /// Loading-bar state per service id (and "link-popup"),
    /// v0.19.1: the last WebView2 navigation stage Rust
    /// observed, keyed by service id. The UI paints its 3px
    /// bar only from "load-state" events derived from this
    /// map, never from clicks, so SPA route changes stay
    /// dark. Entries die with their webview (clear_load_state
    /// on every destroy path); the incarnation inside each
    /// entry keeps events from a destroyed webview from
    /// reviving the state of its same-id replacement.
    load_states: Mutex<HashMap<String, LoadState>>,
    /// Mint for load-state incarnations: one per created
    /// service/popup webview, captured by its watchers.
    load_seq: std::sync::atomic::AtomicU64,
    /// Whether the single load-state tick worker (download
    /// correlation + expiry, see schedule_load_tick) is
    /// already running. Same one-worker pattern as the gate
    /// and notification-persist workers.
    load_tick_worker: std::sync::atomic::AtomicBool,
    /// Per-handler watcher claims ("<label>#<handler>"),
    /// v0.19.1: watchers_attached alone released its claim
    /// when ANY registration failed, and the retry then
    /// re-registered the handlers that had already
    /// succeeded, doubling their events. Each handler now
    /// claims its own slot before queueing and keeps it
    /// until the webview is destroyed, so a retry only
    /// registers what is actually missing.
    watcher_claims: Mutex<HashSet<String>>,
    /// Labels layout_services last left visible in a pane
    /// (v0.19.1 geometry): the deterministic layout order
    /// needs to tell the outgoing service (park it after
    /// the target is final) from one that was already
    /// parked (resize it off-screen first). Updated by
    /// every layout pass; empty while services are blocked
    /// behind a panel, popup, or the lock.
    layout_visible: Mutex<HashSet<String>>,
    /// Last bounds layout_services applied per service
    /// label (v0.19.1): lets the split-swap order shrink
    /// the pane that is getting narrower before widening
    /// the other, instead of guessing from roles.
    layout_rects: Mutex<HashMap<String, PaneRect>>,
    /// Update installer gate (v0.19.3): the one pending
    /// installer registration, if any. The UI registers the
    /// expected SHA-256, size, and version when it finds a
    /// newer release; the path is recorded by Rust itself
    /// from the sodium-update download handler, never sent
    /// by the UI. In memory only: closing the app forgets
    /// the registration and the installer must be
    /// downloaded again, exactly as before this gate.
    pending_installer: Mutex<Option<PendingInstaller>>,
    /// Canonical paths of files this process downloaded
    /// from a service or the link popup (v0.19.3), newest
    /// last, capped at 200. open_file and reveal_file
    /// accept only an exact match against this list, so
    /// the path argument is a lookup key, not a
    /// permission. The sodium-update source is never
    /// recorded here: the update installer may only run
    /// through the pending_installer gate above.
    session_downloads: Mutex<VecDeque<PathBuf>>,
    /// Consecutive failed PIN attempts and the current
    /// wait deadline (v0.19.3), counted in Rust so a
    /// lock/unlock cycle cannot reset the schedule the
    /// way the old UI counter did. In memory only, on
    /// purpose: restarting the app resets it, and a
    /// persisted counter would not stop anyone who can
    /// already edit config.json as this Windows user.
    lock_attempts: Mutex<LockAttempts>,
    /// Bahasa aktif hasil akhir UI ("id" | "en", tahap 5):
    /// tray mengikuti ini. Kosong berarti Indonesia.
    language: Mutex<String>,
    /// Lebar rel kiri (tahap 6): 60 untuk ikon Sangat kecil,
    /// selain itu 76. Helper sidebar_w menormalkan nilai liar.
    sidebar_w: Mutex<f64>,
    /// Bawaan ukuran buka yang diputuskan setup (tahap 6):
    /// "remember" pengguna lama, "center" instalasi baru.
    open_mode_default: Mutex<String>,
    /// Combo ganti cepat efektif (tahap 7). Kosong berarti
    /// Alt+Space. Tidak didaftarkan sebelum UI init memanggil
    /// set_quick_shortcut; tidak ada boot gate.
    quick_shortcut: Mutex<String>,
    /// Seq tertinggi yang sudah diklaim UI untuk combo.
    /// Invoke lebih tua ditolak sebagai stale.
    quick_shortcut_seq: Mutex<u64>,
    /// Combo yang terbukti terdaftar di plugin sekarang.
    quick_shortcut_registered: Mutex<Option<String>>,
    /// Jendela sedang fokus menurut event terakhir.
    quick_shortcut_focused: Mutex<bool>,
    /// UI sudah init dan meminta combo pertama.
    quick_shortcut_ui_ready: Mutex<bool>,
    /// Serialisasi register/unregister combo: worker fokus
    /// dan command swap tidak balapan di plugin.
    quick_shortcut_ops: Mutex<()>,
    /// Permit reset PIN satu kali sesudah Hello Lupa PIN
    /// berhasil (tahap 7). Hanya memori, TTL 10 menit,
    /// habis pada percobaan reset pertama.
    lock_reset_permit: Mutex<Option<Instant>>,
    focus_shortcuts_registered: std::sync::atomic::AtomicBool,
    focus_shortcut_ops: Mutex<()>,
    tray_menu_key: Mutex<Option<(bool, bool, bool)>>,
    startup_config: Mutex<Option<Result<Option<serde_json::Value>, String>>>,
    notifications_loaded: std::sync::atomic::AtomicBool,
    /// True only after the saved store was loaded and merged
    /// with any live entries queued before that (boot locked,
    /// panel not opened yet). Persist is gated on this so a
    /// live entry can never overwrite history still on disk.
    notifications_load_done: std::sync::atomic::AtomicBool,
}

/// The YouTube adblock script bundled with the app: the fallback
/// until the UI downloads a newer one from the repo (the script
/// lives in adblock/ at the repo root so it can be updated without
/// an app release).
const BUNDLED_YT_ADBLOCK: &str = include_str!("../../adblock/youtube.js");

/// The shared bridge script (v0.10.0; trimmed in v0.10.3),
/// injected into every service webview: a liveness hello and
/// page-notification recording, reported back over WebView2
/// WebMessage. It lives in bridge/ at the repo root, next to
/// adblock/, so it stays a readable, separately checkable
/// file.
const BRIDGE_SCRIPT: &str = include_str!("../../bridge/bridge.js");

/// Raw bridge contact for one service (v0.10.1): how many
/// WebMessageReceived callbacks its webview has produced and
/// when the last one arrived (Sodium's own clock — the
/// page's is not trusted). Counts contact, not validity:
/// see bridge_contacts in AppState.
#[derive(Clone, Default)]
struct BridgeContact {
    count: u64,
    last_ms: u64,
}

/// Per-service crash bookkeeping (v0.18.3). The budget is one
/// automatic recovery: a second failure while it is spent
/// marks the service crashed and hands over to the recovery
/// panel instead of reload-looping a broken page. The budget
/// refills after the page proves itself alive again (bridge
/// hello) and a quiet minute has passed since the recovery,
/// or at once on a manual reload.
#[derive(Clone, Default)]
struct CrashState {
    auto_used: bool,
    last_recovery_ms: u64,
    unresponsive_count: u32,
    last_unresponsive_ms: u64,
    unresponsive_marked: bool,
}

/// One navigation stage for the loading bar (v0.19.1),
/// mapped one-to-one from WebView2 events: Starting is
/// NavigationStarting (or the pre-creation initial state),
/// Content is ContentLoading, Dom is DOMContentLoaded, and
/// Done/Failed are NavigationCompleted with IsSuccess
/// true/false. Idle only ever travels to the UI as the
/// "your state is gone" signal; it is never stored as a
/// live stage. Expired is the 90-second safety stop: the
/// bar fades without claiming the page finished.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LoadPhase {
    Idle,
    Starting,
    Content,
    Dom,
    Done,
    Failed,
    Expired,
}

impl LoadPhase {
    fn as_str(self) -> &'static str {
        match self {
            LoadPhase::Idle => "idle",
            LoadPhase::Starting => "starting",
            LoadPhase::Content => "content",
            LoadPhase::Dom => "dom",
            LoadPhase::Done => "done",
            LoadPhase::Failed => "failed",
            LoadPhase::Expired => "expired",
        }
    }
    fn is_active(self) -> bool {
        matches!(self, LoadPhase::Starting | LoadPhase::Content | LoadPhase::Dom)
    }
    fn rank(self) -> u8 {
        match self {
            LoadPhase::Idle => 0,
            LoadPhase::Starting => 1,
            LoadPhase::Content => 2,
            LoadPhase::Dom => 3,
            LoadPhase::Done | LoadPhase::Failed | LoadPhase::Expired => 4,
        }
    }
}

/// Loading-bar bookkeeping for one webview (v0.19.1).
/// navigation_id is None only for the initial state made
/// before add_child, whose NavigationStarting the watcher
/// may have missed; the first stage event then adopts its
/// id. uri is kept only to correlate a DownloadStarting
/// that replaced the navigation (it carries no
/// NavigationId). incarnation names the webview instance
/// this state belongs to.
#[derive(Clone, Debug)]
struct LoadState {
    phase: LoadPhase,
    navigation_id: Option<u64>,
    started_ms: u64,
    last_event_ms: u64,
    uri: String,
    incarnation: u64,
    download_candidate_since: Option<u64>,
}

impl LoadState {
    fn initial(incarnation: u64, uri: &str, now_ms: u64) -> Self {
        LoadState {
            phase: LoadPhase::Starting,
            navigation_id: None,
            started_ms: now_ms,
            last_event_ms: now_ms,
            uri: uri.to_string(),
            incarnation,
            download_candidate_since: None,
        }
    }
}

/// One observed navigation fact, fed to load_transition.
/// Kept as data (not COM args) so the transition rules are
/// unit-tested without a webview.
#[derive(Clone, Debug)]
enum LoadEvent {
    Starting { navigation_id: u64, uri: String, redirected: bool },
    Content { navigation_id: u64 },
    Dom { navigation_id: u64 },
    Completed { navigation_id: u64, success: bool },
    /// Tauri builder on_page_load Started (ContentLoading
    /// underneath): only lifts an initial state that has
    /// no NavigationId yet.
    PageStarted,
    /// Tauri builder on_page_load Finished: only closes an
    /// initial state that has no NavigationId yet.
    PageFinished,
    /// A download started in this webview. Correlated by
    /// URI + time because DownloadStarting has no
    /// NavigationId.
    Download { uri: String },
}

/// How long a download candidate waits for ContentLoading
/// before the navigation is treated as a download that
/// never became a document (v0.19.1 analysis value).
const LOAD_DOWNLOAD_WAIT_MS: u64 = 700;
/// Safety expiry for a navigation with no terminal event:
/// the bar fades as Expired, never as Done.
const LOAD_EXPIRE_MS: u64 = 90_000;

/// Apply one navigation fact to a load state. Returns true
/// when the state changed enough to report to the UI.
/// Rules (v0.19.1 analysis): a redirect keeps the same
/// NavigationId and never restarts the bar or its clock;
/// stage events only count for the active NavigationId
/// (or adopt into an initial state that has none); phases
/// never move backward inside one navigation; a download
/// only becomes a candidate while still Starting with a
/// matching URI.
fn load_transition(state: &mut LoadState, event: &LoadEvent, now_ms: u64) -> bool {
    match event {
        LoadEvent::Starting { navigation_id, uri, redirected } => {
            if state.phase.is_active() && state.navigation_id == Some(*navigation_id) {
                // Redirect (or a duplicate report) inside
                // the same navigation: keep the clock, just
                // follow the URI for download correlation.
                state.uri = uri.clone();
                state.last_event_ms = now_ms;
                return false;
            }
            if state.phase.is_active()
                && state.navigation_id.is_none()
                && (*redirected || state.uri == *uri)
            {
                // The initial navigation, finally observed:
                // adopt its id without restarting the clock
                // the user has already been waiting on.
                state.navigation_id = Some(*navigation_id);
                state.uri = uri.clone();
                state.last_event_ms = now_ms;
                return false;
            }
            *state = LoadState {
                phase: LoadPhase::Starting,
                navigation_id: Some(*navigation_id),
                started_ms: now_ms,
                last_event_ms: now_ms,
                uri: uri.clone(),
                incarnation: state.incarnation,
                download_candidate_since: None,
            };
            true
        }
        LoadEvent::Content { navigation_id } => {
            load_stage(state, *navigation_id, LoadPhase::Content, now_ms)
        }
        LoadEvent::Dom { navigation_id } => {
            load_stage(state, *navigation_id, LoadPhase::Dom, now_ms)
        }
        LoadEvent::Completed { navigation_id, success } => {
            if !state.phase.is_active() {
                return false;
            }
            if let Some(active) = state.navigation_id {
                if active != *navigation_id {
                    return false; // a stale navigation finished
                }
            } else {
                state.navigation_id = Some(*navigation_id);
            }
            state.phase = if *success { LoadPhase::Done } else { LoadPhase::Failed };
            state.last_event_ms = now_ms;
            state.download_candidate_since = None;
            true
        }
        LoadEvent::PageStarted => {
            if state.phase == LoadPhase::Starting && state.navigation_id.is_none() {
                state.phase = LoadPhase::Content;
                state.last_event_ms = now_ms;
                true
            } else {
                false
            }
        }
        LoadEvent::PageFinished => {
            if state.phase.is_active() && state.navigation_id.is_none() {
                state.phase = LoadPhase::Done;
                state.last_event_ms = now_ms;
                state.download_candidate_since = None;
                true
            } else {
                false
            }
        }
        LoadEvent::Download { uri } => {
            if state.phase == LoadPhase::Starting
                && !uri.is_empty()
                && state.uri == *uri
                && state.download_candidate_since.is_none()
            {
                state.download_candidate_since = Some(now_ms);
                true
            } else {
                false
            }
        }
    }
}

/// Shared Content/Dom stage rule: matching NavigationId
/// (or adoption into an id-less initial state), forward
/// only, and any real document stage cancels a download
/// candidate.
fn load_stage(state: &mut LoadState, navigation_id: u64, phase: LoadPhase, now_ms: u64) -> bool {
    if !state.phase.is_active() {
        return false;
    }
    if let Some(active) = state.navigation_id {
        if active != navigation_id {
            return false;
        }
    } else {
        state.navigation_id = Some(navigation_id);
    }
    state.download_candidate_since = None;
    state.last_event_ms = now_ms;
    if phase.rank() > state.phase.rank() {
        state.phase = phase;
        true
    } else {
        false
    }
}

/// Time-driven load-state rules, run by the tick worker:
/// a download candidate with no ContentLoading for
/// LOAD_DOWNLOAD_WAIT_MS closes as Done (the download has
/// its own drawer; no document is coming), and a
/// navigation with no terminal event for LOAD_EXPIRE_MS
/// expires instead of hanging forever. Returns true when
/// the state changed.
fn load_tick(state: &mut LoadState, now_ms: u64) -> bool {
    if !state.phase.is_active() {
        return false;
    }
    if let Some(since) = state.download_candidate_since {
        if state.phase == LoadPhase::Starting
            && now_ms.saturating_sub(since) >= LOAD_DOWNLOAD_WAIT_MS
        {
            state.phase = LoadPhase::Done;
            state.last_event_ms = now_ms;
            state.download_candidate_since = None;
            return true;
        }
    }
    if now_ms.saturating_sub(state.started_ms) >= LOAD_EXPIRE_MS {
        state.phase = LoadPhase::Expired;
        state.last_event_ms = now_ms;
        state.download_candidate_since = None;
        return true;
    }
    false
}

/// The "load-state" event payload. started_ms is Rust's
/// clock; the UI compares it with Date.now() on the same
/// machine for its anti-flicker and pulse timing.
#[derive(Clone, serde::Serialize)]
struct LoadStateEvent {
    id: String,
    phase: String,
    navigation_id: Option<u64>,
    started_ms: u64,
    incarnation: u64,
}

fn emit_load_state(app: &tauri::AppHandle, id: &str, state: &LoadState) {
    let _ = app.emit_to(
        UI_LABEL,
        "load-state",
        LoadStateEvent {
            id: id.to_string(),
            phase: state.phase.as_str().to_string(),
            navigation_id: state.navigation_id,
            started_ms: state.started_ms,
            incarnation: state.incarnation,
        },
    );
}

/// Feed one navigation fact into the stored state for `id`
/// and report it when it changed. Events carrying an
/// incarnation that no longer owns the state (a destroyed
/// webview reporting late) are dropped.
fn apply_load_event(
    app: &tauri::AppHandle,
    id: &str,
    incarnation: u64,
    event: LoadEvent,
) {
    let state = app.state::<AppState>();
    let changed = {
        let mut map = state.load_states.lock().unwrap();
        match map.get_mut(id) {
            Some(entry) if entry.incarnation == incarnation => {
                if load_transition(entry, &event, unix_ms()) {
                    Some(entry.clone())
                } else {
                    None
                }
            }
            _ => None,
        }
    };
    if let Some(entry) = changed {
        emit_load_state(app, id, &entry);
        if entry.phase.is_active() {
            schedule_load_tick(app);
        }
    }
}

/// Mint a fresh incarnation and store the initial
/// (pre-add_child) load state for a webview about to be
/// created, reporting it so the bar can appear as soon as
/// the pane does. Returns the incarnation its watchers
/// must capture. A failed creation must call
/// clear_load_state with this incarnation.
fn begin_load_state(app: &tauri::AppHandle, state: &AppState, id: &str, uri: &str) -> u64 {
    let incarnation = state
        .load_seq
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    let entry = LoadState::initial(incarnation, uri, unix_ms());
    state
        .load_states
        .lock()
        .unwrap()
        .insert(id.to_string(), entry.clone());
    emit_load_state(app, id, &entry);
    schedule_load_tick(app);
    incarnation
}

/// The incarnation currently owning `id`'s load state, if
/// any. Popup re-navigation reuses the live webview, so it
/// reuses the incarnation its watchers captured.
fn load_incarnation(state: &AppState, id: &str) -> Option<u64> {
    state
        .load_states
        .lock()
        .unwrap()
        .get(id)
        .map(|entry| entry.incarnation)
}

/// Restart the load state for a webview that already
/// exists (popup re-navigation): same incarnation, fresh
/// initial state, so the bar covers the wait even if the
/// watcher's NavigationStarting is the only event that
/// follows. Mints an incarnation when none exists yet.
fn restart_load_state(app: &tauri::AppHandle, state: &AppState, id: &str, uri: &str) -> u64 {
    match load_incarnation(state, id) {
        Some(incarnation) => {
            let entry = LoadState::initial(incarnation, uri, unix_ms());
            state
                .load_states
                .lock()
                .unwrap()
                .insert(id.to_string(), entry.clone());
            emit_load_state(app, id, &entry);
            schedule_load_tick(app);
            incarnation
        }
        None => begin_load_state(app, state, id, uri),
    }
}

/// Drop one webview's load state and tell the UI to forget
/// it. With `incarnation`, only the state that incarnation
/// owns is dropped, so cleaning up a failed creation can
/// never erase a replacement's state.
fn clear_load_state(
    app: &tauri::AppHandle,
    state: &AppState,
    id: &str,
    incarnation: Option<u64>,
) {
    let removed = {
        let mut map = state.load_states.lock().unwrap();
        match map.get(id) {
            Some(entry) if incarnation.is_none() || incarnation == Some(entry.incarnation) => {
                map.remove(id)
            }
            _ => None,
        }
    };
    if let Some(entry) = removed {
        let _ = app.emit_to(
            UI_LABEL,
            "load-state",
            LoadStateEvent {
                id: id.to_string(),
                phase: LoadPhase::Idle.as_str().to_string(),
                navigation_id: None,
                started_ms: entry.started_ms,
                incarnation: entry.incarnation,
            },
        );
    }
}

/// One tick worker for every load state (v0.19.1): wakes
/// four times a second while any navigation is active,
/// applies the download-candidate and expiry rules, and
/// stops when nothing is active. Armed by begin/restart/
/// apply whenever an active state appears; the worker
/// flag makes arming idempotent.
fn schedule_load_tick(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state
        .load_tick_worker
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let state = handle.state::<AppState>();
        let now = unix_ms();
        let (changed, any_active) = {
            let mut map = state.load_states.lock().unwrap();
            let mut changed = Vec::new();
            let mut any_active = false;
            for (id, entry) in map.iter_mut() {
                if load_tick(entry, now) {
                    changed.push((id.clone(), entry.clone()));
                }
                if entry.phase.is_active() {
                    any_active = true;
                }
            }
            (changed, any_active)
        };
        for (id, entry) in &changed {
            emit_load_state(&handle, id, entry);
        }
        if !any_active {
            state
                .load_tick_worker
                .store(false, std::sync::atomic::Ordering::SeqCst);
            // A navigation may have started between the
            // check and releasing the flag; re-arm if so.
            let still_active = state
                .load_states
                .lock()
                .unwrap()
                .values()
                .any(|entry| entry.phase.is_active());
            if still_active {
                schedule_load_tick(&handle);
            }
            return;
        }
    });
}

/// What a ProcessFailed kind asks Sodium to do (v0.18.3),
/// following Microsoft's per-kind guidance: a dead main-frame
/// renderer reloads, a dead browser process forces a webview
/// re-creation (Reload cannot help a closed webview), an
/// unresponsive renderer earns the user a wait/reload choice,
/// and supporting-process exits are WebView2's own business
/// (it recreates them) — recorded nowhere, no UI.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CrashAction {
    Reload,
    Recreate,
    Unresponsive,
    Ignore,
}

/// Map a COREWEBVIEW2_PROCESS_FAILED_KIND value to its action.
/// The integers are the locked binding's constants
/// (webview2-com-sys 0.39.1): 0 browser, 1 render, 2 render
/// unresponsive, 3 frame render, 4 utility, 5 sandbox helper,
/// 6 GPU, 7/8 PPAPI, 9 unknown.
fn crash_action(kind: i32) -> CrashAction {
    match kind {
        0 => CrashAction::Recreate,
        1 => CrashAction::Reload,
        2 => CrashAction::Unresponsive,
        _ => CrashAction::Ignore,
    }
}

/// Unresponsive events repeat every few seconds while the
/// renderer hangs; the choice panel appears from the second
/// event, so a single long script does not flash it.
fn unresponsive_should_mark(count: u32) -> bool {
    count >= 2
}

/// One live WebView2 download operation, wrapped so it can
/// live in AppState (v0.14.0). The handle is only ever
/// touched from the UI thread: WebView2 event callbacks fire
/// there, and the download_* commands are synchronous Tauri
/// commands, which run on the main (event-loop) thread — the
/// same STA thread that owns every WebView2 object in this
/// app. That is what makes the Send/Sync impls sound.
#[cfg(target_os = "windows")]
struct DlOperation(webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation);
#[cfg(target_os = "windows")]
unsafe impl Send for DlOperation {}
#[cfg(target_os = "windows")]
unsafe impl Sync for DlOperation {}
#[cfg(not(target_os = "windows"))]
struct DlOperation;
#[cfg(not(target_os = "windows"))]
unsafe impl Send for DlOperation {}
#[cfg(not(target_os = "windows"))]
unsafe impl Sync for DlOperation {}

/// One download the v0.14.0 observer is tracking: the live
/// operation (the Batal / Jeda / Lanjut target), where it
/// came from (a service id, "link-popup" or "sodium-update"),
/// and the progress-emit throttle bookkeeping.
struct DlOp {
    op: DlOperation,
    source: String,
    last_emit_ms: u64,
    last_received: i64,
    /// True while a stuck-download guard/watch thread owns
    /// this entry (v0.19.8): one watcher per download, so
    /// repeated full-byte progress events cannot stack
    /// threads. Cleared when the watcher gives up without
    /// settling (state moved on, pause, final check), so a
    /// later full-byte event can arm a fresh guard.
    guard_armed: bool,
}

/// Whether a full-byte progress report should arm the
/// stuck-download guard (v0.19.8): the operation claims
/// every byte arrived, the total is known, and no watcher
/// owns the entry yet. An unknown total (-1) never arms:
/// without it there is no proof the bytes are complete.
fn download_guard_should_arm(
    in_progress: bool,
    received: i64,
    total: i64,
    already_armed: bool,
) -> bool {
    in_progress && total > 0 && received >= total && !already_armed
}

/// The guard's settle decision (v0.19.8), pure so it can
/// be unit-tested: settle only when the operation is
/// still IN_PROGRESS (a pause reads INTERRUPTED /
/// USER_PAUSED, so pausing at 100 percent is never marked
/// complete), the byte count is unchanged since the guard
/// armed, and the file on disk is exactly the total size.
/// `already_settled` is the idempotence latch: a second
/// decision for the same download never settles again.
fn download_guard_decision(
    in_progress: bool,
    received: i64,
    total: i64,
    armed_received: i64,
    file_size: Option<i64>,
    already_settled: bool,
) -> bool {
    !already_settled
        && in_progress
        && total > 0
        && received >= total
        && received == armed_received
        && file_size == Some(total)
}

/// One progress report for the downloads drawer (v0.14.0),
/// emitted as "download-progress". `total` is -1 when the
/// server gave no Content-Length (the UI draws an
/// indeterminate bar); `status` is one of downloading /
/// paused / interrupted / completed / cancelled; `reason`
/// carries a short Indonesian label for interrupted rows.
#[derive(Clone, serde::Serialize)]
struct DownloadProgress {
    id: String,
    source: String,
    name: String,
    path: String,
    received: i64,
    total: i64,
    status: String,
    can_resume: bool,
    reason: String,
}

/// One recorded notification (Dev 0.27.0 history). `tag`
/// is a grouping key only: a new message with the same tag
/// is a new entry. Quiet entries are metadata only, with
/// title, body, tag and group name empty by construction.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PageNotification {
    #[serde(default)]
    id: String,
    service_id: String,
    title: String,
    body: String,
    at_ms: u64,
    #[serde(default)]
    tag: String,
    #[serde(default)]
    group_key: String,
    #[serde(default)]
    group_name: String,
    #[serde(default)]
    read: bool,
    #[serde(default)]
    quiet: bool,
    #[serde(default = "default_notif_source")]
    source: String,
}

fn default_notif_source() -> String {
    "hook".to_string()
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// youtube.com and any of its subdomains (www., m., music., ...).
fn is_youtube_host(host: &str) -> bool {
    host == "youtube.com" || host.ends_with(".youtube.com")
}

fn label_for(id: &str) -> String {
    format!("service-{id}")
}

fn id_from_label(label: &str) -> &str {
    label.strip_prefix("service-").unwrap_or(label)
}

/// Service ids are minted by the UI (catalog slugs, "<slug>-<n>"
/// clones, "custom-<base36>"): lowercase letters, digits, dashes.
/// Anything else is rejected before it can reach a filesystem path.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Parse a web URL the strict way (v0.19.3): http/https
/// only, a real host, and no userinfo. The old prefix check
/// accepted "https://user@host" and hostless shapes that
/// only failed later, deeper in webview creation.
/// tauri::Url is the url crate re-exported by the locked
/// tauri 2.13.0 (url 2.5.9 in Cargo.lock); it is already
/// used elsewhere in this file, so this adds no dependency.
fn parse_web_url(url: &str) -> Option<tauri::Url> {
    let parsed = tauri::Url::parse(url).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    if parsed.host_str().is_none() {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    Some(parsed)
}

/// Only web URLs may be loaded into a service or popup webview.
fn valid_url(url: &str) -> bool {
    parse_web_url(url).is_some()
}

/// Whether a parsed host is loopback, exactly (v0.19.3):
/// "localhost", any ".localhost" subdomain, IPv4 in
/// 127.0.0.0/8, or ::1. The input is the host string of a
/// parsed URL, so it is already lowercased and IP forms
/// are already normalized by the parser (2130706433 and
/// 0x7f.1 both arrive as 127.0.0.1). LAN addresses and
/// intranet names are NOT loopback: traffic to them can
/// be intercepted on the network, so they still need the
/// user's http acknowledgement.
fn is_loopback_host(host: &str) -> bool {
    // host_str() serializes an IPv6 host WITH its brackets
    // ("[::1]"), unlike the bare form the checks below
    // compare against, and a domain may keep its trailing
    // dot ("localhost."). Normalize both away first, the
    // same way the UI classifier does.
    let host = host.to_ascii_lowercase();
    let host = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(&host);
    let host = host.strip_suffix('.').unwrap_or(host);
    if host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return ip.octets()[0] == 127;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        return ip == std::net::Ipv6Addr::LOCALHOST;
    }
    false
}

/// Whether opening this service URL needs the user's
/// stored http acknowledgement (v0.19.3): plain http to a
/// non-loopback host. Https never does, loopback http
/// never does, and an unparseable URL is valid_url's
/// problem, not this check's.
fn url_needs_http_ack(url: &str) -> bool {
    match parse_web_url(url) {
        Some(parsed) => {
            parsed.scheme() == "http"
                && !parsed.host_str().map(is_loopback_host).unwrap_or(false)
        }
        None => false,
    }
}

/// The shared gate for the three commands that open a
/// stored service (switch_service, start_service_hidden,
/// split_set_companion): the URL must be a valid web URL,
/// and a non-loopback http URL is refused unless the UI
/// passes the acknowledgement the user gave for this
/// service. The refusal starts with HTTP_ACK_REQUIRED so
/// the UI can tell it apart from other errors and show
/// the confirmation dialog instead of a plain failure.
/// The link popup deliberately does not use this gate:
/// following an http link inside a service is navigation,
/// not a decision to store a service.
fn check_service_url(url: &str, http_ack: bool) -> Result<(), String> {
    if !valid_url(url) {
        return Err("invalid service url".into());
    }
    if !http_ack && url_needs_http_ack(url) {
        return Err(
            "HTTP_ACK_REQUIRED: Layanan ini memakai koneksi HTTP yang tidak aman \
             dan belum disetujui. Setujui dulu untuk membukanya."
                .into(),
        );
    }
    Ok(())
}

/// Sane size window for a Sodium installer registration
/// (v0.19.3): the real setup is a few MB, so anything
/// below 512 KB or above 200 MB is not our installer.
const INSTALLER_MIN_BYTES: u64 = 512 * 1024;
const INSTALLER_MAX_BYTES: u64 = 200 * 1024 * 1024;

/// One registered pending update installer (v0.19.3).
/// sha256 is stored lowercase; path starts empty and is
/// filled in by Rust's own download handler when the
/// sodium-update download finishes, never by the UI.
#[derive(Clone, PartialEq, Eq)]
struct PendingInstaller {
    sha256: String,
    size: u64,
    version: String,
    path: Option<PathBuf>,
}

/// Parse a simple x.y.z version (an optional leading v is
/// accepted, GitHub tags carry one). Anything else,
/// including prerelease suffixes, is refused: Sodium
/// releases are plain triples.
fn parse_version_triple(version: &str) -> Option<(u64, u64, u64)> {
    let text = version.trim();
    let text = text
        .strip_prefix('v')
        .or_else(|| text.strip_prefix('V'))
        .unwrap_or(text);
    let mut parts = text.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    let patch = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let number = |part: &str| -> Option<u64> {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    };
    Some((number(major)?, number(minor)?, number(patch)?))
}

/// Validate the shape of an installer registration
/// (v0.19.3) before it may enter the pending slot: hash
/// exactly 64 hex digits, size inside the sane window,
/// version strictly newer than the running one. The
/// running version is a parameter so the rules are
/// unit-tested without depending on the build's version.
fn validate_installer_registration(
    sha256: &str,
    size: u64,
    version: &str,
    current_version: &str,
) -> Result<(), String> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(
            "Hash installer tidak valid. Periksa pembaruan lagi, lalu unduh ulang installernya."
                .into(),
        );
    }
    if !(INSTALLER_MIN_BYTES..=INSTALLER_MAX_BYTES).contains(&size) {
        return Err(
            "Ukuran installer tidak wajar. Periksa pembaruan lagi, lalu unduh ulang installernya."
                .into(),
        );
    }
    let Some(candidate) = parse_version_triple(version) else {
        return Err(
            "Versi installer tidak dikenal. Periksa pembaruan lagi, lalu unduh ulang installernya."
                .into(),
        );
    };
    let current = parse_version_triple(current_version).unwrap_or((0, 0, 0));
    if candidate <= current {
        return Err(
            "Versi installer tidak lebih baru dari Sodium yang berjalan. \
             Periksa pembaruan lagi."
                .into(),
        );
    }
    Ok(())
}

/// The installer gate's decision (v0.19.3) as data, so
/// the whole table is unit-tested: only the all-true
/// combination may spawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InstallerGate {
    Allow,
    NotRegistered,
    NotDownloaded,
    SizeMismatch,
    HashMismatch,
}

fn installer_gate(
    registered: bool,
    downloaded: bool,
    size_ok: bool,
    hash_ok: bool,
) -> InstallerGate {
    if !registered {
        InstallerGate::NotRegistered
    } else if !downloaded {
        InstallerGate::NotDownloaded
    } else if !size_ok {
        InstallerGate::SizeMismatch
    } else if !hash_ok {
        InstallerGate::HashMismatch
    } else {
        InstallerGate::Allow
    }
}

/// SHA-256 of a local file, hex-encoded, streamed in
/// 64 KiB chunks and refusing files above 1 GiB before
/// reading. This is the body of the retired file_sha256
/// command (v0.19.3): the hash is now computed only
/// inside Rust, against the registered pending
/// installer, never for a free-form path from the UI.
fn sha256_file(path: &Path) -> Result<String, String> {
    const MAX_HASH_BYTES: u64 = 1024 * 1024 * 1024;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len > MAX_HASH_BYTES {
        return Err("file terlalu besar untuk di-hash (maks 1 GiB)".to_string());
    }
    use sha2::Digest;
    use std::io::Read;
    let mut hasher = sha2::Sha256::new();
    let mut reader = std::io::BufReader::new(file);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    // sha2 0.11's digest Output does not implement LowerHex,
    // so encode the hex by hand, byte by byte.
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{:02x}", b))
        .collect::<String>())
}

/// Record one canonical download path in the session
/// list (v0.19.3). The sodium-update source is refused
/// here as a second line of defence, so the update
/// installer can never become openable through the
/// downloads drawer even if a caller routes it wrong.
/// Re-downloading the same path refreshes its position
/// instead of duplicating it; the list is capped at 200
/// with the oldest entries dropped.
fn record_session_download(
    list: &mut VecDeque<PathBuf>,
    source: &str,
    canonical: PathBuf,
) -> bool {
    if source == "sodium-update" {
        return false;
    }
    list.retain(|p| p != &canonical);
    list.push_back(canonical);
    while list.len() > 200 {
        list.pop_front();
    }
    true
}

/// Whether a canonical path is in the session download
/// list. Exact match only: canonicalization has already
/// settled case and path-shape differences, and a file
/// the user moved or renamed is a different path that
/// Sodium cannot prove is the same file.
fn session_download_allowed(list: &VecDeque<PathBuf>, canonical: &Path) -> bool {
    list.iter().any(|p| p == canonical)
}

/// Note a successfully finished download (v0.19.3),
/// called by the download handler before it tells the
/// UI, so the UI's next verify/open call already sees
/// the record. Service and popup downloads enter the
/// session list in canonical form; a sodium-update
/// download fills the pending installer's path, and
/// only when a registration is waiting for it.
/// Recording is best-effort: a canonicalization or lock
/// failure means the file cannot be opened from the
/// panel, never that the download itself failed.
fn note_download_finished(app: &tauri::AppHandle, source: &str, path: &Path) {
    let state = app.state::<AppState>();
    if source == "sodium-update" {
        if let Ok(mut slot) = state.pending_installer.lock() {
            if let Some(pending) = slot.as_mut() {
                pending.path = Some(path.to_path_buf());
            }
        }
        return;
    }
    if let Ok(canonical) = std::fs::canonicalize(path) {
        if let Ok(mut list) = state.session_downloads.lock() {
            record_session_download(&mut list, source, canonical);
        }
    }
}

/// Forget the pending installer's recorded path while
/// keeping the registration (v0.19.3): a cancelled or
/// failed update download can be retried without
/// checking for updates again.
fn clear_pending_installer_path(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(mut slot) = state.pending_installer.lock() {
        if let Some(pending) = slot.as_mut() {
            pending.path = None;
        }
    };
    // The semicolon above is load-bearing: as the tail
    // expression, the if-let temporary holding the lock
    // result would outlive `state` (E0597).
}

/// Note a download that reached a terminal cancelled or
/// interrupted state (v0.19.3), from the observer. A
/// partial file left behind by a service or popup
/// download enters the session list, so the drawer row
/// for it can still open what arrived; canonicalization
/// doubles as the existence check, so a Save As the user
/// backed out of records nothing. A sodium-update
/// download instead clears the pending path and keeps
/// the registration for a retry.
fn note_download_terminal(app: &tauri::AppHandle, source: &str, path: &str) {
    if source == "sodium-update" {
        clear_pending_installer_path(app);
        return;
    }
    if path.is_empty() {
        return;
    }
    let state = app.state::<AppState>();
    if let Ok(canonical) = std::fs::canonicalize(path) {
        if let Ok(mut list) = state.session_downloads.lock() {
            record_session_download(&mut list, source, canonical);
        }
    }
}

/// Consecutive PIN failures and the wait deadline
/// (v0.19.3). The deadline is a monotonic Instant, so
/// changing the system clock cannot shorten a wait.
#[derive(Clone, Default)]
struct LockAttempts {
    failures: u32,
    wait_until: Option<Instant>,
}

impl LockAttempts {
    /// Whole seconds of wait left at `now`, rounded up so
    /// the UI countdown never shows 0 while a wait is
    /// still running.
    fn wait_secs(&self, now: Instant) -> u64 {
        match self.wait_until {
            Some(until) if until > now => {
                let millis = (until - now).as_millis();
                ((millis + 999) / 1000) as u64
            }
            _ => 0,
        }
    }

    /// Count one failure and arm the wait when the
    /// schedule says so: four failures free, the fifth
    /// waits 30 seconds, then 60, 120, capped at 300.
    /// Returns the wait now in force, in seconds.
    fn record_failure(&mut self, now: Instant) -> u64 {
        self.failures = self.failures.saturating_add(1);
        let wait = match self.failures {
            0..=4 => 0,
            5 => 30,
            6 => 60,
            7 => 120,
            _ => 300,
        };
        if wait > 0 {
            self.wait_until = now.checked_add(Duration::from_secs(wait));
        }
        wait
    }

    /// A successful unlock, by PIN or Windows Hello,
    /// clears the schedule completely. Locking again
    /// does not: that reset was the old UI counter's
    /// hole.
    fn reset(&mut self) {
        self.failures = 0;
        self.wait_until = None;
    }
}

/// What lock_verify answers (v0.19.3): whether the PIN
/// opened the lock, and how many seconds of wait remain
/// when it did not. The UI only paints the countdown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LockVerifyResult {
    ok: bool,
    wait_secs: u64,
}

/// One PIN attempt against the schedule (v0.19.3), as a
/// pure decision so the transitions are unit-tested.
/// Without a credential the answer is a plain no and
/// nothing is counted. During a wait every PIN is
/// refused, including the correct one, and the PIN is
/// not even checked: accepting the correct PIN mid-wait
/// would keep answering right-or-wrong to a guesser.
/// The check itself is a closure so that refusal is
/// structural, not a convention.
fn lock_verify_decision(
    attempts: &mut LockAttempts,
    now: Instant,
    credential_exists: bool,
    pin_correct: impl FnOnce() -> bool,
) -> LockVerifyResult {
    if !credential_exists {
        return LockVerifyResult {
            ok: false,
            wait_secs: 0,
        };
    }
    let waiting = attempts.wait_secs(now);
    if waiting > 0 {
        return LockVerifyResult {
            ok: false,
            wait_secs: waiting,
        };
    }
    if pin_correct() {
        attempts.reset();
        LockVerifyResult {
            ok: true,
            wait_secs: 0,
        }
    } else {
        let wait = attempts.record_failure(now);
        LockVerifyResult {
            ok: false,
            wait_secs: wait,
        }
    }
}

fn logical_inner_size(window: &tauri::Window) -> LogicalSize<f64> {
    let size = window
        .inner_size()
        .unwrap_or(tauri::PhysicalSize { width: 1280, height: 800 });
    let scale = window.scale_factor().unwrap_or(1.0);
    LogicalSize::new(size.width as f64 / scale, size.height as f64 / scale)
}

/// Bounds for Sodium's own UI webview: the full window.
fn full_bounds(window: &tauri::Window) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    (LogicalPosition::new(0.0, 0.0), logical_inner_size(window))
}

/// Pure service-area size for a window size: right of
/// the sidebar, below the top bar, above the 6px
/// bottom frame. Split panes, the companion, parked
/// panes, and drawer-pushed panes all derive from
/// this content size, so the frame applies to every
/// service rect at once.
fn service_content_size(window: LogicalSize<f64>, rail_w: f64) -> LogicalSize<f64> {
    let w = window.width.max(rail_w + 100.0);
    let h = window.height.max(TOPBAR_H + BOTTOM_FRAME_H + 100.0);
    LogicalSize::new(
        (w - rail_w - RIGHT_RAIL_W).max(0.0),
        h - TOPBAR_H - BOTTOM_FRAME_H,
    )
}

/// Bounds for a service webview: right of the sidebar, below the top
/// bar, above the bottom frame.
fn service_bounds(window: &tauri::Window, rail_w: f64) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    (
        LogicalPosition::new(rail_w, TOPBAR_H),
        service_content_size(logical_inner_size(window), rail_w),
    )
}

/// Where inactive service webviews are parked: far outside every
/// monitor, at their normal service-area size.
const PARK_POS: f64 = -32000.0;

/// Park a service webview off-screen instead of hiding it.
///
/// A hidden WebView2 controller reports its page as not visible, and
/// Chromium then throttles the page's background work (timers, sync)
/// hard after a few minutes. WhatsApp Web loses its session that way
/// and demands a fresh QR scan — even for pinned services, which are
/// never destroyed but used to sit hidden from startup. A parked
/// webview stays shown, so the browser keeps treating the page as
/// visible and it runs exactly as if it were on screen; only its
/// position is off-screen. (Eviction still destroys webviews as
/// before — parking only replaces hiding.)
fn park_webview(wv: &tauri::Webview) {
    let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
    let _ = wv.show();
}

/// Clamp a split ratio so both panes keep at least MIN_PANE_W of
/// the available width (or halve the space when there is not
/// room for two minimum panes — impossible while the gate
/// passes, but the clamp stays total). Returns the effective
/// ratio: the main pane's share of `content_w - DIVIDER_W`.
fn clamp_split_ratio(ratio: f64, content_w: f64) -> f64 {
    let avail = (content_w - DIVIDER_W).max(0.0);
    if avail <= 0.0 {
        return 0.5;
    }
    let min_main = MIN_PANE_W.min(avail / 2.0);
    let main = (avail * ratio).clamp(min_main, avail - min_main);
    main / avail
}

/// Pane widths for split view when a right-side drawer may be
/// occupying its strip (v0.19.0): the drawer width comes off
/// the content width BEFORE the ratio is applied and clamped,
/// so both panes shrink and the companion stays visible beside
/// a pinned notification panel instead of being parked under
/// it. Pure, so the geometry is unit-tested below; the UI
/// mirrors it in splitMainW().
fn split_pane_widths(content_w: f64, drawer_w: f64, ratio: f64) -> (f64, f64) {
    let split_w = (content_w - drawer_w).max(0.0);
    let avail = (split_w - DIVIDER_W).max(0.0);
    let main_w = avail * clamp_split_ratio(ratio, split_w);
    (main_w, (avail - main_w).max(0.0))
}

/// One service pane's final logical rect (v0.19.1 geometry).
/// Plain data so the layout order and the parked size are
/// unit-tested without a window.
#[derive(Clone, Copy, PartialEq, Debug)]
struct PaneRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl PaneRect {
    fn pos(&self) -> LogicalPosition<f64> {
        LogicalPosition::new(self.x, self.y)
    }
    fn size(&self) -> LogicalSize<f64> {
        LogicalSize::new(self.w, self.h)
    }
}

/// Whether the modal park is the layout's governing state
/// (v0.19.2): a modal is up, but neither the lock screen nor
/// the link popup is hiding the services. Hide always wins
/// over park, so locking from under a modal, or a popup
/// opening over one, still hides everything.
fn modal_park_active(services_hidden: bool, link_open: bool, services_parked: bool) -> bool {
    services_parked && !services_hidden && !link_open
}

/// A pane's rect while a modal owns the screen (v0.19.2):
/// parked off-screen at its OWN final size, never resized.
/// The companion keeps its narrower rect, so returning from
/// the modal is a pure move for both panes and neither page
/// reflows. Outside the modal the rect passes through.
fn pane_rect_for(rect: PaneRect, park_blocked: bool) -> PaneRect {
    if park_blocked {
        PaneRect { x: PARK_POS, y: PARK_POS, w: rect.w, h: rect.h }
    } else {
        rect
    }
}

/// The main pane's final size for the current mode: split
/// main width, single mode shrunk by an open drawer, or the
/// full content area. This is also the PARKED size
/// (v0.19.1): a parked webview keeps exactly the size it
/// will have when it becomes the main pane, so switching
/// to it is a pure move with no resize and no reflow in
/// front of the user. The price, accepted by Agung, is
/// that background pages see the narrower viewport while
/// a drawer or split is open; they stay shown off-screen,
/// so sessions, badges, and notifications keep running.
fn main_pane_size(
    content: LogicalSize<f64>,
    split: bool,
    drawer_w: f64,
    ratio: f64,
) -> LogicalSize<f64> {
    if split {
        let (main_w, _) = split_pane_widths(content.width, drawer_w, ratio);
        LogicalSize::new(main_w, content.height)
    } else {
        LogicalSize::new((content.width - drawer_w).max(0.0), content.height)
    }
}

/// The companion pane's final rect: right of the divider,
/// below the companion header strip, drawer-aware through
/// split_pane_widths like the main pane.
fn companion_rect(
    cpos: LogicalPosition<f64>,
    content: LogicalSize<f64>,
    drawer_w: f64,
    ratio: f64,
) -> PaneRect {
    let (main_w, companion_w) = split_pane_widths(content.width, drawer_w, ratio);
    PaneRect {
        x: cpos.x + main_w + DIVIDER_W,
        y: cpos.y + COMPANION_STRIP_H,
        w: companion_w,
        h: (content.height - COMPANION_STRIP_H).max(100.0),
    }
}

/// Which role a not-yet-created webview will take, so it
/// can be created parked at that role's final size and
/// zoom before it ever enters the screen (v0.19.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum InitialRole {
    Main,
    Companion,
    Parked,
}

/// Final size for a webview about to be created in `role`,
/// from the window's current geometry and the live split /
/// drawer state. Parked and Main share the main-pane size
/// by design (see main_pane_size).
fn initial_service_size(
    state: &AppState,
    window: &tauri::Window,
    role: InitialRole,
) -> LogicalSize<f64> {
    let (cpos, csize) = service_bounds(window, sidebar_w(state));
    let split = *state.split_mode.lock().unwrap() && *state.gate_ok.lock().unwrap();
    let drawer_w = if *state.drawer_open.lock().unwrap() {
        drawer_width(window, sidebar_w(state), *state.drawer_w.lock().unwrap())
    } else {
        0.0
    };
    let ratio = *state.split_ratio.lock().unwrap();
    match role {
        InitialRole::Companion if split => {
            companion_rect(cpos, csize, drawer_w, ratio).size()
        }
        _ => main_pane_size(csize, split, drawer_w, ratio),
    }
}

/// Apply position and size as ONE bounds change (v0.19.1).
/// The old set_position-then-set_size pair gave the
/// compositor a frame with the new position at the old
/// size (or the reverse), which read as the page jumping
/// or ghosting during a switch.
fn set_bounds_logical(wv: &tauri::Webview, pos: LogicalPosition<f64>, size: LogicalSize<f64>) {
    let _ = wv.set_bounds(tauri::Rect {
        position: tauri::Position::Logical(pos),
        size: tauri::Size::Logical(size),
    });
}

/// Deterministic layout order (v0.19.1). `desired` is the
/// panes that should be visible (label, final rect);
/// `parked` is every other service label; `was_visible`
/// and `last_rects` are what the previous pass applied.
/// Returns (parked_first, panes, parked_last):
/// - parked_first: already off-screen, resized to the
///   parked size where nobody can see it;
/// - panes: newly appearing panes first (they cover the
///   outgoing service instead of leaving a blank), then
///   panes that stay visible, narrower-first so a split
///   swap shrinks before it widens;
/// - parked_last: the outgoing service, parked only after
///   its replacement is final, so there is never an empty
///   frame between the two.
/// Every list is sorted by label where the order does not
/// otherwise matter: HashMap iteration order must never
/// decide what the user sees.
fn layout_order(
    desired: &[(String, PaneRect)],
    parked: &[String],
    was_visible: &HashSet<String>,
    last_rects: &HashMap<String, PaneRect>,
) -> (Vec<String>, Vec<(String, PaneRect)>, Vec<String>) {
    let mut parked_first: Vec<String> = parked
        .iter()
        .filter(|label| !was_visible.contains(*label))
        .cloned()
        .collect();
    parked_first.sort();
    let mut parked_last: Vec<String> = parked
        .iter()
        .filter(|label| was_visible.contains(*label))
        .cloned()
        .collect();
    parked_last.sort();
    let mut panes: Vec<(String, PaneRect)> = desired.to_vec();
    panes.sort_by(|a, b| {
        let a_new = !was_visible.contains(&a.0);
        let b_new = !was_visible.contains(&b.0);
        // New panes first.
        match b_new.cmp(&a_new) {
            std::cmp::Ordering::Equal => {}
            other => return other,
        }
        // Then the pane whose width shrinks most (split
        // swap), so the widening pane never covers a
        // companion that has not moved yet.
        let a_delta = a.1.w - last_rects.get(&a.0).map(|r| r.w).unwrap_or(a.1.w);
        let b_delta = b.1.w - last_rects.get(&b.0).map(|r| r.w).unwrap_or(b.1.w);
        a_delta
            .partial_cmp(&b_delta)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(&b.0))
    });
    (parked_first, panes, parked_last)
}

/// Width of a right-side drawer strip (v0.11.1 for the
/// notification drawer; shared with the downloads drawer
/// since v0.14.0): the user's stored preference clamped to
/// 280-360, mirroring the CSS `min(var(--drawer-w), 100vw -
/// 160px)` strip, computed from the window's logical inner
/// width (the UI webview spans the whole window, so its
/// 100vw is the inner width). The layout pass shrinks the
/// active service by exactly this much while a drawer is
/// open, so the HTML drawer and the native service never
/// overlap. The flat Obsidian drawer fills the strip.
const DRAWER_W_MIN: f64 = 280.0;
const DRAWER_W_MAX: f64 = 360.0;
fn clamp_drawer_width(w: f64) -> f64 {
    if w.is_finite() { w.clamp(DRAWER_W_MIN, DRAWER_W_MAX) } else { DRAWER_W_MAX }
}
/// Next drag width from the cursor position, rounded to a
/// whole logical pixel; None when unchanged, so polling a
/// still cursor never triggers a layout.
fn drawer_drag_next_width(current: f64, window_w: f64, cursor_x: f64, grab: f64) -> Option<f64> {
    let w = clamp_drawer_width(window_w - RIGHT_RAIL_W - cursor_x + grab).round();
    if (w - current).abs() > 0.5 { Some(w) } else { None }
}
fn drawer_width(window: &tauri::Window, rail_w: f64, pref_w: f64) -> f64 {
    clamp_drawer_width(pref_w)
        .min(logical_inner_size(window).width - rail_w - RIGHT_RAIL_W - 32.0)
        .max(0.0)
}

/// A logical inner size below this is not a real window: it is
/// the transient size Windows reports while a window is being
/// minimized, restored, or moved between monitors (v0.18.0 —
/// the shrunken-webview bug: a layout pass applied at such a
/// size froze the service at the 100x100 service_bounds floor
/// and the UI at a postage stamp, until the next healthy
/// Resized repaired it). A healthy Sodium window is never
/// below its 900x600 minimum, so 200 is far below any real
/// size and far above the transient ones.
const MIN_HEALTHY_SIZE: f64 = 200.0;

/// True while the window cannot be laid out: minimized, or
/// reporting a degenerate inner size. Callers skip the layout
/// pass whole and wait for the next healthy size instead of
/// applying a bogus one.
fn layout_is_degenerate(window: &tauri::Window) -> bool {
    if window.is_minimized().unwrap_or(false) {
        return true;
    }
    let size = logical_inner_size(window);
    size.width < MIN_HEALTHY_SIZE || size.height < MIN_HEALTHY_SIZE
}

/// The one layout pass for the whole window (v0.18.0): the UI
/// webview to the full window, and the service webviews — plus
/// the link popup, which shares their drawer-aware bounds —
/// through layout_services. Skipped whole while the size is
/// degenerate (see layout_is_degenerate). Runs on Resized and
/// on focus regain, so a restore that first reports a tiny size
/// and only later the real one can no longer strand the
/// webviews small.

// Resize coalescing: a drag fires Resized far faster than the
// main thread can lay out every webview. Running the full pass
// synchronously per event queues stale bounds behind each
// other, so panes trail the frame and ghost. Coalesce to one
// pass per frame-ish tick, always with the latest size, plus a
// trailing pass so the final size is never dropped.
static LAYOUT_PENDING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static LAYOUT_DIRTY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
fn schedule_window_layout(app: &tauri::AppHandle) {
    use std::sync::atomic::Ordering::SeqCst;
    if LAYOUT_PENDING.swap(true, SeqCst) {
        LAYOUT_DIRTY.store(true, SeqCst);
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(16));
        LAYOUT_DIRTY.store(false, SeqCst);
        let h = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            if let Some(window) = h.get_window("main") {
                apply_window_layout(&h, &window);
            }
        });
        if !LAYOUT_DIRTY.load(SeqCst) {
            LAYOUT_PENDING.store(false, SeqCst);
            // A resize that landed between the check and the
            // release re-arms instead of being lost.
            if LAYOUT_DIRTY.swap(false, SeqCst) {
                schedule_window_layout(&handle);
            }
            return;
        }
    });
}
fn apply_window_layout(app: &tauri::AppHandle, window: &tauri::Window) {
    let layout_started = Instant::now();
    if layout_is_degenerate(window) {
        return;
    }
    let (ui_pos, ui_size) = full_bounds(window);
    static UI_RECT: Mutex<Option<PaneRect>> = Mutex::new(None);
    let ui_rect = PaneRect { x: ui_pos.x, y: ui_pos.y, w: ui_size.width, h: ui_size.height };
    if *UI_RECT.lock().unwrap() != Some(ui_rect) {
        if let Some(wv) = app.get_webview(UI_LABEL) {
            set_bounds_logical(&wv, ui_pos, ui_size);
        }
        *UI_RECT.lock().unwrap() = Some(ui_rect);
    }
    // Service webviews follow the one layout pass:
    // the active service (and a split companion) get
    // their new bounds, parked ones just track the
    // new full size so they are already correct when
    // activated.
    let state = app.state::<AppState>();
    layout_services(app, &state, window);
    schedule_gate_check(app);
    let layout_ms = layout_started.elapsed().as_millis() as u64;
    if layout_ms >= 16 {
        startup_log_metric("layout_slow_ms", layout_ms);
    }
}

/// The one layout pass for service webviews: who sits where.
/// Single mode: the active service fills the content area. Split
/// mode (on + gate passing): the active service is the main
/// (left) pane at the split ratio and the companion — when one
/// is chosen and alive — the right one, with the divider gap
/// between them; with no companion the right side stays empty
/// for the UI's companion picker. A shown companion sits below
/// the UI's companion header strip (v0.9.1, COMPANION_STRIP_H);
/// while the UI is re-picking a companion (companion_picking)
/// the current one is parked like any inactive service.
/// While the right-side drawer strip is occupied (v0.11.1,
/// drawer_open) the single-mode active service shrinks by the
/// drawer's width (the drawer pushes it); in split mode the
/// drawer width comes off the content width before the ratio
/// is applied (v0.19.0), so both panes shrink and the
/// companion stays visible beside a pinned drawer.
/// Everything else is parked off-screen at the main-pane size (v0.19.1). While the lock screen or the
/// link popup owns the screen (services_hidden / link_open)
/// nothing is shown, but positions are still updated so the
/// restore is exact. While a modal panel owns the screen
/// (services_parked, v0.19.2) the panes park off-screen still
/// shown at their final size and background services stay
/// parked shown untouched, so the modal closing is a pure
/// move back with no black frame and no reflow. The link popup itself is sized here too (v0.18.2):
/// it is a native webview above the UI webview, so while a
/// drawer is open it shrinks by the drawer's width like the
/// active service, or it would cover the drawer. Only its
/// bounds are set here — never hidden or shown; link_open
/// owns its visibility.
fn layout_services(app: &tauri::AppHandle, state: &AppState, window: &tauri::Window) {
    // v0.18.0: never lay out at a degenerate size — this
    // function is also reached from refresh_split_gate (the
    // gate flips when a window shrinks) and from switches,
    // so the guard lives here as well as in
    // apply_window_layout. A skipped pass keeps the last
    // good bounds until a healthy size arrives.
    if layout_is_degenerate(window) {
        return;
    }
    let (cpos, csize) = service_bounds(window, sidebar_w(state));
    let active = state.active.lock().unwrap().clone();
    let companion = state.companion.lock().unwrap().clone();
    let split = *state.split_mode.lock().unwrap() && *state.gate_ok.lock().unwrap();
    let picking = *state.companion_picking.lock().unwrap();
    let drawer = *state.drawer_open.lock().unwrap();
    let services_hidden = *state.services_hidden.lock().unwrap();
    let link_open = *state.link_open.lock().unwrap();
    let blocked = services_hidden || link_open;
    let park_blocked = modal_park_active(
        services_hidden,
        link_open,
        *state.services_parked.lock().unwrap(),
    );
    // Crashed services (v0.18.3) park like inactive ones,
    // whatever slot they hold: the UI's recovery panel owns
    // their pane until a reload succeeds.
    let crashed = state.crashed.lock().unwrap().clone();
    let drawer_w = if drawer { drawer_width(window, sidebar_w(state), *state.drawer_w.lock().unwrap()) } else { 0.0 };
    let ratio = *state.split_ratio.lock().unwrap();
    // The link popup is sized here, in the same pass the
    // drawer toggle reaches through set_drawer_open
    // (v0.18.2): bounds only, never hidden or shown, and
    // one set_bounds so it cannot flash at a half size.
    {
        let (ppos, psize) = popup_bounds(window, drawer, sidebar_w(state), *state.drawer_w.lock().unwrap());
        static POPUP_RECT: Mutex<Option<PaneRect>> = Mutex::new(None);
        let rect = PaneRect { x: ppos.x, y: ppos.y, w: psize.width, h: psize.height };
        if *POPUP_RECT.lock().unwrap() != Some(rect) {
            if let Some(wv) = app.get_webview(POPUP_LABEL) {
                set_bounds_logical(&wv, ppos, psize);
            }
            *POPUP_RECT.lock().unwrap() = Some(rect);
        }
    }
    // Final rects for the visible panes. A drawer pushes
    // the single-mode service (v0.11.1); in split mode both
    // panes share what the drawer leaves (v0.19.0). The
    // companion sits below its header strip (v0.9.1) and
    // parks while the picker owns its pane.
    let main_size = main_pane_size(csize, split, drawer_w, ratio);
    let mut desired: Vec<(String, PaneRect)> = Vec::new();
    if let Some(label) = &active {
        if !crashed.contains(label) {
            desired.push((
                label.clone(),
                PaneRect { x: cpos.x, y: cpos.y, w: main_size.width, h: main_size.height },
            ));
        }
    }
    if split && !picking {
        if let Some(label) = &companion {
            if !crashed.contains(label) && Some(label) != active.as_ref() {
                desired.push((label.clone(), companion_rect(cpos, csize, drawer_w, ratio)));
            }
        }
    }
    // Every alive service webview, by label. The map is
    // only a lookup here; layout_order decides the
    // sequence, so HashMap order never reaches the screen.
    let webviews: HashMap<String, tauri::Webview> = app
        .webviews()
        .into_iter()
        .filter(|(label, _)| label.starts_with("service-"))
        .collect();
    desired.retain(|(label, _)| webviews.contains_key(label));
    let desired_labels: HashSet<String> =
        desired.iter().map(|(label, _)| label.clone()).collect();
    let parked: Vec<String> = webviews
        .keys()
        .filter(|label| !desired_labels.contains(*label))
        .cloned()
        .collect();
    let was_visible = state.layout_visible.lock().unwrap().clone();
    let last_rects = state.layout_rects.lock().unwrap().clone();
    let (parked_first, panes, parked_last) =
        layout_order(&desired, &parked, &was_visible, &last_rects);
    // Parked size = main-pane size (v0.19.1), so the next
    // switch is a pure move. Parked webviews stay shown
    // off-screen (see park_webview), including under a modal
    // (v0.19.2); only the lock screen and the link popup
    // hide them like everything else.
    let park_rect = PaneRect {
        x: PARK_POS,
        y: PARK_POS,
        w: main_size.width,
        h: main_size.height,
    };
    let mut applied: HashMap<String, PaneRect> = HashMap::new();
    let park = |label: &str, move_first: bool, applied: &mut HashMap<String, PaneRect>| {
        // Unchanged parked webviews stay untouched during a
        // resize drag: re-setting identical bounds on every
        // background service is what made panes trail.
        if !blocked && !move_first
            && last_rects.get(label) == Some(&park_rect)
            && !was_visible.contains(label) {
            applied.insert(label.to_string(), park_rect);
            return;
        }
        if let Some(wv) = webviews.get(label) {
            if blocked {
                // Hide before any bounds change: a pane must
                // never flash over the lock or popup while
                // layout is moving it.
                let _ = wv.hide();
            }
            if move_first {
                // The outgoing service: leave the screen at
                // its current size first, resize only once
                // parked, so no frame shows it at the
                // parked size on screen.
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
            set_bounds_logical(wv, park_rect.pos(), park_rect.size());
            if !blocked {
                let _ = wv.show();
            }
            applied.insert(label.to_string(), park_rect);
        }
    };
    for label in &parked_first {
        park(label, false, &mut applied);
    }
    for (label, rect) in &panes {
        if let Some(wv) = webviews.get(label) {
            // Under a modal the pane parks shown at its own
            // final size (v0.19.2); the move back on close
            // changes position only.
            let rect = pane_rect_for(*rect, park_blocked);
            if !blocked && last_rects.get(label) == Some(&rect)
                && was_visible.contains(label) {
                applied.insert(label.clone(), rect);
                continue;
            }
            if blocked {
                let _ = wv.hide();
            }
            set_bounds_logical(wv, rect.pos(), rect.size());
            if !blocked {
                let _ = wv.show();
            }
            applied.insert(label.clone(), rect);
        }
    }
    for label in &parked_last {
        park(label, true, &mut applied);
    }
    *state.layout_rects.lock().unwrap() = applied;
    *state.layout_visible.lock().unwrap() = if blocked || park_blocked {
        HashSet::new()
    } else {
        desired_labels
    };
}

/// The split view double gate: the monitor the window sits on
/// must offer at least 1920 logical px of width (physical size /
/// scale factor), and the window's inner width must be at least
/// 1600 logical px. Below either, two panes side by side get too
/// cramped to be useful, so the feature hides entirely.
fn compute_split_gate(window: &tauri::Window) -> bool {
    if logical_inner_size(window).width < 1600.0 {
        return false;
    }
    match window.current_monitor() {
        Ok(Some(m)) => {
            let scale = m.scale_factor();
            scale > 0.0 && (m.size().width as f64 / scale) >= 1920.0
        }
        _ => false,
    }
}

/// Pure split-gate decision. A degenerate window (minimized,
/// or reporting a transient tiny size during a taskbar
/// minimize/restore) must never change gate state: the size it
/// reports is not the size the user chose, and judging the
/// gate there used to collapse Split view permanently on
/// every taskbar minimize. Only a healthy window may move
/// the gate, and only a healthy pass-to-fail transition while
/// split is on collapses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SplitGateDecision {
    Keep,
    Update(bool),
    Collapse,
}
fn split_gate_decision(
    degenerate: bool,
    previous_ok: bool,
    computed_ok: bool,
    split_mode: bool,
) -> SplitGateDecision {
    if degenerate || previous_ok == computed_ok {
        return SplitGateDecision::Keep;
    }
    if !computed_ok && split_mode {
        SplitGateDecision::Collapse
    } else {
        SplitGateDecision::Update(computed_ok)
    }
}

/// Recompute the gate (called debounced after resize / move /
/// scale changes and on focus regain). On a healthy
/// pass-to-fail transition while split is on, split collapses
/// safely: split mode turns off and the layout pass parks the
/// companion — the choice itself is kept, in Rust's companion
/// slot and in the UI's stored preference, for the next entry.
/// The UI is told through "split-gate". While the window is
/// degenerate (minimized / transient tiny size) nothing
/// changes at all: no gate flip, no split_mode change, no
/// event, so a taskbar minimize/restore keeps Split view.
fn refresh_split_gate(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let window = match state.main_window.lock().unwrap().clone() {
        Some(w) => w,
        None => return,
    };
    if layout_is_degenerate(&window) {
        return;
    }
    let ok = compute_split_gate(&window);
    let split_mode = *state.split_mode.lock().unwrap();
    let decision = {
        let mut g = state.gate_ok.lock().unwrap();
        let decision = split_gate_decision(false, *g, ok, split_mode);
        if decision != SplitGateDecision::Keep {
            *g = ok;
        }
        decision
    };
    match decision {
        SplitGateDecision::Keep => {}
        SplitGateDecision::Update(ok) => {
            let _ = app.emit_to(UI_LABEL, "split-gate", ok);
        }
        SplitGateDecision::Collapse => {
            *state.split_mode.lock().unwrap() = false;
            *state.companion_picking.lock().unwrap() = false;
            layout_services(app, &state, &window);
            let _ = app.emit_to(UI_LABEL, "split-gate", false);
        }
    }
}

/// Debounced gate recheck (~150ms): dragging the window between
/// monitors fires move events continuously, so each event only
/// bumps the generation and arms a single worker thread; the
/// worker recomputes once the generation has stayed quiet for
/// a full debounce window. One worker per burst, never one
/// thread per event (one-worker pattern adopted from PR #2).
fn schedule_gate_check(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    state
        .gate_gen
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if state
        .gate_check_worker
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<AppState>();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let gen = state.gate_gen.load(std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(150));
            if state.gate_gen.load(std::sync::atomic::Ordering::SeqCst) == gen {
                // Release the worker slot BEFORE recomputing, so
                // the flag can never wedge shut if the refresh
                // panics; a later event simply arms a fresh
                // worker.
                state
                    .gate_check_worker
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                refresh_split_gate(&handle);
                return;
            }
        }
    });
}

/// Labels exempt from eviction while split view is on: the two
/// visible panes. They are treated exactly like pinned services
/// for eviction purposes — excluded from the alive count and
/// from victimhood — because a pane the user is looking at must
/// never be destroyed under them. Outside split mode this is
/// empty, so single-mode eviction behaves exactly as before.
fn split_protected_labels(state: &AppState) -> HashSet<String> {
    let mut set = HashSet::new();
    if *state.split_mode.lock().unwrap() {
        if let Some(a) = state.active.lock().unwrap().clone() {
            set.insert(a);
        }
        if let Some(c) = state.companion.lock().unwrap().clone() {
            set.insert(c);
        }
    }
    set
}

/// Download handler for a service or popup webview: without it,
/// downloads silently go nowhere. Answers with the native Save As
/// dialog (Downloads first, then the last folder used) and reports
/// start/finish to the UI for its indicator and history.
fn make_download_handler(
    app: tauri::AppHandle,
    download_dir: std::sync::Arc<Mutex<std::path::PathBuf>>,
    source: String,
) -> impl Fn(tauri::Webview, DownloadEvent) -> bool + Send + Sync + 'static {
    move |_webview, event| {
        match event {
            DownloadEvent::Requested { destination, .. } => {
                let suggested = destination
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "sodium-download".to_string());
                let start_dir = download_dir.lock().unwrap().clone();
                let mut dialog = rfd::FileDialog::new().set_file_name(&suggested);
                if !start_dir.as_os_str().is_empty() {
                    dialog = dialog.set_directory(&start_dir);
                }
                match dialog.save_file() {
                    Some(path) => {
                        if let Some(parent) = path.parent() {
                            *download_dir.lock().unwrap() = parent.to_path_buf();
                        }
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or(suggested);
                        *destination = path;
                        let _ = app.emit_to(UI_LABEL, "download-started", name);
                        true
                    }
                    None => false,
                }
            }
            DownloadEvent::Finished { path, success, .. } => {
                // Record before telling the UI (v0.19.3):
                // a finished service/popup download enters
                // the session list open_file checks, a
                // finished sodium-update download fills
                // the pending installer's path, and a
                // failed update download clears that path
                // while keeping the registration. The
                // observer separately records partial
                // files from terminal cancelled/interrupted
                // service downloads.
                if success {
                    if let Some(p) = path.as_ref() {
                        note_download_finished(&app, &source, p);
                    }
                } else if source == "sodium-update" {
                    clear_pending_installer_path(&app);
                }
                let saved = if success {
                    path.as_ref().map(|p| p.to_string_lossy().into_owned())
                } else {
                    None
                };
                let _ = app.emit_to(
                    UI_LABEL,
                    "download-finished",
                    (saved, source.clone(), success),
                );
                true
            }
            _ => true,
        }
    }
}

/// Combo ganti cepat custom (tahap 7): UI memilih, Rust
/// mendaftarkan hanya sesudah UI init dan hanya selagi
/// jendela fokus. Tidak ada boot gate dan tidak ada
/// pendaftaran di setup. Swap diserialisasi quick_shortcut_ops
/// dan dijaga seq: invoke lama yang mendarat belakangan
/// ditolak stale dan tidak menimpa pilihan terbaru.
fn parse_quick_shortcut(
    combo: &str,
) -> Option<tauri_plugin_global_shortcut::Shortcut> {
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};
    if combo == "off" {
        return None;
    }
    let parts: Vec<&str> = combo.split('+').collect();
    if parts.len() < 2 {
        return None;
    }
    let (key, mods) = parts.split_last()?;
    let mut modifiers = Modifiers::empty();
    for m in mods {
        let flag = match *m {
            "Ctrl" => Modifiers::CONTROL,
            "Alt" => Modifiers::ALT,
            "Shift" => Modifiers::SHIFT,
            _ => return None,
        };
        // Modifier duplikat (Alt+Alt+Space) tidak sah:
        // UI menolaknya, Rust tidak boleh mendaftarkannya
        // lalu label UI tampil failed padahal aktif.
        if modifiers.contains(flag) {
            return None;
        }
        modifiers |= flag;
    }
    if modifiers.is_empty() {
        return None;
    }
    let code = match *key {
        "Space" => Code::Space,
        "Comma" => Code::Comma,
        "Period" => Code::Period,
        "Slash" => Code::Slash,
        "Semicolon" => Code::Semicolon,
        "Quote" => Code::Quote,
        "BracketLeft" => Code::BracketLeft,
        "BracketRight" => Code::BracketRight,
        "Minus" => Code::Minus,
        "Equal" => Code::Equal,
        "Backslash" => Code::Backslash,
        "Backquote" => Code::Backquote,
        "Tab" => Code::Tab,
        "Enter" => Code::Enter,
        "A" => Code::KeyA, "B" => Code::KeyB, "C" => Code::KeyC,
        "D" => Code::KeyD, "E" => Code::KeyE, "F" => Code::KeyF,
        "G" => Code::KeyG, "H" => Code::KeyH, "I" => Code::KeyI,
        "J" => Code::KeyJ, "K" => Code::KeyK, "L" => Code::KeyL,
        "M" => Code::KeyM, "N" => Code::KeyN, "O" => Code::KeyO,
        "P" => Code::KeyP, "Q" => Code::KeyQ, "R" => Code::KeyR,
        "S" => Code::KeyS, "T" => Code::KeyT, "U" => Code::KeyU,
        "V" => Code::KeyV, "W" => Code::KeyW, "X" => Code::KeyX,
        "Y" => Code::KeyY, "Z" => Code::KeyZ,
        "0" => Code::Digit0, "1" => Code::Digit1, "2" => Code::Digit2,
        "3" => Code::Digit3, "4" => Code::Digit4, "5" => Code::Digit5,
        "6" => Code::Digit6, "7" => Code::Digit7, "8" => Code::Digit8,
        "9" => Code::Digit9,
        "F1" => Code::F1, "F2" => Code::F2, "F3" => Code::F3,
        "F4" => Code::F4, "F5" => Code::F5, "F6" => Code::F6,
        "F7" => Code::F7, "F8" => Code::F8, "F9" => Code::F9,
        "F10" => Code::F10, "F11" => Code::F11, "F12" => Code::F12,
        _ => return None,
    };
    let reserved = (modifiers == Modifiers::CONTROL
        && matches!(code, Code::Digit1 | Code::Digit2 | Code::Digit3
            | Code::Digit4 | Code::Digit5 | Code::Digit6 | Code::Digit7
            | Code::Digit8 | Code::Digit9 | Code::Tab | Code::Comma))
        || (modifiers == (Modifiers::CONTROL | Modifiers::SHIFT) && code == Code::Tab)
        || (modifiers == (Modifiers::ALT | Modifiers::SHIFT) && code == Code::KeyL);
    if reserved {
        return None;
    }
    Some(Shortcut::new(Some(modifiers), code))
}

/// Bentuk kanonik combo (Ctrl, Alt, Shift, lalu tombol)
/// sama seperti normalizeQuickShortcut UI. Combo config
/// nonkanonik sah (Shift+Alt+K) menjadi Alt+Shift+K di
/// semua tempat: effective Rust, label UI, perbandingan
/// swap, dan simpanan berikutnya tidak berbeda string
/// untuk shortcut yang sama. Duplikat/reserved None.
fn canonical_quick_shortcut(combo: &str) -> Option<String> {
    if combo == "off" {
        return Some("off".to_string());
    }
    parse_quick_shortcut(combo)?;
    let parts: Vec<&str> = combo.split('+').collect();
    let (key, mods) = parts.split_last()?;
    let mut out: Vec<&str> = ["Ctrl", "Alt", "Shift"]
        .into_iter()
        .filter(|m| mods.contains(m))
        .collect();
    out.push(key);
    Some(out.join("+"))
}


fn current_quick_shortcut(state: &AppState) -> String {
    let combo = state.quick_shortcut.lock().unwrap().clone();
    if combo.is_empty() { "Alt+Space".to_string() } else { combo }
}

#[derive(serde::Serialize)]
struct QuickShortcutOutcome {
    status: String,
}

#[derive(serde::Serialize)]
struct QuickShortcutState {
    combo: String,
    display: String,
    invalid: bool,
    status: String,
}

#[tauri::command]
fn quick_shortcut_state(state: State<'_, AppState>) -> QuickShortcutState {
    let combo = current_quick_shortcut(&state);
    let registered = state.quick_shortcut_registered.lock().unwrap().clone();
    let focused = *state.quick_shortcut_focused.lock().unwrap();
    let ready = *state.quick_shortcut_ui_ready.lock().unwrap();
    let status = if registered.as_deref() == Some(combo.as_str()) && focused {
        "registered"
    } else if ready {
        "stored"
    } else {
        "pending"
    };
    QuickShortcutState {
        display: combo.clone(),
        combo,
        invalid: false,
        status: status.to_string(),
    }
}

/// Lepas combo yang terbukti terdaftar. Pemanggil memegang
/// quick_shortcut_ops. Gagal berarti slot registered tetap
/// terisi: combo lama tidak diklaim sudah lepas.
fn unregister_registered_quick(app: &tauri::AppHandle, state: &AppState) -> Result<(), ()> {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let registered = state.quick_shortcut_registered.lock().unwrap().clone();
    let Some(combo) = registered else { return Ok(()) };
    let Some(shortcut) = parse_quick_shortcut(&combo) else {
        *state.quick_shortcut_registered.lock().unwrap() = None;
        return Ok(());
    };
    match app.global_shortcut().unregister(shortcut) {
        Ok(()) => {
            *state.quick_shortcut_registered.lock().unwrap() = None;
            Ok(())
        }
        Err(_) => Err(()),
    }
}

fn register_quick(
    app: &tauri::AppHandle,
    state: &AppState,
    combo: &str,
) -> Result<(), ()> {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let shortcut = parse_quick_shortcut(combo).ok_or(())?;
    app.global_shortcut().register(shortcut).map_err(|_| ())?;
    *state.quick_shortcut_registered.lock().unwrap() = Some(combo.to_string());
    Ok(())
}

fn emit_quick_worker(app: &tauri::AppHandle, state: &AppState, focused: bool, ok: bool) {
    let _ = app.emit_to(
        UI_LABEL,
        "quick-shortcut-worker",
        serde_json::json!({
            "combo": current_quick_shortcut(state),
            "seq": *state.quick_shortcut_seq.lock().unwrap(),
            "focused": focused,
            "ok": ok,
        }),
    );
}

/// Worker fokus: register saat fokus, unregister saat blur,
/// di thread sendiri supaya plugin yang hang tidak
/// memblokir event jendela. Keadaan dibaca segar sesudah
/// ops lock didapat.
fn schedule_quick_shortcut_worker(app: &tauri::AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<AppState>();
        let _ops = state.quick_shortcut_ops.lock().unwrap();
        if !*state.quick_shortcut_ui_ready.lock().unwrap() {
            return;
        }
        let focused = *state.quick_shortcut_focused.lock().unwrap();
        let combo = current_quick_shortcut(&state);
        if focused && combo != "off" {
            let registered = state.quick_shortcut_registered.lock().unwrap().clone();
            if registered.as_deref() == Some(combo.as_str()) {
                emit_quick_worker(&handle, &state, true, true);
                return;
            }
            if unregister_registered_quick(&handle, &state).is_err() {
                emit_quick_worker(&handle, &state, true, false);
                return;
            }
            // Blur bisa datang selagi unregister berjalan.
            if !*state.quick_shortcut_focused.lock().unwrap() {
                emit_quick_worker(&handle, &state, false, true);
                return;
            }
            let ok = register_quick(&handle, &state, &combo).is_ok();
            emit_quick_worker(&handle, &state, true, ok);
        } else {
            let ok = unregister_registered_quick(&handle, &state).is_ok();
            emit_quick_worker(&handle, &state, false, ok);
        }
    });
}

#[tauri::command]
async fn set_quick_shortcut(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    combo: String,
    seq: u64,
) -> Result<QuickShortcutOutcome, String> {
    {
        let mut slot = state.quick_shortcut_seq.lock().unwrap();
        if seq < *slot {
            return Ok(QuickShortcutOutcome { status: "stale".to_string() });
        }
        *slot = seq;
    }
    let clean = canonical_quick_shortcut(&combo)
        .ok_or_else(|| "quick-shortcut-invalid".to_string())?;
    *state.quick_shortcut_ui_ready.lock().unwrap() = true;
    let _ops = state.quick_shortcut_ops.lock().unwrap();
    if seq < *state.quick_shortcut_seq.lock().unwrap() {
        return Ok(QuickShortcutOutcome { status: "stale".to_string() });
    }
    let prev = current_quick_shortcut(&state);
    let focused = *state.quick_shortcut_focused.lock().unwrap();
    if !focused {
        *state.quick_shortcut.lock().unwrap() = clean;
        return Ok(QuickShortcutOutcome {
            status: if unregister_registered_quick(&app, &state).is_ok() {
                "stored".to_string()
            } else {
                "pending".to_string()
            },
        });
    }
    if clean == "off" {
        *state.quick_shortcut.lock().unwrap() = clean;
        return match unregister_registered_quick(&app, &state) {
            Ok(()) => Ok(QuickShortcutOutcome { status: "stored".to_string() }),
            Err(()) => Err("quick-shortcut-old-still-registered".to_string()),
        };
    }
    let registered = state.quick_shortcut_registered.lock().unwrap().clone();
    if registered.as_deref() == Some(clean.as_str()) {
        *state.quick_shortcut.lock().unwrap() = clean;
        return Ok(QuickShortcutOutcome { status: "registered".to_string() });
    }
    if unregister_registered_quick(&app, &state).is_err() {
        return Err("quick-shortcut-old-still-registered".to_string());
    }
    // Pilihan lebih baru atau blur selagi unregister: jangan
    // daftarkan combo ini ke aplikasi lain.
    if seq < *state.quick_shortcut_seq.lock().unwrap() {
        return Ok(QuickShortcutOutcome { status: "stale".to_string() });
    }
    if !*state.quick_shortcut_focused.lock().unwrap() {
        *state.quick_shortcut.lock().unwrap() = clean;
        return Ok(QuickShortcutOutcome { status: "stored".to_string() });
    }
    match register_quick(&app, &state, &clean) {
        Ok(()) => {
            *state.quick_shortcut.lock().unwrap() = clean;
            Ok(QuickShortcutOutcome { status: "registered".to_string() })
        }
        Err(()) => {
            // Pulihkan combo lama bila masih ada dan jendela
            // masih fokus; status jujur mengikuti buktinya.
            if prev != "off" && *state.quick_shortcut_focused.lock().unwrap() {
                if register_quick(&app, &state, &prev).is_ok() {
                    *state.quick_shortcut.lock().unwrap() = prev;
                    return Err("quick-shortcut-swap-failed-restored".to_string());
                }
            }
            *state.quick_shortcut.lock().unwrap() = clean;
            Err("quick-shortcut-swap-failed-unrestored".to_string())
        }
    }
}

/// Global shortcuts owned by Sodium: Ctrl+1..9 (switch service),
/// Ctrl+Tab / Ctrl+Shift+Tab (step through services in sidebar
/// order, v0.18.0), Alt+Space (quick switcher), Ctrl+, (settings
/// panel, v0.12.0) and Alt+Shift+L (lock the app, v0.15.0 — the
/// Rambox pattern). They are registered only while the
/// Sodium window is focused (and released on blur, so other apps keep
/// their keys): keydown events inside a service webview never reach
/// Sodium's own UI, so without this the shortcuts would be dead
/// exactly while the user is chatting.
/// Patch 2: register/unregister shortcut fokus hanya saat
/// keadaan berubah, di worker sendiri. Event jendela tidak
/// menunggu plugin global shortcut.
fn schedule_focus_shortcuts(app: &tauri::AppHandle, focused: bool) {
    let handle = app.clone();
    std::thread::spawn(move || {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let state = handle.state::<AppState>();
        let _ops = state.focus_shortcut_ops.lock().unwrap();
        let registered = state.focus_shortcuts_registered.load(Ordering::SeqCst);
        if registered == focused {
            return;
        }
        let started = Instant::now();
        let result = if focused {
            handle.global_shortcut().register_multiple(focus_shortcuts())
        } else {
            handle.global_shortcut().unregister_multiple(focus_shortcuts())
        };
        if result.is_ok() {
            state.focus_shortcuts_registered.store(focused, Ordering::SeqCst);
        }
        startup_log_metric(
            if focused { "shortcut_register_ms" } else { "shortcut_unregister_ms" },
            started.elapsed().as_millis() as u64,
        );
    });
}
fn focus_shortcuts() -> Vec<tauri_plugin_global_shortcut::Shortcut> {
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};
    let mut list: Vec<Shortcut> = [
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ]
    .iter()
    .map(|c| Shortcut::new(Some(Modifiers::CONTROL), *c))
    .collect();
    list.push(Shortcut::new(Some(Modifiers::CONTROL), Code::Comma));
    // Ctrl+Tab steps forward, Ctrl+Shift+Tab steps back through
    // the services in sidebar order (v0.18.0 — the order set in
    // Settings, not most-recently-used; Agung, 8 Des 2026).
    list.push(Shortcut::new(Some(Modifiers::CONTROL), Code::Tab));
    list.push(Shortcut::new(
        Some(Modifiers::CONTROL | Modifiers::SHIFT),
        Code::Tab,
    ));
    list.push(Shortcut::new(
        Some(Modifiers::ALT | Modifiers::SHIFT),
        Code::KeyL,
    ));
    list
}

fn shortcut_index(code: tauri_plugin_global_shortcut::Code) -> Option<usize> {
    use tauri_plugin_global_shortcut::Code;
    match code {
        Code::Digit1 => Some(0),
        Code::Digit2 => Some(1),
        Code::Digit3 => Some(2),
        Code::Digit4 => Some(3),
        Code::Digit5 => Some(4),
        Code::Digit6 => Some(5),
        Code::Digit7 => Some(6),
        Code::Digit8 => Some(7),
        Code::Digit9 => Some(8),
        _ => None,
    }
}

/// Unread count from a service page title: the first "(n)" in the
/// first 40 characters — "(3) WhatsApp", "Inbox (3)", "Kotak Masuk
/// (3)". Capped at 999 so title years like "(2024)" read as 0.
fn parse_unread(title: &str) -> usize {
    let head: String = title.chars().take(40).collect();
    let Some(open) = head.find('(') else { return 0 };
    let rest = &head[open + 1..];
    let Some(close) = rest.find(')') else { return 0 };
    let inner = &rest[..close];
    if inner.is_empty() || !inner.bytes().all(|b| b.is_ascii_digit()) {
        return 0;
    }
    inner.parse().ok().filter(|&n| n <= 999).unwrap_or(0)
}

/// Saved main-window geometry (logical pixels), restored on startup so
/// Sodium reopens where and how big the user left it.
#[derive(serde::Serialize, serde::Deserialize)]
struct WindowStateFile {
    width: f64,
    height: f64,
    x: Option<f64>,
    y: Option<f64>,
    #[serde(default)]
    maximized: bool,
}

/// One monitor work area in logical pixels (taskbar excluded).
#[derive(Clone, Copy, Debug, PartialEq)]
struct WorkArea {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Cara jendela dibuka. Pilihan di Pengaturan, Umum, Jendela.
/// Mengganti pilihan berlaku pada buka berikut; geometri tetap
/// disimpan seperti biasa pada semua mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowOpenMode {
    Remember,
    Center50,
    Full,
}

impl WindowOpenMode {
    fn parse(raw: Option<&str>) -> Option<Self> {
        match raw {
            Some("remember") => Some(Self::Remember),
            Some("center") => Some(Self::Center50),
            Some("full") => Some(Self::Full),
            _ => None,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Self::Remember => "remember",
            Self::Center50 => "center",
            Self::Full => "full",
        }
    }
}

/// Bawaan tanpa pilihan eksplisit: pengguna lama tetap ingat
/// terakhir, instalasi baru mulai tengah 50%.
fn default_open_mode(has_existing_data: bool) -> WindowOpenMode {
    if has_existing_data {
        WindowOpenMode::Remember
    } else {
        WindowOpenMode::Center50
    }
}

/// Tengah 50% area kerja: lebar dan tinggi separuh area,
/// posisi tengah. Minimum aman 900x600 menang bila area
/// mampu menampungnya, jadi layar kecil atau skala besar
/// dapat menghasilkan jendela lebih besar dari 50%.
/// Ukuran tidak pernah melewati area dikurangi margin 8px
/// tiap sisi, jadi taskbar tidak tertutup.
fn center50_geometry(area: WorkArea) -> (f64, f64, f64, f64) {
    let max_w = (area.width - 16.0).max(320.0);
    let max_h = (area.height - 16.0).max(240.0);
    let w = (area.width * 0.5).max(900.0_f64.min(max_w)).min(max_w);
    let h = (area.height * 0.5).max(600.0_f64.min(max_h)).min(max_h);
    (
        area.x + ((area.width - w) / 2.0).max(0.0),
        area.y + ((area.height - h) / 2.0).max(0.0),
        w,
        h,
    )
}

/// Geometri buka untuk satu mode: (x, y, lebar, tinggi,
/// maximized). Full adalah maximized normal, bukan
/// fullscreen; bounds normalnya tetap geometri tersimpan
/// yang dijepit, atau tengah 50% bila belum ada, supaya
/// restore mendarat di jendela yang masuk akal.
fn open_geometry(
    mode: WindowOpenMode,
    saved: Option<&WindowStateFile>,
    areas: &[WorkArea],
    primary: usize,
) -> (f64, f64, f64, f64, bool) {
    let primary_area = areas
        .get(primary)
        .or_else(|| areas.first())
        .copied()
        .unwrap_or(WorkArea { x: 0.0, y: 0.0, width: 1920.0, height: 1040.0 });
    match mode {
        WindowOpenMode::Center50 => {
            let (x, y, w, h) = center50_geometry(primary_area);
            (x, y, w, h, false)
        }
        WindowOpenMode::Full => {
            let (x, y, w, h) = match saved {
                Some(_) => clamp_window_geometry(saved, areas, primary),
                None => center50_geometry(primary_area),
            };
            (x, y, w, h, true)
        }
        WindowOpenMode::Remember => {
            let (x, y, w, h) = clamp_window_geometry(saved, areas, primary);
            (x, y, w, h, saved.map(|s| s.maximized).unwrap_or(false))
        }
    }
}

/// Perbaikan geometri sebelum window ditampilkan dari tray,
/// menu Buka, taskbar, atau peluncuran kedua. None berarti
/// geometri sehat dan tidak perlu disentuh. Di luar layar
/// atau irisan terlihat terlalu kecil jatuh ke tengah 50%
/// area utama. Irisan besar cukup dijepit masuk area dengan
/// ukuran dipertahankan sebisa mungkin.
fn repair_show_geometry(
    rect: (f64, f64, f64, f64),
    areas: &[WorkArea],
    primary: usize,
) -> Option<(f64, f64, f64, f64)> {
    let primary_area = areas.get(primary).or_else(|| areas.first()).copied()?;
    let (x, y, w, h) = rect;
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w < 200.0 || h < 200.0 {
        return Some(center50_geometry(primary_area));
    }
    let mut best: Option<(WorkArea, f64, f64)> = None;
    for area in areas {
        let ox = (x + w).min(area.x + area.width) - x.max(area.x);
        let oy = (y + h).min(area.y + area.height) - y.max(area.y);
        if ox > 0.0 && oy > 0.0 {
            let better = best
                .map(|(_, bw, bh)| ox * oy > bw * bh)
                .unwrap_or(true);
            if better {
                best = Some((*area, ox, oy));
            }
        }
    }
    let Some((area, ox, oy)) = best else {
        return Some(center50_geometry(primary_area));
    };
    if ox < 160.0 || oy < 80.0 {
        return Some(center50_geometry(primary_area));
    }
    let max_w = (area.width - 16.0).max(320.0);
    let max_h = (area.height - 16.0).max(240.0);
    let nw = w.min(max_w);
    let nh = h.min(max_h);
    let nx = x.clamp(area.x + 8.0, (area.x + area.width - nw - 8.0).max(area.x + 8.0));
    let ny = y.clamp(area.y + 8.0, (area.y + area.height - nh - 8.0).max(area.y + 8.0));
    if (nx - x).abs() <= 1.0 && (ny - y).abs() <= 1.0 && (nw - w).abs() <= 1.0 && (nh - h).abs() <= 1.0 {
        None
    } else {
        Some((nx, ny, nw, nh))
    }
}

/// Clamp saved geometry into a real work area. Pure, so the unit
/// tests cover the off-screen cases without a window.
///
/// Rules: pick the work area the saved rectangle overlaps most
/// (second monitor included). No overlap at all, or damaged numbers,
/// fall back to centre 50% of the primary area. Size is capped
/// to the area minus an 8px margin each side; the 900x600 minimum
/// only applies when the area can hold it, a small screen never gets
/// a window forced off its edges. Position is clamped so the whole
/// title bar, close button included, stays inside the area.
fn clamp_window_geometry(
    saved: Option<&WindowStateFile>,
    areas: &[WorkArea],
    primary: usize,
) -> (f64, f64, f64, f64) {
    let fallback_area = areas.get(primary).or_else(|| areas.first()).copied();
    let Some(primary_area) = fallback_area else {
        return (0.0, 0.0, 1280.0, 800.0);
    };
    let centred = |area: WorkArea, w: f64, h: f64| {
        let w = w.min((area.width - 16.0).max(320.0));
        let h = h.min((area.height - 16.0).max(240.0));
        (
            area.x + ((area.width - w) / 2.0).max(0.0),
            area.y + ((area.height - h) / 2.0).max(0.0),
            w,
            h,
        )
    };
    let Some(saved) = saved else {
        return center50_geometry(primary_area);
    };
    let (sx, sy) = (saved.x.unwrap_or(f64::NAN), saved.y.unwrap_or(f64::NAN));
    if !saved.width.is_finite()
        || !saved.height.is_finite()
        || saved.width < 300.0
        || saved.height < 200.0
        || saved.width > 10000.0
        || saved.height > 10000.0
    {
        return center50_geometry(primary_area);
    }
    if !sx.is_finite() || !sy.is_finite() {
        // Size without a position: keep the size, centre it.
        return centred(primary_area, saved.width, saved.height);
    }
    // The work area with the largest overlap wins; a saved rectangle
    // that touches no current monitor is stale (monitor unplugged,
    // resolution or scale changed) and falls back to centred.
    let mut best: Option<(WorkArea, f64)> = None;
    for area in areas {
        let ox = (sx + saved.width).min(area.x + area.width) - sx.max(area.x);
        let oy = (sy + saved.height).min(area.y + area.height) - sy.max(area.y);
        if ox > 0.0 && oy > 0.0 {
            let overlap = ox * oy;
            if best.map(|(_, b)| overlap > b).unwrap_or(true) {
                best = Some((*area, overlap));
            }
        }
    }
    let Some((area, _)) = best else {
        return center50_geometry(primary_area);
    };
    let max_w = (area.width - 16.0).max(320.0);
    let max_h = (area.height - 16.0).max(240.0);
    let w = saved.width.clamp(900.0_f64.min(max_w), max_w);
    let h = saved.height.clamp(600.0_f64.min(max_h), max_h);
    let x = sx.clamp(area.x + 8.0, (area.x + area.width - w - 8.0).max(area.x + 8.0));
    let y = sy.clamp(area.y + 8.0, (area.y + area.height - h - 8.0).max(area.y + 8.0));
    (x, y, w, h)
}

/// Logical work areas of every monitor plus the primary index.
/// Physical rects are divided by each monitor's own scale factor,
/// so a 150% laptop panel next to a 100% external monitor clamps in
/// the right units on both.
fn monitor_work_areas(app: &tauri::AppHandle) -> (Vec<WorkArea>, usize) {
    let monitors = app.available_monitors().unwrap_or_default();
    let primary_pos = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| (m.position().x, m.position().y));
    let mut primary = 0usize;
    let areas: Vec<WorkArea> = monitors
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if primary_pos == Some((m.position().x, m.position().y)) {
                primary = i;
            }
            let scale = if m.scale_factor() > 0.0 { m.scale_factor() } else { 1.0 };
            let wa = m.work_area();
            WorkArea {
                x: wa.position.x as f64 / scale,
                y: wa.position.y as f64 / scale,
                width: wa.size.width as f64 / scale,
                height: wa.size.height as f64 / scale,
            }
        })
        .collect();
    (areas, primary)
}

fn load_window_state(app: &tauri::AppHandle) -> Option<WindowStateFile> {
    let dir = app.path().app_data_dir().ok()?;
    let read = |name: &str| -> Option<WindowStateFile> {
        let bytes = read_capped_file(&dir.join(name), DATA_MAX_BYTES).ok()??;
        serde_json::from_slice(&bytes).ok()
    };
    // Angka rusak tidak ditolak di sini; clamp_window_geometry
    // memutuskan fallback aman di satu tempat.
    read("window-state.json").or_else(|| read("window-state.json.bak"))
}

fn read_config_value_opt(app: &tauri::AppHandle) -> Option<serde_json::Value> {
    let dir = app.path().app_data_dir().ok()?;
    read_config_file(&dir.join("config.json")).ok().flatten()
}

/// Mode buka tersimpan dari config.json, dibaca sebelum
/// window dibuat. Kembalikan (mode efektif, bawaan).
/// Pengguna lama dikenali dari window-state atau config
/// yang sudah ada; instalasi baru mulai tengah 50%.
fn saved_window_open_mode(
    app: &tauri::AppHandle,
    has_saved_state: bool,
) -> (WindowOpenMode, WindowOpenMode) {
    let config = read_config_value_opt(app);
    saved_window_open_mode_from(config.as_ref(), has_saved_state)
}
fn saved_window_open_mode_from(
    config: Option<&serde_json::Value>,
    has_saved_state: bool,
) -> (WindowOpenMode, WindowOpenMode) {
    let explicit = config.as_ref().and_then(|value| {
        WindowOpenMode::parse(value.get("data")?.get("sodium.windowOpenMode")?.as_str())
    });
    let default = default_open_mode(has_saved_state || config.is_some());
    (explicit.unwrap_or(default), default)
}

/// Mode buka efektif untuk Pengaturan: pilihan eksplisit di
/// config menang, selain itu bawaan yang diputuskan setup.
#[tauri::command]
fn window_open_mode(app: tauri::AppHandle, state: State<'_, AppState>) -> String {
    let explicit = read_config_value_opt(&app).and_then(|value| {
        WindowOpenMode::parse(value.get("data")?.get("sodium.windowOpenMode")?.as_str())
    });
    if let Some(mode) = explicit {
        return mode.as_str().to_string();
    }
    let captured = state.open_mode_default.lock().unwrap().clone();
    if !captured.is_empty() {
        return captured;
    }
    let has_saved_state = load_window_state(&app).is_some();
    saved_window_open_mode(&app, has_saved_state).0.as_str().to_string()
}

fn save_window_state(app: &tauri::AppHandle, window: &tauri::Window) {
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let saved = if maximized {
        // Bounds normal sebelumnya dipertahankan; hanya flag
        // yang berubah. Menyimpan persegi maximized sebagai
        // bounds normal membuat buka berikut raksasa.
        match load_window_state(app) {
            Some(prev) => WindowStateFile { maximized: true, ..prev },
            None => WindowStateFile {
                width: 1280.0,
                height: 800.0,
                x: None,
                y: None,
                maximized: true,
            },
        }
    } else {
        let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) else {
            return;
        };
        let scale = window.scale_factor().unwrap_or(1.0);
        let scale = if scale > 0.0 { scale } else { 1.0 };
        WindowStateFile {
            width: size.width as f64 / scale,
            height: size.height as f64 / scale,
            x: Some(pos.x as f64 / scale),
            y: Some(pos.y as f64 / scale),
            maximized: false,
        }
    };
    if let Ok(dir) = app.path().app_data_dir() {
        if let Ok(text) = serde_json::to_string(&saved) {
            let _ = write_atomic(&dir.join("window-state.json"), text.as_bytes(), true);
        }
    }
}

/// Caption buttons of the custom title bar. The UI owns the
/// buttons; Rust owns the window. Returns the maximized state
/// after the action so the icon can flip to restore (diagonal
/// B). Close goes through the normal CloseRequested path.
#[tauri::command]
fn window_control(state: State<'_, AppState>, action: String) -> bool {
    let Some(window) = state.main_window.lock().unwrap().clone() else {
        return false;
    };
    match action.as_str() {
        "minimize" => { let _ = window.minimize(); }
        "toggle-maximize" => {
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
        }
        "close" => { let _ = window.close(); }
        _ => {}
    }
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
fn window_is_maximized(state: State<'_, AppState>) -> bool {
    state.main_window.lock().unwrap().clone()
        .map(|w| w.is_maximized().unwrap_or(false)).unwrap_or(false)
}

/// Drag the window from an empty title-bar or brand area.
/// HTML caption buttons are not native caption buttons, so
/// the Windows 11 snap flyout on hover does not appear;
/// Win+arrow and drag-to-edge snapping stay with the OS.
#[tauri::command]
fn window_drag_start(state: State<'_, AppState>) {
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        let _ = window.start_dragging();
    }
}

/// Resize handles (Dev 0.27.14, varian B): invisible HTML
/// grips at three corners and the UI-open edges call this;
/// the OS owns the drag, minimum size, and snapping.
/// NorthEast is deliberately not accepted: the top-right
/// corner belongs to the close button. Maximized and
/// fullscreen windows refuse, unknown directions refuse.
#[tauri::command]
fn window_resize_start(state: State<'_, AppState>, direction: String) {
    use tauri_runtime::ResizeDirection;
    let dir = match direction.as_str() {
        "North" => ResizeDirection::North,
        "South" => ResizeDirection::South,
        "East" => ResizeDirection::East,
        "West" => ResizeDirection::West,
        "NorthWest" => ResizeDirection::NorthWest,
        "SouthEast" => ResizeDirection::SouthEast,
        "SouthWest" => ResizeDirection::SouthWest,
        _ => return,
    };
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        if window.is_maximized().unwrap_or(false)
            || window.is_fullscreen().unwrap_or(false)
        {
            return;
        }
        let _ = window.start_resize_dragging(dir);
    }
}

/// Bounds for the link popup: floating over the content area with a
/// margin on every side, below the top bar and the UI's link bar.
/// While a right-side drawer is open (v0.18.2) the popup shrinks by
/// the drawer's width, like the active service (v0.11.1): the popup
/// is a native webview above the UI webview, so at full width it
/// would cover the drawer. Position, height, and margins unchanged.
fn popup_bounds(window: &tauri::Window, drawer_open: bool, rail_w: f64, drawer_pref_w: f64) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let size = logical_inner_size(window);
    let x = rail_w + 24.0;
    let y = TOPBAR_H + LINKBAR_H + 16.0;
    let mut w = (size.width - x - 24.0 - RIGHT_RAIL_W).max(200.0);
    if drawer_open {
        w = (w - drawer_width(window, rail_w, drawer_pref_w)).max(200.0);
    }
    let h = (size.height - y - 24.0).max(200.0);
    (LogicalPosition::new(x, y), LogicalSize::new(w, h))
}

/// Create one service webview (not yet shown): its own profile
/// folder, link clicks diverted to the popup, downloads handled,
/// title changes forwarded as unread counts.
fn create_service_webview(
    app: &tauri::AppHandle,
    state: &AppState,
    window: &tauri::Window,
    id: &str,
    url: &str,
    role: InitialRole,
) -> Result<(), String> {
    let label = label_for(id);
    // Bump this id's profile generation BEFORE its folder is
    // (re)created (v0.16.3): a profile-delete retry still
    // running from an earlier close_service of the same id
    // sees the generation move and abandons its loop instead
    // of deleting this new incarnation's folder mid-flight.
    {
        let mut gen = state.profile_gen.lock().unwrap();
        *gen.entry(id.to_string()).or_insert(0) += 1;
    }
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("profiles")
        .join(id);
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let parsed = tauri::Url::parse(url).map_err(|e| e.to_string())?;
    // Links that ask for a new window (target=_blank, window.open)
    // would be silently dropped by WebView2. Deny the window and
    // tell the UI instead: it shows the link popup over the service.
    let app_for_links = app.clone();
    let app_for_title = app.clone();
    let app_for_perm = app.clone();
    let id_for_title = id.to_string();
    let id_for_perm = id.to_string();
    let id_for_links = id.to_string();
    let mut load_incarnation_slot =
        std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let mut builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed.clone()))
        .data_directory(data_dir)
        // Tauri's own drop handler replaces WebView2's on Windows,
        // so dropped files would never reach the page (no attaching
        // files in WhatsApp). Disabling it lets the page handle drops.
        .disable_drag_drop_handler()
        // Loading-bar safety net (v0.19.1): the builder hook
        // is registered before navigation starts, so it
        // cannot miss the initial load the way the COM
        // watchers attached after add_child can. It only
        // ever lifts/closes the id-less initial state; once
        // the COM watcher adopts a NavigationId, its
        // NavigationCompleted is the authority. The
        // incarnation is filled in below, before add_child.
        .on_page_load({
            let app_for_load = app.clone();
            let id_for_load = id.to_string();
            let incarnation_slot = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
            load_incarnation_slot = incarnation_slot.clone();
            move |_wv, payload| {
                let incarnation =
                    incarnation_slot.load(std::sync::atomic::Ordering::SeqCst);
                if incarnation == 0 {
                    return;
                }
                let event = match payload.event() {
                    PageLoadEvent::Started => LoadEvent::PageStarted,
                    PageLoadEvent::Finished => LoadEvent::PageFinished,
                };
                apply_load_event(&app_for_load, &id_for_load, incarnation, event);
            }
        })
        .on_new_window(move |u, _features| {
            let _ = app_for_links.emit_to(UI_LABEL, "link-clicked", (id_for_links.clone(), u.to_string()));
            NewWindowResponse::Deny
        })
        .on_download(make_download_handler(
            app.clone(),
            state.download_dir.clone(),
            id.to_string(),
        ))
        .on_document_title_changed(move |_wv, title| {
            let count = parse_unread(&title);
            let _ = app_for_title.emit_to(
                UI_LABEL,
                "unread-changed",
                (id_for_title.clone(), count),
            );
        })
        // Notification permission is answered HERE, on the service
        // webview itself. The app-level handler on the Builder does
        // not reach webviews created at runtime, so service pages
        // were silently denied by WebView2's unanswered-request
        // default (Shopee Seller Chat showed a "browser is blocking
        // notifications" banner). The per-service policy comes from
        // AppState (UI setting, see set_service_notif); no entry
        // means "allow", the historical intent. Microphone and
        // camera requests (v0.8.8) are answered the same way from
        // the media policy (see set_service_media): before this,
        // they fell through to the Default arm and WebView2 denied
        // them silently, so calls could never get the mic/camera.
        .on_permission_request(move |_, kind| match kind {
            PermissionKind::Notifications => {
                let state = app_for_perm.state::<AppState>();
                // Mode Senyap (v0.13.0): the global override is
                // checked BEFORE the per-service policy and wins
                // over it; the policy map itself is never written
                // by the mute, so ending the mute restores the
                // exact previous answers.
                if *state.global_mute.lock().unwrap() {
                    return PermissionResponse::Deny;
                }
                let policy = state.notif_policy.lock().unwrap();
                match policy.get(&id_for_perm).map(String::as_str) {
                    Some("default") => PermissionResponse::Default,
                    Some("deny") => PermissionResponse::Deny,
                    _ => PermissionResponse::Allow,
                }
            }
            PermissionKind::Microphone | PermissionKind::Camera => {
                let state = app_for_perm.state::<AppState>();
                let policy = state.media_policy.lock().unwrap();
                media_permission_response(
                    policy.get(&id_for_perm).map(String::as_str),
                    true,
                )
            }
            _ => PermissionResponse::Default,
        });
    // Bridge (v0.10.0): every service page gets the shared
    // bridge script as an initialization script (main frame).
    // It reports page notifications and a liveness hello back
    // over WebView2 WebMessage; the receiving end is attached
    // right after the webview is created (see attach_bridge).
    //
    // YouTube services with the adblock on get the adblock
    // script too — CONCATENATED behind the bridge script in
    // ONE initialization_script call (v0.10.1). v0.10.0 made
    // two separate calls; if repeated calls replace rather
    // than append in the locked Tauri/wry version, the second
    // call would silently wipe the first script. One call
    // removes the question whatever the semantics are. Bridge
    // first, adblock after, separated by a newline and a stray
    // semicolon so the two files can never fuse into one
    // statement. Webviews that are already alive are not
    // touched — the scripts apply from the next time the
    // service is created.
    let mut init_script = String::from(BRIDGE_SCRIPT);
    if *state.adblock_enabled.lock().unwrap() {
        if let Some(host) = parsed.host_str() {
            if is_youtube_host(host) {
                let script = state.adblock_script.lock().unwrap().clone();
                if !script.is_empty() {
                    init_script.push_str("\n;\n");
                    init_script.push_str(&script);
                }
            }
        }
    }
    builder = builder.initialization_script(init_script);
    // Geometry + loading bar (v0.19.1): the initial load
    // state exists BEFORE add_child (its NavigationStarting
    // may fire before any watcher attaches), and the
    // webview is created parked at its role's final size,
    // so the first frame the user sees already has final
    // bounds; the caller applies zoom while it is still
    // parked, then layout only moves it into place.
    let create_started = Instant::now();
    let incarnation = begin_load_state(app, state, id, url);
    load_incarnation_slot.store(incarnation, std::sync::atomic::Ordering::SeqCst);
    let size = initial_service_size(state, window, role);
    let wv = match window.add_child(
        builder,
        LogicalPosition::new(PARK_POS, PARK_POS),
        size,
    ) {
        Ok(wv) => wv,
        Err(e) => {
            clear_load_state(app, state, id, Some(incarnation));
            return Err(e.to_string());
        }
    };
    // Zoom while still parked, before any layout can move
    // the webview on screen at the wrong scale. Callers
    // used to do this after creation; doing it here covers
    // every creation path (switch, companion, hidden
    // start, crash recreate) in one place.
    let z = state.zoom.lock().unwrap().get(id).copied().unwrap_or(1.0);
    let _ = wv.set_zoom(z);
    attach_bridge(app, &wv, id);
    // Crash/nav watchers (v0.18.3): ProcessFailed recovery and
    // the history/source reports behind the topbar buttons.
    // The creation URL is remembered first, so a browser-
    // process crash can recreate this webview as-is.
    state
        .service_urls
        .lock()
        .unwrap()
        .insert(id.to_string(), url.to_string());
    attach_service_watchers(app, &wv, id, incarnation);
    // Download observer (v0.14.0): progress for this
    // webview's downloads, through the same with_webview
    // channel as the bridge — see attach_download_observer
    // for the observe-only discipline.
    attach_download_observer(app, &wv, id, Some(incarnation));
    startup_log_metric(
        match role {
            InitialRole::Main => "webview_create_active_ms",
            InitialRole::Companion => "webview_create_companion_ms",
            InitialRole::Parked => "webview_create_hidden_ms",
        },
        create_started.elapsed().as_millis() as u64,
    );
    Ok(())
}

/// Attach the receiving end of the bridge (v0.10.0) to
/// one service webview.
///
/// The bridge channel is WebView2's own host messaging: the
/// page calls `window.chrome.webview.postMessage(json)` and the
/// host hears it as the CoreWebView2 `WebMessageReceived`
/// event. The controller comes from Tauri's `with_webview`
/// (`PlatformWebview::controller()`); the handler registration
/// mirrors the one wry itself uses for Tauri's IPC, and the two
/// coexist — WebView2 events are multi-subscriber, and our
/// parser ignores everything that is not a bridge report
/// (Tauri's IPC strings included). The alternatives were
/// weighed and rejected (BLUEPRINT seksi 16): a Tauri remote
/// capability would hand arbitrary user-chosen origins an
/// invoke surface, and a localhost bridge adds a listening
/// server plus token distribution for no gain.
///
/// Security: a page message is untrusted input. It can only
/// ever be DATA for handle_bridge_message — no message shape
/// reaches a command, a shell, or an eval.
///
/// v0.10.1 hardening: v0.10.0 swallowed every failure on this
/// path (the with_webview result, a CoreWebView2 error, the
/// registration result), so a dead registration was silent
/// and permanent — one of the two suspects for Agung's
/// "no media detected at all" test. Now the handler counts
/// RAW contact before anything else.
///
/// v0.14.1 — the mark is CLAIMED synchronously, before the
/// closure is queued, and released inside the closure when
/// registration actually fails, so ensure_bridge_attached
/// can still retry a failed registration. The v0.10.1
/// version marked the label inside the closure, after
/// registration returned Ok — but with_webview only QUEUES
/// the closure on the event loop (tauri-runtime-wry's
/// with_webview is a send_user_message), and the show paths
/// call ensure_bridge_attached synchronously right after
/// create_service_webview. They always saw an empty set and
/// attached a second handler; WebMessageReceived is
/// multi-subscriber, so every bridge report was delivered
/// twice and every notification recorded twice (Agung's
/// duplicate-panel report, 29 Nov 2026). The up-front claim
/// makes registration exactly-once however the calls
/// interleave.
#[cfg(target_os = "windows")]
fn attach_bridge(app: &tauri::AppHandle, wv: &tauri::Webview, id: &str) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
    use webview2_com::{take_pwstr, WebMessageReceivedEventHandler};
    use windows::core::PWSTR;

    let app = app.clone();
    let id = id.to_string();
    // Claim the label before queueing anything (v0.14.1,
    // see the doc comment): a label already claimed is
    // never attached twice, however the callers interleave.
    {
        let state = app.state::<AppState>();
        if !state
            .bridge_attached
            .lock()
            .unwrap()
            .insert(label_for(&id))
        {
            return;
        }
    }
    let _ = wv.with_webview(move |platform| {
        let controller = platform.controller();
        let core: ICoreWebView2 = match unsafe { controller.CoreWebView2() } {
            Ok(c) => c,
            Err(_) => {
                // Release the claim so the show paths can
                // retry instead of leaving the bridge dead.
                let state = app.state::<AppState>();
                state
                    .bridge_attached
                    .lock()
                    .unwrap()
                    .remove(&label_for(&id));
                return;
            }
        };
        let label = label_for(&id);
        let handler_app = app.clone();
        let handler_id = id.clone();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
            // Liveness before everything (v0.10.1): count the
            // RAW callback — before the message is extracted,
            // let alone parsed. The count measures whether the
            // channel itself is alive.
            {
                let state = handler_app.state::<AppState>();
                let mut contacts = state.bridge_contacts.lock().unwrap();
                let contact = contacts.entry(handler_id.clone()).or_default();
                contact.count += 1;
                contact.last_ms = unix_ms();
            }
            let Some(args) = args else {
                return Ok(());
            };
            let mut raw = PWSTR::null();
            if unsafe { args.TryGetWebMessageAsString(&mut raw) }.is_err() {
                // Not a string message (an object post): not a
                // bridge report — our script always posts a
                // JSON string.
                return Ok(());
            }
            let text = take_pwstr(raw);
            handle_bridge_message(&handler_app, &handler_id, &text);
            Ok(())
        }));
        // Native notification recording (v0.19.5 proof,
        // sole door since v0.19.6): listen to
        // NotificationReceived and record what the browser
        // layer sees, including service worker
        // notifications the page hook cannot reach. Field
        // proof showed native catches everything and the
        // hook only a subset, so the hook report no longer
        // records. The event is never marked handled, so
        // the toast and its click behave exactly as
        // before.
        {
            use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_24;
            use webview2_com::NotificationReceivedEventHandler;
            use windows::core::Interface;
            if let Ok(core24) = core.cast::<ICoreWebView2_24>() {
                let native_app = app.clone();
                let native_id = id.clone();
                let native_handler =
                    NotificationReceivedEventHandler::create(Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let Ok(notif) = (unsafe { args.Notification() }) else {
                            return Ok(());
                        };
                        let read = |get: &dyn Fn(&mut PWSTR) -> windows::core::Result<()>| {
                            let mut raw = PWSTR::null();
                            if get(&mut raw).is_err() {
                                return String::new();
                            }
                            take_pwstr(raw)
                        };
                        let clamp = |text: String, max: usize| {
                            text.chars().take(max).collect::<String>()
                        };
                        let quiet = {
                            let state = native_app.state::<AppState>();
                            *state.global_mute.lock().unwrap()
                                || *state.app_locked.lock().unwrap()
                        };
                        // Quiet/locked: do not even read title,
                        // body or tag into the store. Metadata
                        // is service, time and count only.
                        let (title, body, tag) = if quiet {
                            (String::new(), String::new(), String::new())
                        } else {
                            (
                                clamp(read(&|p| unsafe { notif.Title(p) }), 300),
                                clamp(read(&|p| unsafe { notif.Body(p) }), 1000),
                                clamp(read(&|p| unsafe { notif.Tag(p) }), 200),
                            )
                        };
                        static NOTIF_SEQ: std::sync::atomic::AtomicU64 =
                            std::sync::atomic::AtomicU64::new(1);
                        let at_ms = unix_ms();
                        let seq = NOTIF_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let mut note = PageNotification {
                            id: format!("{}-{}-{}", native_id, at_ms, seq),
                            service_id: native_id.clone(),
                            title,
                            body,
                            at_ms,
                            tag,
                            group_key: String::new(),
                            group_name: String::new(),
                            read: false,
                            quiet,
                            source: "native".to_string(),
                        };
                        normalize_notification(&mut note);
                        let outcome = {
                            let state = native_app.state::<AppState>();
                            let mut list = state.page_notifications.lock().unwrap();
                            let outcome = record_notification(&mut list, note.clone());
                            prune_notifications(&mut list, at_ms);
                            outcome
                        };
                        match outcome {
                            NotifRecord::Added => {
                                let _ = native_app.emit_to(UI_LABEL, "notif-added", note);
                                schedule_persist_notifications(&native_app);
                            }
                            NotifRecord::Dropped => {}
                        }
                        Ok(())
                    }));
                let mut native_token = Default::default();
                let _ = unsafe { core24.add_NotificationReceived(&native_handler, &mut native_token) };
            }
        }
        let mut token = Default::default();
        if unsafe { core.add_WebMessageReceived(&handler, &mut token) }.is_err() {
            // Registration failed: release the v0.14.1 claim
            // so ensure_bridge_attached can retry on the
            // next show (the retry insurance itself is
            // v0.10.1).
            let state = app.state::<AppState>();
            state.bridge_attached.lock().unwrap().remove(&label);
        }
    });
}

/// Sodium ships for Windows only; anywhere else the bridge is
/// simply absent and pages cannot report notifications.
#[cfg(not(target_os = "windows"))]
fn attach_bridge(_app: &tauri::AppHandle, _wv: &tauri::Webview, _id: &str) {}

/// Re-attach insurance (v0.10.1): paths that SHOW a service
/// call this so a live webview whose handler registration
/// failed silently at creation time gets a second chance,
/// instead of a bridge that stays dead for the webview's
/// whole life. bridge_attached is the guard against double
/// registration: a label already in the set is never
/// attached twice.
fn ensure_bridge_attached(app: &tauri::AppHandle, state: &AppState, id: &str) {
    let label = label_for(id);
    if state.bridge_attached.lock().unwrap().contains(&label) {
        return;
    }
    if let Some(wv) = app.get_webview(&label) {
        attach_bridge(app, &wv, id);
    }
}

/// Drop one webview's download-observer state (v0.14.0):
/// its registration mark (so a re-created webview is
/// observed again) and every tracked operation that came
/// from it (their handles aim at a webview that no longer
/// exists). Called everywhere a webview is destroyed —
/// eviction, close_service, close_webview, popup close —
/// next to clear_bridge_state.
///
/// The UI hears about every dropped entry first
/// (v0.16.1, "download-orphaned"): a dropped operation can
/// never report again, so without the event the drawer's
/// row would sit on "downloading" forever, its Jeda /
/// Batal aimed at an id Rust no longer holds — exactly
/// the frozen-popup-download bug this event exists to
/// prevent.
fn clear_download_state(app: &tauri::AppHandle, state: &AppState, label: &str, source: &str) {
    state.dl_observed.lock().unwrap().remove(label);
    let dropped: Vec<String> = {
        let map = state.dl_ops.lock().unwrap();
        map.iter()
            .filter(|(_, e)| e.source == source)
            .map(|(id, _)| id.clone())
            .collect()
    };
    for id in &dropped {
        let _ = app.emit_to(UI_LABEL, "download-orphaned", id.clone());
    }
    if !dropped.is_empty() {
        state
            .dl_ops
            .lock()
            .unwrap()
            .retain(|_, e| e.source != source);
    }
}

/// Attach the download observer (v0.14.0) to one webview
/// that carries the Tauri download handler (services, the
/// link popup, the UI webview itself).
///
/// Tauri's DownloadEvent knows only start and finish — no
/// progress exists anywhere in the Tauri/wry layer — so,
/// exactly like the bridge, this goes one level down: the
/// CoreWebView2 behind `with_webview` is cast to
/// ICoreWebView2_4, which owns add_DownloadStarting, and
/// every DownloadOperation gets BytesReceivedChanged +
/// StateChanged subscriptions feeding the downloads drawer.
///
/// THE OBSERVER ONLY OBSERVES. wry registers its own
/// DownloadStarting handler for the Save As flow and alone
/// decides the final path through SetResultFilePath /
/// SetHandled / SetCancel on the event args. COM events are
/// multi-subscriber but the call order between subscribers
/// is not guaranteed, so this handler must NEVER call those
/// three methods — the moment it writes, whose write lands
/// last becomes a race. The authoritative final path keeps
/// arriving through the existing Tauri download-finished
/// event; the observer reads ResultFilePath off the
/// operation only to label its own progress rows.
#[cfg(target_os = "windows")]
fn attach_download_observer(
    app: &tauri::AppHandle,
    wv: &tauri::Webview,
    source: &str,
    incarnation: Option<u64>,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2_4};
    use webview2_com::DownloadStartingEventHandler;
    use windows::core::Interface;

    let label = wv.label().to_string();
    {
        let state = app.state::<AppState>();
        if !state.dl_observed.lock().unwrap().insert(label.clone()) {
            return; // already observed
        }
    }
    let app = app.clone();
    let source = source.to_string();
    let _ = wv.with_webview(move |platform| {
        let controller = platform.controller();
        let core: ICoreWebView2 = match unsafe { controller.CoreWebView2() } {
            Ok(c) => c,
            Err(_) => {
                let state = app.state::<AppState>();
                state.dl_observed.lock().unwrap().remove(&label);
                return;
            }
        };
        let core4: ICoreWebView2_4 = match core.cast() {
            Ok(c) => c,
            Err(_) => {
                let state = app.state::<AppState>();
                state.dl_observed.lock().unwrap().remove(&label);
                return;
            }
        };
        let handler_app = app.clone();
        let handler_source = source.clone();
        let handler = DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let op = unsafe { args.DownloadOperation() }?;
            // Loading-bar correlation (v0.19.1): a download
            // that replaced a navigation must not leave the
            // bar hanging. DownloadStarting carries no
            // NavigationId, so the operation URI is matched
            // against the navigation URI in load_transition.
            // Observe-only still: nothing is written back.
            if let Some(incarnation) = incarnation {
                use webview2_com::take_pwstr;
                use windows::core::PWSTR;
                let mut raw = PWSTR::null();
                if unsafe { op.Uri(&mut raw) }.is_ok() {
                    let uri = take_pwstr(raw);
                    apply_load_event(
                        &handler_app,
                        &handler_source,
                        incarnation,
                        LoadEvent::Download { uri },
                    );
                }
            }
            register_download(&handler_app, &handler_source, op);
            Ok(())
        }));
        let mut token = Default::default();
        if unsafe { core4.add_DownloadStarting(&handler, &mut token) }.is_err() {
            // Registration failed: unmark, so a later attach
            // (or the webview's re-creation) can retry instead
            // of leaving the observer silently dead.
            let state = app.state::<AppState>();
            state.dl_observed.lock().unwrap().remove(&label);
        }
    });
}

/// Sodium ships for Windows only; anywhere else there is
/// simply no download observer and the drawer keeps the
/// start/finish behaviour it had before v0.14.0.
#[cfg(not(target_os = "windows"))]
fn attach_download_observer(
    _app: &tauri::AppHandle,
    _wv: &tauri::Webview,
    _source: &str,
    _incarnation: Option<u64>,
) {}

/// Drop one webview's crash/nav watcher state (v0.18.3): the
/// registration claim, the crashed mark, and the budget record
/// go with the webview, so a re-created webview is watched
/// again and starts with a full recovery budget. The UI hears
/// "service-recovered" when a marked service disappears this
/// way (eviction, Bebaskan RAM, disable), so its rail marker
/// and recovery panel never outlive the webview.
fn clear_crash_state(app: &tauri::AppHandle, state: &AppState, id: &str) {
    let label = label_for(id);
    state.watchers_attached.lock().unwrap().remove(&label);
    state
        .watcher_claims
        .lock()
        .unwrap()
        .retain(|claim| !claim.starts_with(&format!("{label}#")));
    // The loading bar dies with the webview too (v0.19.1),
    // on every path that already funnels through here:
    // eviction, disable, delete, Bebaskan RAM, recreate.
    clear_load_state(app, state, id, None);
    let was_crashed = state.crashed.lock().unwrap().remove(&label);
    state.crash_state.lock().unwrap().remove(id);
    if was_crashed {
        let _ = app.emit_to(UI_LABEL, "service-recovered", id.to_string());
    }
}

/// Run one layout pass if the main window exists yet.
fn layout_now(app: &tauri::AppHandle, state: &AppState) {
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(app, state, &window);
    }
}

/// Mark a service crashed: layout parks its native webview and
/// the UI shows the recovery panel (active/companion) or the
/// rail marker (background). No toast either way — a
/// background crash waits quietly, per Agung's decision.
fn mark_crashed(app: &tauri::AppHandle, state: &AppState, id: &str, kind: &str) {
    state.crashed.lock().unwrap().insert(label_for(id));
    let _ = app.emit_to(UI_LABEL, "service-crashed", (id.to_string(), kind.to_string()));
    layout_now(app, state);
}

/// Read the honest navigation state off a CoreWebView2 and
/// report it to the UI (v0.18.3): CanGoBack / CanGoForward /
/// Source are WebView2's own truth, including single-page-app
/// navigations Source follows. A failed read reports nothing —
/// the buttons keep their last honest state instead of
/// flickering to a guessed one.
#[cfg(target_os = "windows")]
fn emit_nav_state(
    app: &tauri::AppHandle,
    id: &str,
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
) {
    use webview2_com::take_pwstr;
    use windows::core::{BOOL, PWSTR};
    let mut back = BOOL::default();
    let mut fwd = BOOL::default();
    let mut raw = PWSTR::null();
    let ok = unsafe { core.CanGoBack(&mut back) }.is_ok()
        && unsafe { core.CanGoForward(&mut fwd) }.is_ok()
        && unsafe { core.Source(&mut raw) }.is_ok();
    if !ok {
        return;
    }
    let url = take_pwstr(raw);
    let _ = app.emit_to(
        UI_LABEL,
        "nav-state",
        (id.to_string(), back.as_bool(), fwd.as_bool(), url),
    );
}

/// Claim one watcher handler slot (v0.19.1): true when
/// this call owns the registration. Claims are taken
/// synchronously, before the with_webview closure is
/// queued, exactly like the label claims before them.
fn claim_watcher(state: &AppState, label: &str, handler: &str) -> bool {
    state
        .watcher_claims
        .lock()
        .unwrap()
        .insert(format!("{label}#{handler}"))
}

/// Release one handler slot after a failed registration,
/// so a later attach retries only what is missing.
fn release_watcher(state: &AppState, label: &str, handler: &str) {
    state
        .watcher_claims
        .lock()
        .unwrap()
        .remove(&format!("{label}#{handler}"));
}

/// Attach the navigation-stage watchers behind the loading
/// bar (v0.19.1) to one CoreWebView2: NavigationStarting,
/// ContentLoading, DOMContentLoaded (on ICoreWebView2_2;
/// a failed cast only loses the DOM stage, never the
/// bar), and NavigationCompleted. Each handler claims its
/// own slot, reads its args, and feeds load_transition;
/// none of them writes back (no SetCancel, ever), so
/// navigation behaviour is untouched. SourceChanged and
/// HistoryChanged deliberately do NOT feed the bar: SPA
/// route changes are not document loads.
#[cfg(target_os = "windows")]
fn attach_load_watchers(
    app: &tauri::AppHandle,
    core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2,
    label: &str,
    id: &str,
    incarnation: u64,
) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_2;
    use webview2_com::{
        take_pwstr, ContentLoadingEventHandler, DOMContentLoadedEventHandler,
        NavigationCompletedEventHandler, NavigationStartingEventHandler,
    };
    use windows::core::{Interface, BOOL, PWSTR};

    let state = app.state::<AppState>();
    let mut ok = true;
    if claim_watcher(&state, label, "nav-starting") {
        let handler_app = app.clone();
        let handler_id = id.to_string();
        let handler = NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut navigation_id = 0u64;
            let mut redirected = BOOL::default();
            let mut raw = PWSTR::null();
            if unsafe { args.NavigationId(&mut navigation_id) }.is_ok()
                && unsafe { args.IsRedirected(&mut redirected) }.is_ok()
                && unsafe { args.Uri(&mut raw) }.is_ok()
            {
                let uri = take_pwstr(raw);
                apply_load_event(
                    &handler_app,
                    &handler_id,
                    incarnation,
                    LoadEvent::Starting {
                        navigation_id,
                        uri,
                        redirected: redirected.as_bool(),
                    },
                );
            }
            Ok(())
        }));
        let mut token = Default::default();
        if unsafe { core.add_NavigationStarting(&handler, &mut token) }.is_err() {
            release_watcher(&state, label, "nav-starting");
            ok = false;
        }
    }
    if claim_watcher(&state, label, "content-loading") {
        let handler_app = app.clone();
        let handler_id = id.to_string();
        let handler = ContentLoadingEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut navigation_id = 0u64;
            if unsafe { args.NavigationId(&mut navigation_id) }.is_ok() {
                apply_load_event(
                    &handler_app,
                    &handler_id,
                    incarnation,
                    LoadEvent::Content { navigation_id },
                );
            }
            Ok(())
        }));
        let mut token = Default::default();
        if unsafe { core.add_ContentLoading(&handler, &mut token) }.is_err() {
            release_watcher(&state, label, "content-loading");
            ok = false;
        }
    }
    if claim_watcher(&state, label, "dom-loaded") {
        let registered = match core.cast::<ICoreWebView2_2>() {
            Ok(core2) => {
                let handler_app = app.clone();
                let handler_id = id.to_string();
                let handler =
                    DOMContentLoadedEventHandler::create(Box::new(move |_sender, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let mut navigation_id = 0u64;
                        if unsafe { args.NavigationId(&mut navigation_id) }.is_ok() {
                            apply_load_event(
                                &handler_app,
                                &handler_id,
                                incarnation,
                                LoadEvent::Dom { navigation_id },
                            );
                        }
                        Ok(())
                    }));
                let mut token = Default::default();
                unsafe { core2.add_DOMContentLoaded(&handler, &mut token) }.is_ok()
            }
            Err(_) => false,
        };
        if !registered {
            // An old runtime without ICoreWebView2_2 simply
            // never reports the DOM stage; the bar runs
            // content -> done. The claim is released so a
            // recreated webview retries the cast.
            release_watcher(&state, label, "dom-loaded");
        }
    }
    if claim_watcher(&state, label, "nav-completed") {
        let handler_app = app.clone();
        let handler_id = id.to_string();
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let mut navigation_id = 0u64;
            let mut success = BOOL::default();
            if unsafe { args.NavigationId(&mut navigation_id) }.is_ok()
                && unsafe { args.IsSuccess(&mut success) }.is_ok()
            {
                apply_load_event(
                    &handler_app,
                    &handler_id,
                    incarnation,
                    LoadEvent::Completed {
                        navigation_id,
                        success: success.as_bool(),
                    },
                );
            }
            Ok(())
        }));
        let mut token = Default::default();
        if unsafe { core.add_NavigationCompleted(&handler, &mut token) }.is_err() {
            release_watcher(&state, label, "nav-completed");
            ok = false;
        }
    }
    ok
}

/// Attach the crash/nav watchers (v0.18.3) plus the
/// loading-bar navigation watchers (v0.19.1) to one
/// service webview: ProcessFailed for recovery,
/// HistoryChanged and SourceChanged for the topbar
/// buttons, and the four navigation stages for the bar.
/// Exactly-once discipline: the label is claimed before
/// the with_webview closure is queued, each handler
/// claims its own slot inside it, and the label claim is
/// released when any registration fails so a later
/// creation retries only the missing handlers.
#[cfg(target_os = "windows")]
fn attach_service_watchers(
    app: &tauri::AppHandle,
    wv: &tauri::Webview,
    id: &str,
    incarnation: u64,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, COREWEBVIEW2_PROCESS_FAILED_KIND,
    };
    use webview2_com::{
        HistoryChangedEventHandler, ProcessFailedEventHandler, SourceChangedEventHandler,
    };

    let label = label_for(id);
    {
        let state = app.state::<AppState>();
        if !state.watchers_attached.lock().unwrap().insert(label.clone()) {
            return;
        }
    }
    let app = app.clone();
    let id = id.to_string();
    let _ = wv.with_webview(move |platform| {
        let release = |app: &tauri::AppHandle| {
            let state = app.state::<AppState>();
            state.watchers_attached.lock().unwrap().remove(&label);
        };
        // A closure queued by a webview that has since been
        // destroyed and recreated must not register its
        // (stale-incarnation) handlers or steal the new
        // webview's claims.
        {
            let state = app.state::<AppState>();
            if load_incarnation(&state, &id) != Some(incarnation) {
                return;
            }
        }
        let controller = platform.controller();
        let core: ICoreWebView2 = match unsafe { controller.CoreWebView2() } {
            Ok(c) => c,
            Err(_) => {
                release(&app);
                return;
            }
        };
        let state = app.state::<AppState>();
        let mut ok = true;
        if claim_watcher(&state, &label, "process-failed") {
            let handler_app = app.clone();
            let handler_id = id.clone();
            let handler = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if unsafe { args.ProcessFailedKind(&mut kind) }.is_ok() {
                    handle_process_failed(&handler_app, &handler_id, kind.0);
                }
                Ok(())
            }));
            let mut token = Default::default();
            if unsafe { core.add_ProcessFailed(&handler, &mut token) }.is_err() {
                release_watcher(&state, &label, "process-failed");
                ok = false;
            }
        }
        if claim_watcher(&state, &label, "history-changed") {
            let handler_app = app.clone();
            let handler_id = id.clone();
            let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(core) = sender {
                    emit_nav_state(&handler_app, &handler_id, &core);
                }
                Ok(())
            }));
            let mut token = Default::default();
            if unsafe { core.add_HistoryChanged(&handler, &mut token) }.is_err() {
                release_watcher(&state, &label, "history-changed");
                ok = false;
            }
        }
        if claim_watcher(&state, &label, "source-changed") {
            let handler_app = app.clone();
            let handler_id = id.clone();
            let handler = SourceChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(core) = sender {
                    emit_nav_state(&handler_app, &handler_id, &core);
                }
                Ok(())
            }));
            let mut token = Default::default();
            if unsafe { core.add_SourceChanged(&handler, &mut token) }.is_err() {
                release_watcher(&state, &label, "source-changed");
                ok = false;
            }
        }
        if !attach_load_watchers(&app, &core, &label, &id, incarnation) {
            ok = false;
        }
        if !ok {
            release(&app);
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn attach_service_watchers(
    _app: &tauri::AppHandle,
    _wv: &tauri::Webview,
    _id: &str,
    _incarnation: u64,
) {
}

/// Attach only the loading-bar navigation watchers to the
/// link popup (v0.19.1; the popup joined the bar by
/// Agung's decision). No crash/nav watching: the popup
/// can still be closed and reopened from the same link.
/// Claims live under the popup label and are cleared when
/// the popup webview is really destroyed, including the
/// deferred-download close.
#[cfg(target_os = "windows")]
fn attach_popup_watchers(app: &tauri::AppHandle, wv: &tauri::Webview, incarnation: u64) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;

    {
        let state = app.state::<AppState>();
        if !state
            .watchers_attached
            .lock()
            .unwrap()
            .insert(POPUP_LABEL.to_string())
        {
            return;
        }
    }
    let app = app.clone();
    let _ = wv.with_webview(move |platform| {
        {
            let state = app.state::<AppState>();
            if load_incarnation(&state, POPUP_LABEL) != Some(incarnation) {
                return;
            }
        }
        let controller = platform.controller();
        let core: ICoreWebView2 = match unsafe { controller.CoreWebView2() } {
            Ok(c) => c,
            Err(_) => {
                let state = app.state::<AppState>();
                state.watchers_attached.lock().unwrap().remove(POPUP_LABEL);
                return;
            }
        };
        if !attach_load_watchers(&app, &core, POPUP_LABEL, POPUP_LABEL, incarnation) {
            let state = app.state::<AppState>();
            state.watchers_attached.lock().unwrap().remove(POPUP_LABEL);
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn attach_popup_watchers(_app: &tauri::AppHandle, _wv: &tauri::Webview, _incarnation: u64) {}

/// Drop the popup's load state and watcher claims when its
/// webview is really destroyed (v0.19.1). A deferred close
/// (download in flight) keeps both until settle_popup_close
/// destroys the webview for real.
fn clear_popup_load_state(app: &tauri::AppHandle, state: &AppState) {
    state.watchers_attached.lock().unwrap().remove(POPUP_LABEL);
    state
        .watcher_claims
        .lock()
        .unwrap()
        .retain(|claim| !claim.starts_with(&format!("{POPUP_LABEL}#")));
    clear_load_state(app, state, POPUP_LABEL, None);
}

/// Recreate one service's webview in place (v0.18.3): same id,
/// same creation URL, same profile folder, so the login
/// session survives a browser-process crash. The active /
/// companion slots and the MRU position destroy_webview
/// clears are restored around the recreation, so layout and
/// the next eviction see the service exactly where it was.
/// Caller holds the lifecycle lock.
fn recreate_service_webview(
    app: &tauri::AppHandle,
    state: &AppState,
    id: &str,
) -> Result<(), String> {
    let label = label_for(id);
    let url = state
        .service_urls
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or("service url unknown")?;
    let was_active = state.active.lock().unwrap().as_deref() == Some(label.as_str());
    let was_companion = state.companion.lock().unwrap().as_deref() == Some(label.as_str());
    let mru_index = state
        .alive_mru
        .lock()
        .unwrap()
        .iter()
        .position(|l| l == &label);
    destroy_webview(app, state, id);
    let window = state
        .main_window
        .lock()
        .unwrap()
        .clone()
        .ok_or("main window missing")?;
    let role = if was_active {
        InitialRole::Main
    } else if was_companion {
        InitialRole::Companion
    } else {
        InitialRole::Parked
    };
    let result = create_service_webview(app, state, &window, id, &url, role);
    if was_active {
        *state.active.lock().unwrap() = Some(label.clone());
    }
    if was_companion {
        *state.companion.lock().unwrap() = Some(label.clone());
    }
    if result.is_ok() {
        if let Some(wv) = app.get_webview(&label) {
            let z = state.zoom.lock().unwrap().get(id).copied().unwrap_or(1.0);
            let _ = wv.set_zoom(z);
        }
        ensure_bridge_attached(app, state, id);
        let mut mru = state.alive_mru.lock().unwrap();
        mru.retain(|l| l != &label);
        let at = mru_index.unwrap_or(0).min(mru.len());
        mru.insert(at, label.clone());
    }
    layout_services(app, state, &window);
    result
}

/// One ProcessFailed report, routed by kind (v0.18.3). Runs
/// inside the COM callback, so it only does bookkeeping and
/// spawns the recovery thread — the reload / recreation
/// happens after the callback returns, never inside it. A
/// report for a webview the user already destroyed (disable,
/// delete, Bebaskan RAM racing the event) is dropped: the
/// label is no longer alive.
fn handle_process_failed(app: &tauri::AppHandle, id: &str, kind: i32) {
    let action = crash_action(kind);
    if action == CrashAction::Ignore {
        return;
    }
    let state = app.state::<AppState>();
    let label = label_for(id);
    if !state.alive_mru.lock().unwrap().contains(&label) {
        return;
    }
    if action == CrashAction::Unresponsive {
        let (mark_now, last_ms) = {
            let mut map = state.crash_state.lock().unwrap();
            let entry = map.entry(id.to_string()).or_default();
            entry.unresponsive_count += 1;
            entry.last_unresponsive_ms = unix_ms();
            let mark = unresponsive_should_mark(entry.unresponsive_count)
                && !entry.unresponsive_marked;
            if mark {
                entry.unresponsive_marked = true;
            }
            (mark, entry.last_unresponsive_ms)
        };
        if mark_now {
            mark_crashed(app, &state, id, "unresponsive");
            // If the renderer recovers on its own, the repeat
            // events stop; after a quiet spell the panel takes
            // itself away instead of waiting for a click.
            let app2 = app.clone();
            let id2 = id.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(12));
                let state = app2.state::<AppState>();
                let clear = {
                    let mut map = state.crash_state.lock().unwrap();
                    match map.get_mut(&id2) {
                        Some(entry)
                            if entry.unresponsive_marked
                                && entry.last_unresponsive_ms == last_ms =>
                        {
                            entry.unresponsive_marked = false;
                            entry.unresponsive_count = 0;
                            true
                        }
                        _ => false,
                    }
                };
                if clear {
                    state.crashed.lock().unwrap().remove(&label_for(&id2));
                    let _ = app2.emit_to(UI_LABEL, "service-recovered", id2.clone());
                    layout_now(&app2, &state);
                }
            });
        }
        return;
    }
    // Reload / Recreate spend the one automatic recovery.
    let allowed = {
        let mut map = state.crash_state.lock().unwrap();
        let entry = map.entry(id.to_string()).or_default();
        if entry.auto_used {
            false
        } else {
            entry.auto_used = true;
            entry.last_recovery_ms = unix_ms();
            true
        }
    };
    if !allowed {
        // The crash panel takes over; the bar must not keep
        // claiming a load is running (v0.19.1).
        if let Some(incarnation) = load_incarnation(&state, id) {
            apply_load_event(
                app,
                id,
                incarnation,
                LoadEvent::Completed {
                    navigation_id: state
                        .load_states
                        .lock()
                        .unwrap()
                        .get(id)
                        .and_then(|entry| entry.navigation_id)
                        .unwrap_or(0),
                    success: false,
                },
            );
        }
        mark_crashed(app, &state, id, "crashed");
        return;
    }
    let app2 = app.clone();
    let id2 = id.to_string();
    std::thread::spawn(move || {
        // Let the failed process finish dying before touching
        // the webview again.
        std::thread::sleep(std::time::Duration::from_millis(300));
        let state = app2.state::<AppState>();
        let label = label_for(&id2);
        if !state.alive_mru.lock().unwrap().contains(&label) {
            return;
        }
        match action {
            CrashAction::Reload => {
                let ok = app2
                    .get_webview(&label)
                    .map(|wv| wv.reload().is_ok())
                    .unwrap_or(false);
                if !ok {
                    mark_crashed(&app2, &state, &id2, "crashed");
                }
            }
            CrashAction::Recreate => {
                // Same serialization as the lifecycle
                // commands: this thread blocks on webview
                // creation exactly like an async command does,
                // never on the main thread the callback ran on.
                let _lifecycle = state.lifecycle.lock().unwrap();
                if !state.alive_mru.lock().unwrap().contains(&label) {
                    return;
                }
                let result = recreate_service_webview(&app2, &state, &id2);
                // destroy_webview inside the recreation cleared
                // the budget record; the spent budget stands.
                {
                    let mut map = state.crash_state.lock().unwrap();
                    let entry = map.entry(id2.clone()).or_default();
                    entry.auto_used = true;
                    entry.last_recovery_ms = unix_ms();
                }
                if result.is_err() {
                    mark_crashed(&app2, &state, &id2, "crashed");
                }
            }
            _ => {}
        }
    });
}

/// Register one freshly started download with the observer
/// (v0.14.0): mint its id, store the live operation for the
/// Batal / Jeda / Lanjut commands (and as the eviction
/// protection marker), and subscribe to its progress and
/// state events. Terminal bookkeeping lives in the state
/// handler: completed and user-cancelled entries are
/// removed at once; paused entries stay (Lanjut needs the
/// handle); interrupted entries stay only while the server
/// says the download can resume.
#[cfg(target_os = "windows")]
fn register_download(
    app: &tauri::AppHandle,
    source: &str,
    op: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
        COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED,
    };
    use webview2_com::{BytesReceivedChangedEventHandler, StateChangedEventHandler};
    use windows::core::BOOL;

    let id = {
        let state = app.state::<AppState>();
        let seq = state
            .dl_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        let id = format!("dl-{seq}");
        state.dl_ops.lock().unwrap().insert(
            id.clone(),
            DlOp {
                op: DlOperation(op.clone()),
                source: source.to_string(),
                last_emit_ms: 0,
                last_received: -1,
                guard_armed: false,
            },
        );
        id
    };

    let progress_app = app.clone();
    let progress_id = id.clone();
    let progress = BytesReceivedChangedEventHandler::create(Box::new(move |sender, _args| {
        if sender.is_some() {
            emit_download_progress(&progress_app, &progress_id, false);
        }
        Ok(())
    }));
    let mut token = Default::default();
    if unsafe { op.add_BytesReceivedChanged(&progress, &mut token) }.is_err() {
        // No progress events will arrive (v0.19.8): log it
        // and let the watch thread poll the operation
        // instead, so progress and the terminal settle
        // still reach the drawer.
        eprintln!("[sodium] download progress subscription failed for {id}");
        spawn_download_watch(app, &id);
    }

    let state_app = app.clone();
    let state_id = id.clone();
    let on_state = StateChangedEventHandler::create(Box::new(move |sender, _args| {
        let Some(op) = sender else {
            return Ok(());
        };
        let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
        if unsafe { op.State(&mut st) }.is_err() {
            // Never leave silently (v0.19.8): the watch
            // thread re-reads the state on its own clock
            // and settles or reports whatever it finds.
            eprintln!("[sodium] download state read failed for {state_id}");
            spawn_download_watch(&state_app, &state_id);
            return Ok(());
        }
        if st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
            emit_download_progress(&state_app, &state_id, false);
            return Ok(());
        }
        // INTERRUPTED (or COMPLETED): why decides what
        // happens to the entry. Read the reason and the
        // resumability once, up front, so the terminal
        // recording below and the bookkeeping after the
        // emit agree on the same facts.
        let mut reason = Default::default();
        let _ = unsafe { op.InterruptReason(&mut reason) };
        let mut can = BOOL::default();
        let _ = unsafe { op.CanResume(&mut can) };
        // Terminal cancelled/interrupted (v0.19.3): the
        // download will not move again, so a partial file
        // it left behind is recorded for the drawer (or,
        // for sodium-update, the pending installer path
        // is cleared). Paused and resumable-interrupted
        // downloads are not terminal and record nothing
        // yet. This runs before the emit, so the row the
        // UI is about to paint is already openable.
        let terminal_partial = st != COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED
            && (reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
                || (reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED
                    && !can.as_bool()));
        if terminal_partial {
            let source = {
                let state = state_app.state::<AppState>();
                let map = state.dl_ops.lock().unwrap();
                map.get(&state_id).map(|e| e.source.clone())
            };
            if let Some(source) = source {
                use webview2_com::take_pwstr;
                use windows::core::PWSTR;
                let mut raw_path = PWSTR::null();
                let _ = unsafe { op.ResultFilePath(&mut raw_path) };
                let path = take_pwstr(raw_path);
                note_download_terminal(&state_app, &source, &path);
            }
        }
        // Every other state is reported at once (forced past
        // the throttle): the drawer must never sit on a stale
        // "downloading" row.
        emit_download_progress(&state_app, &state_id, true);
        if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
            remove_dl_op(&state_app, &state_id);
            settle_popup_close(&state_app);
            return Ok(());
        }
        if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
            // Includes a Save As the user backed out of (wry
            // cancels the operation from its own handler):
            // the UI drops those without a history row, as
            // before v0.14.0.
            remove_dl_op(&state_app, &state_id);
        } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
            // Paused: the entry (and its eviction protection)
            // stays — Lanjut calls Resume on this very handle.
        } else if !can.as_bool() {
            // Dead for good: nothing left to call.
            remove_dl_op(&state_app, &state_id);
        }
        settle_popup_close(&state_app);
        Ok(())
    }));
    let mut token = Default::default();
    if unsafe { op.add_StateChanged(&on_state, &mut token) }.is_err() {
        // No state events will arrive (v0.19.8): log it
        // and poll instead. The byte-full guard would
        // catch a stuck completion on its own, but an
        // unknown-total download has no byte proof, so
        // the watch thread is its only terminal signal.
        eprintln!("[sodium] download state subscription failed for {id}");
        spawn_download_watch(app, &id);
    }
}

/// Claim the watcher slot for one download (v0.19.8):
/// true when this caller armed it, false when a guard or
/// watch thread already owns the entry (or it is gone).
fn claim_download_guard(app: &tauri::AppHandle, id: &str) -> bool {
    let state = app.state::<AppState>();
    let mut map = state.dl_ops.lock().unwrap();
    let claimed = match map.get_mut(id) {
        Some(entry) if !entry.guard_armed => {
            entry.guard_armed = true;
            true
        }
        _ => false,
    };
    claimed
}

/// Release the watcher slot without settling (v0.19.8),
/// so a later full-byte event can arm a fresh guard.
fn clear_download_guard(app: &tauri::AppHandle, id: &str) {
    let state = app.state::<AppState>();
    let mut map = state.dl_ops.lock().unwrap();
    if let Some(entry) = map.get_mut(id) {
        entry.guard_armed = false;
    }
}

/// Arm the stuck-download guard (v0.19.8): the operation
/// reported every byte received but is still IN_PROGRESS,
/// the exact shape of the WebView2 runtime bug where
/// StateChanged Completed never fires and the row sits on
/// "Sedang berjalan" at 100 percent with the file already
/// whole on disk. Recheck on the main thread (the STA
/// thread that owns every WebView2 object) after 5 and
/// 15 seconds; a download merely finalising normally
/// changes state inside that grace and the real signal
/// wins. The caller has already claimed the watcher slot
/// in emit_download_progress.
#[cfg(target_os = "windows")]
fn spawn_download_guard(app: &tauri::AppHandle, id: &str, armed: (i64, i64)) {
    let app = app.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5));
        let (keep, _) = download_watch_check_on_main(&app, &id, Some(armed), false, false);
        if keep {
            std::thread::sleep(std::time::Duration::from_secs(10));
            let _ = download_watch_check_on_main(&app, &id, Some(armed), true, false);
        }
    });
}

/// Poll one download whose event subscription failed
/// (v0.19.8): every 5 seconds on the main thread, up to
/// an hour, until it settles, reaches a terminal state,
/// or leaves dl_ops. A full-byte reading arms the same
/// stability proof as the guard: the next poll settles
/// only if the byte count is unchanged and the file on
/// disk is exactly the total size.
#[cfg(target_os = "windows")]
fn spawn_download_watch(app: &tauri::AppHandle, id: &str) {
    if !claim_download_guard(app, id) {
        return;
    }
    let app = app.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        let mut armed: Option<(i64, i64)> = None;
        for _ in 0..720 {
            std::thread::sleep(std::time::Duration::from_secs(5));
            let (keep, full) = download_watch_check_on_main(&app, &id, armed, false, true);
            if !keep {
                return;
            }
            armed = full;
        }
        clear_download_guard(&app, &id);
    });
}

/// Run one guard/watch check on the main thread and wait
/// for its verdict (v0.19.8): (keep watching, current
/// full-byte snapshot when still in progress at 100
/// percent). The check itself touches COM, so it must
/// run on the STA thread; this helper only sleeps and
/// waits, never touching the operation.
#[cfg(target_os = "windows")]
fn download_watch_check_on_main(
    app: &tauri::AppHandle,
    id: &str,
    armed: Option<(i64, i64)>,
    final_check: bool,
    watch: bool,
) -> (bool, Option<(i64, i64)>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let app2 = app.clone();
    let id2 = id.to_string();
    if app
        .run_on_main_thread(move || {
            let _ = tx.send(download_watch_check(&app2, &id2, armed, final_check, watch));
        })
        .is_err()
    {
        return (false, None);
    }
    rx.recv().unwrap_or((false, None))
}

/// One guard/watch check, main thread only (v0.19.8).
/// COMPLETED settles in full (the Tauri Finished signal
/// rides the same stuck state change, so history cannot
/// wait for it). IN_PROGRESS settles only on the guard
/// decision: bytes full and unchanged since arming, file
/// on disk exactly the total size. INTERRUPTED reports
/// the state and does the terminal bookkeeping the state
/// handler would have done, which is a no-op duplicate
/// when that handler is alive (the UI retires the row on
/// the first terminal report and ignores the second).
#[cfg(target_os = "windows")]
fn download_watch_check(
    app: &tauri::AppHandle,
    id: &str,
    armed: Option<(i64, i64)>,
    final_check: bool,
    watch: bool,
) -> (bool, Option<(i64, i64)>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED,
    };
    use webview2_com::take_pwstr;
    use windows::core::{BOOL, PWSTR};

    let state = app.state::<AppState>();
    let (op, source) = {
        let map = state.dl_ops.lock().unwrap();
        match map.get(id) {
            Some(e) => (e.op.0.clone(), e.source.clone()),
            None => return (false, None),
        }
    };
    let mut received: i64 = 0;
    let mut total: i64 = -1;
    let mut st = Default::default();
    let mut reason = Default::default();
    let mut can = BOOL::default();
    let mut raw_path = PWSTR::null();
    unsafe {
        let _ = op.BytesReceived(&mut received);
        let _ = op.TotalBytesToReceive(&mut total);
        if op.State(&mut st).is_err() {
            // Still unreadable: keep watching unless this
            // was the guard's last look.
            if final_check {
                clear_download_guard(app, id);
                return (false, None);
            }
            return (true, armed);
        }
        let _ = op.InterruptReason(&mut reason);
        let _ = op.CanResume(&mut can);
        let _ = op.ResultFilePath(&mut raw_path);
    }
    let path = take_pwstr(raw_path);
    if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
        settle_download_completed(app, id);
        return (false, None);
    }
    if st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
        // Paused, cancelled, or interrupted. Report it,
        // then mirror the state handler's bookkeeping.
        let terminal_partial = reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
            || (reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED
                && !can.as_bool());
        if terminal_partial {
            note_download_terminal(app, &source, &path);
        }
        emit_download_progress(app, id, true);
        if terminal_partial {
            remove_dl_op(app, id);
            settle_popup_close(app);
            return (false, None);
        }
        // Paused or resumable: the entry and its eviction
        // protection stay. The guard stops here (the state
        // handler owns the rest, and a pause at 100
        // percent must never be settled); a watch poller
        // keeps going because its subscriptions are dead
        // and nothing else will report the resume.
        if !watch {
            clear_download_guard(app, id);
            return (false, None);
        }
        return (true, None);
    }
    // Still IN_PROGRESS. The watch poller doubles as the
    // progress source when its subscriptions failed; the
    // emit is throttled and cannot re-arm (slot claimed).
    emit_download_progress(app, id, false);
    let file_size = std::fs::metadata(&path)
        .ok()
        .and_then(|m| i64::try_from(m.len()).ok());
    if let Some((armed_received, _armed_total)) = armed {
        if download_guard_decision(true, received, total, armed_received, file_size, false) {
            settle_download_completed(app, id);
            return (false, None);
        }
    }
    if final_check {
        clear_download_guard(app, id);
        return (false, None);
    }
    let full = if total > 0 && received >= total {
        Some((received, total))
    } else {
        None
    };
    (true, full)
}

/// Settle one download as completed exactly once
/// (v0.19.8), the guard's answer to a completion signal
/// that never arrived. Claiming the entry out of dl_ops
/// is the idempotence latch: whichever path removes it
/// first (guard, watch poller, or the real state
/// handler) owns the settle, and a late real signal
/// finds nothing to settle twice. Removal also releases
/// the eviction protection. The file is recorded for the
/// open-file session gate (or the pending installer, for
/// sodium-update) before the UI hears download-finished,
/// exactly like the Tauri handler, and a deferred popup
/// close settles last. Returns false when the entry was
/// already gone.
#[cfg(target_os = "windows")]
fn settle_download_completed(app: &tauri::AppHandle, id: &str) -> bool {
    use webview2_com::take_pwstr;
    use windows::core::PWSTR;

    let state = app.state::<AppState>();
    let entry = state.dl_ops.lock().unwrap().remove(id);
    let Some(entry) = entry else {
        return false;
    };
    let op = entry.op.0.clone();
    let source = entry.source.clone();
    let mut received: i64 = 0;
    let mut total: i64 = -1;
    let mut raw_path = PWSTR::null();
    unsafe {
        let _ = op.BytesReceived(&mut received);
        let _ = op.TotalBytesToReceive(&mut total);
        let _ = op.ResultFilePath(&mut raw_path);
    }
    let path = take_pwstr(raw_path);
    if !path.is_empty() {
        note_download_finished(app, &source, std::path::Path::new(&path));
    }
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = app.emit_to(
        UI_LABEL,
        "download-progress",
        DownloadProgress {
            id: id.to_string(),
            source: source.clone(),
            name,
            path: path.clone(),
            received,
            total,
            status: "completed".to_string(),
            can_resume: false,
            reason: String::new(),
        },
    );
    let saved = if path.is_empty() { None } else { Some(path) };
    let _ = app.emit_to(UI_LABEL, "download-finished", (saved, source, true));
    settle_popup_close(app);
    true
}

/// Forget one tracked download (v0.14.0): its operation
/// handle, its emit bookkeeping and its eviction protection
/// all end here.
fn remove_dl_op(app: &tauri::AppHandle, id: &str) {
    let state = app.state::<AppState>();
    state.dl_ops.lock().unwrap().remove(id);
}

/// Finish a deferred link-popup close (v0.16.1): the popup
/// was asked to close while one of its downloads was in
/// flight, so it was only hidden (see close_link_popup).
/// Once its last tracked download has left dl_ops, destroy
/// it for real. Called from the observer's state handler —
/// the one place entries leave on state changes — and a
/// no-op unless a close is actually deferred.
fn settle_popup_close(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if !state
        .popup_close_deferred
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    if state
        .dl_ops
        .lock()
        .unwrap()
        .values()
        .any(|e| e.source == "link-popup")
    {
        return;
    }
    state
        .popup_close_deferred
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        let _ = wv.close();
    }
    clear_download_state(app, &state, POPUP_LABEL, "link-popup");
    clear_popup_load_state(app, &state);
}

/// Short Indonesian label for an interrupt reason (v0.14.0),
/// shown on failed rows in the downloads drawer. Grouped
/// coarsely on purpose: the user needs "the network died"
/// vs "the server refused", not a hex code.
#[cfg(target_os = "windows")]
fn dl_reason_label(
    reason: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON,
) -> String {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    let text = if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST
    {
        "Jaringan bermasalah"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
    {
        "Server menolak akses"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_NO_RANGE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CROSS_ORIGIN_REDIRECT
    {
        "Server bermasalah"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE {
        "Ruang disk habis"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
    {
        "Akses berkas ditolak"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED
    {
        "Diblokir pemeriksaan keamanan"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN {
        "Aplikasi ditutup"
    } else {
        "Terputus"
    };
    text.to_string()
}

/// Read one tracked download's operation and report it to
/// the UI as "download-progress" (v0.14.0). Progress emits
/// are throttled to ±4/second per download (a byte event can
/// fire far more often than any bar can move); state changes
/// pass `force` and always land. The status string is
/// derived here, from the operation itself — INTERRUPTED +
/// USER_PAUSED is "paused", INTERRUPTED + USER_CANCELED is
/// "cancelled", any other interruption is "interrupted".
#[cfg(target_os = "windows")]
fn emit_download_progress(app: &tauri::AppHandle, id: &str, force: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED,
    };
    use webview2_com::take_pwstr;
    use windows::core::{BOOL, PWSTR};

    let state = app.state::<AppState>();
    let (op, source) = {
        let map = state.dl_ops.lock().unwrap();
        match map.get(id) {
            Some(e) => (e.op.0.clone(), e.source.clone()),
            None => return,
        }
    };
    let mut received: i64 = 0;
    let mut total: i64 = -1;
    let mut st = Default::default();
    let mut reason = Default::default();
    let mut can = BOOL::default();
    let mut raw_path = PWSTR::null();
    unsafe {
        let _ = op.BytesReceived(&mut received);
        let _ = op.TotalBytesToReceive(&mut total);
        let _ = op.State(&mut st);
        let _ = op.InterruptReason(&mut reason);
        let _ = op.CanResume(&mut can);
        let _ = op.ResultFilePath(&mut raw_path);
    }
    let path = take_pwstr(raw_path);
    let status = if st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
        "downloading"
    } else if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
        "completed"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED {
        "paused"
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED {
        "cancelled"
    } else {
        "interrupted"
    };
    let now = unix_ms();
    let mut guard_snapshot: Option<(i64, i64)> = None;
    {
        let mut map = state.dl_ops.lock().unwrap();
        let Some(entry) = map.get_mut(id) else {
            return;
        };
        if !force && now.saturating_sub(entry.last_emit_ms) < 240 && received != total {
            return; // throttled: nothing the bar would show has changed enough
        }
        entry.last_emit_ms = now;
        entry.last_received = received;
        // Full bytes while still IN_PROGRESS arms the
        // stuck-download guard (v0.19.8), claiming the
        // watcher slot here so repeated full-byte events
        // cannot stack guard threads.
        if download_guard_should_arm(
            st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
            received,
            total,
            entry.guard_armed,
        ) {
            entry.guard_armed = true;
            guard_snapshot = Some((received, total));
        }
    }
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = app.emit_to(
        UI_LABEL,
        "download-progress",
        DownloadProgress {
            id: id.to_string(),
            source,
            name,
            path,
            received,
            total,
            status: status.to_string(),
            can_resume: can.as_bool(),
            reason: if status == "interrupted" {
                dl_reason_label(reason)
            } else {
                String::new()
            },
        },
    );
    if let Some(armed) = guard_snapshot {
        spawn_download_guard(app, id, armed);
    }
}

/// Call one method on a tracked download's live operation
/// (v0.14.0) — the shared body of the Batal / Jeda / Lanjut
/// commands. The state handler hears about the result and
/// does the bookkeeping; the commands themselves only call.
///
/// Since v0.16.1 the call REPORTS its outcome: an unknown
/// id (the entry is gone — its source webview was destroyed
/// and the handle dropped) or a failed COM call (the
/// operation is dead) comes back as Err, so the UI can tell
/// the user and retire its row instead of the click landing
/// nowhere, silently, forever.
#[cfg(target_os = "windows")]
fn with_dl_op(
    state: &AppState,
    id: &str,
    f: impl Fn(&webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation) -> Result<(), String>,
) -> Result<(), String> {
    let op = {
        state
            .dl_ops
            .lock()
            .unwrap()
            .get(id)
            .map(|e| e.op.0.clone())
    };
    match op {
        Some(op) => f(&op),
        None => Err("Unduhan sudah tidak berjalan.".to_string()),
    }
}

/// Cancel one in-flight download (v0.14.0). The operation
/// turns INTERRUPTED / USER_CANCELED, the observer reports
/// "cancelled" and drops the entry. When the call itself
/// fails (v0.16.1) the stored entry is dropped here too —
/// a dead handle must not keep vouching for the download
/// (eviction protection, the live-id set) — and the error
/// still reaches the UI so it can retire its row: Batal
/// always makes the row go away.
#[tauri::command]
fn download_cancel(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let r = with_dl_op(&state, &id, |op| {
            unsafe { op.Cancel() }.map_err(|e| e.to_string())
        });
        if r.is_err() {
            state.dl_ops.lock().unwrap().remove(&id);
            // No state change will follow from a dead
            // operation, so a deferred popup close that was
            // waiting on this entry must settle here.
            settle_popup_close(&app);
        }
        return r;
    }
    #[cfg(not(target_os = "windows"))]
    return Err("Unduhan tidak didukung di platform ini.".to_string());
}

/// Pause one in-flight download (v0.14.0). The operation
/// turns INTERRUPTED / USER_PAUSED and KEEPS its observer
/// entry, so Lanjut can resume this very download.
#[tauri::command]
fn download_pause(state: State<'_, AppState>, id: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    return with_dl_op(&state, &id, |op| {
        unsafe { op.Pause() }.map_err(|e| e.to_string())
    });
    #[cfg(not(target_os = "windows"))]
    return Err("Unduhan tidak didukung di platform ini.".to_string());
}

/// Resume one paused or interrupted download (v0.14.0).
/// Only meaningful while WebView2 reports CanResume for it;
/// the UI only offers the button then.
#[tauri::command]
fn download_resume(state: State<'_, AppState>, id: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    return with_dl_op(&state, &id, |op| {
        unsafe { op.Resume() }.map_err(|e| e.to_string())
    });
    #[cfg(not(target_os = "windows"))]
    return Err("Unduhan tidak didukung di platform ini.".to_string());
}

/// Ids of the downloads Rust still holds a live operation
/// for (v0.16.1). The downloads drawer reconciles its
/// running rows against this set when it opens: a row
/// whose id is absent has no operation behind it anymore
/// (its source webview is gone) and is retired as
/// interrupted instead of hanging in "Sedang berjalan"
/// forever.
#[tauri::command]
fn download_live_ids(state: State<'_, AppState>) -> Vec<String> {
    state.dl_ops.lock().unwrap().keys().cloned().collect()
}

/// Which of these paths still name an existing file
/// (v0.14.0): the downloads drawer's lazy stale-row check,
/// batched so one render costs one call.
#[tauri::command]
fn files_exist(paths: Vec<String>) -> Vec<bool> {
    paths
        .iter()
        .map(|p| std::path::Path::new(p).is_file())
        .collect()
}

/// What record_notification did with one report.
enum NotifRecord {
    Added,
    Dropped,
}

const NOTIF_MAX_TOTAL: usize = 500;
const NOTIF_MAX_PER_SERVICE: usize = 250;
const NOTIF_MAX_AGE_MS: u64 = 14 * 24 * 60 * 60 * 1000;

fn normalize_notification(note: &mut PageNotification) {
    // Bound every stored string, not only content: a crafted
    // or corrupt store must not bloat memory or the panel.
    note.service_id = note.service_id.chars().take(64).collect();
    note.id = note.id.chars().take(200).collect();
    note.source = note.source.chars().take(32).collect();
    if note.source.is_empty() { note.source = "hook".to_string(); }
    if note.id.is_empty() {
        note.id = format!("{}-{}-legacy", note.service_id, note.at_ms);
    }
    note.title = note.title.chars().take(300).collect();
    note.body = note.body.chars().take(1000).collect();
    note.tag = note.tag.chars().take(200).collect();
    if note.quiet {
        note.title.clear();
        note.body.clear();
        note.tag.clear();
        note.group_name.clear();
        note.group_key = format!("{}|quiet", note.service_id);
        return;
    }
    note.group_name = if note.title.trim().is_empty() {
        note.service_id.clone()
    } else {
        note.title.clone()
    };
    note.group_key = if !note.tag.is_empty() {
        format!("{}|tag|{}", note.service_id, note.tag)
    } else {
        format!("{}|title|{}", note.service_id, note.title.trim().to_lowercase())
    };
}

/// Tag is only a group key (Dev 0.27.0). Only a technical
/// duplicate inside 5 seconds is dropped; the same text
/// later, or a new message under the same tag, is kept.
fn record_notification(list: &mut Vec<PageNotification>, mut note: PageNotification) -> NotifRecord {
    normalize_notification(&mut note);
    // Quiet/locked entries are metadata counts only: every
    // one counts, consecutive quiet entries inside 5 seconds
    // must not merge into one and lose the count.
    if note.quiet {
        list.push(note);
        return NotifRecord::Added;
    }
    let duplicate = list.iter().any(|n| {
        n.service_id == note.service_id
            && n.tag == note.tag
            && n.title == note.title
            && n.body == note.body
            && n.quiet == note.quiet
            && note.at_ms >= n.at_ms
            && note.at_ms - n.at_ms <= 5_000
    });
    if duplicate {
        return NotifRecord::Dropped;
    }
    list.push(note);
    NotifRecord::Added
}

fn prune_notifications(list: &mut Vec<PageNotification>, now_ms: u64) {
    // A future timestamp (clock skew, crafted store) must
    // not defeat the 14-day retention forever: clamp it to
    // now, so it ages out like any other entry.
    for n in list.iter_mut() { if n.at_ms > now_ms { n.at_ms = now_ms; } }
    let cutoff = now_ms.saturating_sub(NOTIF_MAX_AGE_MS);
    list.retain(|n| n.at_ms >= cutoff);
    // Per-service cap, keeping newest (list is chronological).
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut keep = vec![true; list.len()];
    for i in (0..list.len()).rev() {
        let c = counts.entry(list[i].service_id.clone()).or_insert(0);
        *c += 1;
        if *c > NOTIF_MAX_PER_SERVICE { keep[i] = false; }
    }
    let mut idx = 0;
    list.retain(|_| { let k = keep[idx]; idx += 1; k });
    if list.len() > NOTIF_MAX_TOTAL {
        let excess = list.len() - NOTIF_MAX_TOTAL;
        list.drain(..excess);
    }
}

/// Pure decision for the shared data guard (v0.19.5): the
/// named mutex already existing means the other Sodium
/// build is running on the same data folder.
fn data_guard_allows(already_exists: bool) -> bool {
    !already_exists
}

/// Stable FNV-1a for the data-folder mutex name. DefaultHasher
/// does not promise the same output across Rust releases, and
/// Dev and standard builds may not share a toolchain.
fn stable_path_hash(key: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in key.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Shared data guard (v0.19.5): Dev and standard builds
/// refuse to run at the same time, because a junction can
/// point both at one data folder and two processes on one
/// WebView2 profile set corrupt each other. Same code in
/// both builds, no Dev branch. Called from setup, after
/// the single-instance plugin has already handled a second
/// launch of the same build, so reaching here with the
/// mutex held means the OTHER build is running. The handle
/// is leaked on purpose: the OS releases it when the
/// process dies, crash included.
#[cfg(target_os = "windows")]
fn claim_data_guard(app: &tauri::AppHandle) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    // Guard the data folder, not the build identity: Dev and
    // standard with separate folders run side by side, while
    // two builds pointed at one folder through a junction
    // still refuse each other.
    let dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from("sodium-dev"));
    // Create the folder first: canonicalize on a missing
    // folder fails and the junction spelling would hash
    // differently from the real target, letting two builds
    // share one folder unnoticed on first run.
    let _ = std::fs::create_dir_all(&dir);
    let canonical = std::fs::canonicalize(&dir).unwrap_or(dir);
    let mut key = canonical.to_string_lossy().to_lowercase();
    if let Some(rest) = key.strip_prefix(r"\\?\unc\") {
        key = format!(r"\\{}", rest);
    } else if let Some(rest) = key.strip_prefix(r"\\?\") {
        key = rest.to_string();
    }
    while key.len() > 3 && key.ends_with('\\') {
        key.pop();
    }
    let name = HSTRING::from(format!(
        "Local\\SodiumDataGuard-{:016x}",
        stable_path_hash(&key)
    ));
    let handle = unsafe { CreateMutexW(None, false, &name) };
    match handle {
        Ok(h) => {
            let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            let _ = h; // handle stays open for process life
            data_guard_allows(exists)
        }
        // Failing to create the mutex at all must not brick
        // the app; the guard is a safety net, not a gate.
        Err(_) => true,
    }
}

#[cfg(not(target_os = "windows"))]
fn claim_data_guard(_app: &tauri::AppHandle) -> bool {
    true
}

/// Native message box for the data guard refusal. The app
/// window does not exist yet at that point.
#[cfg(target_os = "windows")]
fn data_guard_refused_message() {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    unsafe {
        MessageBoxW(
            None,
            w!("Sodium lain sedang berjalan dan memakai folder data yang sama. Tutup dulu aplikasi itu, lalu buka lagi.\n\nAnother Sodium is already running with the same data folder. Close that app first, then open this one again."),
            w!("Sodium Dev"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn data_guard_refused_message() {}

/// Handle one raw bridge message from one service's page. The
/// page is untrusted: the payload is size-capped before
/// parsing, the version and type must match the known
/// report shapes ("notif", the v0.10.1 liveness "hello",
/// and the v0.12.2 drawer outside-click "pagepointer"), and
/// every field is type-checked and clamped. Anything else
/// is dropped silently.
fn handle_bridge_message(app: &tauri::AppHandle, id: &str, text: &str) {
    if text.len() > 8192 {
        return;
    }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
        return;
    };
    if v.get("v").and_then(|x| x.as_u64()) != Some(1) {
        return;
    }
    let state = app.state::<AppState>();
    match v.get("t").and_then(|x| x.as_str()) {
        Some("notif") => {
            // v0.19.6: the page hook report no longer
            // records. Native NotificationReceived is the
            // sole recording door after the v0.19.5 proof
            // showed it catches everything, service worker
            // notifications included, while the hook only
            // catches a subset. The bridge script still
            // posts these and its other reports (hello,
            // pagepointer) keep working; only panel
            // recording from this door is off, so one
            // notification is one entry again.
        }
        Some("hello") => {
            // Liveness hello (v0.10.1): the bridge script is
            // alive in this page — it posts one at script
            // start and one on DOMContentLoaded. The raw
            // contact was already counted in the handler
            // closure. Since v0.18.3 it also settles crash
            // bookkeeping: a hello shortly after an automatic
            // recovery proves the reload worked, so a crash
            // mark from a second failure clears; the recovery
            // budget itself refills only after a quiet minute,
            // so a crash-reload-crash loop cannot refill it.
            let now = unix_ms();
            let (clear_mark, refill) = {
                let mut map = state.crash_state.lock().unwrap();
                match map.get_mut(id) {
                    Some(entry) => {
                        let clear = entry.last_recovery_ms > 0
                            && now.saturating_sub(entry.last_recovery_ms) > 5_000;
                        let refill = entry.last_recovery_ms > 0
                            && now.saturating_sub(entry.last_recovery_ms) > 60_000;
                        if refill {
                            entry.auto_used = false;
                            entry.unresponsive_count = 0;
                        }
                        (clear, refill)
                    }
                    None => (false, false),
                }
            };
            let _ = refill;
            if clear_mark && state.crashed.lock().unwrap().remove(&label_for(id)) {
                let _ = app.emit_to(UI_LABEL, "service-recovered", id.to_string());
                layout_now(app, &state);
            }
        }
        Some("pagepointer") => {
            // Outside-click signal for the right-side
            // drawers (v0.12.2 for notifications; generalized
            // to any drawer in v0.14.0): the page reports its
            // pointerdowns (throttled page-side to one per
            // 500 ms), but a press only means "close the
            // drawer" while a drawer is actually open. The
            // gate lives here because the page is never told
            // the drawers' state. Drawer open: the UI hears
            // about it and closes the drawer through
            // closePanels — the same path as the X button
            // and Escape — so the pushed service rect is
            // restored by set_drawer_open(false) exactly as
            // usual. No drawer: dropped right here, no emit,
            // no side effects.
            if *state.drawer_open.lock().unwrap() {
                let _ = app.emit_to(UI_LABEL, "page-pointer", ());
            }
        }
        _ => {}
    }
}

fn notifications_plain_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("notifications.json"))
}
fn notifications_encrypted_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("notifications.dpapi"))
}

/// Serialize for disk. Windows: DPAPI CurrentUser blob of
/// the JSON, no key file beside it. Non-Windows: honest
/// metadata-only JSON in the .dpapi-named file is avoided;
/// callers get an error and bodies are stripped by
/// metadata_only_notifications before a plain fallback in
/// notifications.meta.json (see persist_notifications).
fn encode_notifications(list: &[PageNotification]) -> Result<Vec<u8>, String> {
    let json = serde_json::to_vec(list).map_err(|e| e.to_string())?;
    dpapi_protect(&json, None)
}
fn decode_notifications(bytes: &[u8]) -> Result<Vec<PageNotification>, String> {
    let json = dpapi_unprotect(bytes, None)?;
    serde_json::from_slice(&json).map_err(|e| e.to_string())
}
fn metadata_only_notifications(list: &[PageNotification]) -> Vec<PageNotification> {
    list.iter().map(|n| {
        let mut m = n.clone();
        m.title.clear(); m.body.clear(); m.tag.clear(); m.group_name.clear();
        m.group_key = format!("{}|metadata", m.service_id);
        m
    }).collect()
}
fn notifications_meta_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("notifications.meta.json"))
}

/// Remove one history file. Already gone is success; any
/// other failure is real and must surface, never be
/// swallowed (plaintext left behind, clear that did not
/// clear). No path or content is logged.
fn remove_history_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("notification-store-blocked".to_string()),
    }
}
fn remove_history_files(paths: &[std::path::PathBuf]) -> bool {
    // Try every file even when one fails, so a clear removes
    // as much as it can; report whether all are gone.
    let mut all_gone = true;
    for path in paths {
        if remove_history_file(path).is_err() { all_gone = false; }
    }
    all_gone
}
/// Block the notification store honestly: flag, log stage
/// only (no content), and tell the UI so the panel shows
/// the failure instead of pretending history saved.
fn block_notif_store(app: &tauri::AppHandle, stage: &'static str) {
    let state = app.state::<AppState>();
    state.notif_store_blocked.store(true, Ordering::SeqCst);
    *state.notif_store_blocked_reason.lock().unwrap() = stage.to_string();
    startup_log(stage);
    let _ = app.emit_to(UI_LABEL, "notif-store-blocked", stage);
}
/// Plaintext notifications.json and its .bak must not
/// survive migration or sit beside the encrypted store.
/// Failure blocks the store and is reported, not ignored.
fn ensure_plaintext_removed(app: &tauri::AppHandle) -> Result<(), String> {
    let Some(plain) = notifications_plain_path(app) else { return Ok(()) };
    let bak = plain.with_file_name("notifications.json.bak");
    if remove_history_files(&[plain, bak]) { Ok(()) } else {
        block_notif_store(app, "notifications_plaintext_remove_failed");
        Err("notification-plaintext-left".to_string())
    }
}

fn finish_loaded_notifications(raw: Vec<PageNotification>) -> Vec<PageNotification> {
    finish_loaded_notifications_at(raw, unix_ms())
}
/// Load path must stay fast even for a 16 MB store full of
/// small entries: normalize and age-filter first, sort once,
/// dedup through a hash map keyed by the technical-duplicate
/// identity (never a scan of the whole list per entry), then
/// prune to the caps. Quiet entries always count.
fn finish_loaded_notifications_at(raw: Vec<PageNotification>, now_ms: u64) -> Vec<PageNotification> {
    let cutoff = now_ms.saturating_sub(NOTIF_MAX_AGE_MS);
    let mut notes: Vec<PageNotification> = raw.into_iter().filter_map(|mut note| {
        normalize_notification(&mut note);
        if note.at_ms > now_ms { note.at_ms = now_ms; }
        if note.at_ms >= cutoff { Some(note) } else { None }
    }).collect();
    notes.sort_by_key(|n| n.at_ms);
    let mut last_kept: HashMap<(String, String, String, String), u64> = HashMap::new();
    let mut list: Vec<PageNotification> = Vec::with_capacity(notes.len().min(NOTIF_MAX_TOTAL * 2));
    for note in notes {
        if !note.quiet {
            let key = (note.service_id.clone(), note.tag.clone(), note.title.clone(), note.body.clone());
            if let Some(&prev) = last_kept.get(&key) {
                if note.at_ms >= prev && note.at_ms - prev <= 5_000 { continue; }
            }
            last_kept.insert(key, note.at_ms);
        }
        list.push(note);
    }
    prune_notifications(&mut list, now_ms);
    list
}
/// Merge saved history with live entries queued before the
/// store was loaded (boot locked). Saved first, live through
/// the same dedup, caps applied once at the end.
fn merge_loaded_notifications(saved: Vec<PageNotification>, live: Vec<PageNotification>) -> Vec<PageNotification> {
    let mut list = saved;
    for note in live { record_notification(&mut list, note); }
    prune_notifications(&mut list, unix_ms());
    list
}

/// Load encrypted history, migrating the old plaintext
/// notifications.json once: read, encrypt, verify by
/// decrypting, only then delete plaintext and its .bak.
/// Any failure blocks persisting (no silent overwrite, no
/// new body saved) and is reported to the UI.
/// A load result is only merged when no Clear happened
/// since the load started (same generation). A stale result
/// is discarded whole: merging it would resurrect history
/// the user just cleared.
fn merge_loaded_if_current(saved: Vec<PageNotification>, live: Vec<PageNotification>, gen_at_start: u64, gen_now: u64) -> Option<Vec<PageNotification>> {
    if gen_at_start != gen_now { return None; }
    Some(merge_loaded_notifications(saved, live))
}
fn load_notifications(app: &tauri::AppHandle) -> Result<Vec<PageNotification>, String> {
    match load_notifications_inner(app) {
        Ok(list) => Ok(list),
        Err(e) => {
            // Every read/migrate failure blocks persisting, so
            // queued live entries can never overwrite a store
            // that could not be read. Keep a specific reason
            // (plaintext left / plaintext corrupt) for the UI
            // banner instead of flattening it to load failed.
            let stage = match e.as_str() {
                "notification-plaintext-left" => "notifications_plaintext_remove_failed",
                "notification-plaintext-corrupt" => "notifications_plaintext_corrupt",
                "notification-plaintext-beside-encrypted" => "notifications_plaintext_beside_encrypted",
                _ => "notifications_load_failed",
            };
            block_notif_store(app, stage);
            Err(e)
        }
    }
}
/// Encrypted store unreadable: is old plaintext still beside
/// it? Checked, never auto-deleted in that state: deleting
/// the only readable copy while the encrypted store cannot
/// be decrypted would destroy the recovery path. The banner
/// names the plaintext files instead.
fn plaintext_beside_encrypted(app: &tauri::AppHandle) -> bool {
    match notifications_plain_path(app) {
        Some(plain) => plain.exists() || plain.with_file_name("notifications.json.bak").exists(),
        None => false,
    }
}
/// Every encrypted-store failure (read error, oversize, not a
/// plain file, missing bytes, decode failure) goes through
/// here: if plaintext still sits beside the unreadable
/// encrypted store, the blocked reason names it so the banner
/// can offer recovery. Plaintext is never auto-deleted in
/// this state; it may be the only readable copy left.
fn encrypted_store_unreadable(app: &tauri::AppHandle) -> String {
    let state = app.state::<AppState>();
    state.notif_store_blocked.store(true, Ordering::SeqCst);
    if plaintext_beside_encrypted(app) {
        *state.notif_store_blocked_reason.lock().unwrap() =
            "notifications_plaintext_beside_encrypted".to_string();
        "notification-plaintext-beside-encrypted".to_string()
    } else {
        "notification-store-blocked".to_string()
    }
}
fn load_notifications_inner(app: &tauri::AppHandle) -> Result<Vec<PageNotification>, String> {
    let state = app.state::<AppState>();
    if let Some(path) = notifications_encrypted_path(app) {
        if path.exists() {
            // Read failure (permission, oversize, not a plain
            // file) is checked for plaintext beside it exactly
            // like a decode failure, never a generic block that
            // hides leftover plaintext from the banner.
            let bytes = match read_capped_file(&path, DATA_MAX_BYTES) {
                Ok(Some(b)) => b,
                _ => return Err(encrypted_store_unreadable(app)),
            };
            // Decryption proven first; only then may leftover
            // plaintext from a crashed migration be removed.
            // Removal failure blocks, never silently remains.
            return match decode_notifications(&bytes) {
                Ok(raw) => {
                    ensure_plaintext_removed(app)?;
                    Ok(finish_loaded_notifications(raw))
                }
                Err(_) => Err(encrypted_store_unreadable(app)),
            };
        }
    }
    // Non-Windows metadata fallback from a previous run.
    if cfg!(not(windows)) {
        if let Some(path) = notifications_meta_path(app) {
            if path.exists() {
                let bytes = match read_capped_file(&path, DATA_MAX_BYTES) {
                    Ok(Some(b)) => b,
                    _ => return Err(encrypted_store_unreadable(app)),
                };
                let raw: Vec<PageNotification> = match serde_json::from_slice(&bytes) {
                    Ok(v) => v,
                    Err(_) => return Err(encrypted_store_unreadable(app)),
                };
                ensure_plaintext_removed(app)?;
                return Ok(finish_loaded_notifications(raw));
            }
        }
    }
    let Some(plain) = notifications_plain_path(app) else { return Ok(Vec::new()) };
    let bak = plain.with_file_name("notifications.json.bak");
    // Plaintext recovery, honestly: a corrupt notifications.json
    // falls back to its .bak; a .bak alone (crash mid-write)
    // migrates the same way. Only when neither parses is the
    // store blocked as plaintext-corrupt, and the banner then
    // names the plaintext files and the recovery choices.
    let parse_file = |path: &Path| -> Option<Vec<PageNotification>> {
        match read_capped_file(path, DATA_MAX_BYTES) {
            Ok(Some(b)) => serde_json::from_slice(&b).ok(),
            _ => None,
        }
    };
    let plain_exists = plain.exists();
    let bak_exists = bak.exists();
    let raw: Vec<PageNotification> = match parse_file(&plain).or_else(|| parse_file(&bak)) {
        Some(v) => v,
        None if !plain_exists && !bak_exists => return Ok(Vec::new()),
        None => {
            state.notif_store_blocked.store(true, Ordering::SeqCst);
            return Err("notification-plaintext-corrupt".to_string());
        }
    };
    let list = finish_loaded_notifications(raw);
    if cfg!(windows) {
        let encoded = encode_notifications(&list).map_err(|_| {
            state.notif_store_blocked.store(true, Ordering::SeqCst);
            "notification-store-blocked".to_string()
        })?;
        // Verify content, not only count, before deleting
        // plaintext: the decrypted form must serialize back
        // to exactly the migrated list.
        let verified = decode_notifications(&encoded)
            .map(|v| serde_json::to_string(&v).ok() == serde_json::to_string(&list).ok()
                && serde_json::to_string(&list).is_ok())
            .unwrap_or(false);
        if !verified {
            state.notif_store_blocked.store(true, Ordering::SeqCst);
            return Err("notification-store-blocked".to_string());
        }
        let enc_path = notifications_encrypted_path(app)
            .ok_or_else(|| "notification-store-blocked".to_string())?;
        write_atomic(&enc_path, &encoded, false).map_err(|_| {
            state.notif_store_blocked.store(true, Ordering::SeqCst);
            "notification-store-blocked".to_string()
        })?;
        ensure_plaintext_removed(app)?;
    } else {
        // Honest fallback: keep metadata only, drop bodies,
        // remove plaintext after the metadata file lands.
        let meta = metadata_only_notifications(&list);
        let text = serde_json::to_vec(&meta).unwrap_or_else(|_| b"[]".to_vec());
        if let Some(mp) = notifications_meta_path(app) {
            write_atomic(&mp, &text, false).map_err(|_| {
                block_notif_store(app, "notifications_persist_failed");
                "notification-store-blocked".to_string()
            })?;
        }
        ensure_plaintext_removed(app)?;
        return Ok(meta);
    }
    Ok(list)
}

/// Persist now and report the outcome: true only when the
/// store on disk matches memory. Blocked store or load not
/// done yet is false, never a silent success, so delete,
/// mark, and clear commands can answer honestly.
fn persist_notifications(app: &tauri::AppHandle) -> bool {
    let state = app.state::<AppState>();
    if state.notif_store_blocked.load(Ordering::SeqCst) { return false; }
    // Gate: until the saved store is loaded and merged, live
    // entries only queue in memory. Persisting now would
    // overwrite history still on disk (boot locked case).
    if !state.notifications_load_done.load(Ordering::SeqCst) { return false; }
    let _guard = state.notif_persist_lock.lock().unwrap();
    persist_notifications_locked(app)
}
/// Caller holds notif_persist_lock (Clear holds it across
/// file removal plus the empty persist, so a debounced
/// writer can never land an older snapshot afterwards).
fn persist_notifications_locked(app: &tauri::AppHandle) -> bool {
    let state = app.state::<AppState>();
    if state.notif_store_blocked.load(Ordering::SeqCst) { return false; }
    if !state.notifications_load_done.load(Ordering::SeqCst) { return false; }
    let mut list = state.page_notifications.lock().unwrap().clone();
    prune_notifications(&mut list, unix_ms());
    if cfg!(windows) {
        let Some(path) = notifications_encrypted_path(app) else {
            block_notif_store(app, "notifications_persist_failed");
            return false;
        };
        match encode_notifications(&list) {
            Ok(bytes) => {
                if write_atomic(&path, &bytes, false).is_err() {
                    block_notif_store(app, "notifications_persist_failed");
                    return false;
                }
            }
            Err(_) => {
                block_notif_store(app, "notifications_persist_failed");
                return false;
            }
        }
    } else {
        let Some(path) = notifications_meta_path(app) else {
            block_notif_store(app, "notifications_persist_failed");
            return false;
        };
        let meta = metadata_only_notifications(&list);
        let text = serde_json::to_vec(&meta).unwrap_or_else(|_| b"[]".to_vec());
        if write_atomic(&path, &text, false).is_err() {
            block_notif_store(app, "notifications_persist_failed");
            return false;
        }
    }
    true
}

fn schedule_persist_notifications(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    state.notif_save_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if state.notif_save_worker.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<AppState>();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let gen = state.notif_save_gen.load(std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(400));
            if state.notif_save_gen.load(std::sync::atomic::Ordering::SeqCst) == gen {
                state.notif_save_worker.store(false, std::sync::atomic::Ordering::SeqCst);
                let _ = persist_notifications(&handle);
                return;
            }
        }
    });
}

#[tauri::command]
async fn notifications_list(app: tauri::AppHandle) -> Result<Vec<PageNotification>, String> {
    // History load is blocking work: file read, DPAPI,
    // migration write with sync_data, and a persist of queued
    // live entries, all under std mutexes. Run it on the
    // blocking pool so it can never occupy an async worker
    // that startup service creation also needs (field report
    // Dev 0.27.6: Not Responding at first open).
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_list_blocking(&app, &state)
    }).await.map_err(|_| "notification-store-blocked".to_string())?
}
fn notifications_list_blocking(app: &tauri::AppHandle, state: &AppState) -> Result<Vec<PageNotification>, String> {
    if *state.app_locked.lock().unwrap() { return Ok(Vec::new()); }
    // Load under a lock, and only mark done after success:
    // a failed load (file locked, transient IO) can retry on
    // the next panel open in the same session instead of
    // staying blocked until restart.
    let _load_guard = state.notif_load_lock.lock().unwrap();
    if !state.notifications_load_done.load(Ordering::SeqCst) {
        let gen_at_start = state.notif_load_gen.load(Ordering::SeqCst);
        let started = Instant::now();
        let saved = load_notifications(app)?;
        startup_log_metric("notifications_load_ms", started.elapsed().as_millis() as u64);
        startup_log_metric("notifications_count", saved.len() as u64);
        let had_live = {
            let mut list = state.page_notifications.lock().unwrap();
            let live = std::mem::take(&mut *list);
            let had_live = !live.is_empty();
            // Clear bumps the generation under this same load
            // lock; a result from before a Clear is discarded
            // instead of resurrecting cleared history. Live
            // entries queued meanwhile always survive.
            match merge_loaded_if_current(saved, live.clone(), gen_at_start, state.notif_load_gen.load(Ordering::SeqCst)) {
                Some(merged) => { *list = merged; }
                None => { *list = live; }
            }
            had_live
        };
        state.notifications_loaded.store(true, Ordering::SeqCst);
        state.notifications_load_done.store(true, Ordering::SeqCst);
        state.notif_store_blocked.store(false, Ordering::SeqCst);
        state.notif_store_blocked_reason.lock().unwrap().clear();
        // Queued live entries (boot locked) now persist merged
        // with saved history instead of overwriting it.
        if had_live { let _ = persist_notifications(app); }
    }
    if state.notif_store_blocked.load(Ordering::SeqCst) {
        let reason = state.notif_store_blocked_reason.lock().unwrap().clone();
        return Err(if reason.is_empty() { "notification-store-blocked".to_string() } else { reason });
    }
    let list = state.page_notifications.lock().unwrap();
    Ok(list.iter().rev().cloned().collect())
}

#[tauri::command]
async fn notifications_clear(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_clear_blocking(&app, &state)
    }).await.map_err(|_| "notifications_clear_failed".to_string())?
}
fn notifications_clear_blocking(app: &tauri::AppHandle, state: &AppState) -> Result<(), String> {
    // Same serial lock as load (and delete/mark): Clear can
    // never interleave a retry load, so a load finishing
    // after Clear cannot resurrect cleared history. The
    // generation bump also discards any load result captured
    // before this Clear. Persist lock is held across file
    // removal and the empty persist, so a debounced writer
    // cannot land an older snapshot after the clear.
    let _serial = state.notif_load_lock.lock().unwrap();
    state.notif_load_gen.fetch_add(1, Ordering::SeqCst);
    state.notif_save_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let _persist_guard = state.notif_persist_lock.lock().unwrap();
    // Clear is the recovery path for a blocked store too:
    // remove every history file, then persist empty. A file
    // that cannot be removed is a failed clear, reported
    // honestly; memory is only emptied once disk is clean.
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    for p in [notifications_plain_path(app), notifications_encrypted_path(app), notifications_meta_path(app)] {
        if let Some(p) = p {
            paths.push(p.with_file_name("notifications.json.bak"));
            paths.push(p);
        }
    }
    if !remove_history_files(&paths) {
        block_notif_store(app, "notifications_clear_failed");
        return Err("notifications_clear_failed".to_string());
    }
    state.page_notifications.lock().unwrap().clear();
    state.notif_store_blocked.store(false, Ordering::SeqCst);
    state.notif_store_blocked_reason.lock().unwrap().clear();
    state.notifications_loaded.store(true, Ordering::SeqCst);
    state.notifications_load_done.store(true, Ordering::SeqCst);
    // Success is only reported once the empty store is
    // persisted (store recovered); a persist failure after
    // the files are gone is its own honest error.
    if !persist_notifications_locked(app) {
        return Err("notifications_persist_failed".to_string());
    }
    Ok(())
}

fn delete_one_notification(list: &mut Vec<PageNotification>, service_id: &str, at_ms: u64, tag: &str, title: &str, body: &str) -> bool {
    let pos = list.iter().rposition(|n| n.service_id == service_id && n.at_ms == at_ms && n.tag == tag && n.title == title && n.body == body);
    match pos { Some(i) => { list.remove(i); true } None => false }
}
fn delete_service_notifications(list: &mut Vec<PageNotification>, service_id: &str) -> usize {
    let before = list.len();
    list.retain(|n| n.service_id != service_id);
    before - list.len()
}
fn delete_group_notifications(list: &mut Vec<PageNotification>, service_id: &str, group_key: &str) -> usize {
    let before = list.len();
    list.retain(|n| !(n.service_id == service_id && n.group_key == group_key));
    before - list.len()
}
/// Delete only the entries the user confirmed by id. A new
/// entry arriving while the confirm dialog is open is not
/// in the confirmed set and survives, so the dialog count
/// can never silently cover more than it showed.
fn delete_group_notifications_by_ids(list: &mut Vec<PageNotification>, service_id: &str, group_key: &str, ids: &HashSet<String>) -> usize {
    let before = list.len();
    list.retain(|n| !(n.service_id == service_id && n.group_key == group_key && ids.contains(&n.id)));
    before - list.len()
}

/// Run one in-memory mutation and persist it before
/// reporting success. Serialized with load and Clear under
/// the same lock. When persist fails (blocked store, disk
/// error) the mutation is rolled back and the command
/// errors, so the UI never shows a delete or mark that a
/// restart would undo. Returns the mutation's own result.
fn mutate_notifications<T>(app: &tauri::AppHandle, state: &AppState, changed: impl Fn(&T) -> bool, mutate: impl FnOnce(&mut Vec<PageNotification>) -> T) -> Result<T, String> {
    let _serial = state.notif_load_lock.lock().unwrap();
    let backup = state.page_notifications.lock().unwrap().clone();
    let result = { let mut list = state.page_notifications.lock().unwrap(); mutate(&mut list) };
    if !changed(&result) { return Ok(result); }
    state.notif_save_gen.fetch_add(1, Ordering::SeqCst);
    if persist_notifications(app) { return Ok(result); }
    // Roll back only what this mutation touched: entries
    // that arrived live meanwhile are not in the backup and
    // must survive the rollback.
    {
        let mut list = state.page_notifications.lock().unwrap();
        let live_new: Vec<PageNotification> = list.iter()
            .filter(|n| !backup.iter().any(|b| b.id == n.id)).cloned().collect();
        *list = backup;
        for note in live_new { record_notification(&mut list, note); }
    }
    Err("notifications_persist_failed".to_string())
}

#[tauri::command]
async fn notifications_delete(app: tauri::AppHandle, service_id: String, at_ms: u64, tag: String, title: String, body: String) -> Result<bool, String> {
    // Persist is DPAPI plus sync_data write; a sync command
    // would run it on the main thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_delete_blocking(&app, &state, service_id, at_ms, tag, title, body)
    }).await.map_err(|_| "notifications_persist_failed".to_string())?
}
fn notifications_delete_blocking(app: &tauri::AppHandle, state: &AppState, service_id: String, at_ms: u64, tag: String, title: String, body: String) -> Result<bool, String> {
    if !valid_id(&service_id) || tag.chars().count() > 200 || title.chars().count() > 300 || body.chars().count() > 1000 { return Ok(false); }
    mutate_notifications(app, state, |r: &bool| *r, |list| delete_one_notification(list, &service_id, at_ms, &tag, &title, &body))
}
#[tauri::command]
async fn notifications_delete_id(app: tauri::AppHandle, id: String) -> Result<bool, String> {
    // Persist is DPAPI plus sync_data write; a sync command
    // would run it on the main thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_delete_id_blocking(&app, &state, id)
    }).await.map_err(|_| "notifications_persist_failed".to_string())?
}
fn notifications_delete_id_blocking(app: &tauri::AppHandle, state: &AppState, id: String) -> Result<bool, String> {
    if id.is_empty() || id.len() > 200 { return Ok(false); }
    mutate_notifications(app, state, |r: &bool| *r, |list| { let b=list.len(); list.retain(|n| n.id != id); list.len()!=b })
}
#[tauri::command]
async fn notifications_delete_group(app: tauri::AppHandle, service_id: String, group_key: String, ids: Vec<String>) -> Result<usize, String> {
    // Persist is DPAPI plus sync_data write; a sync command
    // would run it on the main thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_delete_group_blocking(&app, &state, service_id, group_key, ids)
    }).await.map_err(|_| "notifications_persist_failed".to_string())?
}
fn notifications_delete_group_blocking(app: &tauri::AppHandle, state: &AppState, service_id: String, group_key: String, ids: Vec<String>) -> Result<usize, String> {
    if !valid_id(&service_id) || group_key.len() > 500 { return Ok(0); }
    if ids.is_empty() || ids.len() > NOTIF_MAX_TOTAL || ids.iter().any(|i| i.is_empty() || i.len() > 200) { return Ok(0); }
    let id_set: HashSet<String> = ids.into_iter().collect();
    mutate_notifications(app, state, |r: &usize| *r > 0, |list| delete_group_notifications_by_ids(list, &service_id, &group_key, &id_set))
}
#[tauri::command]
async fn notifications_delete_service(app: tauri::AppHandle, service_id: String) -> Result<usize, String> {
    // Persist is DPAPI plus sync_data write; a sync command
    // would run it on the main thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_delete_service_blocking(&app, &state, service_id)
    }).await.map_err(|_| "notifications_persist_failed".to_string())?
}
fn notifications_delete_service_blocking(app: &tauri::AppHandle, state: &AppState, service_id: String) -> Result<usize, String> {
    if !valid_id(&service_id) { return Ok(0); }
    mutate_notifications(app, state, |r: &usize| *r > 0, |list| delete_service_notifications(list, &service_id))
}
#[tauri::command]
async fn notifications_mark_read(app: tauri::AppHandle, id: String, read: bool) -> Result<bool, String> {
    // Persist is DPAPI plus sync_data write; a sync command
    // would run it on the main thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_mark_read_blocking(&app, &state, id, read)
    }).await.map_err(|_| "notifications_persist_failed".to_string())?
}
fn notifications_mark_read_blocking(app: &tauri::AppHandle, state: &AppState, id: String, read: bool) -> Result<bool, String> {
    if id.is_empty() || id.len() > 200 { return Ok(false); }
    mutate_notifications(app, state, |r: &bool| *r, |list| { let mut c=false; for n in list.iter_mut() { if n.id==id && n.read!=read { n.read=read; c=true; } } c })
}
#[tauri::command]
async fn notifications_mark_all_read(app: tauri::AppHandle) -> Result<usize, String> {
    // Persist is DPAPI plus sync_data write; a sync command
    // would run it on the main thread and freeze the window.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        notifications_mark_all_read_blocking(&app, &state)
    }).await.map_err(|_| "notifications_persist_failed".to_string())?
}
fn notifications_mark_all_read_blocking(app: &tauri::AppHandle, state: &AppState) -> Result<usize, String> {
    mutate_notifications(app, state, |r: &usize| *r > 0, |list| { let mut c=0; for n in list.iter_mut() { if !n.read { n.read=true; c+=1; } } c })
}

/// Forget a service's per-webview bridge state (its webview
/// is gone): the registration mark and the contact record go
/// with it, so liveness never describes a dead webview as
/// connected, and a re-created webview starts from a clean
/// slate (its fresh attach marks the label again).
fn clear_bridge_state(state: &AppState, id: &str) {
    state.bridge_attached.lock().unwrap().remove(&label_for(id));
    state.bridge_contacts.lock().unwrap().remove(id);
}

/// Create a pinned service's webview at startup, parked off-screen
/// (not hidden — see park_webview), so its notifications work from
/// boot. Async for the same WebView2 reason as switch_service.
#[tauri::command]
async fn start_service_hidden(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    url: String,
    http_ack: bool,
) -> Result<(), String> {
    // Lifecycle serialization (v0.16.3): see AppState.lifecycle.
    let _lifecycle = state.lifecycle.lock().unwrap();
    if !valid_id(&id) {
        return Err("invalid service id".into());
    }
    check_service_url(&url, http_ack)?;
    let label = label_for(&id);
    if app.get_webview(&label).is_some() {
        return Ok(());
    }
    let window = state
        .main_window
        .lock()
        .unwrap()
        .clone()
        .ok_or("main window missing")?;
    create_service_webview(&app, &state, &window, &id, &url, InitialRole::Parked)?;
    if let Some(wv) = app.get_webview(&label) {
        park_webview(&wv);
    }
    // Same MRU discipline as switch_service (v0.16.3): newest
    // at the front. The old push() put a just-started service
    // at the LRU tail, making the newest service the first
    // eviction victim.
    {
        let mut mru = state.alive_mru.lock().unwrap();
        mru.retain(|l| l != &label);
        mru.insert(0, label.clone());
    }
    // Hidden starts count toward the "Hidup bareng" limit too
    // (v0.16.3): starting a whole group (or the pinned set at
    // boot) used to leave every member alive until the next
    // switch trimmed the set — a limit of 1 with a 6-service
    // group meant 6 live webviews and their RAM in between.
    // Pinned services, split panes and downloading services
    // stay exempt inside evict_down_to, as with a switch.
    evict_over_limit(&app, &state);
    // Keep the layout authoritative: if split view is on and this
    // service is one of the panes, it belongs in its pane, not in
    // the park.
    layout_services(&app, &state, &window);
    Ok(())
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_window("main") {
        let _ = window.unminimize();
        // Perbaiki geometri di luar layar sebelum tampil
        // (klik tray, menu Buka, peluncuran kedua): monitor
        // dicabut tidak boleh membuat jendela hilang.
        if !window.is_maximized().unwrap_or(false) {
            if let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) {
                let scale = window.scale_factor().unwrap_or(1.0);
                let scale = if scale > 0.0 { scale } else { 1.0 };
                let rect = (
                    pos.x as f64 / scale,
                    pos.y as f64 / scale,
                    size.width as f64 / scale,
                    size.height as f64 / scale,
                );
                let (areas, primary) = monitor_work_areas(app);
                if let Some((x, y, w, h)) = repair_show_geometry(rect, &areas, primary) {
                    let _ = window.set_position(LogicalPosition::new(x, y));
                    let _ = window.set_size(LogicalSize::new(w, h));
                }
            }
        }
        let _ = window.show();
        let _ = window.set_focus();
        let state = app.state::<AppState>();
        layout_services(app, &state, &window);
    }
}

/// Bahasa aktif dari UI (hasil akhir "id" | "en"): tray
/// mengikuti langsung tanpa restart.
#[tauri::command]
fn set_app_language(app: tauri::AppHandle, state: State<'_, AppState>, language: String) {
    let next = if language == "en" { "en" } else { "id" }.to_string();
    let changed = {
        let mut slot = state.language.lock().unwrap();
        let changed = *slot != next;
        *slot = next;
        changed
    };
    if changed {
        refresh_tray_menu(&app, &state);
    }
}

#[tauri::command]
fn autostart_status(app: tauri::AppHandle) -> Result<autostart::Status, String> {
    autostart::status(&app.config().identifier)
}

#[tauri::command]
fn set_autostart(
    app: tauri::AppHandle,
    enabled: bool,
    tray: bool,
) -> Result<autostart::Status, String> {
    autostart::set(&app.config().identifier, enabled, tray)
}

/// Graceful shutdown: close every service webview (and the link
/// popup) first so WebView2 gets a chance to flush its on-disk
/// profiles, wait a moment, then exit. Without this the process
/// dies wherever it happens to be — worst case Windows kills it at
/// shutdown while the window is only hidden in the tray — and a
/// half-written profile is left behind. WhatsApp's session lives
/// across several stores, so the mixed old/new state a hard kill
/// leaves behind makes it reject the session on the next run and
/// demand a fresh QR scan.
fn begin_graceful_shutdown(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state
        .shutting_down
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    if let Some(window) = app.get_window("main") {
        save_window_state(app, &window);
    }
    for wv in app.webviews().values() {
        if wv.label().starts_with("service-") || wv.label() == POPUP_LABEL {
            let _ = wv.close();
        }
    }
    // Give WebView2 a window to flush the profiles it just closed
    // before the process goes away; ~1.2 s still fits inside the
    // grace Windows grants apps while the machine shuts down.
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        handle.exit(0);
    });
}

/// System tray icon: left-click brings the window back, the menu
/// offers Buka/Keluar. Quitting only happens from that menu —
/// closing the window hides it instead (see on_window_event).
/// The tray menu, rebuilt whenever the Mode Senyap state
/// flips so the check mark always shows the effective state
/// the UI last pushed (see set_global_mute). The menu events
/// are handled by the tray icon's on_menu_event regardless of
/// which menu instance is attached, so replacing the menu
/// does not disturb the handler.
fn make_tray_menu(
    app: &tauri::AppHandle,
    muted: bool,
    lock_configured: bool,
    english: bool,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem};
    let open_item = MenuItem::with_id(
        app,
        "tray-open",
        if english { "Open Sodium Dev" } else { "Buka Sodium Dev" },
        true,
        None::<&str>,
    )?;
    let mute_item = CheckMenuItem::with_id(
        app,
        "tray-mute",
        if english { "Quiet mode" } else { "Mode Senyap" },
        true,
        muted,
        None::<&str>,
    )?;
    // App lock (v0.15.0): enabled only while a PIN exists —
    // a lock item that does nothing would be a dead control.
    // The click is forwarded to the UI as an event, exactly
    // like tray-mute: the UI owns the locking itself.
    let lock_item = MenuItem::with_id(
        app,
        "tray-lock",
        if english { "Lock Sodium Dev" } else { "Kunci Sodium Dev" },
        lock_configured,
        None::<&str>,
    )?;
    // "Bebaskan RAM" (v0.18.0): forwarded to the UI as an event,
    // exactly like tray-mute — the UI owns the action and its
    // toast (see the "free-ram" event).
    let free_ram_item = MenuItem::with_id(app, "tray-free-ram", if english { "Free up RAM" } else { "Bebaskan RAM" }, true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "tray-quit", if english { "Quit" } else { "Keluar" }, true, None::<&str>)?;
    MenuBuilder::new(app)
        .item(&open_item)
        .item(&mute_item)
        .item(&lock_item)
        .item(&free_ram_item)
        .separator()
        .item(&quit_item)
        .build()
}

fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let state = app.state::<AppState>();
    let muted = *state.global_mute.lock().unwrap();
    let lock_on = *state.lock_configured.lock().unwrap();
    let english = state.language.lock().unwrap().as_str() == "en";
    let menu = make_tray_menu(app, muted, lock_on, english)?;
    *state.tray_menu_key.lock().unwrap() = Some((muted, lock_on, english));
    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("Sodium Dev")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray-open" => show_main_window(app),
            // Mode Senyap from the tray is a plain until-off
            // toggle. The mute model (durations, schedule,
            // persistence) lives in the UI, so the click is
            // forwarded there as an event; the UI flips its
            // manual state and pushes the new effective bool
            // back through set_global_mute, which rebuilds
            // this menu with the authoritative check mark.
            "tray-mute" => {
                let _ = app.emit_to(UI_LABEL, "mute-toggle", ());
            }
            // App lock (v0.15.0): forwarded to the UI, which
            // owns the lock screen; see the "lock-app" event.
            "tray-lock" => {
                let _ = app.emit_to(UI_LABEL, "lock-app", ());
            }
            // "Bebaskan RAM" (v0.18.0): forwarded to the UI,
            // which runs free_ram and shows the toast.
            "tray-free-ram" => {
                let _ = app.emit_to(UI_LABEL, "free-ram", ());
            }
            "tray-quit" => begin_graceful_shutdown(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Switch to a service. Over the "Hidup bareng" limit, the
/// least-recently-used non-pinned webview is destroyed (sessions
/// survive in its on-disk profile). Async on purpose: creating a
/// webview from a sync command can deadlock on Windows.
#[tauri::command]
async fn switch_service(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    url: String,
    http_ack: bool,
) -> Result<(), String> {
    // Lifecycle serialization (v0.16.3): see AppState.lifecycle.
    let _lifecycle = state.lifecycle.lock().unwrap();
    if !valid_id(&id) {
        return Err("invalid service id".into());
    }
    check_service_url(&url, http_ack)?;
    let label = label_for(&id);
    let window = state
        .main_window
        .lock()
        .unwrap()
        .clone()
        .ok_or("main window missing")?;

    if app.get_webview(&label).is_none() {
        // Make room first: creating first and evicting after would
        // peak at limit+1 webviews (and their RAM) for a moment.
        if !state.pinned.lock().unwrap().contains(&id) {
            let max = *state.max_alive.lock().unwrap();
            if max > 0 {
                evict_down_to(&app, &state, max - 1);
            }
        }
        create_service_webview(&app, &state, &window, &id, &url, InitialRole::Main)?;
    }

    // Apply this service's own zoom level to the (possibly just created)
    // webview.
    if let Some(wv) = app.get_webview(&label) {
        let z = state.zoom.lock().unwrap().get(&id).copied().unwrap_or(1.0);
        let _ = wv.set_zoom(z);
    }

    // Bridge attach insurance (v0.10.1): if this webview's
    // handler registration failed silently at creation time,
    // retry it now instead of leaving the bridge dead.
    ensure_bridge_attached(&app, &state, &id);

    // Native webviews stack with the newest on top, so only the
    // target may sit in the service area; the layout pass puts it
    // there (full area, or the main pane in split view), keeps a
    // split companion in its pane, and parks the rest off-screen
    // (not hidden — see park_webview) so their pages keep running
    // unthrottled.
    *state.active.lock().unwrap() = Some(label.clone());
    layout_services(&app, &state, &window);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.set_focus();
    }

    {
        let mut mru = state.alive_mru.lock().unwrap();
        mru.retain(|l| l != &label);
        mru.insert(0, label.clone());
    }

    evict_over_limit(&app, &state);
    Ok(())
}

/// Hand OS keyboard focus back to the active service webview
/// (v0.16.7). The UI calls this when the quick switcher is
/// dismissed without a choice (Escape / outside click): while
/// the palette is up the UI webview holds the focus, and DOM
/// focus alone cannot hand it across native webview controls.
/// No active service (welcome screen) is a successful no-op.
#[tauri::command]
fn focus_active_service(app: tauri::AppHandle, state: State<'_, AppState>) {
    let label = state.active.lock().unwrap().clone();
    if let Some(label) = label {
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.set_focus();
        }
    }
}

/// Destroy least-recently-used non-pinned webviews while more of
/// them are alive than the user's "Hidup bareng" limit. Called after
/// every switch and immediately when the limit itself changes, so
/// lowering the limit takes effect at once instead of on the next
/// switch.
fn evict_over_limit(app: &tauri::AppHandle, state: &AppState) {
    let max_alive = *state.max_alive.lock().unwrap();
    if max_alive == 0 {
        return;
    }
    evict_down_to(app, state, max_alive);
}

/// Destroy LRU non-pinned webviews until at most `target` remain.
fn evict_down_to(app: &tauri::AppHandle, state: &AppState, target: usize) {
    loop {
        let victim: Option<String> = {
            let mru = state.alive_mru.lock().unwrap();
            let pinned = state.pinned.lock().unwrap();
            // While split view is on, its two panes are exempt
            // exactly like pinned services: they neither count
            // towards the limit nor can be chosen as victims.
            let protected = split_protected_labels(state);
            // Services with a download in flight (v0.14.0) are
            // exempt the same way: a DownloadOperation dies
            // with its webview, so evicting its source would
            // silently kill the download mid-flight. (Sources
            // that are not services — "link-popup",
            // "sodium-update" — map to labels that never match
            // a service webview, so they exempt nothing.)
            let downloading: HashSet<String> = state
                .dl_ops
                .lock()
                .unwrap()
                .values()
                .map(|e| label_for(&e.source))
                .collect();
            let non_pinned: Vec<&String> = mru
                .iter()
                .filter(|l| {
                    !pinned.contains(id_from_label(l))
                        && !protected.contains(*l)
                        && !downloading.contains(*l)
                })
                .collect();
            if non_pinned.len() <= target {
                None
            } else {
                // Last non-pinned in MRU order = least recently used.
                non_pinned.last().map(|s| (*s).clone())
            }
        };
        match victim {
            Some(v) => {
                if let Some(wv) = app.get_webview(&v) {
                    let _ = wv.close();
                }
                // A destroyed webview has no live count: clear its
                // badge instead of leaving a stale number behind.
                let _ = app.emit_to(
                    UI_LABEL,
                    "unread-changed",
                    (id_from_label(&v).to_string(), 0usize),
                );
                // Same for its per-webview bridge state: a dead
                // webview must not stay marked as attached.
                clear_bridge_state(state, id_from_label(&v));
                // And its download-observer state (v0.14.0).
                // Eviction can no longer pick a downloading
                // service, so this is belt-and-braces today —
                // but a stale op must never outlive its webview.
                clear_download_state(app, state, &v, id_from_label(&v));
                // And its crash/nav watcher state (v0.18.3):
                // eviction duplicates destroy_webview's cleanup
                // instead of calling it, so the clear lives here
                // too — a crashed victim must not keep its rail
                // marker or recovery panel after eviction.
                clear_crash_state(app, state, id_from_label(&v));
                state.alive_mru.lock().unwrap().retain(|l| l != &v);
                // (T7) The victim can be the active service or
                // the split companion: MRU order does not always
                // put the active service first
                // (split_set_companion inserts the companion at
                // the front; split_swap swaps the panes without
                // touching MRU), and split_exit leaves both
                // panes alive above the limit. A destroyed
                // webview must not stay the active or companion
                // slot — clear it and tell the UI, mirroring
                // close_service / close_webview.
                let victim_id = id_from_label(&v).to_string();
                let was_active = {
                    let mut active = state.active.lock().unwrap();
                    let hit = active.as_deref() == Some(v.as_str());
                    if hit {
                        *active = None;
                    }
                    hit
                };
                let was_companion = {
                    let mut comp = state.companion.lock().unwrap();
                    let hit = comp.as_deref() == Some(v.as_str());
                    if hit {
                        *comp = None;
                    }
                    hit
                };
                if was_active || was_companion {
                    let _ = app.emit_to(UI_LABEL, "service-evicted", victim_id);
                }
            }
            None => break,
        }
    }
}

/// Hide or show all alive service webviews for the lock
/// screen: native webviews layer above the UI, so they would
/// cover it. Hiding is not destroying; sessions stay alive.
/// Modal panels park the panes instead (set_services_parked,
/// v0.19.2); locking from under a modal clears that park, so
/// unlock restores the panes directly. While the link popup
/// is open, the services stay hidden behind it.
#[tauri::command]
fn set_services_visible(app: tauri::AppHandle, state: State<'_, AppState>, visible: bool) {
    *state.services_hidden.lock().unwrap() = !visible;
    if !visible {
        *state.services_parked.lock().unwrap() = false;
    }
    let link_open = *state.link_open.lock().unwrap();
    if !visible || link_open {
        for wv in app.webviews().values() {
            if wv.label().starts_with("service-") {
                let _ = wv.hide();
            } else if wv.label() == POPUP_LABEL {
                if visible && link_open {
                    let _ = wv.show();
                } else {
                    let _ = wv.hide();
                }
            }
        }
        return;
    }
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        let _ = wv.hide();
    }
}

/// Park or restore the service panes while a modal panel
/// owns the screen (v0.19.2). Parking moves the panes
/// off-screen still shown at their final size and leaves
/// background services parked shown untouched, replacing
/// the old hide-everything cycle whose show painted a black
/// first frame and reflowed the page in front of the user.
/// The drawer flag is frozen by the UI for the whole modal,
/// so geometry cannot change under it; a strip change the
/// modal itself caused is synced while still parked, before
/// this restore moves the panes back. The link popup keeps
/// hiding like before: it is hidden while a modal is up and
/// restored only if it is still open when the modal closes.
/// The lock screen never parks; it hides (set_services_visible).
#[tauri::command]
fn set_services_parked(app: tauri::AppHandle, state: State<'_, AppState>, parked: bool) {
    *state.services_parked.lock().unwrap() = parked;
    if parked {
        if let Some(wv) = app.get_webview(POPUP_LABEL) {
            let _ = wv.hide();
        }
    }
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
    if !parked {
        if let Some(wv) = app.get_webview(POPUP_LABEL) {
            if *state.link_open.lock().unwrap() {
                let _ = wv.show();
            } else {
                let _ = wv.hide();
            }
        }
    }
}

/// Take or free the right-side drawer strip (v0.11.1 as
/// set_inbox_open for the notification drawer; generalized
/// to set_drawer_open in v0.14.0 for the downloads drawer;
/// the pinned notification panel shares the strip since
/// v0.19.0). Unlike the modal panels, a drawer does NOT hide
/// the services: the flag is all the layout pass needs — it
/// shrinks the active service by the drawer width (push),
/// and in split mode both panes share what remains. The UI's
/// drawer state machine calls this whenever the strip is
/// taken or freed, and once with `false` at startup, so the
/// flag can never outlive a drawer.
#[tauri::command]
fn set_drawer_open(app: tauri::AppHandle, state: State<'_, AppState>, open: bool) {
    let changed = {
        let mut slot = state.drawer_open.lock().unwrap();
        let changed = *slot != open;
        *slot = open;
        changed
    };
    if changed {
        if let Some(window) = state.main_window.lock().unwrap().clone() {
            layout_services(&app, &state, &window);
        }
    }
}

/// Set the shared drawer strip width. The UI persists the
/// preference (sodium.drawerWidth); Rust only clamps and
/// relayouts so the active service widens as the panel
/// narrows. During a drag the polling thread owns the width
/// and this command stands aside, so two drivers never queue
/// full layouts against each other.
#[tauri::command]
fn set_drawer_width(app: tauri::AppHandle, state: State<'_, AppState>, width: f64) {
    if state.drawer_dragging.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let w = clamp_drawer_width(width).round();
    let changed = {
        let mut cur = state.drawer_w.lock().unwrap();
        let changed = (*cur - w).abs() > 0.5;
        *cur = w;
        changed
    };
    if changed {
        if let Some(window) = state.main_window.lock().unwrap().clone() {
            layout_services(&app, &state, &window);
        }
    }
}

/// Begin a drawer resize drag. Rust is the single drag
/// owner: the thread polls the cursor about once per frame
/// (a UI pointermove drag would die the moment the cursor
/// crossed a native service webview), reads only the latest
/// position, ignores unchanged widths, relayouts, and
/// reports the width to the UI as "drawer-width". The
/// session ends when the left button comes up, the drawer
/// closes, or drawer_drag_stop lands; the final width goes
/// out as "drawer-drag-end" for the UI to persist. Cancel
/// restores the start width. A heartbeat event keeps the
/// UI watchdog from killing a long still hold.
#[tauri::command]
fn drawer_drag_start(app: tauri::AppHandle, state: State<'_, AppState>, grab_offset: f64) {
    if state
        .drawer_dragging
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    state
        .drawer_drag_cancel
        .store(false, std::sync::atomic::Ordering::SeqCst);
    *state.drawer_drag_start_w.lock().unwrap() = *state.drawer_w.lock().unwrap();
    let grab = if grab_offset.is_finite() {
        grab_offset.clamp(0.0, 24.0)
    } else {
        0.0
    };
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        let mut last_alive = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let state = app.state::<AppState>();
            let stop = !state.drawer_dragging.load(std::sync::atomic::Ordering::SeqCst)
                || !left_button_down()
                || !*state.drawer_open.lock().unwrap()
                || std::time::Instant::now() > deadline;
            if stop {
                state
                    .drawer_dragging
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                if state
                    .drawer_drag_cancel
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    *state.drawer_w.lock().unwrap() =
                        clamp_drawer_width(*state.drawer_drag_start_w.lock().unwrap());
                }
                let w = *state.drawer_w.lock().unwrap();
                if let Some(window) = state.main_window.lock().unwrap().clone() {
                    layout_services(&app, &state, &window);
                }
                let _ = app.emit_to(UI_LABEL, "drawer-drag-end", w);
                return;
            }
            let window = match state.main_window.lock().unwrap().clone() {
                Some(w) => w,
                None => continue,
            };
            let Ok(pos) = window.cursor_position() else {
                continue;
            };
            let scale = window.scale_factor().unwrap_or(1.0);
            if scale <= 0.0 {
                continue;
            }
            let size = logical_inner_size(&window);
            let x = pos.x / scale;
            let current = *state.drawer_w.lock().unwrap();
            if let Some(w) = drawer_drag_next_width(current, size.width, x, grab) {
                *state.drawer_w.lock().unwrap() = w;
                layout_services(&app, &state, &window);
                let _ = app.emit_to(UI_LABEL, "drawer-width", w);
                last_alive = std::time::Instant::now();
            } else if last_alive.elapsed() >= std::time::Duration::from_secs(5) {
                let _ = app.emit_to(UI_LABEL, "drawer-drag-alive", current);
                last_alive = std::time::Instant::now();
            }
        }
    });
}

#[tauri::command]
fn drawer_drag_stop(state: State<'_, AppState>, cancel: bool) {
    if cancel {
        state
            .drawer_drag_cancel
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    state
        .drawer_dragging
        .store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Open the link popup over the active service, or navigate it if it is
/// already open. The active service webview is hidden while the popup is
/// open: the UI's link bar sits in the strip above the popup and would
/// otherwise be covered by the (native) service webview.
/// Async for the same WebView2 reason as switch_service.
#[tauri::command]
async fn open_link_popup(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    url: String,
    source: Option<String>,
) -> Result<(), String> {
    if !valid_url(&url) {
        return Err("invalid url".into());
    }
    let window = state
        .main_window
        .lock()
        .unwrap()
        .clone()
        .ok_or("main window missing")?;
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    *state.link_open.lock().unwrap() = true;
    // The popup is wanted again (v0.16.1): any deferred
    // close standing from a download still running in it
    // is cancelled — the webview stays in use.
    state
        .popup_close_deferred
        .store(false, std::sync::atomic::Ordering::SeqCst);
    // Remember which service this popup belongs to (v0.19.7),
    // so its permission handler can answer mic/camera from
    // that service's media policy. A live source service wins;
    // a link clicked inside the popup itself ("link-popup")
    // keeps the previous origin; with neither, fall back to
    // the active service once.
    {
        let live_source = source
            .clone()
            .filter(|s| app.get_webview(&label_for(s)).is_some());
        let mut slot = state.popup_source.lock().unwrap();
        if let Some(s) = live_source {
            *slot = Some(s);
        } else if slot.is_none() {
            *slot = state
                .active
                .lock()
                .unwrap()
                .clone()
                .map(|label| id_from_label(&label).to_string());
        }
    }
    let active = state.active.lock().unwrap().clone();
    if let Some(active_label) = &active {
        if let Some(wv) = app.get_webview(active_label) {
            let _ = wv.hide();
        }
    }
    // In split view the companion pane would cover the popup's
    // right half the same way, so it hides too.
    let companion = state.companion.lock().unwrap().clone();
    if let Some(comp_label) = &companion {
        if let Some(wv) = app.get_webview(comp_label) {
            let _ = wv.hide();
        }
    }
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        // Re-navigation of the live popup (v0.19.1): fresh
        // initial load state under the same incarnation, so
        // its bar covers this wait too.
        let incarnation = restart_load_state(&app, &state, POPUP_LABEL, &url);
        attach_popup_watchers(&app, &wv, incarnation);
        let _ = wv.navigate(parsed);
        let (pos, size) = popup_bounds(&window, *state.drawer_open.lock().unwrap(), sidebar_w(&state), *state.drawer_w.lock().unwrap());
        set_bounds_logical(&wv, pos, size);
        let _ = wv.show();
    } else {
        // The popup shares the profile of the service the link
        // came from (v0.18.2): its own empty profile asked for a
        // fresh login on every site. A source that is not a live
        // service (a link clicked inside the popup itself) falls
        // back to the active service; with no active service the
        // popup keeps its own folder.
        let profile_id = source
            .filter(|s| app.get_webview(&label_for(s)).is_some())
            .or_else(|| {
                state
                    .active
                    .lock()
                    .unwrap()
                    .clone()
                    .map(|label| id_from_label(&label).to_string())
            });
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|e| e.to_string())?
            .join("profiles")
            .join(profile_id.as_deref().unwrap_or("link-popup"));
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        let app_for_links = app.clone();
        let mut popup_incarnation_slot =
            std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let builder = WebviewBuilder::new(POPUP_LABEL, WebviewUrl::External(parsed))
            .data_directory(data_dir)
            .disable_drag_drop_handler()
            // Same loading-bar safety net as services
            // (v0.19.1): only lifts/closes the id-less
            // initial state.
            .on_page_load({
                let app_for_load = app.clone();
                let incarnation_slot = std::sync::Arc::new(
                    std::sync::atomic::AtomicU64::new(0),
                );
                popup_incarnation_slot = incarnation_slot.clone();
                move |_wv, payload| {
                    let incarnation =
                        incarnation_slot.load(std::sync::atomic::Ordering::SeqCst);
                    if incarnation == 0 {
                        return;
                    }
                    let event = match payload.event() {
                        PageLoadEvent::Started => LoadEvent::PageStarted,
                        PageLoadEvent::Finished => LoadEvent::PageFinished,
                    };
                    apply_load_event(&app_for_load, POPUP_LABEL, incarnation, event);
                }
            })
            .on_new_window(move |u, _features| {
                let _ = app_for_links.emit_to(UI_LABEL, "link-clicked", ("link-popup", u.to_string()));
                NewWindowResponse::Deny
            })
            .on_download(make_download_handler(
                app.clone(),
                state.download_dir.clone(),
                "link-popup".to_string(),
            ))
            // Mic/camera in the popup (v0.19.7): a call window
            // opened by a service page lands here, and without
            // a handler WebView2 denied its camera silently
            // ("Couldn't switch camera device"). Answer from
            // the origin service's media policy, exactly like
            // the service webview; a service set to Tolak stays
            // denied, and an unknown origin allows nothing.
            // Every other permission kind keeps the WebView2
            // default: notifications in the popup stay
            // unrecorded and unanswered, as before.
            .on_permission_request({
                let app_for_perm = app.clone();
                move |_, kind| match kind {
                    PermissionKind::Microphone | PermissionKind::Camera => {
                        let state = app_for_perm.state::<AppState>();
                        let source = state.popup_source.lock().unwrap().clone();
                        let policy = state.media_policy.lock().unwrap();
                        media_permission_response(
                            source
                                .as_deref()
                                .and_then(|id| policy.get(id).map(String::as_str)),
                            source.is_some(),
                        )
                    }
                    _ => PermissionResponse::Default,
                }
            });
        let (pos, size) = popup_bounds(&window, *state.drawer_open.lock().unwrap(), sidebar_w(&state), *state.drawer_w.lock().unwrap());
        // Initial load state before add_child (v0.19.1),
        // like services: the first NavigationStarting may
        // fire before the watchers attach.
        let incarnation = begin_load_state(&app, &state, POPUP_LABEL, &url);
        popup_incarnation_slot
            .store(incarnation, std::sync::atomic::Ordering::SeqCst);
        let wv = match window.add_child(builder, pos, size) {
            Ok(wv) => wv,
            Err(e) => {
                clear_load_state(&app, &state, POPUP_LABEL, Some(incarnation));
                return Err(e.to_string());
            }
        };
        attach_popup_watchers(&app, &wv, incarnation);
        // Download observer (v0.14.0), same as the services.
        attach_download_observer(&app, &wv, "link-popup", Some(incarnation));
    }
    Ok(())
}

/// Close the link popup and bring the service layout back
/// (single mode or both split panes, via the layout pass).
///
/// A popup with a download in flight is NOT destroyed
/// (v0.16.1): the DownloadOperation dies with its webview —
/// the same fact that exempts a downloading service from
/// eviction — so destroying it here orphaned the download:
/// its handle was dropped by clear_download_state, no
/// terminal event could ever reach the UI, and the
/// drawer's row froze mid-download with Jeda / Batal
/// calling into nothing. Instead the popup is only hidden
/// and the close is deferred; settle_popup_close destroys
/// it once its last download leaves dl_ops.
#[tauri::command]
fn close_link_popup(app: tauri::AppHandle, state: State<'_, AppState>) {
    *state.link_open.lock().unwrap() = false;
    let popup_busy = state
        .dl_ops
        .lock()
        .unwrap()
        .values()
        .any(|e| e.source == "link-popup");
    if popup_busy {
        state
            .popup_close_deferred
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(wv) = app.get_webview(POPUP_LABEL) {
            let _ = wv.hide();
        }
        if let Some(window) = state.main_window.lock().unwrap().clone() {
            layout_services(&app, &state, &window);
        }
        return;
    }
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        let _ = wv.close();
    }
    // The popup webview is destroyed: its download-observer
    // registration must not outlive it, or a re-opened popup
    // would never be observed again (v0.14.0).
    clear_download_state(&app, &state, POPUP_LABEL, "link-popup");
    clear_popup_load_state(&app, &state);
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
}

/// Open a link in the user's default browser (the link bar's escape
/// hatch). http/https only, passed as a single argument (no shell).
#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("only http/https links can be opened externally".into());
    }
    // Porting Fase 0: the opener differs per OS — Explorer on
    // Windows, `open` on macOS, `xdg-open` on Linux/other Unix.
    // The URL still goes as a single argument (no shell).
    #[cfg(target_os = "windows")]
    let opener = "explorer";
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let opener = "xdg-open";
    std::process::Command::new(opener)
        .arg(parsed.as_str())
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Register the update installer the UI found (v0.19.3):
/// the expected SHA-256, size, and version of the newest
/// release asset. Rust validates the shape (see
/// validate_installer_registration) and stores it in the
/// pending slot, replacing any older registration and
/// forgetting any path recorded for it. The path itself
/// is recorded later by Rust's own download handler when
/// the sodium-update download finishes.
#[tauri::command]
fn register_update_installer(
    state: State<'_, AppState>,
    sha256: String,
    size: u64,
    version: String,
) -> Result<(), String> {
    let _ = (&sha256, size, &version);
    return Err("Pembaruan dimatikan pada Sodium Dev.".to_string());
    #[allow(unreachable_code)]
    validate_installer_registration(&sha256, size, &version, env!("CARGO_PKG_VERSION"))?;
    *state.pending_installer.lock().unwrap() = Some(PendingInstaller {
        sha256: sha256.to_ascii_lowercase(),
        size,
        version: version.trim().to_string(),
        path: None,
    });
    Ok(())
}

/// Forget the pending installer registration entirely
/// (v0.19.3): the update check found nothing newer, or
/// the UI is abandoning the update flow.
#[tauri::command]
fn clear_update_installer(state: State<'_, AppState>) {
    *state.pending_installer.lock().unwrap() = None;
}

/// Status of the pending installer for the update panel
/// (v0.19.3). This only reports; run_installer checks
/// everything again itself before spawning, so a stale
/// or lying status can never launch anything.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VerifyPendingInstaller {
    registered: bool,
    downloaded: bool,
    size_ok: bool,
    hash_ok: bool,
    version: Option<String>,
}

#[tauri::command]
fn verify_pending_installer(state: State<'_, AppState>) -> VerifyPendingInstaller {
    let pending = state.pending_installer.lock().unwrap().clone();
    let Some(pending) = pending else {
        return VerifyPendingInstaller {
            registered: false,
            downloaded: false,
            size_ok: false,
            hash_ok: false,
            version: None,
        };
    };
    let mut downloaded = false;
    let mut size_ok = false;
    let mut hash_ok = false;
    if let Some(path) = pending.path.as_ref() {
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.is_file() {
                downloaded = true;
                size_ok = meta.len() == pending.size;
                // Hash only inside the sane installer
                // window: a swapped-in huge file must not
                // turn a status check into a long read.
                // Its hash_ok stays false either way,
                // because the size already disagrees.
                if meta.len() <= INSTALLER_MAX_BYTES {
                    hash_ok = sha256_file(path)
                        .map(|hash| hash == pending.sha256)
                        .unwrap_or(false);
                }
            }
        }
    }
    VerifyPendingInstaller {
        registered: true,
        downloaded,
        size_ok,
        hash_ok,
        version: Some(pending.version),
    }
}

/// Clear the pending slot only if it still holds this
/// exact registration, so a newer registration made in
/// the meantime is never wiped by an older attempt.
fn clear_pending_installer_if(state: &AppState, snapshot: &PendingInstaller) {
    let mut slot = state.pending_installer.lock().unwrap();
    if slot.as_ref() == Some(snapshot) {
        *slot = None;
    }
}

/// Launch the registered update installer, then exit so
/// it can replace the running app (v0.19.3). Takes no
/// path: the file is the one Rust recorded from the
/// sodium-update download, and it runs only when its
/// size matches the registration exactly and its
/// SHA-256, computed here, matches too. A size or hash
/// failure clears the registration, so the way back is
/// always the same: check for updates and download
/// again, or download manually from the release page.
/// The small window between hashing and spawning is
/// accepted and recorded in the blueprint; closing it
/// fully waits for Authenticode signing.
#[tauri::command]
fn run_installer(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let _ = (&app, &state);
    return Err("Pembaruan dimatikan pada Sodium Dev.".to_string());
    #[allow(unreachable_code)]
    let pending = state.pending_installer.lock().unwrap().clone();
    let Some(pending) = pending else {
        return Err(
            "Belum ada installer pembaruan yang terdaftar. \
             Periksa pembaruan lagi, lalu unduh installernya."
                .into(),
        );
    };
    let Some(path) = pending.path.clone() else {
        return Err(
            "Installer pembaruan belum selesai diunduh. Unduh installernya dulu.".into(),
        );
    };
    // Kept from the old command: only a .exe may run.
    // A renamed download keeps its registration, so
    // renaming it back or downloading again recovers.
    let is_exe = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if !is_exe {
        return Err(
            "Berkas installer bukan .exe. Unduh ulang installernya dari panel pembaruan."
                .into(),
        );
    }
    let Ok(meta) = std::fs::metadata(&path) else {
        return Err(
            "Berkas installer tidak ditemukan, mungkin sudah dipindah atau dihapus. \
             Unduh ulang installernya."
                .into(),
        );
    };
    if !meta.is_file() {
        return Err(
            "Berkas installer tidak ditemukan, mungkin sudah dipindah atau dihapus. \
             Unduh ulang installernya."
                .into(),
        );
    }
    let size_ok = meta.len() == pending.size;
    if !size_ok {
        clear_pending_installer_if(&state, &pending);
        return Err(
            "Ukuran installer tidak cocok dengan data rilis. \
             Periksa pembaruan lagi, lalu unduh ulang installernya."
                .into(),
        );
    }
    let hash_ok = sha256_file(&path)
        .map(|hash| hash == pending.sha256)
        .unwrap_or(false);
    if installer_gate(true, true, size_ok, hash_ok) != InstallerGate::Allow {
        clear_pending_installer_if(&state, &pending);
        return Err(
            "Hash installer tidak cocok dengan data rilis, berkasnya mungkin rusak \
             atau sudah diganti. Periksa pembaruan lagi, lalu unduh ulang installernya."
                .into(),
        );
    }
    if let Some(window) = app.get_window("main") {
        save_window_state(&app, &window);
    }
    // A spawn failure keeps the registration: the file
    // itself verified, so trying Instal again is a sane
    // recovery once whatever blocked it is gone.
    std::process::Command::new(&path)
        .spawn()
        .map_err(|e| format!("Installer gagal dijalankan: {e}"))?;
    clear_pending_installer_if(&state, &pending);
    app.exit(0);
    Ok(())
}

/// Destroy one service's webview and forget it (used when the user
/// deletes the service from the sidebar).
#[tauri::command]
async fn close_service(app: tauri::AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    // Lifecycle serialization (v0.16.3): see AppState.lifecycle.
    let _lifecycle = state.lifecycle.lock().unwrap();
    let label = label_for(&id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.close();
    }
    let _ = app.emit_to(UI_LABEL, "unread-changed", (id.clone(), 0usize));
    clear_bridge_state(&state, &id);
    // The webview is gone, so its downloads die with it
    // (v0.14.0): drop their observer entries rather than
    // leaving Batal / Jeda / Lanjut aimed at a dead object.
    // The UI is told about each dropped entry (v0.16.1).
    clear_download_state(&app, &state, &label, &id);
    clear_crash_state(&app, &state, &id);
    // The remembered creation URL dies with the service
    // itself (v0.18.3) — destroy_webview keeps it, because
    // crash recovery recreates from it.
    state.service_urls.lock().unwrap().remove(&id);
    state.alive_mru.lock().unwrap().retain(|l| l != &label);
    let mut active = state.active.lock().unwrap();
    if active.as_deref() == Some(label.as_str()) {
        *active = None;
    }
    drop(active);
    // A destroyed webview cannot stay the split companion; the
    // UI keeps its own stored choice and re-creates it on the
    // next split entry if it still wants this service there.
    let mut comp = state.companion.lock().unwrap();
    if comp.as_deref() == Some(label.as_str()) {
        *comp = None;
    }
    drop(comp);
    // The per-service settings die with the service (v0.16.3):
    // a service re-added later under the same id starts from
    // the same defaults as a brand-new one — no inherited
    // notification/media policy, no inherited pin — instead of
    // silently keeping this incarnation's entries, and the
    // maps stop growing for the app's whole lifetime. (Zoom is
    // re-pushed by the UI on every switchTo, so dropping it
    // here cannot strand a re-added service at a wrong zoom.)
    state.zoom.lock().unwrap().remove(&id);
    state.notif_policy.lock().unwrap().remove(&id);
    state.media_policy.lock().unwrap().remove(&id);
    state.pinned.lock().unwrap().remove(&id);
    // Delete the profile folder too: it holds cookies and session
    // tokens that must not outlive the service. WebView2 can keep
    // the files locked briefly after the webview closes, so a
    // failed first attempt retries in the background.
    if valid_id(&id) {
        if let Ok(dir) = app.path().app_data_dir() {
            let profile = dir.join("profiles").join(&id);
            if profile.exists() && std::fs::remove_dir_all(&profile).is_err() {
                // Capture this id's profile generation before
                // spawning the retry (v0.16.3): if the service
                // is created again while the retries are still
                // running — same catalog slug, same id, same
                // folder — create_service_webview bumps the
                // generation, and the retry must abandon its
                // loop rather than delete the NEW incarnation's
                // live session folder. The webview-existence
                // check is a second layer on top of the epoch.
                let gen_at_close = state
                    .profile_gen
                    .lock()
                    .unwrap()
                    .get(&id)
                    .copied()
                    .unwrap_or(0);
                let app_retry = app.clone();
                let id_retry = id.clone();
                std::thread::spawn(move || {
                    for _ in 0..5 {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        let retry_state = app_retry.state::<AppState>();
                        let gen_now = retry_state
                            .profile_gen
                            .lock()
                            .unwrap()
                            .get(&id_retry)
                            .copied()
                            .unwrap_or(0);
                        if gen_now != gen_at_close
                            || app_retry.get_webview(&label).is_some()
                        {
                            break;
                        }
                        if !profile.exists() || std::fs::remove_dir_all(&profile).is_ok() {
                            break;
                        }
                    }
                });
            }
        }
    }
    Ok(())
}

/// Destroy one service's webview and forget it, but KEEP its
/// profile folder (session survives). Used by config import, where
/// a removed or re-URLed service must stop running without losing
/// the login it may need again if the config is re-imported.
/// Shared with free_ram below; the caller holds the lifecycle
/// lock (v0.16.3), so this helper takes none.
fn destroy_webview(app: &tauri::AppHandle, state: &AppState, id: &str) {
    let label = label_for(id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.close();
    }
    let _ = app.emit_to(UI_LABEL, "unread-changed", (id.to_string(), 0usize));
    clear_bridge_state(state, id);
    // Same download-observer cleanup as close_service
    // (v0.14.0): the webview is gone, its downloads with it.
    clear_download_state(app, state, &label, id);
    // Crash/nav watcher state dies with the webview too
    // (v0.18.3); a marked service reports recovered so the
    // UI marker and panel clear with it.
    clear_crash_state(app, state, id);
    state.alive_mru.lock().unwrap().retain(|l| l != &label);
    let mut active = state.active.lock().unwrap();
    if active.as_deref() == Some(label.as_str()) {
        *active = None;
    }
    drop(active);
    // Same companion cleanup as close_service: a destroyed
    // webview cannot stay the split companion.
    let mut comp = state.companion.lock().unwrap();
    if comp.as_deref() == Some(label.as_str()) {
        *comp = None;
    }
}

#[tauri::command]
async fn close_webview(app: tauri::AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    // Lifecycle serialization (v0.16.3): see AppState.lifecycle.
    let _lifecycle = state.lifecycle.lock().unwrap();
    destroy_webview(&app, &state, &id);
    Ok(())
}

/// "Bebaskan RAM" (v0.18.0): destroy every alive service webview
/// except the active one, pinned ones, the split companion, and
/// services with a download in flight. The exemptions reuse the
/// eviction machine's own sets (split_protected_labels +
/// dl_ops), so the two paths cannot drift apart; the active
/// service is the one extra exemption, because eviction may
/// take it (see T7 in evict_down_to) while freeing RAM must
/// never blank the screen. Sessions survive: destroy_webview
/// keeps the profile folder, so a closed service re-opens in
/// 1-3 s when picked again. Returns how many were closed, so
/// the UI toast can say the honest number.
#[tauri::command]
async fn free_ram(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    // S28: async + lifecycle, like the five lifecycle commands —
    // a sync command runs on the main thread, and evicting from
    // there while a switch holds the lock would deadlock.
    let _lifecycle = state.lifecycle.lock().unwrap();
    let victims: Vec<String> = {
        let alive = state.alive_mru.lock().unwrap().clone();
        let pinned = state.pinned.lock().unwrap();
        // While split view is on, its two panes are exempt
        // exactly like pinned services (see evict_down_to).
        let protected = split_protected_labels(&state);
        // Services with a download in flight (v0.14.0) are
        // exempt the same way: a DownloadOperation dies
        // with its webview, so closing its source would
        // silently kill the download mid-flight.
        let downloading: HashSet<String> = state
            .dl_ops
            .lock()
            .unwrap()
            .values()
            .map(|e| label_for(&e.source))
            .collect();
        let active = state.active.lock().unwrap().clone();
        alive
            .into_iter()
            .filter(|l| {
                Some(l.as_str()) != active.as_deref()
                    && !pinned.contains(id_from_label(l))
                    && !protected.contains(l)
                    && !downloading.contains(l)
            })
            .collect()
    };
    let count = victims.len();
    for label in &victims {
        destroy_webview(&app, &state, id_from_label(label));
    }
    Ok(count)
}

#[tauri::command]
async fn set_pinned(app: tauri::AppHandle, state: State<'_, AppState>, id: String, pinned: bool) -> Result<(), String> {
    // S28: async + lifecycle, like the five lifecycle commands —
    // a sync command runs on the main thread, and evicting from
    // there while a switch holds the lock would deadlock.
    let _lifecycle = state.lifecycle.lock().unwrap();
    {
        let mut set = state.pinned.lock().unwrap();
        if pinned {
            set.insert(id);
        } else {
            set.remove(&id);
        }
    }
    // Unpinning can put the alive count over the limit; evict now
    // instead of waiting for the next switch.
    if !pinned {
        evict_over_limit(&app, &state);
    }
    Ok(())
}

/// Set how many non-pinned services may be alive at once. 0 = unlimited.
#[tauri::command]
async fn set_max_alive(app: tauri::AppHandle, state: State<'_, AppState>, max: usize) -> Result<(), String> {
    // S28: async + lifecycle, like the five lifecycle commands —
    // a sync command runs on the main thread, and evicting from
    // there while a switch holds the lock would deadlock.
    let _lifecycle = state.lifecycle.lock().unwrap();
    *state.max_alive.lock().unwrap() = max;
    evict_over_limit(&app, &state);
    Ok(())
}

/// Set the page zoom for one service (1.0 = 100%). Stored per service so
/// a newly created webview gets its own service's zoom, and applied at
/// once when that service's webview is already alive.
#[tauri::command]
fn set_service_zoom(app: tauri::AppHandle, state: State<'_, AppState>, id: String, scale: f64) {
    // S29: defence in depth — a wild scale from an import is
    // clamped here too, like split_set_ratio clamps its ratio.
    let scale = scale.clamp(0.5, 2.0);
    state.zoom.lock().unwrap().insert(id.clone(), scale);
    if let Some(wv) = app.get_webview(&label_for(&id)) {
        let _ = wv.set_zoom(scale);
    }
}

/// Set one service's notification permission policy: "allow"
/// (answer Allow), "default" (leave the request to WebView2) or
/// "deny". Unknown values fall back to "allow", the historical
/// behaviour. The service webview's permission handler reads this
/// map on every request, so the change also reaches webviews that
/// are already alive.
#[tauri::command]
fn set_service_notif(state: State<'_, AppState>, id: String, mode: String) {
    let mode = match mode.as_str() {
        "default" | "deny" => mode,
        _ => "allow".to_string(),
    };
    state.notif_policy.lock().unwrap().insert(id, mode);
}

/// Answer for a microphone/camera permission request from a
/// stored policy value. `has_source` is false only for a popup
/// whose origin service is unknown: then nothing is allowed on
/// its behalf and the request falls to the WebView2 default.
/// A known service without a policy entry keeps the historical
/// allow, and "deny" always denies (v0.19.7).
fn media_permission_response(policy: Option<&str>, has_source: bool) -> PermissionResponse {
    if !has_source {
        return PermissionResponse::Default;
    }
    match policy {
        Some("default") => PermissionResponse::Default,
        Some("deny") => PermissionResponse::Deny,
        _ => PermissionResponse::Allow,
    }
}

/// Set one service's microphone/camera permission policy:
/// "allow" (answer Allow), "default" (leave the request to
/// WebView2) or "deny". Unknown values fall back to "allow",
/// mirroring set_service_notif. The service webview's permission
/// handler reads this map on every request, so the change also
/// reaches webviews that are already alive.
#[tauri::command]
fn set_service_media(state: State<'_, AppState>, id: String, mode: String) {
    let mode = match mode.as_str() {
        "default" | "deny" => mode,
        _ => "allow".to_string(),
    };
    state.media_policy.lock().unwrap().insert(id, mode);
}

/// Set the global Mode Senyap override (v0.13.0): while on,
/// the service webviews' permission handler answers Deny to
/// every notification request, ahead of the per-service
/// policies (which stay untouched underneath). The UI owns
/// the whole model — manual duration, the Jadwal Tenang
/// schedule, persistence — and pushes only the effective
/// bool: at startup, on every settings change, and on a
/// periodic re-evaluation tick so a schedule boundary or an
/// expiring duration lands on time. The permission handler
/// reads the flag on every request, so the change also
/// reaches webviews that are already alive (for their NEXT
/// request; a permission a page already holds is stored in
/// its WebView2 profile and cannot be revoked from here).
/// When the value actually flips, the tray menu is rebuilt
/// so its Mode Senyap check mark shows the new state.
#[tauri::command]
fn set_global_mute(app: tauri::AppHandle, state: State<'_, AppState>, muted: bool) {
    let flipped = {
        let mut flag = state.global_mute.lock().unwrap();
        let flipped = *flag != muted;
        *flag = muted;
        flipped
    };
    if flipped {
        refresh_tray_menu(&app, &state);
    }
}

/// Rebuild the tray menu from the current mute + lock state
/// (its two stateful items). Called whenever either flips.
fn refresh_tray_menu(app: &tauri::AppHandle, state: &AppState) {
    let muted = *state.global_mute.lock().unwrap();
    let lock_on = *state.lock_configured.lock().unwrap();
    let english = state.language.lock().unwrap().as_str() == "en";
    let key = (muted, lock_on, english);
    if *state.tray_menu_key.lock().unwrap() == Some(key) {
        return;
    }
    if let Some(tray) = app.tray_by_id("main-tray") {
        if let Ok(menu) = make_tray_menu(app, muted, lock_on, english) {
            if tray.set_menu(Some(menu)).is_ok() {
                *state.tray_menu_key.lock().unwrap() = Some(key);
            }
        }
    }
}

/// Enter split view (v0.9.0): the active service becomes the
/// main (left) pane at the given ratio; a chosen companion takes
/// the right pane, otherwise the right side stays empty for the
/// UI's companion picker. The layout pass enforces the gate, so
/// entering while the gate fails simply changes nothing visible.
#[tauri::command]
fn split_enter(app: tauri::AppHandle, state: State<'_, AppState>, ratio: f64) {
    // R45: clamp like split_set_ratio — the stored value must
    // stay in range even for direct invokes.
    *state.split_ratio.lock().unwrap() = ratio.clamp(0.05, 0.95);
    *state.split_mode.lock().unwrap() = true;
    *state.companion_picking.lock().unwrap() = false;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
}

/// Leave split view: the companion is parked by the layout pass
/// (never closed — leaving split must not kill anything), and
/// the main pane takes the full content area again.
#[tauri::command]
async fn split_exit(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // S28: async + lifecycle, like the five lifecycle commands —
    // a sync command runs on the main thread, and evicting from
    // there while a switch holds the lock would deadlock.
    let _lifecycle = state.lifecycle.lock().unwrap();
    *state.split_mode.lock().unwrap() = false;
    *state.companion_picking.lock().unwrap() = false;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
    // S2 (v0.17.2): leaving split can leave two webviews alive
    // above the "Hidup bareng" limit — evict back down to it,
    // like set_max_alive and unpin do.
    evict_over_limit(&app, &state);
    Ok(())
}

/// Choose (or clear, with None) the split companion. Creating the
/// companion's webview follows the same rules as a switch —
/// own profile folder, own zoom, permission handlers — except
/// eviction: while split is on the two panes are protected (see
/// split_protected_labels), so creating the companion may exceed
/// the "Hidup bareng" limit as a special case. Async for the
/// same WebView2 reason as switch_service.
#[tauri::command]
async fn split_set_companion(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
    url: Option<String>,
    http_ack: bool,
) -> Result<(), String> {
    // Lifecycle serialization (v0.16.3): see AppState.lifecycle.
    let _lifecycle = state.lifecycle.lock().unwrap();
    let window = state
        .main_window
        .lock()
        .unwrap()
        .clone()
        .ok_or("main window missing")?;
    if let (Some(id), Some(url)) = (id, url) {
        if !valid_id(&id) {
            return Err("invalid service id".into());
        }
        check_service_url(&url, http_ack)?;
        let label = label_for(&id);
        if app.get_webview(&label).is_none() {
            create_service_webview(
                &app,
                &state,
                &window,
                &id,
                &url,
                InitialRole::Companion,
            )?;
        }
        // Same bridge attach insurance as switch_service
        // (v0.10.1): a companion webview that already existed
        // gets a registration retry if its first one failed.
        ensure_bridge_attached(&app, &state, &id);
        *state.companion.lock().unwrap() = Some(label.clone());
        let mut mru = state.alive_mru.lock().unwrap();
        mru.retain(|l| l != &label);
        mru.insert(0, label);
    } else {
        *state.companion.lock().unwrap() = None;
    }
    // Choosing (or clearing) the companion ends any replace
    // pick in progress: the new companion shows under its
    // header strip, not parked behind the picker.
    *state.companion_picking.lock().unwrap() = false;
    layout_services(&app, &state, &window);
    Ok(())
}

/// Enter or leave "replace companion" picking (v0.9.1): while
/// picking, the layout parks the current companion so the UI's
/// picker owns the right pane; leaving picking (the UI's Batal
/// / Esc, or a choice — which goes through split_set_companion
/// and resets the flag itself) restores it under its header
/// strip. Pure flag + relayout: nothing is created, closed or
/// destroyed here.
#[tauri::command]
fn split_set_picking(app: tauri::AppHandle, state: State<'_, AppState>, picking: bool) {
    *state.companion_picking.lock().unwrap() = picking;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
}

/// Whether a split role swap may run: split is on and the
/// gate passes, nothing owns the screen over the panes
/// (lock, hidden services, modal park, link popup), and the
/// two panes are distinct live choices. Pure for tests.
fn split_swap_allowed(
    split_on: bool,
    gate_ok: bool,
    blocked: bool,
    active: &Option<String>,
    companion: &Option<String>,
) -> bool {
    split_on
        && gate_ok
        && !blocked
        && matches!((active, companion), (Some(a), Some(c)) if a != c)
}

/// Swap the two split panes: the companion becomes the main
/// service (Rust's active) and the main becomes the companion.
/// Both webviews already exist, so this is a pure relayout.
/// Only the explicit "Tukar peran" choice reaches this
/// command; Rust re-validates the state, and a refusal
/// leaves both roles exactly as they were.
#[tauri::command]
fn split_swap(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let active = state.active.lock().unwrap().clone();
    let companion = state.companion.lock().unwrap().clone();
    let blocked = *state.app_locked.lock().unwrap()
        || *state.services_hidden.lock().unwrap()
        || *state.services_parked.lock().unwrap()
        || *state.link_open.lock().unwrap();
    let allowed = split_swap_allowed(
        *state.split_mode.lock().unwrap(),
        *state.gate_ok.lock().unwrap(),
        blocked,
        &active,
        &companion,
    );
    if !allowed {
        return Err("split-swap-blocked".into());
    }
    if let (Some(a), Some(c)) = (active, companion) {
        *state.active.lock().unwrap() = Some(c);
        *state.companion.lock().unwrap() = Some(a);
    }
    *state.companion_picking.lock().unwrap() = false;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
    Ok(())
}

/// Set the split ratio (divider keyboard control, double-click
/// reset). The stored value is the requested ratio; the layout
/// pass clamps it against the current content width.
#[tauri::command]
fn split_set_ratio(app: tauri::AppHandle, state: State<'_, AppState>, ratio: f64) {
    *state.split_ratio.lock().unwrap() = ratio.clamp(0.05, 0.95);
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
}

/// Whether the split double gate currently passes, recomputed
/// fresh (the UI also receives "split-gate" events on changes).
#[tauri::command]
fn split_gate(state: State<'_, AppState>) -> bool {
    match state.main_window.lock().unwrap().clone() {
        Some(w) => compute_split_gate(&w),
        None => false,
    }
}

/// Whether the left mouse button is currently down, asked of
/// Windows directly. The divider drag session polls this because
/// Sodium's own UI cannot be trusted to see the release: during
/// the drag the cursor spends most of its time over the native
/// service webviews, which swallow the pointer events.
#[cfg(target_os = "windows")]
fn left_button_down() -> bool {
    extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_LBUTTON: i32 = 0x01;
    (unsafe { GetAsyncKeyState(VK_LBUTTON) } as u16 & 0x8000) != 0
}

#[cfg(not(target_os = "windows"))]
fn left_button_down() -> bool {
    true
}

/// Begin a split-divider drag session. A background thread polls
/// the global cursor position (Window::cursor_position) roughly
/// every frame, turns it into a split ratio, stores it, relays
/// out (throttled by the poll rate itself) and reports it to the
/// UI as "split-ratio" so the divider strip and its
/// aria-valuenow follow. The session ends when the left button
/// comes up — wherever the cursor is by then — and the final
/// ratio goes out as "split-drag-end" for the UI to persist. A
/// naive pointer-capture drag in the UI would break the moment
/// the cursor crossed a native webview, which is most of the
/// drag. The 120 s cap is a safety net for a session whose
/// window vanished mid-drag.
#[tauri::command]
fn split_drag_start(app: tauri::AppHandle, state: State<'_, AppState>) {
    if state
        .split_dragging
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let state = app.state::<AppState>();
            let stop = !state.split_dragging.load(std::sync::atomic::Ordering::SeqCst)
                || !left_button_down()
                || !*state.split_mode.lock().unwrap()
                || std::time::Instant::now() > deadline;
            if stop {
                state
                    .split_dragging
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                let ratio = *state.split_ratio.lock().unwrap();
                let _ = app.emit_to(UI_LABEL, "split-drag-end", ratio);
                return;
            }
            let window = match state.main_window.lock().unwrap().clone() {
                Some(w) => w,
                None => continue,
            };
            let Ok(pos) = window.cursor_position() else {
                continue;
            };
            let scale = window.scale_factor().unwrap_or(1.0);
            if scale <= 0.0 {
                continue;
            }
            let size = logical_inner_size(&window);
            // A drawer occupying the right strip (v0.19.0)
            // comes off the split content width here exactly
            // as in layout_services, or dragging beside a
            // pinned panel would store a ratio measured
            // against the full width and the panes would jump
            // when the drawer closed.
            let drawer_w = if *state.drawer_open.lock().unwrap() {
                drawer_width(&window, sidebar_w(&state), *state.drawer_w.lock().unwrap())
            } else {
                0.0
            };
            let rail_w = sidebar_w(&state);
            let content_w = size.width - rail_w - RIGHT_RAIL_W - drawer_w;
            if content_w <= DIVIDER_W + 2.0 {
                continue;
            }
            // cursor_position is relative to the window's client
            // area, in physical pixels: to logical content
            // coordinates, then to a (clamped) ratio.
            let x = pos.x / scale - rail_w;
            let ratio = clamp_split_ratio(x / (content_w - DIVIDER_W), content_w);
            let changed = {
                let mut r = state.split_ratio.lock().unwrap();
                let changed = (*r - ratio).abs() > 0.0005;
                if changed {
                    *r = ratio;
                }
                changed
            };
            if changed {
                layout_services(&app, &state, &window);
                let _ = app.emit_to(UI_LABEL, "split-ratio", ratio);
            }
        }
    });
}

#[tauri::command]
fn alive_services(state: State<'_, AppState>) -> Vec<String> {
    state.alive_mru.lock().unwrap().clone()
}

/// Reload the active service's page (a hung WhatsApp Web tab
/// otherwise needs a service round-trip to recover).
#[tauri::command]
fn reload_service(app: tauri::AppHandle, state: State<'_, AppState>) {
    let active = state.active.lock().unwrap().clone();
    if let Some(label) = active {
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.reload();
        }
    }
}

/// History back on the active service (v0.18.3), one level
/// below Tauri: CanGoBack/GoBack exist only on the
/// CoreWebView2. The button's disabled state comes from the
/// watchers' nav-state reports, so this never fires blind.
#[tauri::command]
fn service_go_back(app: tauri::AppHandle, state: State<'_, AppState>) {
    #[cfg(target_os = "windows")]
    {
        let active = state.active.lock().unwrap().clone();
        if let Some(label) = active {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.with_webview(|platform| {
                    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
                    if let Ok(core) = unsafe { platform.controller().CoreWebView2() } {
                        let core: ICoreWebView2 = core;
                        let _ = unsafe { core.GoBack() };
                    }
                });
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, state);
    }
}

/// History forward on the active service (v0.18.3), the twin
/// of service_go_back.
#[tauri::command]
fn service_go_forward(app: tauri::AppHandle, state: State<'_, AppState>) {
    #[cfg(target_os = "windows")]
    {
        let active = state.active.lock().unwrap().clone();
        if let Some(label) = active {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.with_webview(|platform| {
                    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
                    if let Ok(core) = unsafe { platform.controller().CoreWebView2() } {
                        let core: ICoreWebView2 = core;
                        let _ = unsafe { core.GoForward() };
                    }
                });
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, state);
    }
}

/// Ask for one service's fresh navigation state (v0.18.3):
/// the UI calls this after switching, because the page may
/// have moved while the service was parked. The answer rides
/// the same "nav-state" event the watchers emit; a missing
/// webview answers honestly disabled.
#[tauri::command]
fn service_nav_state(app: tauri::AppHandle, id: String) {
    #[cfg(target_os = "windows")]
    {
        let label = label_for(&id);
        match app.get_webview(&label) {
            Some(wv) => {
                let app2 = app.clone();
                let id2 = id.clone();
                let _ = wv.with_webview(move |platform| {
                    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
                    match unsafe { platform.controller().CoreWebView2() } {
                        Ok(core) => {
                            let core: ICoreWebView2 = core;
                            emit_nav_state(&app2, &id2, &core);
                        }
                        Err(_) => {
                            let _ = app2.emit_to(
                                UI_LABEL,
                                "nav-state",
                                (id2.clone(), false, false, String::new()),
                            );
                        }
                    }
                });
            }
            None => {
                let _ = app.emit_to(
                    UI_LABEL,
                    "nav-state",
                    (id.clone(), false, false, String::new()),
                );
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app.emit_to(UI_LABEL, "nav-state", (id, false, false, String::new()));
    }
}

/// The webview's current URL (v0.18.3), the copy-address
/// fallback before any watcher report has landed.
#[tauri::command]
fn service_current_url(app: tauri::AppHandle, id: String) -> Option<String> {
    app.get_webview(&label_for(&id))
        .and_then(|wv| wv.url().ok())
        .map(|u| u.to_string())
}

/// Manual recovery from the crash panel (v0.18.3): reload
/// the service, recreating its webview from the remembered
/// URL when the browser process took it down entirely. The
/// automatic-recovery budget refills in full — the user
/// asked, so the next crash earns its one automatic try
/// again. `role` is the UI's current truth ("active" /
/// "companion") for restoring the slot a recreation clears.
#[tauri::command]
async fn reload_service_id(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
    role: String,
) -> Result<(), String> {
    let _lifecycle = state.lifecycle.lock().unwrap();
    if !valid_id(&id) {
        return Err("invalid service id".into());
    }
    let label = label_for(&id);
    {
        let mut map = state.crash_state.lock().unwrap();
        let entry = map.entry(id.clone()).or_default();
        entry.auto_used = false;
        entry.unresponsive_count = 0;
        entry.unresponsive_marked = false;
        entry.last_recovery_ms = unix_ms();
    }
    let was_crashed = state.crashed.lock().unwrap().remove(&label);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.reload();
    } else {
        recreate_service_webview(&app, &state, &id)?;
        // The recreation restored the slots it captured; the
        // UI's role wins when they disagree (the user may
        // have switched panes while the panel was up).
        if role == "active" {
            *state.active.lock().unwrap() = Some(label.clone());
        } else if role == "companion" {
            *state.companion.lock().unwrap() = Some(label.clone());
        }
        let mut mru = state.alive_mru.lock().unwrap();
        if !mru.contains(&label) {
            mru.insert(0, label.clone());
        }
    }
    if was_crashed {
        let _ = app.emit_to(UI_LABEL, "service-recovered", id.clone());
    }
    layout_now(&app, &state);
    Ok(())
}

/// "Tunggu" on the unresponsive panel (v0.18.3): the user
/// chooses to wait, so the mark clears and the page comes
/// back exactly as it was. If it is still hung, the repeat
/// ProcessFailed events re-mark it on their own.
#[tauri::command]
fn service_wait_recovery(app: tauri::AppHandle, state: State<'_, AppState>, id: String) {
    {
        let mut map = state.crash_state.lock().unwrap();
        if let Some(entry) = map.get_mut(&id) {
            entry.unresponsive_marked = false;
            entry.unresponsive_count = 0;
        }
    }
    if state.crashed.lock().unwrap().remove(&label_for(&id)) {
        let _ = app.emit_to(UI_LABEL, "service-recovered", id.clone());
    }
    layout_now(&app, &state);
}

/// Resolve a path argument to a file this process
/// actually downloaded (v0.19.3): canonicalize it, which
/// also proves it still exists, then require an exact
/// match in the session download list. Anything else, a
/// row from an older session, an imported row, a file
/// the user moved or renamed, is refused with the way
/// back named. The argument is a lookup key, not a
/// permission.
fn recorded_download_path(
    state: &AppState,
    path: &str,
    refusal: &str,
) -> Result<PathBuf, String> {
    let canonical = std::fs::canonicalize(path).map_err(|_| refusal.to_string())?;
    if !canonical.is_file() {
        return Err(refusal.to_string());
    }
    let list = state.session_downloads.lock().unwrap();
    if session_download_allowed(&list, &canonical) {
        Ok(canonical)
    } else {
        Err(refusal.to_string())
    }
}

/// Show a downloaded file selected in the file manager
/// (Explorer on Windows, Finder on macOS). On Linux there is
/// no portable "select this file" verb, so the containing
/// folder is opened with `xdg-open` instead (Fase 0).
/// Only files downloaded this session qualify (v0.19.3);
/// canonicalization also gives this command the
/// existence check it used to lack.
#[tauri::command]
fn reveal_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let path = recorded_download_path(
        &state,
        &path,
        "Berkas ini tidak tercatat sebagai unduhan sesi ini, atau sudah dipindah. \
         Tampilkan lewat File Explorer.",
    )?;
    #[cfg(target_os = "windows")]
    {
        // S31: path as a separate argument — never interpolated
        // into one string, so a quote inside the path cannot
        // split the /select argument (opener-crate pattern).
        std::process::Command::new("explorer")
            .arg("/select,")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let target = path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| path.clone());
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Open a downloaded file with its default application
/// (v0.14.0), the Buka file button in the downloads drawer.
/// ShellExecuteW with the "open" verb is the canonical
/// Windows route — unlike `cmd /C start` it does not mangle
/// paths with spaces or quotes. Since v0.19.3 the guard
/// lives here, not in the UI: only a file this process
/// downloaded from a service or the popup, recorded in
/// the session list, may open. The update installer is
/// never in that list, so this cannot become a side door
/// around the installer gate.
#[tauri::command]
fn open_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let path = recorded_download_path(
        &state,
        &path,
        "Berkas ini tidak tercatat sebagai unduhan sesi ini, atau sudah dipindah. \
         Buka lewat File Explorer.",
    )?;
    let path = path.to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let r = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // ShellExecuteW reports success as a value above 32.
        if (r.0 as isize) <= 32 {
            return Err("could not open file".into());
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        // `open` hands the file to its default application,
        // the macOS counterpart of the ShellExecuteW "open"
        // verb above (Fase 0).
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Replace the active YouTube adblock script (the UI downloaded a
/// newer one from the repo). Applies to service webviews created
/// after this call; alive ones keep the script they started with.
#[tauri::command]
fn set_adblock_script(state: State<'_, AppState>, script: String) -> Result<(), String> {
    // S6 (v0.17.2): the script is code injected into YouTube
    // webviews — refuse anything above 128 KB, so a compromised
    // or corrupted download cannot smuggle a large payload in.
    // The JS side already checks the SHA-256 of the download
    // against the hash pinned in main.js; this is the second gate.
    if script.len() > 128 * 1024 {
        return Err("adblock script too large".into());
    }
    *state.adblock_script.lock().unwrap() = script;
    Ok(())
}

/// Switch the YouTube adblock on or off (applies at webview
/// creation, like the script itself).
#[tauri::command]
fn set_adblock_enabled(state: State<'_, AppState>, enabled: bool) {
    *state.adblock_enabled.lock().unwrap() = enabled;
}

#[derive(serde::Serialize)]
struct StartupState {
    config: Option<String>,
    config_error: bool,
    lock: LockStatus,
    split_gate: bool,
    maximized: bool,
}
/// Patch 4: satu invoke startup mengganti load_config,
/// lock_status, split_gate, dan window_is_maximized awal.
/// Config berasal dari satu baca setup; snapshot dikonsumsi
/// sekali supaya save/import sesudahnya membaca disk segar.
#[tauri::command]
async fn startup_state(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<StartupState, String> {
    let started = Instant::now();
    let snapshot = state.startup_config.lock().unwrap().take();
    let (config, config_error, lock) = match snapshot {
        Some(result) => {
            let lock = lock_status_from_state(lock_state_from_config(&result));
            match result {
                Ok(Some(value)) => (serde_json::to_string(&value).ok(), false, lock),
                Ok(None) => (None, false, lock),
                Err(_) => (None, true, lock),
            }
        }
        None => {
            let result = read_config_value(&app);
            let lock = lock_status_from_state(lock_state_from_config(&result));
            match result {
                Ok(Some(value)) => (serde_json::to_string(&value).ok(), false, lock),
                Ok(None) => (None, false, lock),
                Err(_) => (None, true, lock),
            }
        }
    };
    if let Some(text) = &config {
        startup_log_metric("config_bytes", text.len() as u64);
    }
    startup_log_metric("startup_state_ms", started.elapsed().as_millis() as u64);
    let window = state.main_window.lock().unwrap().clone();
    Ok(StartupState {
        config,
        config_error,
        lock,
        split_gate: *state.gate_ok.lock().unwrap(),
        maximized: window.as_ref().map(|w| w.is_maximized().unwrap_or(false)).unwrap_or(false),
    })
}
#[derive(serde::Deserialize)]
struct StartupPolicy {
    id: String,
    notif: String,
    media: String,
}
/// Patch 4: batch pinned, policy, max alive, mute, drawer,
/// sidebar, dan saklar YouTube dalam satu invoke. Policy
/// siap sebelum webview layanan pertama dibuat.
#[tauri::command]
async fn startup_apply(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    max_alive: usize,
    pinned_ids: Vec<String>,
    policies: Vec<StartupPolicy>,
    muted: bool,
    drawer_width: f64,
    sidebar_width: f64,
    yt_enabled: bool,
) -> Result<(), String> {
    let started = Instant::now();
    let _lifecycle = state.lifecycle.lock().unwrap();
    *state.max_alive.lock().unwrap() = max_alive;
    *state.pinned.lock().unwrap() = pinned_ids.iter().cloned().collect();
    {
        let mut notif = state.notif_policy.lock().unwrap();
        let mut media = state.media_policy.lock().unwrap();
        for policy in &policies {
            notif.insert(policy.id.clone(), match policy.notif.as_str() { "default" | "deny" => policy.notif.clone(), _ => "allow".to_string() });
            media.insert(policy.id.clone(), match policy.media.as_str() { "default" | "deny" => policy.media.clone(), _ => "allow".to_string() });
        }
    }
    *state.adblock_enabled.lock().unwrap() = yt_enabled;
    *state.drawer_w.lock().unwrap() = clamp_drawer_width(drawer_width).round();
    *state.sidebar_w.lock().unwrap() = if (sidebar_width - SIDEBAR_W_SMALL).abs() < 0.5 { SIDEBAR_W_SMALL } else { SIDEBAR_W };
    let mute_flipped = {
        let mut flag = state.global_mute.lock().unwrap();
        let flipped = *flag != muted;
        *flag = muted;
        flipped
    };
    if mute_flipped { refresh_tray_menu(&app, &state); }
    startup_log_metric("startup_apply_policies", policies.len() as u64);
    startup_log_metric("startup_apply_pinned", pinned_ids.len() as u64);
    startup_log_metric("startup_apply_ms", started.elapsed().as_millis() as u64);
    Ok(())
}
/// Read the durable settings file (config.json), if it exists.
/// Missing is None. Existing but unreadable, linked, oversize,
/// or damaged config is an error so the UI does not overwrite
/// it with a local snapshot.
#[tauri::command]
async fn load_config(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let started = Instant::now();
    let snapshot = {
        let state = app.state::<AppState>();
        let snapshot = state.startup_config.lock().unwrap().take();
        snapshot
    };
    let value = match snapshot {
        Some(result) => result?,
        None => {
            let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
            read_config_file(&dir.join("config.json"))?
        }
    };
    startup_log_metric("config_load_ms", started.elapsed().as_millis() as u64);
    match value {
        // Serialize the value already read under the cap; a
        // second uncapped read could race a growing file.
        Some(value) => serde_json::to_string(&value)
            .map(Some)
            .map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

/// Write settings atomically with a backup of the previous
/// file. Unknown keys from a newer build and the on-disk lock
/// credential are preserved. Damaged existing config fails
/// closed and is left untouched.
#[tauri::command]
async fn save_config(app: tauri::AppHandle, data: String) -> Result<(), String> {
    if data.len() as u64 > CONFIG_MAX_BYTES {
        return Err("config terlalu besar".to_string());
    }
    let incoming: serde_json::Value =
        serde_json::from_str(&data).map_err(|_| "config tidak valid".to_string())?;
    let known_values_ok = incoming
        .get("data")
        .and_then(|v| v.as_object())
        .map(|data| {
            KNOWN_CFG_KEYS
                .iter()
                .all(|key| data.get(*key).map(|v| v.is_string()).unwrap_or(true))
        })
        .unwrap_or(false);
    if !incoming.is_object()
        || !known_values_ok
        || incoming
            .get("schemaVersion")
            .map(|v| v.as_u64() != Some(1))
            .unwrap_or(true)
        || incoming
            .get("rev")
            .map(|v| {
                v.as_f64()
                    .map(|n| !n.is_finite() || n < 0.0)
                    .unwrap_or(true)
            })
            .unwrap_or(true)
    {
        return Err("config tidak valid".to_string());
    }
    let state = app.state::<AppState>();
    let _config_guard = state.config_lock.lock().unwrap();
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let path = dir.join("config.json");
    let existing = read_config_file(&path)?;
    // If this process started with a lock credential, a
    // config save must not silently recreate config.json
    // without it after the file or sodium.lock was removed
    // externally. The documented reset happens while the
    // app is closed; while it runs, fail honestly instead.
    if *state.lock_configured.lock().unwrap() {
        let lock_present = existing
            .as_ref()
            .and_then(|cfg| cfg.get("sodium.lock"))
            .map(|raw| {
                serde_json::from_value::<LockStore>(raw.clone())
                    .map(|store| store.v == 1 && !store.pin.is_empty())
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if !lock_present {
            return Err(
                "config tidak disimpan: data kunci hilang atau rusak saat aplikasi berjalan"
                    .to_string(),
            );
        }
    }
    let merged = merge_preserving_foreign_config(existing.as_ref(), incoming)?;
    let text = serialize_config_capped(&merged)?;
    write_atomic(&path, text.as_bytes(), true)
}

// ------------------------------------------------------------------
// App lock (v0.15.0) — Kunci Aplikasi PIN, Opsi B.
//
// The PIN is never stored and never hashed. Setting a PIN
// mints a random 32-byte token and DPAPI-encrypts it with the
// PIN as optional entropy; only the blob is kept, in this
// file's top-level "sodium.lock" key, managed ONLY by the
// commands below: the key never enters the UI's CFG_KEYS
// mirror (so it is never exported), imports ignore it, and
// save_config carries it over verbatim (see merge_preserving_foreign_config
// above). Unlocking = a trial decryption: DPAPI integrity
// makes a wrong PIN fail, a right one succeed. Windows Hello
// is the alternative opener: a second blob of the SAME token,
// DPAPI-encrypted with NO entropy, created only after the PIN
// has been presented once; opening via Hello means the OS
// verification succeeded AND that blob decrypts. Deleting the
// "sodium.lock" key from config.json by hand is the documented
// last-resort reset — login sessions live in the per-service
// profile folders and are untouched by it.
//
// Honest scope (also stated in the Settings UI): this is a
// screen gate, not encryption. Service profiles on disk stay
// readable, and DPAPI blobs are bound to this Windows user on
// this machine — useless copied elsewhere, openable by any
// process running as the same user.

/// The stored credential: two DPAPI blobs of one random token.
#[derive(serde::Serialize, serde::Deserialize)]
struct LockStore {
    v: u32,
    /// Base64 DPAPI blob of the token, PIN as entropy.
    pin: String,
    /// Base64 DPAPI blob of the same token, no entropy — the
    /// Windows Hello path, gated by the OS verification.
    #[serde(default)]
    hello: Option<String>,
    #[serde(default)]
    hello_on: bool,
}

fn config_file_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("config.json"))
}

fn read_config_value(app: &tauri::AppHandle) -> Result<Option<serde_json::Value>, String> {
    let path = config_file_path(app).ok_or("folder data tidak tersedia")?;
    read_config_file(&path)
}

fn write_config_value(app: &tauri::AppHandle, value: &serde_json::Value) -> Result<(), String> {
    let path = config_file_path(app).ok_or("folder data tidak tersedia")?;
    let text = serialize_config_capped(value)?;
    write_atomic(&path, text.as_bytes(), true)
}

enum LockState {
    Missing,
    Valid(LockStore),
    Invalid,
}

fn read_lock_state(app: &tauri::AppHandle) -> LockState {
    let cfg = match read_config_value(app) {
        Ok(Some(cfg)) => cfg,
        Ok(None) => return LockState::Missing,
        Err(_) => return LockState::Invalid,
    };
    match cfg.get("sodium.lock") {
        None => LockState::Missing,
        Some(raw) => match serde_json::from_value::<LockStore>(raw.clone()) {
            Ok(store) if store.v == 1 && !store.pin.is_empty() => LockState::Valid(store),
            _ => LockState::Invalid,
        },
    }
}

fn lock_state_from_config(
    cfg: &Result<Option<serde_json::Value>, String>,
) -> LockState {
    let cfg = match cfg {
        Ok(Some(cfg)) => cfg,
        Ok(None) => return LockState::Missing,
        Err(_) => return LockState::Invalid,
    };
    match cfg.get("sodium.lock") {
        None => LockState::Missing,
        Some(raw) => match serde_json::from_value::<LockStore>(raw.clone()) {
            Ok(store) if store.v == 1 && !store.pin.is_empty() => LockState::Valid(store),
            _ => LockState::Invalid,
        },
    }
}
fn lock_status_from_state(state: LockState) -> LockStatus {
    match state {
        LockState::Valid(s) => LockStatus { configured: true, hello_on: s.hello_on && s.hello.is_some(), invalid: false },
        LockState::Invalid => LockStatus { configured: true, hello_on: false, invalid: true },
        LockState::Missing => LockStatus { configured: false, hello_on: false, invalid: false },
    }
}
fn read_lock_store(app: &tauri::AppHandle) -> Option<LockStore> {
    match read_lock_state(app) {
        LockState::Valid(store) => Some(store),
        _ => None,
    }
}

fn write_lock_store(app: &tauri::AppHandle, store: Option<&LockStore>) -> Result<(), String> {
    let state = app.state::<AppState>();
    let _config_guard = state.config_lock.lock().unwrap();
    write_lock_store_locked(app, store)
}

fn write_lock_store_locked(app: &tauri::AppHandle, store: Option<&LockStore>) -> Result<(), String> {
    let mut cfg = read_config_value(app)?.unwrap_or_else(|| serde_json::json!({}));
    let obj = cfg.as_object_mut().ok_or("config.json rusak")?;
    match store {
        Some(s) => {
            obj.insert(
                "sodium.lock".to_string(),
                serde_json::to_value(s).map_err(|e| e.to_string())?,
            );
        }
        None => {
            obj.remove("sodium.lock");
        }
    }
    write_config_value(app, &cfg)
}

/// Minimal standard-base64 codec for the DPAPI blobs — small
/// enough to write by hand rather than take a dependency for.
fn b64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_decode(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a') as u32 + 26),
            b'0'..=b'9' => Some((c - b'0') as u32 + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let pad = chunk.iter().filter(|&&c| c == b'=').count();
        if pad > 2 {
            return None;
        }
        let mut n: u32 = 0;
        for (i, &c) in chunk.iter().enumerate() {
            n |= if c == b'=' {
                0
            } else {
                val(c)? << (18 - 6 * i)
            };
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// DPAPI-protect `data`, optionally with `entropy` mixed in
/// (the PIN). CRYPTPROTECT_UI_FORBIDDEN guarantees no system
/// prompt can ever appear from this call.
#[cfg(windows)]
fn dpapi_protect(data: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    unsafe {
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        };
        let entropy_blob = entropy.map(|e| CRYPT_INTEGER_BLOB {
            cbData: e.len() as u32,
            pbData: e.as_ptr() as *mut u8,
        });
        let entropy_ref = entropy_blob
            .as_ref()
            .map(|b| b as *const CRYPT_INTEGER_BLOB);
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(
            &in_blob,
            windows::core::PCWSTR::null(),
            entropy_ref,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| e.to_string())?;
        let out = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
        Ok(out)
    }
}

#[cfg(not(windows))]
fn dpapi_protect(_data: &[u8], _entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    Err("DPAPI hanya tersedia di Windows.".to_string())
}

/// Trial decryption is the PIN check: DPAPI integrity makes a
/// wrong entropy fail instead of returning garbage.
#[cfg(windows)]
fn dpapi_unprotect(blob: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    unsafe {
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: blob.len() as u32,
            pbData: blob.as_ptr() as *mut u8,
        };
        let entropy_blob = entropy.map(|e| CRYPT_INTEGER_BLOB {
            cbData: e.len() as u32,
            pbData: e.as_ptr() as *mut u8,
        });
        let entropy_ref = entropy_blob
            .as_ref()
            .map(|b| b as *const CRYPT_INTEGER_BLOB);
        let mut out_blob = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(
            &in_blob,
            None,
            entropy_ref,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| e.to_string())?;
        let out = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
        Ok(out)
    }
}

#[cfg(not(windows))]
fn dpapi_unprotect(_blob: &[u8], _entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    Err("DPAPI hanya tersedia di Windows.".to_string())
}

/// The lock token: 32 bytes from the Windows cryptographic
/// RNG (BCryptGenRandom with the system-preferred RNG).
#[cfg(windows)]
fn random_token() -> Result<Vec<u8>, String> {
    use windows::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    let mut buf = vec![0u8; 32];
    let status = unsafe { BCryptGenRandom(None, &mut buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.0 < 0 {
        return Err(format!("BCryptGenRandom gagal (0x{:08x})", status.0 as u32));
    }
    Ok(buf)
}

#[cfg(not(windows))]
fn random_token() -> Result<Vec<u8>, String> {
    Err("RNG sistem hanya tersedia di Windows.".to_string())
}

fn valid_pin(pin: &str) -> bool {
    (4..=6).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Recover the token with a PIN, or None when the PIN is wrong
/// (or the store is damaged). The length check keeps a fluke
/// decryption from ever counting as success.
fn unlock_token(store: &LockStore, pin: &str) -> Option<Vec<u8>> {
    let blob = b64_decode(&store.pin)?;
    let token = dpapi_unprotect(&blob, Some(pin.as_bytes())).ok()?;
    if token.len() == 32 {
        Some(token)
    } else {
        None
    }
}

#[derive(Clone, serde::Serialize)]
struct LockStatus {
    configured: bool,
    hello_on: bool,
    invalid: bool,
}

/// Whether a PIN credential exists, and whether the Windows
/// Hello opener is armed. The UI asks at boot (the startup
/// gate) and whenever Settings → Umum is painted.
#[tauri::command]
async fn lock_status(app: tauri::AppHandle) -> LockStatus {
    lock_status_from_state(read_lock_state(&app))
}

/// Create the credential: mint the token, encrypt it with the
/// PIN, store only the blob. Any previous Hello blob is
/// dropped — it wrapped a token that no longer exists.
#[tauri::command]
fn lock_setup(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pin: String,
) -> Result<(), String> {
    if !valid_pin(&pin) {
        return Err("PIN harus 4–6 digit angka.".to_string());
    }
    let _config_guard = state.config_lock.lock().unwrap();
    // R42: setup must not silently replace an existing PIN —
    // changing the PIN goes through lock_change (old PIN first).
    match read_lock_state(&app) {
        LockState::Missing => {}
        LockState::Valid(_) => {
            return Err("PIN sudah diatur — pakai Ganti PIN.".to_string());
        }
        LockState::Invalid => {
            return Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string());
        }
    }
    let token = random_token()?;
    let blob = dpapi_protect(&token, Some(pin.as_bytes()))?;
    let store = LockStore {
        v: 1,
        pin: b64_encode(&blob),
        hello: None,
        hello_on: false,
    };
    write_lock_store_locked(&app, Some(&store))?;
    *state.lock_reset_permit.lock().unwrap() = None;
    *state.lock_configured.lock().unwrap() = true;
    refresh_tray_menu(&app, &state);
    Ok(())
}

/// The lock screen's PIN check: ok only when the trial
/// decryption recovers the token, under the attempt
/// schedule Rust now owns (v0.19.3, see
/// lock_verify_decision). A malformed PIN counts as a
/// failure while a credential exists; without one the
/// answer is a plain no and nothing is counted. The
/// attempts lock is held across the check so concurrent
/// calls cannot slip past a wait together.
/// lock_change, lock_disable, and lock_hello_setup are
/// deliberately not counted: they sit behind the open
/// app, and counting them could lock the owner out of
/// the lock screen over a typo in Settings.
#[tauri::command]
fn lock_verify(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pin: String,
) -> LockVerifyResult {
    // Hold the config lock across read and verify so a
    // concurrent PIN change or disable cannot make this
    // answer succeed against a stale credential.
    let _config_guard = state.config_lock.lock().unwrap();
    let Some(store) = read_lock_store(&app) else {
        return LockVerifyResult {
            ok: false,
            wait_secs: 0,
        };
    };
    let mut attempts = state.lock_attempts.lock().unwrap();
    lock_verify_decision(&mut attempts, Instant::now(), true, || {
        valid_pin(&pin) && unlock_token(&store, &pin).is_some()
    })
}

/// Change the PIN (the old one is always required first):
/// decrypt the token with the old PIN, re-encrypt the SAME
/// token with the new one. A Hello blob, if any, stays valid —
/// it wraps the same token.
#[tauri::command]
fn lock_change(app: tauri::AppHandle, state: State<'_, AppState>, old_pin: String, new_pin: String) -> Result<bool, String> {
    let _config_guard = state.config_lock.lock().unwrap();
    if !valid_pin(&new_pin) {
        return Err("PIN baru harus 4–6 digit angka.".to_string());
    }
    let mut store = match read_lock_state(&app) {
        LockState::Valid(s) => s,
        LockState::Invalid => {
            return Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string());
        }
        LockState::Missing => return Ok(false),
    };
    let Some(token) = unlock_token(&store, &old_pin) else {
        return Ok(false);
    };
    store.pin = b64_encode(&dpapi_protect(&token, Some(new_pin.as_bytes()))?);
    write_lock_store_locked(&app, Some(&store))?;
    *state.lock_reset_permit.lock().unwrap() = None;
    Ok(true)
}

/// Turn the lock off (the current PIN is always required
/// first): the whole credential is removed from config.json.
#[tauri::command]
fn lock_disable(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pin: String,
) -> Result<bool, String> {
    let _config_guard = state.config_lock.lock().unwrap();
    let store = match read_lock_state(&app) {
        LockState::Valid(s) => s,
        LockState::Invalid => {
            return Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string());
        }
        LockState::Missing => return Ok(false),
    };
    if unlock_token(&store, &pin).is_none() {
        return Ok(false);
    }
    write_lock_store_locked(&app, None)?;
    *state.lock_reset_permit.lock().unwrap() = None;
    *state.lock_configured.lock().unwrap() = false;
    *state.app_locked.lock().unwrap() = false;
    refresh_tray_menu(&app, &state);
    Ok(true)
}

/// Run a WinRT consent-verifier call on a dedicated thread
/// with its own COM apartment: Tauri's command threads are
/// not guaranteed one, and the verifier's prompt is hosted by
/// a system process, so blocking this thread on the result is
/// the documented desktop pattern (the caller thread waits on
/// an event inside `join`, it does not spin).
#[cfg(windows)]
fn run_on_com_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let inited = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let out = f();
        if inited {
            unsafe { CoUninitialize() };
        }
        out
    })
    .join()
    .ok()
}

#[cfg(not(windows))]
fn run_on_com_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let _ = f;
    None
}

#[cfg(windows)]
fn hello_available_blocking() -> bool {
    use windows::Security::Credentials::UI::{
        UserConsentVerifier, UserConsentVerifierAvailability,
    };
    // No windows_future::Async import: in windows-future 0.3
    // `.join()` on IAsyncOperation is an inherent method, and
    // the Async trait itself is not nameable from outside the
    // crate (its module is private — CI E0603).
    (|| -> windows::core::Result<bool> {
        let avail = UserConsentVerifier::CheckAvailabilityAsync()?.join()?;
        Ok(avail == UserConsentVerifierAvailability::Available)
    })()
    .unwrap_or(false)
}

#[cfg(not(windows))]
fn hello_available_blocking() -> bool {
    false
}

/// The Hello prompt itself, bound to the main window through
/// the consent-verifier interop (the plain statics call has
/// no window to attach to from a desktop app). True only when
/// the system reports the user Verified.
#[cfg(windows)]
fn hello_verify_blocking(hwnd: windows::Win32::Foundation::HWND, english: bool) -> bool {
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows_future::IAsyncOperation;
    (|| -> windows::core::Result<bool> {
        let interop: IUserConsentVerifierInterop =
            windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let message = windows::core::HSTRING::from(if english { "Unlock Sodium Dev" } else { "Buka kunci Sodium Dev" });
        let op: IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(hwnd, &message) }?;
        Ok(op.join()? == UserConsentVerificationResult::Verified)
    })()
    .unwrap_or(false)
}

#[cfg(not(windows))]
fn hello_verify_blocking(_hwnd: (), _english: bool) -> bool {
    false
}

/// Whether Windows Hello is set up on this device at all.
/// Settings shows the Hello row disabled with an explanation
/// when this is false, rather than hiding it.
#[tauri::command]
fn lock_hello_available() -> bool {
    run_on_com_thread(hello_available_blocking).unwrap_or(false)
}

/// Arm the Hello opener: the PIN is required once, to recover
/// the token, which is then re-encrypted with NO entropy into
/// the second blob. From then on the OS verification is the
/// only gate on that blob.
#[tauri::command]
fn lock_hello_setup(app: tauri::AppHandle, state: State<'_, AppState>, pin: String) -> Result<bool, String> {
    let _config_guard = state.config_lock.lock().unwrap();
    let mut store = match read_lock_state(&app) {
        LockState::Valid(s) => s,
        LockState::Invalid => {
            return Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string());
        }
        LockState::Missing => return Ok(false),
    };
    let Some(token) = unlock_token(&store, &pin) else {
        return Ok(false);
    };
    store.hello = Some(b64_encode(&dpapi_protect(&token, None)?));
    store.hello_on = true;
    write_lock_store_locked(&app, Some(&store))?;
    *state.lock_reset_permit.lock().unwrap() = None;
    Ok(true)
}

/// Disarm Hello: the second blob is destroyed, not merely
/// flagged off, so nothing recoverable without the PIN stays
/// behind.
#[tauri::command]
fn lock_hello_disable(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pin: String,
) -> Result<bool, String> {
    // Disarming Hello destroys the recovery opener, so it
    // asks for the PIN like setup and disable do. An open
    // but unattended app must not lose its Hello path to a
    // stray click.
    let _config_guard = state.config_lock.lock().unwrap();
    match read_lock_state(&app) {
        LockState::Valid(mut store) => {
            if unlock_token(&store, &pin).is_none() {
                return Ok(false);
            }
            store.hello = None;
            store.hello_on = false;
            write_lock_store_locked(&app, Some(&store))?;
            *state.lock_reset_permit.lock().unwrap() = None;
            Ok(true)
        }
        LockState::Invalid => {
            Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string())
        }
        LockState::Missing => Ok(false),
    }
}

/// Open via Windows Hello: the system verification must
/// succeed AND the no-entropy blob must decrypt to the token —
/// either one alone is not enough.
#[tauri::command]
fn lock_hello_verify(app: tauri::AppHandle, state: State<'_, AppState>) -> bool {
    let Some(store) = read_lock_store(&app) else {
        return false;
    };
    if !store.hello_on {
        return false;
    }
    let Some(blob_b64) = store.hello.clone() else {
        return false;
    };
    #[cfg(windows)]
    {
        let Some(window) = state.main_window.lock().unwrap().clone() else {
            return false;
        };
        let Ok(hwnd) = window.hwnd() else {
            return false;
        };
        // HWND wraps a raw pointer, so it is not Send and
        // cannot cross into the COM thread as-is. Window
        // handles are valid process-wide, so send the handle
        // value as a usize and rebuild the HWND inside the
        // closure (the standard pattern for HWND + threads).
        let hwnd_raw = hwnd.0 as usize;
        let english = state.language.lock().unwrap().as_str() == "en";
        let verified = run_on_com_thread(move || {
            hello_verify_blocking(
                windows::Win32::Foundation::HWND(hwnd_raw as *mut std::ffi::c_void),
                english,
            )
        })
        .unwrap_or(false);
        if !verified {
            return false;
        }
    }
    #[cfg(not(windows))]
    {
        return false;
    }
    // The Hello prompt can stay open while the credential
    // changes through another path. Re-read under the config
    // lock and require the exact same store before opening.
    let _config_guard = state.config_lock.lock().unwrap();
    let Some(current) = read_lock_store(&app) else {
        return false;
    };
    if !current.hello_on
        || current.pin != store.pin
        || current.hello.as_deref() != Some(blob_b64.as_str())
    {
        return false;
    }
    let Some(blob) = b64_decode(&blob_b64) else {
        return false;
    };
    let ok = dpapi_unprotect(&blob, None)
        .map(|t| t.len() == 32)
        .unwrap_or(false);
    if ok {
        // A Hello unlock clears the PIN schedule too
        // (v0.19.3): Hello stays usable during a PIN wait
        // as the way back in, and afterwards the PIN is
        // not still being punished. A failed Hello adds
        // nothing; the OS limits biometric attempts
        // itself.
        state.lock_attempts.lock().unwrap().reset();
    }
    ok
}

/// The UI pushes the auto-lock delay (minutes, 0 = off) at
/// startup and on every change — the idle watcher thread
/// reads it from here.
#[tauri::command]
fn set_lock_idle(state: State<'_, AppState>, minutes: u32) {
    *state.lock_idle_minutes.lock().unwrap() = minutes;
}

/// The UI pushes its locked state so the idle watcher does
/// not re-fire the lock event at a locked UI.
#[tauri::command]
fn set_app_locked(state: State<'_, AppState>, locked: bool, gen: u64) -> bool {
    // Generation gate: only the newest lock/unlock cycle
    // may move the flag. An older call arriving late (a
    // background unlock retry, a relock correction) is
    // rejected and reports false so the UI knows its
    // generation was superseded, not applied.
    {
        let mut applied = state.app_locked_gen.lock().unwrap();
        if gen < *applied {
            return false;
        }
        *applied = gen;
    }
    if locked {
        // Mengunci lagi membatalkan permit reset yang belum
        // dipakai: jalan Lupa PIN harus ditempuh ulang.
        *state.lock_reset_permit.lock().unwrap() = None;
    }
    *state.app_locked.lock().unwrap() = locked;
    true
}

/// Lupa PIN lewat Windows Hello (tahap 7): verifikasi yang
/// sama seperti buka kunci Hello, dan keberhasilan memberi
/// permit reset satu kali (10 menit, hanya memori).
#[tauri::command]
fn lock_forgot_hello_verify(app: tauri::AppHandle, state: State<'_, AppState>) -> bool {
    let ok = lock_hello_verify(app.clone(), app.state::<AppState>());
    let mut permit = state.lock_reset_permit.lock().unwrap();
    *permit = if ok { Some(Instant::now()) } else { None };
    ok
}

/// Atur PIN baru tanpa PIN lama, hanya sesudah permit
/// Lupa PIN Hello. Permit habis pada percobaan pertama,
/// berhasil atau gagal. Token yang sama dipertahankan,
/// jadi blob Hello tetap sah.
#[tauri::command]
fn lock_reset_pin(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    new_pin: String,
) -> Result<bool, String> {
    let permit = state.lock_reset_permit.lock().unwrap().take();
    let Some(granted) = permit else {
        return Ok(false);
    };
    if granted.elapsed() > Duration::from_secs(600) {
        return Ok(false);
    }
    if !valid_pin(&new_pin) {
        return Err("PIN baru harus 4–6 digit angka.".to_string());
    }
    let _config_guard = state.config_lock.lock().unwrap();
    let mut store = match read_lock_state(&app) {
        LockState::Valid(s) => s,
        LockState::Invalid => {
            return Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string());
        }
        LockState::Missing => return Ok(false),
    };
    if !store.hello_on {
        return Ok(false);
    }
    let Some(blob_b64) = store.hello.clone() else {
        return Ok(false);
    };
    let Some(blob) = b64_decode(&blob_b64) else {
        return Err("Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string());
    };
    let token = dpapi_unprotect(&blob, None)
        .ok()
        .filter(|t| t.len() == 32)
        .ok_or_else(|| "Data kunci rusak atau tidak terbaca. PIN tidak direset.".to_string())?;
    store.pin = b64_encode(&dpapi_protect(&token, Some(new_pin.as_bytes()))?);
    write_lock_store_locked(&app, Some(&store))?;
    state.lock_attempts.lock().unwrap().reset();
    Ok(true)
}

/// Seconds since the last keyboard/mouse input anywhere in
/// the system (GetLastInputInfo), the Rambox-style idle
/// measure. Tick-count subtraction wraps correctly.
#[cfg(windows)]
fn system_idle_seconds() -> u64 {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if !GetLastInputInfo(&mut lii).as_bool() {
            return 0;
        }
        (GetTickCount().wrapping_sub(lii.dwTime) / 1000) as u64
    }
}

#[cfg(not(windows))]
fn system_idle_seconds() -> u64 {
    0
}

/// Auto-lock watcher: every ±30 s, when a PIN is configured,
/// the app is not already locked, and the system has been
/// idle past the configured delay, ask the UI to lock (the
/// "lock-app" event — the UI owns the actual locking, like
/// the tray's mute toggle).
fn spawn_idle_watcher(app: tauri::AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        let state = app.state::<AppState>();
        let minutes = *state.lock_idle_minutes.lock().unwrap();
        if minutes == 0 {
            continue;
        }
        if !*state.lock_configured.lock().unwrap() {
            continue;
        }
        if *state.app_locked.lock().unwrap() {
            continue;
        }
        if system_idle_seconds() >= (minutes as u64) * 60 {
            let _ = app.emit_to(UI_LABEL, "lock-app", ());
        }
    });
}

/// Export the settings snapshot to a JSON file the user picks.
/// Returns false when the dialog was cancelled.
#[tauri::command]
fn export_config(data: String) -> Result<bool, String> {
    if data.len() as u64 > CONFIG_MAX_BYTES {
        return Err("Data ekspor tidak valid.".to_string());
    }
    // Parse instead of substring search: a unicode-escaped
    // "sodium.lock" key must not slip past, and the words
    // inside a service name must not block a clean export.
    let value: serde_json::Value =
        serde_json::from_str(&data).map_err(|_| "Data ekspor tidak valid.".to_string())?;
    fn has_lock_key(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Object(map) => {
                map.contains_key("sodium.lock") || map.values().any(has_lock_key)
            }
            serde_json::Value::Array(items) => items.iter().any(has_lock_key),
            _ => false,
        }
    }
    if !value.is_object() || has_lock_key(&value) {
        return Err("Data ekspor tidak valid.".to_string());
    }
    let Some(path) = rfd::FileDialog::new()
        .set_file_name("sodium-config.json")
        .add_filter("JSON", &["json"])
        .save_file()
    else {
        return Ok(false);
    };
    write_atomic(&path, data.as_bytes(), false)?;
    Ok(true)
}

/// Import a settings snapshot from a JSON file the user picks.
/// Returns None when the dialog was cancelled. Files over
/// 16 MB are refused up front (v0.12.0): a real snapshot is
/// orders of magnitude smaller, and the UI validates the
/// contents before anything is applied.
#[tauri::command]
fn import_config() -> Result<Option<String>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("JSON", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let bytes = read_capped_file(&path, CONFIG_MAX_BYTES)
        .map_err(|_| "Berkas terlalu besar (maks 16 MB).".to_string())?
        .ok_or("Berkas konfigurasi tidak valid.")?;
    let text = String::from_utf8(bytes).map_err(|_| "Berkas konfigurasi tidak valid.".to_string())?;
    // Shape gate in Rust too: JSON.parse in the UI turns
    // 1e999 into Infinity, so a non-finite rev must die
    // here, and a lock credential never rides an import,
    // escaped key or not.
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "Berkas konfigurasi tidak valid.".to_string())?;
    let obj = value
        .as_object()
        .ok_or("Berkas konfigurasi tidak valid.")?;
    if obj.contains_key("sodium.lock")
        || obj
            .get("data")
            .and_then(|d| d.as_object())
            .map(|d| d.contains_key("sodium.lock"))
            .unwrap_or(false)
        || obj
            .get("schemaVersion")
            .map(|v| v.as_u64().map(|n| n < 1).unwrap_or(true))
            .unwrap_or(false)
        || obj
            .get("rev")
            .map(|v| {
                v.as_f64()
                    .map(|n| !n.is_finite() || n < 0.0)
                    .unwrap_or(true)
            })
            .unwrap_or(false)
    {
        return Err("Berkas konfigurasi tidak valid.".to_string());
    }
    Ok(Some(text))
}


/// Import one custom theme file (tahap akhir, pola Dev).
/// The UI validates the JSON token schema; Rust only caps
/// the size at 128 KB and reads text, refusing links like
/// every other durable read in this build.
#[tauri::command]
fn import_theme_file(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let en = state.language.lock().unwrap().as_str() == "en";
    let Some(path) = rfd::FileDialog::new()
        .set_title(if en { "Import theme" } else { "Impor tema" })
        .add_filter(if en { "Sodium theme" } else { "Tema Sodium" }, &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    let bytes = read_capped_file(&path, 128 * 1024)
        .map_err(|_| {
            if en {
                "Theme file is too large, maximum 128 KB.".to_string()
            } else {
                "File tema terlalu besar, maksimal 128 KB.".to_string()
            }
        })?
        .ok_or(if en {
            "Theme file could not be read."
        } else {
            "File tema tidak bisa dibaca."
        })?;
    let text = String::from_utf8(bytes).map_err(|_| {
        if en {
            "Theme file is not valid.".to_string()
        } else {
            "File tema tidak valid.".to_string()
        }
    })?;
    Ok(Some(text))
}

/// Export the active custom theme. Capped at 128 KB like
/// the import; the suggested file name is sanitised to a
/// plain basename before the save dialog, and the write
/// is atomic like export_config.
#[tauri::command]
fn export_theme_file(
    state: State<'_, AppState>,
    data: String,
    file_name: String,
) -> Result<bool, String> {
    let en = state.language.lock().unwrap().as_str() == "en";
    if data.len() > 128 * 1024 {
        return Err(if en {
            "Theme is too large to export.".to_string()
        } else {
            "Tema terlalu besar untuk diekspor.".to_string()
        });
    }
    let safe: String = file_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(80)
        .collect();
    let safe = if safe.is_empty() || safe.starts_with('.') {
        "custom.sodium-theme.json".to_string()
    } else {
        safe
    };
    let Some(path) = rfd::FileDialog::new()
        .set_title(if en { "Export active theme" } else { "Ekspor tema aktif" })
        .set_file_name(&safe)
        .add_filter(if en { "Sodium theme" } else { "Tema Sodium" }, &["json"])
        .save_file()
    else {
        return Ok(false);
    };
    write_atomic(&path, data.as_bytes(), false)?;
    Ok(true)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = process_start();
    touch_main_heartbeat();
    startup_log("process_start");
    spawn_heartbeat_watchdog();
    tauri::Builder::default()
        // Single instance: a second launch must not fight the first one
        // over the same WebView2 profile folders (they are locked per
        // process). Focus the existing window instead. This plugin has
        // to be registered first.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // Peluncuran kedua dengan --tray (autostart saat
            // Sodium sudah jalan) tidak menampilkan jendela.
            if autostart::start_in_tray(&args) {
                return;
            }
            show_main_window(app);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    use tauri_plugin_global_shortcut::{Code, Modifiers, ShortcutState};
                    if event.state() == ShortcutState::Pressed {
                        let quick = {
                            let state = app.state::<AppState>();
                            parse_quick_shortcut(&current_quick_shortcut(&state))
                        };
                        if quick.map(|q| q.key == shortcut.key && q.mods == shortcut.mods).unwrap_or(false) {
                            // Focus the UI webview first (v0.16.7): the
                            // event alone only reaches the page — while
                            // the user sits inside a service webview,
                            // that control holds the OS keyboard focus,
                            // so keystrokes would keep landing in the
                            // service page instead of the palette.
                            if let Some(wv) = app.get_webview(UI_LABEL) {
                                let _ = wv.set_focus();
                            }
                            let _ = app.emit_to(UI_LABEL, "quick-switch", ());
                        } else if shortcut.key == Code::Comma && shortcut.mods == Modifiers::CONTROL {
                            if let Some(wv) = app.get_webview(UI_LABEL) {
                                let _ = wv.set_focus();
                            }
                            let _ = app.emit_to(UI_LABEL, "shortcut-settings", ());
                        } else if shortcut.key == Code::KeyL
                            && shortcut.mods == (Modifiers::ALT | Modifiers::SHIFT)
                        {
                            if let Some(wv) = app.get_webview(UI_LABEL) {
                                let _ = wv.set_focus();
                            }
                            let _ = app.emit_to(UI_LABEL, "lock-app", ());
                        } else if shortcut.key == Code::Tab
                            && shortcut.mods == Modifiers::CONTROL
                        {
                            // Ctrl+Tab: next service in sidebar order.
                            let _ = app.emit_to(UI_LABEL, "shortcut-cycle", 1i32);
                        } else if shortcut.key == Code::Tab
                            && shortcut.mods == (Modifiers::CONTROL | Modifiers::SHIFT)
                        {
                            // Ctrl+Shift+Tab: previous service in sidebar order.
                            let _ = app.emit_to(UI_LABEL, "shortcut-cycle", -1i32);
                        } else if let Some(idx) = shortcut_index(shortcut.key) {
                            let _ = app.emit_to(UI_LABEL, "shortcut-switch", idx);
                        }
                    }
                })
                .build(),
        )
        .manage(AppState {
            max_alive: Mutex::new(1),
            split_ratio: Mutex::new(0.5),
            zoom: Mutex::new(HashMap::new()),
            adblock_script: Mutex::new(BUNDLED_YT_ADBLOCK.to_string()),
            adblock_enabled: Mutex::new(true),
            lifecycle: Mutex::new(()),
            config_lock: Mutex::new(()),
            profile_gen: Mutex::new(HashMap::new()),
            gate_check_worker: std::sync::atomic::AtomicBool::new(false),
            notif_save_worker: std::sync::atomic::AtomicBool::new(false),
            drawer_w: Mutex::new(DRAWER_W_MAX),
            drawer_drag_start_w: Mutex::new(DRAWER_W_MAX),
            ..Default::default()
        })
        .setup(|app| {
            startup_log("setup_enter");
            touch_main_heartbeat();
            if let Ok(dir) = app.path().app_data_dir() {
                startup_log_init(dir);
            }
            // Shared data guard (v0.19.5): refuse to start
            // while the other Sodium build runs on the same
            // data folder. Runs after single-instance, so a
            // second launch of this same build never lands
            // here.
            if !claim_data_guard(app.handle()) {
                startup_log("data_guard_refused");
                data_guard_refused_message();
                std::process::exit(0);
            }
            startup_log("data_guard_done");
            // The main window is built here as a plain `tauri::Window`
            // (tauri.conf.json declares no windows) because only `Window`
            // supports `add_child`; a config-created window is a
            // WebviewWindow, which cannot host service webviews.
            // Startup Windows (tahap 6): --tray mulai diam,
            // jendela tidak ditampilkan sampai klik tray atau
            // menu Buka. Path exe di registry diperbaiki
            // tanpa mengubah pilihan pengguna.
            let args: Vec<String> = std::env::args().collect();
            let start_tray = autostart::start_in_tray(&args);
            autostart::refresh_path(&app.config().identifier);
            // Ukuran buka (tahap 6): Ingat terakhir, Tengah
            // 50% area kerja utama, atau Full area kerja
            // (maximized normal, bukan fullscreen).
            let saved = load_window_state(app.handle());
            // Patch 3: config dibaca satu kali di setup.
            // Hasil yang sama dipakai mode buka, bahasa,
            // lock seed, dan startup_state UI.
            let config_started = Instant::now();
            let startup_config = read_config_value(app.handle());
            startup_log_metric("config_read_ms", config_started.elapsed().as_millis() as u64);
            let config_ref = startup_config.as_ref().ok().and_then(|v| v.as_ref());
            let (open_mode, open_default) =
                saved_window_open_mode_from(config_ref, saved.is_some());
            {
                let state = app.state::<AppState>();
                *state.open_mode_default.lock().unwrap() =
                    open_default.as_str().to_string();
                if let Some(lang) = config_ref.and_then(|v| {
                    v.get("data")?
                        .get("sodium.language")?
                        .as_str()
                        .map(|s| s.to_string())
                }) {
                    if lang == "en" || lang == "id" {
                        *state.language.lock().unwrap() = lang;
                    }
                }
                if !matches!(lock_state_from_config(&startup_config), LockState::Missing) {
                    *state.lock_configured.lock().unwrap() = true;
                }
                *state.startup_config.lock().unwrap() = Some(startup_config);
            }
            startup_log("phase_config_lock");
            let (areas, primary) = monitor_work_areas(app.handle());
            let (gx, gy, gw, gh, gmax) =
                open_geometry(open_mode, saved.as_ref(), &areas, primary);
            let win_builder = tauri::window::WindowBuilder::new(app, "main")
                .title("Sodium Dev")
                .inner_size(gw, gh)
                .position(gx, gy)
                .min_inner_size(900.0_f64.min(gw), 600.0_f64.min(gh))
                .visible(!start_tray)
                .maximized(gmax)
                .decorations(!cfg!(target_os = "windows"));
            startup_log("window_create_start");
            let window = win_builder.build()?;
            startup_log("window_created");
            startup_log_metric("window_maximized", if gmax { 1 } else { 0 });
            startup_log_metric("start_tray", if start_tray { 1 } else { 0 });
            touch_main_heartbeat();
            // Shortcut fokus hanya bila jendela tampil;
            // mulai diam di tray tidak mencuri tombol
            // aplikasi lain. Combo ganti cepat tidak pernah
            // didaftarkan di setup: UI init yang meminta.
            if !start_tray {
                schedule_focus_shortcuts(app.handle(), true);
            }
            startup_log("shortcuts_done");
            let size = window.inner_size()?;
            let state = app.state::<AppState>();
            // The split gate's initial value, so the very first
            // layout decisions and the UI's first query agree.
            *state.gate_ok.lock().unwrap() = compute_split_gate(&window);
            // The notification panel's history (v0.11.0):
            // reload the persisted store so it survives the
            // restart. A missing or damaged file starts empty.
            // Patch 3: riwayat notifikasi dimuat malas saat
            // panel/list pertama sesudah shell ready.
            startup_log("notifications_deferred");
            // The UI webview gets the download handler too (source
            // "sodium-update") so update installers download inside
            // Sodium instead of opening the system browser.
            let ui_builder = WebviewBuilder::new(UI_LABEL, WebviewUrl::App("index.html".into()))
                .on_download(make_download_handler(
                    app.handle().clone(),
                    state.download_dir.clone(),
                    "sodium-update".to_string(),
                ));
            startup_log("ui_webview_create_start");
            let ui_wv = window.add_child(ui_builder, LogicalPosition::new(0.0, 0.0), size)?;
            startup_log("ui_webview_created");
            startup_log("phase_shell");
            touch_main_heartbeat();
            // Download observer (v0.14.0) for the UI webview
            // too — but its downloads are the app's own
            // update installers (source "sodium-update"),
            // which keep their separate updater flow: the UI
            // never shows them in the downloads drawer.
            attach_download_observer(app.handle(), &ui_wv, "sodium-update", None);
            *state.main_window.lock().unwrap() = Some(window);
            if let Ok(dir) = app.path().download_dir() {
                *state.download_dir.lock().unwrap() = dir;
            }
            if build_tray(app.handle()).is_ok() {
                state
                    .tray_ok
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                startup_log("tray_done");
            } else {
                startup_log("tray_failed");
                // Tanpa tray, mulai diam berarti terjebak:
                // tampilkan jendela supaya ada jalan masuk.
                if start_tray {
                    if let Some(window) = state.main_window.lock().unwrap().clone() {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                }
            }
            // App lock (v0.15.0): seed the in-memory configured
            // flag from the credential store (the tray menu's
            // Kunci Sodium item and the idle watcher read it),
            // then start the auto-lock watcher. The tray menu
            // was built before this seeding, so rebuild it once
            // with the real lock state.
            startup_log("lock_seed_done");
            spawn_idle_watcher(app.handle().clone());
            {
                let handle = app.handle().clone();
                let _ = std::thread::Builder::new()
                    .name("sodium-heartbeat-ping".to_string())
                    .spawn(move || loop {
                        std::thread::sleep(Duration::from_secs(1));
                        let _ = handle.run_on_main_thread(|| touch_main_heartbeat());
                    });
            }
            startup_log("setup_done");
            touch_main_heartbeat();
            Ok(())
        })
        // Allow notification requests (unanswered, WebView2 denies
        // them — WhatsApp's "turn on notifications" could never be
        // enabled before this); everything else keeps the default.
        .on_permission_request(|_, kind| match kind {
            PermissionKind::Notifications => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .invoke_handler(tauri::generate_handler![
            switch_service,
            focus_active_service,
            start_service_hidden,
            set_services_visible,
            set_services_parked,
            set_drawer_open,
            set_drawer_width,
            drawer_drag_start,
            drawer_drag_stop,
            close_service,
            close_webview,
            free_ram,
            set_pinned,
            set_max_alive,
            set_service_zoom,
            set_service_notif,
            set_service_media,
            set_global_mute,
            split_enter,
            split_exit,
            split_set_companion,
            split_set_picking,
            split_swap,
            split_set_ratio,
            split_drag_start,
            split_gate,
            open_link_popup,
            close_link_popup,
            open_external,
            register_update_installer,
            clear_update_installer,
            verify_pending_installer,
            run_installer,
            alive_services,
            reload_service,
            service_go_back,
            service_go_forward,
            service_nav_state,
            service_current_url,
            reload_service_id,
            service_wait_recovery,
            reveal_file,
            open_file,
            download_cancel,
            download_pause,
            download_resume,
            download_live_ids,
            files_exist,
            startup_state,
            startup_apply,
            load_config,
            save_config,
            export_config,
            import_config,
            export_theme_file,
            import_theme_file,
            set_adblock_script,
            set_adblock_enabled,
            notifications_list,
            notifications_clear,
            notifications_delete,
            notifications_delete_service,
            notifications_delete_id,
            notifications_delete_group,
            notifications_mark_read,
            notifications_mark_all_read,
            lock_status,
            lock_setup,
            lock_verify,
            lock_change,
            lock_disable,
            lock_hello_available,
            lock_hello_setup,
            lock_hello_disable,
            lock_hello_verify,
            lock_forgot_hello_verify,
            lock_reset_pin,
            set_lock_idle,
            set_app_locked,
            startup_log_stage,
            window_control,
            window_is_maximized,
            window_drag_start,
            window_resize_start,
            set_app_language,
            set_sidebar_width,
            autostart_status,
            set_autostart,
            window_open_mode,
            set_quick_shortcut,
            quick_shortcut_state
        ])
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            touch_main_heartbeat();
            match event {
                WindowEvent::Focused(true) => {
                    if !FIRST_FOCUSED_LOGGED.swap(true, Ordering::Relaxed) {
                        startup_log("window_first_focused");
                    }
                }
                WindowEvent::Resized(_) => {
                    if !FIRST_RESIZED_LOGGED.swap(true, Ordering::Relaxed) {
                        startup_log("window_first_resized");
                    }
                }
                _ => {}
            }
            {
                match event {
                    // Ctrl+1..9, Alt+Space and Ctrl+, belong to Sodium only
                    // while its window is focused; release them when
                    // it blurs.
                    WindowEvent::Focused(true) => {
                        schedule_focus_shortcuts(&window.app_handle(), true);
                        {
                            let handle = window.app_handle();
                            let state = handle.state::<AppState>();
                            *state.quick_shortcut_focused.lock().unwrap() = true;
                        }
                        schedule_quick_shortcut_worker(&window.app_handle());
                        // v0.18.0: re-run the layout pass on focus
                        // regain (alt-tab back, tray restore,
                        // restore from minimize). A restore first
                        // reports a tiny size and only later the
                        // real one; the degenerate pass is skipped
                        // inside apply_window_layout, and this
                        // pass restores the full bounds once the
                        // size is healthy again. Layout is
                        // idempotent, so the extra call is cheap.
                        schedule_window_layout(&window.app_handle());
                        // Focus regain is also when a restore
                        // from minimize settles at its real
                        // size: recheck the split gate then.
                        // The check itself skips degenerate
                        // sizes, so Split view survives the
                        // minimize and is only judged at the
                        // healthy restored size.
                        schedule_gate_check(&window.app_handle());
                    }
                    WindowEvent::Focused(false) => {
                        schedule_focus_shortcuts(&window.app_handle(), false);
                        {
                            let handle = window.app_handle();
                            let state = handle.state::<AppState>();
                            *state.quick_shortcut_focused.lock().unwrap() = false;
                        }
                        schedule_quick_shortcut_worker(&window.app_handle());
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        save_window_state(&window.app_handle(), window);
                        // With a tray icon, closing hides the window:
                        // services keep running (and notifying) in
                        // the background. Real exit is the tray
                        // menu's "Keluar".
                        let handle = window.app_handle();
                        let state = handle.state::<AppState>();
                        if state.tray_ok.load(std::sync::atomic::Ordering::Relaxed) {
                            api.prevent_close();
                            let _ = window.hide();
                        }
                    }
                    _ => {}
                }
            }
            if let WindowEvent::Resized(_) = event {
                schedule_window_layout(&window.app_handle());
            }
            // Moving between monitors can flip the split gate
            // either way; recheck it (debounced inside
            // schedule_gate_check). A display scale change needs
            // no arm of its own: Tauri 2 has no ScaleChanged
            // window event — the change surfaces as Resized,
            // whose branch above already rechecks the gate.
            if let WindowEvent::Moved(_) = event {
                schedule_gate_check(&window.app_handle());
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Sodium")
        .run(|app, event| {
            touch_main_heartbeat();
            // Intercept exit requests (Windows shutdown/logoff and
            // any app.exit land here): hold the exit until the
            // service webviews have been closed gracefully, so
            // their profiles are flushed — see
            // begin_graceful_shutdown. Once a graceful shutdown is
            // under way, let its scheduled exit proceed untouched.
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                let state = app.state::<AppState>();
                if !state
                    .shutting_down
                    .load(std::sync::atomic::Ordering::SeqCst)
                {
                    api.prevent_exit();
                    begin_graceful_shutdown(app);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::{
        check_service_url, clamp_split_ratio, companion_rect, crash_action, installer_gate,
        is_loopback_host, layout_order, load_tick, load_transition, lock_verify_decision,
        main_pane_size, modal_park_active, pane_rect_for, parse_unread, service_content_size,
        clamp_drawer_width, data_guard_allows, delete_group_notifications, delete_group_notifications_by_ids, delete_one_notification, delete_service_notifications, finish_loaded_notifications_at, merge_loaded_if_current, merge_loaded_notifications, metadata_only_notifications, normalize_notification, remove_history_file, remove_history_files, prune_notifications, NOTIF_MAX_AGE_MS,
        download_guard_decision, download_guard_should_arm, drawer_drag_next_width, media_permission_response, record_notification, record_session_download, split_swap_allowed, NotifRecord,
        merge_preserving_foreign_config, read_config_file, serialize_config_capped, stable_path_hash, session_download_allowed,
        startup_log_line, write_atomic, PageNotification, split_gate_decision, split_pane_widths,
        SplitGateDecision,
        unresponsive_should_mark, valid_id, valid_url, validate_installer_registration,
        CrashAction, InstallerGate, LoadEvent, LoadPhase, LoadState, LockAttempts,
        LogicalPosition, LogicalSize, PaneRect, INSTALLER_MAX_BYTES, INSTALLER_MIN_BYTES,
        PARK_POS,
    };
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    #[test]
    fn stable_path_hash_is_fixed() {
        assert_eq!(stable_path_hash(""), 0xcbf29ce484222325);
        assert_eq!(stable_path_hash("a"), 0xaf63dc4c8601ec8c);
    }

    #[test]
    fn split_gate_minimized_keeps_state() {
        // Taskbar minimize: degenerate size must not flip the
        // gate, collapse split, or emit a failure.
        assert_eq!(
            split_gate_decision(true, true, false, true),
            SplitGateDecision::Keep
        );
        assert_eq!(
            split_gate_decision(true, false, true, false),
            SplitGateDecision::Keep
        );
    }

    #[test]
    fn split_gate_healthy_fail_collapses() {
        // A window really shrunk below the gate still
        // collapses Split view, as before.
        assert_eq!(
            split_gate_decision(false, true, false, true),
            SplitGateDecision::Collapse
        );
        // Gate failing with split already off only hides the
        // button.
        assert_eq!(
            split_gate_decision(false, true, false, false),
            SplitGateDecision::Update(false)
        );
    }

    #[test]
    fn split_gate_healthy_pass_shows_button() {
        assert_eq!(
            split_gate_decision(false, false, true, false),
            SplitGateDecision::Update(true)
        );
        assert_eq!(
            split_gate_decision(false, true, true, true),
            SplitGateDecision::Keep
        );
    }

    #[test]
    fn split_gate_restore_after_minimize_keeps_split() {
        // Minimize (degenerate, computed fail) then restore at
        // the healthy size (computed pass): split stays on.
        let mut gate_ok = true;
        let mut split_mode = true;
        for (degenerate, computed) in [(true, false), (false, true)] {
            match split_gate_decision(degenerate, gate_ok, computed, split_mode) {
                SplitGateDecision::Keep => {}
                SplitGateDecision::Update(ok) => gate_ok = ok,
                SplitGateDecision::Collapse => {
                    gate_ok = false;
                    split_mode = false;
                }
            }
        }
        assert!(gate_ok);
        assert!(split_mode);
    }

    #[test]
    fn merged_config_over_cap_is_refused() {
        let big = "x".repeat(17 * 1024 * 1024);
        let value = serde_json::json!({"data": {"sodium.future": big}});
        assert!(serialize_config_capped(&value).is_err());
    }

    #[test]
    fn foreign_config_keys_survive_base_save() {
        let existing = serde_json::json!({
            "schemaVersion": 1,
            "rev": 9,
            "futureTop": {"keep": true},
            "sodium.lock": {"v": 1, "pin": "disk"},
            "data": {
                "sodium.services": "[]",
                "sodium.theme": "graphite",
                "sodium.futureSetting": "keep",
                "sodium.lock": {"pin": "foreign"}
            }
        });
        let incoming = serde_json::json!({
            "schemaVersion": 1,
            "rev": 10,
            "sodium.lock": {"pin": "incoming"},
            "data": {
                "sodium.services": "[{\"id\":\"wa\"}]",
                "sodium.lock": {"pin": "incoming-data"}
            }
        });
        let merged = merge_preserving_foreign_config(Some(&existing), incoming).unwrap();
        assert_eq!(merged["futureTop"]["keep"], true);
        assert_eq!(merged["sodium.lock"]["pin"], "disk");
        assert_eq!(merged["data"]["sodium.futureSetting"], "keep");
        assert!(merged["data"].get("sodium.lock").is_none());
        assert!(merged["data"].get("sodium.theme").is_none());
        let existing = serde_json::json!({
            "schemaVersion": 2, "rev": 50, "futureTop": "disk",
            "data": {"sodium.futureSetting": "disk"}
        });
        let incoming = serde_json::json!({
            "schemaVersion": 1, "rev": 3, "futureTop": "incoming",
            "data": {"sodium.futureSetting": "incoming"}
        });
        let merged = merge_preserving_foreign_config(Some(&existing), incoming).unwrap();
        assert_eq!(merged["schemaVersion"], 2);
        assert_eq!(merged["rev"], 50);
        assert_eq!(merged["futureTop"], "disk");
        assert_eq!(merged["data"]["sodium.futureSetting"], "disk");
    }

    #[test]
    fn damaged_config_fails_closed_and_atomic_write_backs_up() {
        let dir = std::env::temp_dir().join(format!(
            "sodium-base-config-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, "{rusak").unwrap();
        assert!(read_config_file(&path).is_err());
        std::fs::write(&path, "{\"rev\":1}").unwrap();
        write_atomic(&path, b"{\"rev\":2}", true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"rev\":2}");
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json.bak")).unwrap(),
            "{\"rev\":1}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_numeric_disk_schema_rev_survive_merge() {
        let existing = serde_json::json!({
            "schemaVersion": "future", "rev": "future",
            "data": {"sodium.futureSetting": "disk"}
        });
        let incoming = serde_json::json!({
            "schemaVersion": 1, "rev": 99,
            "data": {"sodium.services": "[]"}
        });
        let merged = merge_preserving_foreign_config(Some(&existing), incoming).unwrap();
        assert_eq!(merged["schemaVersion"], "future");
        assert_eq!(merged["rev"], "future");
        assert_eq!(merged["data"]["sodium.futureSetting"], "disk");
        // Incoming non-numeric never overwrites numeric disk.
        let existing = serde_json::json!({"schemaVersion": 2, "rev": 50, "data": {}});
        let incoming = serde_json::json!({"schemaVersion": "x", "rev": null, "data": {}});
        let merged = merge_preserving_foreign_config(Some(&existing), incoming).unwrap();
        assert_eq!(merged["schemaVersion"], 2);
        assert_eq!(merged["rev"], 50);
    }

    #[test]
    fn remove_history_file_missing_ok_directory_fails() {
        let dir = std::env::temp_dir().join(format!(
            "sodium-notif-remove-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Already gone is success (clear and migration rely
        // on it), a real file is removed, and a directory in
        // place of the file is a failure that must surface.
        assert!(remove_history_file(&dir.join("notifications.json")).is_ok());
        let plain = dir.join("notifications.json");
        std::fs::write(&plain, b"[]").unwrap();
        assert!(remove_history_file(&plain).is_ok());
        assert!(!plain.exists());
        let stuck = dir.join("notifications.dpapi");
        std::fs::create_dir_all(&stuck).unwrap();
        assert!(remove_history_file(&stuck).is_err());
        // Clear helper tries every path and reports not-all-gone.
        let other = dir.join("notifications.meta.json");
        std::fs::write(&other, b"[]").unwrap();
        assert!(!remove_history_files(&[stuck.clone(), other.clone()]));
        assert!(!other.exists());
        assert!(stuck.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_log_line_has_stage_only() {
        let line = startup_log_line("setup_done", Some(12));
        assert!(line.contains("stage=setup_done"));
        assert!(line.contains("detail_ms=12"));
        assert!(!line.contains("config"));
    }

    #[test]
    fn unread_from_titles() {
        assert_eq!(parse_unread("(3) WhatsApp"), 3);
        assert_eq!(parse_unread("Inbox (12) - Gmail"), 12);
        assert_eq!(parse_unread("Kotak Masuk (3) - a@b.com"), 3);
        assert_eq!(parse_unread("(2024) Rekap"), 0);
        assert_eq!(parse_unread("WhatsApp"), 0);
    }

    #[test]
    fn id_guard_rejects_paths_and_junk() {
        assert!(valid_id("wa"));
        assert!(valid_id("wa-1"));
        assert!(valid_id("custom-1a2b"));
        assert!(valid_id(&"x".repeat(64)));
        assert!(!valid_id(""));
        assert!(!valid_id("../etc"));
        assert!(!valid_id("wa/1"));
        assert!(!valid_id("wa\\1"));
        assert!(!valid_id("WA"));
        assert!(!valid_id(&"x".repeat(65)));
    }

    #[test]
    fn crash_kinds_map_to_recovery_actions() {
        // COREWEBVIEW2_PROCESS_FAILED_KIND values, locked
        // binding webview2-com-sys 0.39.1.
        assert_eq!(crash_action(0), CrashAction::Recreate); // browser
        assert_eq!(crash_action(1), CrashAction::Reload); // render
        assert_eq!(crash_action(2), CrashAction::Unresponsive);
        assert_eq!(crash_action(3), CrashAction::Ignore); // frame render
        assert_eq!(crash_action(4), CrashAction::Ignore); // utility
        assert_eq!(crash_action(5), CrashAction::Ignore); // sandbox helper
        assert_eq!(crash_action(6), CrashAction::Ignore); // GPU
        assert_eq!(crash_action(7), CrashAction::Ignore); // PPAPI plugin
        assert_eq!(crash_action(8), CrashAction::Ignore); // PPAPI broker
        assert_eq!(crash_action(9), CrashAction::Ignore); // unknown
        assert_eq!(crash_action(-1), CrashAction::Ignore);
        assert_eq!(crash_action(99), CrashAction::Ignore);
    }

    #[test]
    fn unresponsive_marks_from_second_event() {
        assert!(!unresponsive_should_mark(0));
        assert!(!unresponsive_should_mark(1));
        assert!(unresponsive_should_mark(2));
        assert!(unresponsive_should_mark(5));
    }

    #[test]
    fn split_panes_share_width_left_by_drawer() {
        // Split gate minimum: 1600px window, 1524px content,
        // 380px drawer. Both panes keep the 400px minimum
        // against the reduced width, and the parts sum back
        // to the content width.
        assert_eq!(split_pane_widths(1524.0, 380.0, 0.5), (569.0, 569.0));
        assert_eq!(split_pane_widths(1524.0, 380.0, 0.95), (738.0, 400.0));
        assert_eq!(split_pane_widths(1524.0, 380.0, 0.05), (400.0, 738.0));
        // No drawer: geometry is exactly what it was before.
        assert_eq!(split_pane_widths(1524.0, 0.0, 0.5), (759.0, 759.0));
        // Too narrow for two minimum panes: halve, never
        // negative; a drawer wider than the content: zeros.
        assert_eq!(split_pane_widths(606.0, 0.0, 0.9), (300.0, 300.0));
        assert_eq!(split_pane_widths(300.0, 380.0, 0.5), (0.0, 0.0));
        assert_eq!(clamp_split_ratio(0.5, 6.0), 0.5);
    }

    #[test]
    fn parked_size_matches_main_pane() {
        // Single mode, no drawer: full content.
        let content = LogicalSize::new(1524.0, 800.0);
        assert_eq!(
            main_pane_size(content, false, 0.0, 0.5),
            LogicalSize::new(1524.0, 800.0)
        );
        // Single mode with the pinned drawer: content minus
        // the drawer, exactly where the active service sits.
        assert_eq!(
            main_pane_size(content, false, 380.0, 0.5),
            LogicalSize::new(1144.0, 800.0)
        );
        // Split with drawer: the main pane of
        // split_pane_widths, so a parked service switched
        // into the main pane never resizes.
        assert_eq!(
            main_pane_size(content, true, 380.0, 0.5),
            LogicalSize::new(569.0, 800.0)
        );
        // Companion rect: right of main + divider, below
        // the 32px header strip.
        let rect = companion_rect(LogicalPosition::new(76.0, 44.0), content, 380.0, 0.5);
        assert_eq!(
            rect,
            PaneRect { x: 651.0, y: 76.0, w: 569.0, h: 768.0 }
        );
    }

    #[test]
    fn bottom_frame_shortens_every_service_pane() {
        // 1920x1080 window, 76px sidebar: content stops
        // 6px above the bottom (1080 - 44 topbar - 6
        // frame = 1030), maximized or not; the geometry
        // has no maximized branch.
        let content = service_content_size(LogicalSize::new(1920.0, 1080.0), 76.0);
        assert_eq!(content, LogicalSize::new(1792.0, 1030.0));
        // Main pane, drawer-pushed pane, and parked pane
        // all keep the framed height.
        assert_eq!(main_pane_size(content, false, 0.0, 0.5).height, 1030.0);
        assert_eq!(main_pane_size(content, false, 360.0, 0.5).height, 1030.0);
        assert_eq!(main_pane_size(content, true, 360.0, 0.5).height, 1030.0);
        // Companion ends at the same framed bottom:
        // y 44 + 32 strip + h = 1080 - 6.
        let rect = companion_rect(LogicalPosition::new(76.0, 44.0), content, 360.0, 0.5);
        assert_eq!(rect.y + rect.h, 1074.0);
        // Small sidebar and a short window keep the
        // 100px service floor above the frame.
        assert_eq!(
            service_content_size(LogicalSize::new(900.0, 600.0), 60.0),
            LogicalSize::new(788.0, 550.0)
        );
        assert_eq!(
            service_content_size(LogicalSize::new(900.0, 120.0), 76.0).height,
            100.0
        );
    }

    #[test]
    fn layout_order_covers_before_parking_outgoing() {
        let rect = |x: f64, w: f64| PaneRect { x, y: 44.0, w, h: 800.0 };
        // Switch A -> B with C already parked: C resizes
        // off-screen first, B lands final, only then A parks.
        let desired = vec![("service-b".to_string(), rect(76.0, 1144.0))];
        let parked = vec!["service-a".to_string(), "service-c".to_string()];
        let was: HashSet<String> = ["service-a".to_string()].into_iter().collect();
        let last: HashMap<String, PaneRect> = [
            ("service-a".to_string(), rect(76.0, 1144.0)),
            ("service-c".to_string(), rect(-32000.0, 1524.0)),
        ]
        .into_iter()
        .collect();
        let (first, panes, last_parked) = layout_order(&desired, &parked, &was, &last);
        assert_eq!(first, vec!["service-c".to_string()]);
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].0, "service-b");
        assert_eq!(last_parked, vec!["service-a".to_string()]);
        // Split swap: both panes stay visible; the pane
        // shrinking into the companion slot moves before
        // the pane widening into the main slot.
        let desired = vec![
            ("service-a".to_string(), rect(651.0, 569.0)),
            ("service-b".to_string(), rect(76.0, 569.0)),
        ];
        let was: HashSet<String> = ["service-a".to_string(), "service-b".to_string()]
            .into_iter()
            .collect();
        let last: HashMap<String, PaneRect> = [
            ("service-a".to_string(), rect(76.0, 738.0)),
            ("service-b".to_string(), rect(820.0, 400.0)),
        ]
        .into_iter()
        .collect();
        let (_, panes, _) = layout_order(&desired, &[], &was, &last);
        assert_eq!(panes[0].0, "service-a");
        assert_eq!(panes[1].0, "service-b");
    }

    #[test]
    fn modal_park_yields_to_lock_and_popup() {
        // Modal up, nothing hiding: park governs.
        assert!(modal_park_active(false, false, true));
        // No modal: never park-blocked.
        assert!(!modal_park_active(false, false, false));
        // Lock screen and link popup hide, park or not.
        assert!(!modal_park_active(true, false, true));
        assert!(!modal_park_active(false, true, true));
        assert!(!modal_park_active(true, true, true));
    }

    #[test]
    fn modal_park_keeps_pane_size() {
        // Companion pane under a modal: off-screen, own
        // final size untouched, so the return is a pure
        // move and the page never reflows.
        let companion = PaneRect { x: 651.0, y: 76.0, w: 569.0, h: 768.0 };
        assert_eq!(
            pane_rect_for(companion, true),
            PaneRect { x: PARK_POS, y: PARK_POS, w: 569.0, h: 768.0 }
        );
        // Outside the modal the rect passes through.
        assert_eq!(pane_rect_for(companion, false), companion);
    }

    #[test]
    fn load_state_follows_navigation_id() {
        let mut st = LoadState::initial(7, "https://example.com/", 1000);
        // Initial events adopt the NavigationId without
        // restarting the clock.
        assert!(load_transition(
            &mut st,
            &LoadEvent::Content { navigation_id: 42 },
            1200
        ));
        assert_eq!(st.phase, LoadPhase::Content);
        assert_eq!(st.navigation_id, Some(42));
        assert_eq!(st.started_ms, 1000);
        // A stale navigation cannot move or close the bar.
        assert!(!load_transition(
            &mut st,
            &LoadEvent::Dom { navigation_id: 41 },
            1300
        ));
        assert!(!load_transition(
            &mut st,
            &LoadEvent::Completed { navigation_id: 41, success: true },
            1400
        ));
        assert_eq!(st.phase, LoadPhase::Content);
        // Redirect: same id, clock kept, phase kept.
        assert!(!load_transition(
            &mut st,
            &LoadEvent::Starting {
                navigation_id: 42,
                uri: "https://example.com/home".to_string(),
                redirected: true,
            },
            1500
        ));
        assert_eq!(st.started_ms, 1000);
        assert_eq!(st.phase, LoadPhase::Content);
        // Forward stages, then terminal.
        assert!(load_transition(
            &mut st,
            &LoadEvent::Dom { navigation_id: 42 },
            1600
        ));
        assert!(load_transition(
            &mut st,
            &LoadEvent::Completed { navigation_id: 42, success: false },
            1700
        ));
        assert_eq!(st.phase, LoadPhase::Failed);
        // A new navigation restarts cleanly.
        assert!(load_transition(
            &mut st,
            &LoadEvent::Starting {
                navigation_id: 43,
                uri: "https://example.com/next".to_string(),
                redirected: false,
            },
            2000
        ));
        assert_eq!(st.phase, LoadPhase::Starting);
        assert_eq!(st.started_ms, 2000);
    }

    #[test]
    fn load_state_download_and_expiry() {
        // Download replacing the navigation: candidate at
        // 700ms with no ContentLoading closes as Done.
        let mut st = LoadState::initial(1, "https://example.com/file.zip", 0);
        // The initial navigation finally observed: its id is
        // adopted into the pre-add_child state without
        // restarting the clock, and nothing visible changed,
        // so there is nothing new to report to the UI.
        assert!(!load_transition(
            &mut st,
            &LoadEvent::Starting {
                navigation_id: 9,
                uri: "https://example.com/file.zip".to_string(),
                redirected: false,
            },
            0
        ));
        assert_eq!(st.phase, LoadPhase::Starting);
        assert_eq!(st.navigation_id, Some(9));
        assert_eq!(st.started_ms, 0);
        assert!(load_transition(
            &mut st,
            &LoadEvent::Download {
                uri: "https://example.com/file.zip".to_string()
            },
            100
        ));
        assert!(!load_tick(&mut st, 799));
        assert!(load_tick(&mut st, 800));
        assert_eq!(st.phase, LoadPhase::Done);
        // ContentLoading cancels the candidate: the document
        // is real and the bar keeps following it.
        let mut st = LoadState::initial(1, "https://example.com/file.zip", 0);
        load_transition(
            &mut st,
            &LoadEvent::Download {
                uri: "https://example.com/file.zip".to_string()
            },
            100,
        );
        load_transition(&mut st, &LoadEvent::Content { navigation_id: 9 }, 200);
        assert!(!load_tick(&mut st, 5000));
        assert_eq!(st.phase, LoadPhase::Content);
        // A download during Content never kills the bar.
        assert!(!load_transition(
            &mut st,
            &LoadEvent::Download {
                uri: "https://example.com/file.zip".to_string()
            },
            300
        ));
        // No terminal event for 90s: expire, never Done.
        assert!(load_tick(&mut st, 90_000));
        assert_eq!(st.phase, LoadPhase::Expired);
        // Builder safety net only touches id-less initials.
        let mut st = LoadState::initial(1, "https://example.com/", 0);
        assert!(load_transition(&mut st, &LoadEvent::PageStarted, 100));
        assert_eq!(st.phase, LoadPhase::Content);
        assert!(load_transition(&mut st, &LoadEvent::PageFinished, 200));
        assert_eq!(st.phase, LoadPhase::Done);
        let mut st = LoadState::initial(1, "https://example.com/", 0);
        load_transition(&mut st, &LoadEvent::Content { navigation_id: 5 }, 100);
        assert!(!load_transition(&mut st, &LoadEvent::PageFinished, 200));
        assert_eq!(st.phase, LoadPhase::Content);
    }

    #[test]
    fn url_guard_only_allows_web_schemes() {
        assert!(valid_url("https://web.whatsapp.com/"));
        assert!(valid_url("http://localhost:8080/"));
        assert!(valid_url("HTTPS://example.com"));
        assert!(!valid_url("file:///C:/Windows/calc.exe"));
        assert!(!valid_url("javascript:alert(1)"));
        assert!(!valid_url("ftp://example.com"));
        assert!(!valid_url(""));
        // v0.19.3: parsed host, not a string prefix.
        // Userinfo and hostless shapes are refused, while
        // loopback spellings the parser normalizes pass.
        assert!(!valid_url("https://user:pass@example.com/"));
        assert!(!valid_url("https://user@example.com/"));
        assert!(!valid_url("http://:pass@example.com/"));
        // Note: "https:///path" is not hostless to the
        // WHATWG parser, it reads host "path", exactly as
        // the webview would navigate it.
        assert!(!valid_url("https://?query"));
        assert!(!valid_url("https://:8080/"));
        assert!(!valid_url("http://"));
        assert!(!valid_url("https://example.com:99999/"));
        assert!(valid_url("http://127.0.0.2:8080/"));
        assert!(valid_url("http://[::1]:8080/"));
        assert!(valid_url("http://sub.localhost:8080/"));
        assert!(valid_url("http://localhost.evil.com/"));
    }

    #[test]
    fn installer_gate_only_allows_all_true() {
        // The whole 16-row table: exactly one combination
        // may spawn, and the refusal names the first
        // missing fact in gate order.
        for registered in [false, true] {
            for downloaded in [false, true] {
                for size_ok in [false, true] {
                    for hash_ok in [false, true] {
                        let expected = if !registered {
                            InstallerGate::NotRegistered
                        } else if !downloaded {
                            InstallerGate::NotDownloaded
                        } else if !size_ok {
                            InstallerGate::SizeMismatch
                        } else if !hash_ok {
                            InstallerGate::HashMismatch
                        } else {
                            InstallerGate::Allow
                        };
                        assert_eq!(
                            installer_gate(registered, downloaded, size_ok, hash_ok),
                            expected,
                            "registered={registered} downloaded={downloaded} \
                             size_ok={size_ok} hash_ok={hash_ok}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn installer_registration_shape_is_validated() {
        let hash = "a".repeat(64);
        let current = "0.19.3";
        // A well-formed newer registration passes,
        // including both size bounds and a v-prefixed tag.
        assert!(validate_installer_registration(&hash, 5_000_000, "0.19.4", current).is_ok());
        assert!(validate_installer_registration(
            &hash,
            INSTALLER_MIN_BYTES,
            "v0.20.0",
            current
        )
        .is_ok());
        assert!(validate_installer_registration(
            &"AB12".repeat(16),
            INSTALLER_MAX_BYTES,
            "1.0.0",
            current
        )
        .is_ok());
        // Hash: wrong length or non-hex is refused.
        assert!(validate_installer_registration(&"a".repeat(63), 5_000_000, "0.19.4", current).is_err());
        assert!(validate_installer_registration(&"a".repeat(65), 5_000_000, "0.19.4", current).is_err());
        assert!(validate_installer_registration(&"g".repeat(64), 5_000_000, "0.19.4", current).is_err());
        assert!(validate_installer_registration("", 5_000_000, "0.19.4", current).is_err());
        // Size: outside the sane window is refused.
        assert!(validate_installer_registration(&hash, INSTALLER_MIN_BYTES - 1, "0.19.4", current).is_err());
        assert!(validate_installer_registration(&hash, INSTALLER_MAX_BYTES + 1, "0.19.4", current).is_err());
        assert!(validate_installer_registration(&hash, 0, "0.19.4", current).is_err());
        // Version: equal, older, and malformed are refused.
        assert!(validate_installer_registration(&hash, 5_000_000, "0.19.3", current).is_err());
        assert!(validate_installer_registration(&hash, 5_000_000, "0.19.2", current).is_err());
        assert!(validate_installer_registration(&hash, 5_000_000, "0.18.9", current).is_err());
        assert!(validate_installer_registration(&hash, 5_000_000, "0.19", current).is_err());
        assert!(validate_installer_registration(&hash, 5_000_000, "0.19.4.1", current).is_err());
        assert!(validate_installer_registration(&hash, 5_000_000, "0.19.x", current).is_err());
        assert!(validate_installer_registration(&hash, 5_000_000, "", current).is_err());
    }

    #[test]
    fn lock_attempts_schedule_wait_and_reset() {
        let t0 = Instant::now();
        let mut attempts = LockAttempts::default();
        // No credential: plain no, nothing counted, even
        // for a correct-looking PIN.
        let r = lock_verify_decision(&mut attempts, t0, false, || true);
        assert!(!r.ok);
        assert_eq!(r.wait_secs, 0);
        assert_eq!(attempts.failures, 0);
        // Four failures are free. A malformed PIN reaches
        // the decision as pin_correct=false and counts
        // exactly like a wrong one.
        for _ in 0..4 {
            let r = lock_verify_decision(&mut attempts, t0, true, || false);
            assert!(!r.ok);
            assert_eq!(r.wait_secs, 0);
        }
        // The fifth failure arms a 30 second wait.
        let r = lock_verify_decision(&mut attempts, t0, true, || false);
        assert!(!r.ok);
        assert_eq!(r.wait_secs, 30);
        // During the wait the correct PIN is refused and
        // not even checked.
        let checked = Cell::new(false);
        let r = lock_verify_decision(&mut attempts, t0 + Duration::from_secs(10), true, || {
            checked.set(true);
            true
        });
        assert!(!r.ok);
        assert_eq!(r.wait_secs, 20);
        assert!(!checked.get());
        // Locking again is not a reset: only a success
        // clears the schedule, so the failures and the
        // wait are still standing here.
        assert_eq!(attempts.failures, 5);
        // Escalation after each wait expires: 60, 120,
        // then capped at 300.
        let mut now = t0 + Duration::from_secs(30);
        for expected in [60, 120, 300, 300] {
            let r = lock_verify_decision(&mut attempts, now, true, || false);
            assert!(!r.ok);
            assert_eq!(r.wait_secs, expected);
            now += Duration::from_secs(expected);
        }
        // A success after the wait resets everything: the
        // next failures start free again.
        let r = lock_verify_decision(&mut attempts, now, true, || true);
        assert!(r.ok);
        assert_eq!(r.wait_secs, 0);
        assert_eq!(attempts.failures, 0);
        assert_eq!(attempts.wait_secs(now), 0);
        let r = lock_verify_decision(&mut attempts, now, true, || false);
        assert!(!r.ok);
        assert_eq!(r.wait_secs, 0);
        // The Hello path resets through the same reset():
        // after a fresh wait is armed, reset clears it.
        for _ in 0..4 {
            lock_verify_decision(&mut attempts, now, true, || false);
        }
        assert_eq!(attempts.wait_secs(now), 30);
        attempts.reset();
        assert_eq!(attempts.failures, 0);
        assert_eq!(attempts.wait_secs(now), 0);
    }

    #[test]
    fn session_downloads_record_and_match() {
        let mut list: VecDeque<PathBuf> = VecDeque::new();
        let file = PathBuf::from("/downloads/laporan.pdf");
        let popup_file = PathBuf::from("/downloads/foto.png");
        let installer = PathBuf::from("/downloads/Sodium-Setup.exe");
        // Service and popup downloads are recorded.
        assert!(record_session_download(&mut list, "wa", file.clone()));
        assert!(record_session_download(&mut list, "link-popup", popup_file.clone()));
        assert!(session_download_allowed(&list, &file));
        assert!(session_download_allowed(&list, &popup_file));
        // The update installer never enters the list, so
        // open_file cannot run it around the gate.
        assert!(!record_session_download(&mut list, "sodium-update", installer.clone()));
        assert!(!session_download_allowed(&list, &installer));
        // Anything outside the list is refused, including
        // a moved or renamed copy of a recorded file.
        assert!(!session_download_allowed(
            &list,
            &PathBuf::from("/downloads/laporan (1).pdf")
        ));
        assert!(!session_download_allowed(
            &list,
            &PathBuf::from("/elsewhere/laporan.pdf")
        ));
        // Re-recording the same path refreshes it instead
        // of duplicating it.
        assert!(record_session_download(&mut list, "wa", file.clone()));
        assert_eq!(list.len(), 2);
        assert_eq!(list.back(), Some(&file));
        // The cap drops the oldest entries.
        let mut capped: VecDeque<PathBuf> = VecDeque::new();
        for i in 0..205 {
            record_session_download(
                &mut capped,
                "wa",
                PathBuf::from(format!("/downloads/file-{i}.bin")),
            );
        }
        assert_eq!(capped.len(), 200);
        assert!(!session_download_allowed(
            &capped,
            &PathBuf::from("/downloads/file-4.bin")
        ));
        assert!(session_download_allowed(
            &capped,
            &PathBuf::from("/downloads/file-204.bin")
        ));
    }

    #[test]
    fn loopback_classifier_and_http_ack_gate() {
        // Loopback, exactly as specified.
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("sub.localhost"));
        assert!(is_loopback_host("deep.sub.localhost"));
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("127.0.0.2"));
        assert!(is_loopback_host("127.255.0.9"));
        assert!(is_loopback_host("127.5.6.7"));
        assert!(is_loopback_host("::1"));
        // The serialized host_str() form of an IPv6 host
        // keeps its brackets; that is what the gate feeds in.
        assert!(is_loopback_host("[::1]"));
        assert!(is_loopback_host("localhost."));
        // Lookalikes and LAN hosts are not loopback.
        assert!(!is_loopback_host("localhost.evil.com"));
        assert!(!is_loopback_host("evilocalhost"));
        assert!(!is_loopback_host("notlocalhost.com"));
        assert!(!is_loopback_host("192.168.1.1"));
        assert!(!is_loopback_host("10.0.0.5"));
        assert!(!is_loopback_host("128.0.0.1"));
        assert!(!is_loopback_host("::2"));
        assert!(!is_loopback_host("[::2]"));
        assert!(!is_loopback_host("127.0.0.1.evil.com"));
        assert!(!is_loopback_host("example.com"));
        // The gate: https and loopback http open freely,
        // other http needs the acknowledgement, and the
        // refusal carries the marker the UI keys on.
        assert!(check_service_url("https://example.com/", false).is_ok());
        assert!(check_service_url("http://localhost:8080/", false).is_ok());
        assert!(check_service_url("http://sub.localhost/", false).is_ok());
        assert!(check_service_url("http://127.0.0.2/", false).is_ok());
        assert!(check_service_url("http://[::1]/", false).is_ok());
        assert!(check_service_url("http://[::1]:8080/dasbor", false).is_ok());
        assert!(check_service_url("http://127.5.6.7:3000/", false).is_ok());
        assert!(check_service_url("http://192.168.1.1/", true).is_ok());
        assert!(check_service_url("http://localhost.evil.com/", true).is_ok());
        let err = check_service_url("http://192.168.1.1/", false).unwrap_err();
        assert!(err.starts_with("HTTP_ACK_REQUIRED"), "got: {err}");
        let err = check_service_url("http://localhost.evil.com/", false).unwrap_err();
        assert!(err.starts_with("HTTP_ACK_REQUIRED"), "got: {err}");
        let err = check_service_url("http://127.0.0.1.evil.com/", false).unwrap_err();
        assert!(err.starts_with("HTTP_ACK_REQUIRED"), "got: {err}");
        let err = check_service_url("http://[::2]/", false).unwrap_err();
        assert!(err.starts_with("HTTP_ACK_REQUIRED"), "got: {err}");
        // An invalid URL is refused as invalid, with or
        // without an acknowledgement.
        assert!(check_service_url("file:///etc/passwd", true).is_err());
        assert!(check_service_url("https://user@example.com/", true).is_err());
    }

    #[test]
    fn data_guard_refuses_only_when_mutex_held() {
        assert!(data_guard_allows(false));
        assert!(!data_guard_allows(true));
    }

    fn test_note(svc: &str, at: u64, tag: &str, title: &str, body: &str) -> PageNotification {
        let mut n = PageNotification { id: format!("{svc}-{at}-{tag}-{body}"), service_id: svc.into(), title: title.into(), body: body.into(), at_ms: at, tag: tag.into(), group_key: String::new(), group_name: String::new(), read: false, quiet: false, source: "native".into() };
        normalize_notification(&mut n); n
    }

    #[test]
    fn history_tag_same_keeps_every_message() {
        // WhatsApp synthetic: chat A 3 same tag, group B 2, chat C 1.
        let mut list = Vec::new();
        for (at, tag, body) in [(1000,"a","satu"),(2000,"a","dua"),(3000,"a","tiga"),(4000,"b","grup1"),(5000,"b","grup2"),(6000,"c","sendiri")] {
            assert!(matches!(record_notification(&mut list, test_note("wa", at, tag, "Chat", body)), NotifRecord::Added));
        }
        assert_eq!(list.len(), 6);
        assert_eq!(list.iter().filter(|n| n.group_key=="wa|tag|a").count(), 3);
        assert_eq!(list.iter().filter(|n| n.group_key=="wa|tag|b").count(), 2);
        // Technical duplicate inside 5s drops; same text later keeps.
        assert!(matches!(record_notification(&mut list, test_note("wa", 6500, "c", "Chat", "sendiri")), NotifRecord::Dropped));
        assert!(matches!(record_notification(&mut list, test_note("wa", 12000, "c", "Chat", "sendiri")), NotifRecord::Added));
        // No tag / empty tag groups by title, still kept.
        assert!(matches!(record_notification(&mut list, test_note("gmail", 13000, "", "Pengirim", "ringkasan 5 email")), NotifRecord::Added));
        assert!(matches!(record_notification(&mut list, test_note("gmail", 20000, "", "Pengirim", "ringkasan 6 email")), NotifRecord::Added));
    }

    #[test]
    fn history_limits_and_quiet_metadata() {
        let now = 100 * 24 * 60 * 60 * 1000u64;
        let mut list = Vec::new();
        for i in 0..300u64 { list.push(test_note("wa", now - i*1000, "a", "Chat", &format!("m{i}"))); }
        list.reverse();
        list.push(test_note("wa", now - NOTIF_MAX_AGE_MS - 1, "old", "Chat", "lama"));
        prune_notifications(&mut list, now);
        assert_eq!(list.iter().filter(|n| n.service_id=="wa").count(), 250);
        assert!(list.iter().all(|n| n.body != "lama"));
        let mut q = test_note("wa", now, "secret-tag", "Nama Rahasia", "isi rahasia");
        q.quiet = true; normalize_notification(&mut q);
        assert!(q.title.is_empty() && q.body.is_empty() && q.tag.is_empty() && q.group_name.is_empty());
        assert_eq!(q.group_key, "wa|quiet");
        let meta = metadata_only_notifications(&[test_note("gmail", now, "t", "Subjek", "badan")]);
        assert!(meta[0].title.is_empty() && meta[0].body.is_empty() && meta[0].tag.is_empty());
    }

    #[test]
    fn quiet_consecutive_entries_all_count() {
        // Senyap/locked beruntun di dalam 5 detik: hitungan
        // tidak boleh hilang tergabung jadi satu.
        let now = 100 * 24 * 60 * 60 * 1000u64;
        let mut list = Vec::new();
        for i in 0..4u64 {
            let mut q = test_note("wa", now + i * 1000, "tag", "Nama", "isi");
            q.quiet = true;
            assert!(matches!(record_notification(&mut list, q), NotifRecord::Added));
        }
        assert_eq!(list.len(), 4);
        assert!(list.iter().all(|n| n.quiet && n.title.is_empty() && n.body.is_empty()));
    }

    #[test]
    fn merge_saved_with_queued_live_keeps_both() {
        // Boot terkunci: notif live antre sebelum store dimuat,
        // sesudah unlock gabungan menyimpan lama dan live.
        let now = unix_ms_for_test();
        let saved = vec![test_note("wa", now - 60_000, "a", "Chat", "lama")];
        let mut locked = test_note("wa", now - 1_000, "tag", "Nama", "isi");
        locked.quiet = true;
        let merged = merge_loaded_notifications(saved, vec![locked]);
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().any(|n| n.body == "lama"));
        assert!(merged.iter().any(|n| n.quiet));
    }
    #[test]
    fn clear_generation_discards_stale_retry_load() {
        // Balapan Clear lawan retry load: hasil load yang
        // dimulai sebelum Clear (generasi lama) dibuang utuh,
        // history lama tidak hidup lagi. Entri live yang antre
        // tetap selamat. Generasi sama: gabungan normal jalan.
        let now = unix_ms_for_test();
        let saved = vec![test_note("wa", now - 60_000, "a", "Chat", "lama")];
        let live = vec![test_note("wa", now - 1_000, "b", "Chat", "baru")];
        assert!(merge_loaded_if_current(saved.clone(), live.clone(), 3, 4).is_none());
        let merged = merge_loaded_if_current(saved, live, 4, 4).unwrap();
        assert_eq!(merged.len(), 2);
        // Serial lock yang sama: Clear yang memegang kunci
        // membuat retry load menunggu, lalu generasi berubah
        // sebelum load membaca hasil lamanya.
        let lock = std::sync::Mutex::new(());
        let gen = std::sync::atomic::AtomicU64::new(0);
        {
            let _clear_guard = lock.lock().unwrap();
            gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        let _load_guard = lock.lock().unwrap();
        assert_eq!(gen.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
    fn unix_ms_for_test() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    #[test]
    fn finish_loaded_large_store_caps_without_quadratic_dedup() {
        // Store besar sintetis: 20000 entri kecil, banyak
        // duplikat teknis dan Senyap beruntun. Hasil wajib
        // kena batas total 500 dan per layanan 250.
        let now = 100 * 24 * 60 * 60 * 1000u64;
        let mut raw = Vec::new();
        for i in 0..20_000u64 {
            let svc = format!("svc{}", i % 20);
            let mut n = test_note(&svc, now - 20_000 + i, "t", "Judul", &format!("isi{}", i % 50));
            if i % 10 == 0 { n.quiet = true; }
            raw.push(n);
        }
        let list = finish_loaded_notifications_at(raw, now);
        assert!(list.len() <= 500, "total {}", list.len());
        for s in 0..20 {
            let svc = format!("svc{s}");
            assert!(list.iter().filter(|n| n.service_id == svc).count() <= 250);
        }
        // Duplikat teknis persis di dalam 5 detik terbuang;
        // yang ketiga 7 detik sesudah yang pertama tetap
        // baris sendiri. Timestamp masa depan tidak dipakai
        // di sini karena di-clamp ke now dan ikut jendela.
        let dup = vec![
            test_note("wa", now - 9000, "a", "Chat", "sama"),
            test_note("wa", now - 8000, "a", "Chat", "sama"),
            test_note("wa", now - 2000, "a", "Chat", "sama"),
        ];
        assert_eq!(finish_loaded_notifications_at(dup, now).len(), 2);
    }

    #[test]
    fn drawer_width_clamps_and_drag_coalesces() {
        assert_eq!(clamp_drawer_width(360.0), 360.0);
        assert_eq!(clamp_drawer_width(999.0), 360.0);
        assert_eq!(clamp_drawer_width(280.0), 280.0);
        assert_eq!(clamp_drawer_width(100.0), 280.0);
        assert_eq!(clamp_drawer_width(f64::NAN), 360.0);
        assert_eq!(clamp_drawer_width(f64::INFINITY), 360.0);
        assert_eq!(drawer_drag_next_width(360.0, 1600.0, 1248.0, 0.0), Some(300.0));
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1248.0, 0.0), None);
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1248.4, 0.0), None);
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1240.0, 4.0), Some(312.0));
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 100.0, 0.0), Some(360.0));
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1500.0, 0.0), Some(280.0));
    }

    #[test]
    fn delete_group_by_confirmed_ids_keeps_new_arrival() {
        // Dialog confirmed 2 ids; a third entry in the same
        // group arrived while it was open and must survive.
        let mut list = vec![test_note("wa",1000,"a","Chat","satu"), test_note("wa",2000,"a","Chat","dua"), test_note("wa",3000,"a","Chat","baru")];
        let ids: HashSet<String> = list[..2].iter().map(|n| n.id.clone()).collect();
        assert_eq!(delete_group_notifications_by_ids(&mut list, "wa", "wa|tag|a", &ids), 2);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].body, "baru");
    }

    #[test]
    fn future_timestamp_clamped_and_fields_bounded() {
        let now = 100 * 24 * 60 * 60 * 1000u64;
        let mut list = vec![test_note("wa", now + 365 * 24 * 60 * 60 * 1000, "a", "Chat", "masa depan")];
        prune_notifications(&mut list, now);
        assert_eq!(list[0].at_ms, now);
        // Eight days later it ages out like everything else.
        prune_notifications(&mut list, now + NOTIF_MAX_AGE_MS + 1);
        assert!(list.is_empty());
        let mut n = test_note(&"s".repeat(200), now, "a", "Chat", "isi");
        n.id = "i".repeat(500);
        n.source = "x".repeat(200);
        normalize_notification(&mut n);
        assert!(n.service_id.chars().count() <= 64);
        assert!(n.id.chars().count() <= 200);
        assert!(n.source.chars().count() <= 32);
    }

    #[test]
    fn notification_delete_one_group_and_service() {
        let mut list = vec![test_note("wa",1000,"a","Judul","a"), test_note("tg",2000,"b","Judul","b"), test_note("wa",3000,"a","Judul","c")];
        assert!(delete_one_notification(&mut list, "wa", 1000, "a", "Judul", "a"));
        assert_eq!(delete_group_notifications(&mut list, "wa", "wa|tag|a"), 1);
        assert_eq!(delete_service_notifications(&mut list, "tg"), 1);
        assert!(list.is_empty());
    }

    #[test]
    fn split_swap_guard() {
        let a = Some("service-a".to_string());
        let c = Some("service-c".to_string());
        assert!(split_swap_allowed(true, true, false, &a, &c));
        assert!(!split_swap_allowed(false, true, false, &a, &c));
        assert!(!split_swap_allowed(true, false, false, &a, &c));
        assert!(!split_swap_allowed(true, true, true, &a, &c));
        assert!(!split_swap_allowed(true, true, false, &a, &a));
        assert!(!split_swap_allowed(true, true, false, &a, &None));
        assert!(!split_swap_allowed(true, true, false, &None, &c));
    }

    #[test]
    fn media_permission_follows_policy_and_source() {
        use super::PermissionResponse;
        // Known service: policy decides, no entry allows.
        assert!(matches!(
            media_permission_response(None, true),
            PermissionResponse::Allow
        ));
        assert!(matches!(
            media_permission_response(Some("allow"), true),
            PermissionResponse::Allow
        ));
        assert!(matches!(
            media_permission_response(Some("deny"), true),
            PermissionResponse::Deny
        ));
        assert!(matches!(
            media_permission_response(Some("default"), true),
            PermissionResponse::Default
        ));
        // Popup with unknown origin allows nothing on its own,
        // whatever a stray policy value says.
        assert!(matches!(
            media_permission_response(None, false),
            PermissionResponse::Default
        ));
        assert!(matches!(
            media_permission_response(Some("allow"), false),
            PermissionResponse::Default
        ));
    }

    #[test]
    fn download_guard_settles_only_full_stable_files() {
        // Full bytes, unchanged, file exactly the total:
        // settle.
        assert!(download_guard_decision(true, 100, 100, 100, Some(100), false));
        // Paused at 100 percent reads not-in-progress:
        // never settle.
        assert!(!download_guard_decision(false, 100, 100, 100, Some(100), false));
        // Unknown total: no byte proof, never settle.
        assert!(!download_guard_decision(true, 100, -1, 100, Some(100), false));
        // File still short of the total: not whole yet.
        assert!(!download_guard_decision(true, 100, 100, 100, Some(99), false));
        // File missing or unreadable: no proof.
        assert!(!download_guard_decision(true, 100, 100, 100, None, false));
        // Byte count moved since arming: not stable.
        assert!(!download_guard_decision(true, 101, 100, 100, Some(100), false));
        // Second settle for the same download: refused.
        assert!(!download_guard_decision(true, 100, 100, 100, Some(100), true));
        // Arming needs full bytes, a known total, and a
        // free watcher slot.
        assert!(download_guard_should_arm(true, 100, 100, false));
        assert!(!download_guard_should_arm(true, 99, 100, false));
        assert!(!download_guard_should_arm(true, 100, -1, false));
        assert!(!download_guard_should_arm(false, 100, 100, false));
        assert!(!download_guard_should_arm(true, 100, 100, true));
    }

    #[test]
    fn old_store_entries_read_as_hook_source() {
        let raw = r#"{"service_id":"wa","title":"t","body":"b","at_ms":1}"#;
        let note: PageNotification = serde_json::from_str(raw).unwrap();
        assert_eq!(note.source, "hook");
        assert_eq!(note.tag, "");
    }
}
