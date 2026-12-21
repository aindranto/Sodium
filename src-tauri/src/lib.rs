use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::webview::{
    DownloadEvent, NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse,
    WebviewBuilder,
};
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WindowEvent};

/// Width of the sidebar rendered by Sodium's own UI (ui/index.html).
const SIDEBAR_W: f64 = 76.0;

/// Height of the top bar rendered by Sodium's own UI (ui/index.html):
/// active service name, zoom controls and the "Hidup bareng" setting.
const TOPBAR_H: f64 = 44.0;

/// Height of the link bar the UI shows above the link popup.
const LINKBAR_H: f64 = 40.0;

/// Label of the link-popup webview. Deliberately not "service-"-prefixed:
/// it is not a service (no eviction, no profile-per-service rules).
const POPUP_LABEL: &str = "link-popup";

/// Label of the webview that renders Sodium's own UI inside the main window.
const UI_LABEL: &str = "ui";

/// Whether this build is the Dev build, decided only from
/// the identity the bundler baked in (identifier and
/// productName in tauri.conf.json), never from a hand edit
/// per build: the Dev identity is id.sodium.dev with
/// productName "Sodium Dev", the standard one is
/// id.sodium.desktop with "Sodium". Either signal alone is
/// enough, so a Dev build that only changed one of the two
/// still labels itself Dev everywhere.
fn is_dev_build(identifier: &str, product_name: Option<&str>) -> bool {
    identifier == "id.sodium.dev"
        || identifier.ends_with(".dev")
        || product_name == Some("Sodium Dev")
}

/// The name every surface shows: window title, tray
/// tooltip, the header version label and Settings. Dev
/// always reads "Sodium Dev"; standard keeps its
/// productName, falling back to "Sodium".
fn app_display_name(identifier: &str, product_name: Option<&str>) -> String {
    if is_dev_build(identifier, product_name) {
        "Sodium Dev".to_string()
    } else {
        product_name
            .filter(|name| !name.trim().is_empty())
            .unwrap_or("Sodium")
            .to_string()
    }
}

/// Identity the UI paints and branches on: display name
/// (Dev aware), identifier, version, and the OS and CPU
/// architecture this binary runs on, so the update panel
/// picks the release asset for this platform and the
/// shortcut hints name the right modifier key. The OS and
/// arch come from the binary itself, never from a
/// user-agent string a webview may report loosely.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AppIdentity {
    name: String,
    identifier: String,
    version: String,
    dev: bool,
    os: &'static str,
    arch: &'static str,
}

#[tauri::command]
fn app_identity(app: tauri::AppHandle) -> AppIdentity {
    let config = app.config();
    let product_name = config.product_name.as_deref();
    AppIdentity {
        name: app_display_name(&config.identifier, product_name),
        identifier: config.identifier.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        dev: is_dev_build(&config.identifier, product_name),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    }
}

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
    /// Linux only: WebKitGTK download-started lives on the
    /// WebContext, and tauri-runtime-wry shares one context
    /// per data directory for the whole app lifetime, so a
    /// service and the link popup on the same profile share
    /// a context. These three maps keep the observer honest
    /// under that sharing: contexts already connected (by
    /// object pointer, stable because the context is never
    /// freed on Linux), the source each live webview object
    /// downloads as (by object pointer, filled by
    /// attach_download_observer and cleared with the
    /// webview in clear_download_state), and the downloads
    /// the user cancelled through Batal, whose failed signal
    /// must read "cancelled" even if the error kind does
    /// not say so.
    #[cfg(target_os = "linux")]
    dl_contexts_observed: Mutex<HashSet<usize>>,
    #[cfg(target_os = "linux")]
    dl_webview_sources: Mutex<HashMap<usize, (String, Option<u64>)>>,
    #[cfg(target_os = "linux")]
    dl_cancel_requested: Mutex<HashSet<String>>,
    /// Linux WebContexts whose initialize-notification-
    /// permissions signal is already connected (by object
    /// pointer, same lifetime argument as dl_contexts).
    #[cfg(target_os = "linux")]
    notif_contexts_observed: Mutex<HashSet<usize>>,
    /// Linux service webviews start on about:blank so the
    /// bridge attach can initialize notification
    /// permissions before the web process loads the real
    /// page; the target URL waits here by label.
    #[cfg(target_os = "linux")]
    linux_pending_nav: Mutex<HashMap<String, String>>,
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
/// Linux twin of the Windows handle above: the WebKitGTK
/// Download object. It is only ever touched from the main
/// thread (the download signals fire there, and the
/// download_* commands are synchronous Tauri commands),
/// which is what makes the Send/Sync impls sound here too.
/// WebKitGTK has no pause/resume for downloads, only
/// cancel; the commands say so honestly.
#[cfg(target_os = "linux")]
struct DlOperation(webkit2gtk::Download);
#[cfg(target_os = "linux")]
unsafe impl Send for DlOperation {}
#[cfg(target_os = "linux")]
unsafe impl Sync for DlOperation {}
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
struct DlOperation;
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
unsafe impl Send for DlOperation {}
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
unsafe impl Sync for DlOperation {}

/// Clamp untrusted text to a character cap (the native
/// notification doors use 300 / 1000 / 200 for title /
/// body / tag, the same caps the bridge script applies).
#[allow(dead_code)]
fn clamp_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// The WebKitGTK download error kinds the observer
/// distinguishes, as plain data so the terminal decision
/// is unit-tested without a Download object. Mapped from
/// the glib error in the failed signal handler.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
enum LinuxDlError {
    CancelledByUser,
    Network,
    Destination,
    Other,
}

/// Terminal status and drawer reason for one Linux
/// download that failed (or was cancelled): a Batal the
/// user asked for through Sodium, and WebKitGTK's own
/// cancelled-by-user error (the Save As dialog backed
/// out of, which wry cancels), both read "cancelled";
/// anything else is "interrupted" with a short label.
/// Pure: no Download object involved.
#[allow(dead_code)]
fn linux_download_terminal(
    cancel_requested: bool,
    error: LinuxDlError,
) -> (&'static str, &'static str) {
    if cancel_requested || error == LinuxDlError::CancelledByUser {
        ("cancelled", "")
    } else if error == LinuxDlError::Network {
        ("interrupted", "Jaringan bermasalah")
    } else if error == LinuxDlError::Destination {
        ("interrupted", "Akses berkas ditolak")
    } else {
        ("interrupted", "Terputus")
    }
}

/// Total bytes for the drawer from a WebKitGTK response
/// content length: 0 means the server gave no length, so
/// the total is unknown (-1, indeterminate bar), exactly
/// like a WebView2 total of -1. Absurd lengths saturate
/// instead of wrapping.
#[allow(dead_code)]
fn linux_download_total(content_length: u64) -> i64 {
    if content_length == 0 {
        -1
    } else {
        i64::try_from(content_length).unwrap_or(i64::MAX)
    }
}

/// Map a WebKitGTK web-process termination onto the
/// ProcessFailed kind handle_process_failed routes: a
/// crashed or memory-killed web process is the render
/// kind (1, reload the webview in place); a termination
/// the API asked for is Sodium's own doing (destroying
/// the webview) and earns no recovery at all.
#[allow(dead_code)]
fn linux_crash_kind(terminated_by_api: bool) -> Option<i32> {
    if terminated_by_api {
        None
    } else {
        Some(1)
    }
}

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

/// One page notification the bridge script recorded (v0.10.0),
/// listed by the v0.11.0 notification panel and persisted to
/// notifications.json. `at_ms` is Sodium's own receive time:
/// the page's clock is not trusted. `tag` is the page's own
/// notification tag (v0.14.1) when it set one — the
/// Notification API treats a repeated tag as the same
/// notification updated, and the store mirrors that (see
/// record_notification). Serde-defaulted so stores written
/// before v0.14.1 (no tag field) still load.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct PageNotification {
    service_id: String,
    title: String,
    body: String,
    at_ms: u64,
    #[serde(default)]
    tag: String,
    /// Which door recorded this entry (v0.19.5 proof
    /// period): "hook" for the page bridge report,
    /// "native" for the WebView2 NotificationReceived
    /// observation. Since v0.19.6 native is the only
    /// recording door and the mark is no longer shown;
    /// the field stays so old stores keep loading
    /// unchanged, with no destructive migration.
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

/// Stable per-service profile identifier for macOS
/// (porting jalur C). WKWebView has no data_directory:
/// every webview shares the default WKWebsiteDataStore
/// unless it is given its own store identifier, so the
/// per-service profile folders Sodium relies on for
/// session isolation on Windows simply do not exist on
/// macOS. Tauri's profile_identifier is the replacement
/// (the older data_store_identifier name is deprecated in
/// the locked Tauri 2.13.0 and reaches the same wry path):
/// wry turns the 16 bytes into an NSUUID and asks WebKit
/// for the data store with that identifier, so two
/// services with different identifiers get fully separate
/// cookies and storage, and the same service keeps its
/// session across restarts because the identifier is a
/// pure function of its id.
///
/// The derivation is SHA-256 over a versioned namespace
/// plus the service id, truncated to 16 bytes with the
/// UUID version and variant bits set, so the bytes read
/// as a well-formed version 5 style UUID. sha2 is already
/// a direct dependency for the update-installer check;
/// this adds no crate. The namespace string is part of
/// the identity: changing it would orphan every existing
/// macOS session, so it only ever changes with a
/// deliberate migration.
///
/// Availability floor: wry only honours the identifier on
/// macOS 14 and newer (WKWebsiteDataStore per-identifier
/// stores arrived in macOS 14); below that it silently
/// falls back to the shared default store and services
/// would share one session jar, breaking the multi
/// account isolation Sodium exists for. That is why the
/// bundle floor is macOS 14 (tauri.conf.json
/// minimumSystemVersion), not 11: on 11 to 13 the app
/// would run but could not keep two accounts of the same
/// service apart. See the packaging notes for the full
/// trade-off.
fn mac_profile_identifier(id: &str) -> [u8; 16] {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"sodium-profile-v1\0");
    hasher.update(id.as_bytes());
    let digest = hasher.finalize();
    let mut identifier = [0u8; 16];
    identifier.copy_from_slice(&digest[..16]);
    // UUID version 5 and the RFC 4122 variant, so the
    // bytes are a well-formed UUID for NSUUID.
    identifier[6] = (identifier[6] & 0x0f) | 0x50;
    identifier[8] = (identifier[8] & 0x3f) | 0x80;
    identifier
}

/// Attach the macOS profile identifier to a webview
/// builder (porting jalur C). On macOS this is the whole
/// session-isolation story (see mac_profile_identifier);
/// everywhere else it is the identity function, so the
/// Windows data_directory profiles and the Linux profile
/// handling keep their exact current behaviour.
/// profile_identifier is deliberately NOT set on Windows:
/// there it would switch WebView2 to a named profile
/// inside the data directory and silently move every
/// existing session to a fresh, empty one.
#[cfg(target_os = "macos")]
fn with_mac_profile<R: tauri::Runtime>(builder: WebviewBuilder<R>, id: &str) -> WebviewBuilder<R> {
    builder.profile_identifier(mac_profile_identifier(id))
}

#[cfg(not(target_os = "macos"))]
fn with_mac_profile<R: tauri::Runtime>(builder: WebviewBuilder<R>, _id: &str) -> WebviewBuilder<R> {
    builder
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

/// The update package each platform may install, by file
/// extension. The UI picks the release asset for this
/// platform, and Rust refuses anything else here, so a
/// Windows setup can never be handed to a Linux or Mac
/// install path and the reverse. Pure, unit-tested.
fn installer_extension_for_os(os: &str) -> Option<&'static str> {
    match os {
        "windows" => Some("exe"),
        "linux" => Some("AppImage"),
        "macos" => Some("dmg"),
        _ => None,
    }
}

fn installer_path_matches_os(os: &str, path: &Path) -> bool {
    let Some(expected) = installer_extension_for_os(os) else {
        return false;
    };
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case(expected))
        .unwrap_or(false)
}

/// How a verified Linux update gets installed. When
/// Sodium itself runs as an AppImage, the runtime sets
/// APPIMAGE to its own path and the verified download
/// replaces that file, then relaunches it: a real
/// in-place update. Without it (a deb install, a dev
/// run) there is no file Sodium may safely overwrite, so
/// the verified AppImage is made executable and left for
/// the user to run, said plainly in the message. Pure
/// decision, unit-tested.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum LinuxInstallPlan {
    ReplaceCurrentAppImage,
    ManualFile,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_install_plan(appimage_env: Option<&str>) -> LinuxInstallPlan {
    match appimage_env {
        Some(path) if !path.trim().is_empty() => LinuxInstallPlan::ReplaceCurrentAppImage,
        _ => LinuxInstallPlan::ManualFile,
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

/// Bounds for a service webview: right of the sidebar, below the top
/// bar.
fn service_bounds(window: &tauri::Window) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let size = logical_inner_size(window);
    let w = size.width.max(SIDEBAR_W + 100.0);
    let h = size.height.max(TOPBAR_H + 100.0);
    (
        LogicalPosition::new(SIDEBAR_W, TOPBAR_H),
        LogicalSize::new(w - SIDEBAR_W, h - TOPBAR_H),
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
    let (cpos, csize) = service_bounds(window);
    let split = *state.split_mode.lock().unwrap() && *state.gate_ok.lock().unwrap();
    let drawer_w = if *state.drawer_open.lock().unwrap() {
        drawer_width(window)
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

/// Width of a right-side drawer (v0.11.1 for the
/// notification drawer; shared with the downloads drawer
/// since v0.14.0): mirrors the CSS `min(380px, 100vw -
/// 108px)` on .drawer, computed from the window's logical
/// inner width (the UI webview spans the whole window, so
/// its 100vw is the inner width). The layout pass shrinks
/// the active service by exactly this much while a drawer
/// is open, so the HTML drawer and the native service never
/// overlap.
fn drawer_width(window: &tauri::Window) -> f64 {
    (380.0f64)
        .min(logical_inner_size(window).width - 108.0)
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
fn apply_window_layout(app: &tauri::AppHandle, window: &tauri::Window) {
    if layout_is_degenerate(window) {
        return;
    }
    let (ui_pos, ui_size) = full_bounds(window);
    if let Some(wv) = app.get_webview(UI_LABEL) {
        set_bounds_logical(&wv, ui_pos, ui_size);
    }
    // Service webviews follow the one layout pass:
    // the active service (and a split companion) get
    // their new bounds, parked ones just track the
    // new full size so they are already correct when
    // activated.
    let state = app.state::<AppState>();
    layout_services(app, &state, window);
    schedule_gate_check(app);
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
    let (cpos, csize) = service_bounds(window);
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
    let drawer_w = if drawer { drawer_width(window) } else { 0.0 };
    let ratio = *state.split_ratio.lock().unwrap();
    // The link popup is sized here, in the same pass the
    // drawer toggle reaches through set_drawer_open
    // (v0.18.2): bounds only, never hidden or shown, and
    // one set_bounds so it cannot flash at a half size.
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        let (ppos, psize) = popup_bounds(window, drawer);
        set_bounds_logical(&wv, ppos, psize);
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
        if let Some(wv) = webviews.get(label) {
            if move_first {
                // The outgoing service: leave the screen at
                // its current size first, resize only once
                // parked, so no frame shows it at the
                // parked size on screen.
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
            set_bounds_logical(wv, park_rect.pos(), park_rect.size());
            if blocked {
                let _ = wv.hide();
            } else {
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
            set_bounds_logical(wv, rect.pos(), rect.size());
            if blocked {
                let _ = wv.hide();
            } else {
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

/// Recompute the gate (called debounced after resize / move /
/// scale changes). On a pass-to-fail transition while split is
/// on, split collapses safely: split mode turns off and the
/// layout pass parks the companion — the choice itself is kept,
/// in Rust's companion slot and in the UI's stored preference,
/// for the next entry. The UI is told through "split-gate".
fn refresh_split_gate(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    let window = match state.main_window.lock().unwrap().clone() {
        Some(w) => w,
        None => return,
    };
    let ok = compute_split_gate(&window);
    let changed = {
        let mut g = state.gate_ok.lock().unwrap();
        let changed = *g != ok;
        *g = ok;
        changed
    };
    if !changed {
        return;
    }
    if !ok && *state.split_mode.lock().unwrap() {
        *state.split_mode.lock().unwrap() = false;
        *state.companion_picking.lock().unwrap() = false;
        layout_services(app, &state, &window);
    }
    let _ = app.emit_to(UI_LABEL, "split-gate", ok);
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

/// Native Save As dialog. Windows and macOS keep rfd, whose
/// backends there are the platform dialogs. Linux uses the
/// GTK file chooser directly: rfd's Linux backend is the XDG
/// desktop portal, absent on minimal window managers, where
/// the dialog then never appears and the download hangs
/// undecided (measured in the lab), and rfd's gtk3 feature
/// cannot link beside WebKitGTK's gtk-sys 0.19.
#[cfg(not(target_os = "linux"))]
fn save_file_dialog(
    suggested: &str,
    start_dir: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_file_name(suggested);
    if !start_dir.as_os_str().is_empty() {
        dialog = dialog.set_directory(start_dir);
    }
    dialog.save_file()
}

#[cfg(target_os = "linux")]
fn save_file_dialog(
    suggested: &str,
    start_dir: &std::path::Path,
) -> Option<std::path::PathBuf> {
    use gtk::prelude::*;
    let dialog = gtk::FileChooserDialog::new(
        Some("Simpan berkas"),
        None::<&gtk::Window>,
        gtk::FileChooserAction::Save,
    );
    dialog.add_button("Batal", gtk::ResponseType::Cancel);
    dialog.add_button("Simpan", gtk::ResponseType::Accept);
    dialog.set_do_overwrite_confirmation(true);
    dialog.set_current_name(suggested);
    if !start_dir.as_os_str().is_empty() {
        dialog.set_current_folder(start_dir);
    }
    let response = dialog.run();
    let path = if response == gtk::ResponseType::Accept {
        dialog.filename()
    } else {
        None
    };
    dialog.close();
    path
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
                match save_file_dialog(&suggested, &start_dir) {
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

/// The modifier Sodium's own shortcuts ride on: Cmd on
/// macOS, Ctrl everywhere else. Neither Tauri nor wry maps
/// Ctrl to Cmd for global shortcuts; the plugin registers
/// exactly the modifiers named here, so the mapping is
/// Sodium's to make. This mirrors global-hotkey's own
/// CMD_OR_CTRL constant, which the Tauri plugin does not
/// re-export.
fn primary_shortcut_modifier() -> tauri_plugin_global_shortcut::Modifiers {
    use tauri_plugin_global_shortcut::Modifiers;
    #[cfg(target_os = "macos")]
    {
        Modifiers::SUPER
    }
    #[cfg(not(target_os = "macos"))]
    {
        Modifiers::CONTROL
    }
}

/// Global shortcuts owned by Sodium: Ctrl+1..9 (switch
/// service, Cmd+1..9 on macOS), Ctrl+Tab / Ctrl+Shift+Tab
/// (step through services in sidebar order, v0.18.0, Ctrl
/// on macOS too), Alt+Space (quick switcher), Ctrl+,
/// (settings panel, v0.12.0, Cmd+, on macOS) and
/// Alt+Shift+L (lock the app, v0.15.0, the Rambox
/// pattern). They are registered only while the Sodium
/// window is focused (and released on blur, so other apps
/// keep their keys): keydown events inside a service
/// webview never reach Sodium's own UI, so without this
/// the shortcuts would be dead exactly while the user is
/// chatting.
fn focus_shortcuts() -> Vec<tauri_plugin_global_shortcut::Shortcut> {
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};
    let primary = primary_shortcut_modifier();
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
    .map(|c| Shortcut::new(Some(primary), *c))
    .collect();
    // Alt+Space stays Alt (Option on a Mac keyboard) on
    // every platform: it is the quick switcher chord users
    // already know, and Cmd+Space belongs to Spotlight.
    list.push(Shortcut::new(Some(Modifiers::ALT), Code::Space));
    list.push(Shortcut::new(Some(primary), Code::Comma));
    // Ctrl+Tab steps forward, Ctrl+Shift+Tab steps back through
    // the services in sidebar order (v0.18.0 — the order set in
    // Settings, not most-recently-used; Agung, 8 Des 2026).
    // Tab keeps Ctrl even on macOS: Cmd+Tab is the system
    // app switcher and is not Sodium's to take, while
    // Ctrl+Tab is the browser convention there too.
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
}

fn load_window_state(app: &tauri::AppHandle) -> Option<WindowStateFile> {
    let path = app.path().app_data_dir().ok()?.join("window-state.json");
    let text = std::fs::read_to_string(path).ok()?;
    let saved: WindowStateFile = serde_json::from_str(&text).ok()?;
    if saved.width < 900.0 || saved.height < 600.0 || saved.width > 10000.0 || saved.height > 10000.0
    {
        return None;
    }
    if let (Some(x), Some(y)) = (saved.x, saved.y) {
        if x < -10000.0 || x > 10000.0 || y < -10000.0 || y > 10000.0 {
            return None;
        }
    }
    Some(saved)
}

fn save_window_state(app: &tauri::AppHandle, window: &tauri::Window) {
    let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let saved = WindowStateFile {
        width: size.width as f64 / scale,
        height: size.height as f64 / scale,
        x: Some(pos.x as f64 / scale),
        y: Some(pos.y as f64 / scale),
    };
    if let Ok(dir) = app.path().app_data_dir() {
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string(&saved) {
            let _ = std::fs::write(dir.join("window-state.json"), text);
        }
    }
}

/// Bounds for the link popup: floating over the content area with a
/// margin on every side, below the top bar and the UI's link bar.
/// While a right-side drawer is open (v0.18.2) the popup shrinks by
/// the drawer's width, like the active service (v0.11.1): the popup
/// is a native webview above the UI webview, so at full width it
/// would cover the drawer. Position, height, and margins unchanged.
fn popup_bounds(window: &tauri::Window, drawer_open: bool) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let size = logical_inner_size(window);
    let x = SIDEBAR_W + 24.0;
    let y = TOPBAR_H + LINKBAR_H + 16.0;
    let mut w = (size.width - x - 24.0).max(200.0);
    if drawer_open {
        w = (w - drawer_width(window)).max(200.0);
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
    // Linux starts blank: notification permission
    // initialization only affects web processes not yet
    // created, so the real page must load after
    // attach_bridge has initialized the context. The
    // attach closure navigates to the pending URL.
    #[cfg(target_os = "linux")]
    let start_url = {
        state
            .linux_pending_nav
            .lock()
            .unwrap()
            .insert(label.clone(), url.to_string());
        WebviewUrl::External(
            tauri::Url::parse("about:blank").expect("about:blank parses"),
        )
    };
    #[cfg(not(target_os = "linux"))]
    let start_url = WebviewUrl::External(parsed.clone());
    let mut builder = WebviewBuilder::new(&label, start_url)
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
    // macOS session isolation (porting jalur C): the
    // profile identifier derived from this service id.
    // Identity on Windows and Linux, see with_mac_profile.
    builder = with_mac_profile(builder, id);
    builder = builder.initialization_script(init_script);
    // Geometry + loading bar (v0.19.1): the initial load
    // state exists BEFORE add_child (its NavigationStarting
    // may fire before any watcher attaches), and the
    // webview is created parked at its role's final size,
    // so the first frame the user sees already has final
    // bounds; the caller applies zoom while it is still
    // parked, then layout only moves it into place.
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
                        let note = PageNotification {
                            service_id: native_id.clone(),
                            title: clamp(read(&|p| unsafe { notif.Title(p) }), 300),
                            body: clamp(read(&|p| unsafe { notif.Body(p) }), 1000),
                            at_ms: unix_ms(),
                            tag: clamp(read(&|p| unsafe { notif.Tag(p) }), 200),
                            source: "native".to_string(),
                        };
                        let outcome = {
                            let state = native_app.state::<AppState>();
                            let mut list = state.page_notifications.lock().unwrap();
                            let outcome = record_notification(&mut list, note.clone());
                            if list.len() > 200 {
                                let excess = list.len() - 200;
                                list.drain(..excess);
                            }
                            outcome
                        };
                        match outcome {
                            NotifRecord::Added => {
                                let _ = native_app.emit_to(UI_LABEL, "notif-added", note);
                                schedule_persist_notifications(&native_app);
                            }
                            NotifRecord::Replaced => {
                                let _ = native_app.emit_to(UI_LABEL, "notif-replaced", note);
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

/// Linux twin of the Windows attach_bridge above, with
/// the same exactly-once claim discipline: the label is
/// claimed synchronously before the with_webview closure
/// is queued, and released inside it when registration
/// actually fails, so ensure_bridge_attached can retry.
///
/// The channel is a WebKitGTK script message handler
/// named sodiumBridge on the webview's own
/// UserContentManager; the bridge script posts the same
/// JSON string it posts to window.chrome.webview on
/// Windows. The name is deliberately not wry's own "ipc"
/// handler: that one stays Tauri's alone. (wry connects
/// its ipc receiver without a signal detail, so it also
/// hears sodiumBridge strings and its parser drops them
/// as non-IPC, exactly like WebMessageReceived on
/// Windows; our receiver connects with the sodiumBridge
/// detail and hears only ours.)
///
/// Native notification recording rides along here, the
/// same place the Windows door registers
/// NotificationReceived: the WebView show-notification
/// signal is the Linux equivalent, service worker
/// notifications included. The handler records and
/// returns false, so WebKitGTK's own presentation (the
/// system toast and its click) runs unchanged.
#[cfg(target_os = "linux")]
fn attach_bridge(app: &tauri::AppHandle, wv: &tauri::Webview, id: &str) {
    use webkit2gtk::{NotificationExt, UserContentManagerExt, WebViewExt};

    let app = app.clone();
    let id = id.to_string();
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
        let webview = platform.inner();
        let release = |app: &tauri::AppHandle| {
            let state = app.state::<AppState>();
            state
                .bridge_attached
                .lock()
                .unwrap()
                .remove(&label_for(&id));
        };
        let Some(manager) = webview.user_content_manager() else {
            release(&app);
            return;
        };
        // Register before connecting, unlike wry's ipc:
        // a failed registration then leaves nothing
        // connected, so releasing the claim and retrying
        // can never stack a second receiver and double
        // every report. A hello posted in the gap is
        // dropped; the DOMContentLoaded hello follows,
        // the same race Windows already lives with.
        if !manager.register_script_message_handler("sodiumBridge") {
            release(&app);
            return;
        }
        let handler_app = app.clone();
        let handler_id = id.clone();
        manager.connect_script_message_received(
            Some("sodiumBridge"),
            move |_manager, message| {
                // Liveness before everything, like Windows:
                // count the RAW callback before the message
                // is extracted or parsed.
                {
                    let state = handler_app.state::<AppState>();
                    let mut contacts = state.bridge_contacts.lock().unwrap();
                    let contact = contacts.entry(handler_id.clone()).or_default();
                    contact.count += 1;
                    contact.last_ms = unix_ms();
                }
                let Some(value) = message.js_value() else {
                    return;
                };
                // Only a JSON string is a bridge report; an
                // object post is dropped, mirroring
                // TryGetWebMessageAsString failing on
                // Windows.
                use javascriptcore::ValueExt;
                if !value.is_string() {
                    return;
                }
                let text = value.to_string();
                handle_bridge_message(&handler_app, &handler_id, &text);
            },
        );
        // Native notification recording (the Linux door;
        // sole recording door since v0.19.6, the page hook
        // report does not record). Never handled: return
        // false so the system notification shows as usual.
        let native_app = app.clone();
        let native_id = id.clone();
        webview.connect_show_notification(move |_webview, notification| {
            let note = PageNotification {
                service_id: native_id.clone(),
                title: clamp_chars(
                    notification.title().as_deref().unwrap_or_default(),
                    300,
                ),
                body: clamp_chars(
                    notification.body().as_deref().unwrap_or_default(),
                    1000,
                ),
                at_ms: unix_ms(),
                tag: clamp_chars(
                    notification.tag().as_deref().unwrap_or_default(),
                    200,
                ),
                source: "native".to_string(),
            };
            record_native_notification(&native_app, note);
            false
        });
        // Notification permission initialization (Linux):
        // WebKitGTK denies Notification.requestPermission
        // outright until the app initializes the context's
        // notification permissions with the origins it
        // allows; there is no native prompt to fall back
        // to, so the Tauri permission handler alone never
        // grants anything here (measured in the lab:
        // requestPermission resolved "denied" with the
        // handler answering Allow, and the initialize
        // signal never fired because Tauri creates the
        // context inside add_child, before any attach can
        // connect to it). So initialize directly, once
        // per context, from the live policy and Mode
        // Senyap. A "default" policy cannot prompt on
        // Linux, so it initializes as disallowed, the
        // honest equivalent.
        if let Some(context) = webview.context() {
            use webkit2gtk::glib::object::ObjectType;
            use webkit2gtk::{SecurityOrigin, WebContextExt};
            let ptr = context.as_ptr() as usize;
            let first = {
                let state = app.state::<AppState>();
                let inserted =
                    state.notif_contexts_observed.lock().unwrap().insert(ptr);
                inserted
            };
            if first {
                let state = app.state::<AppState>();
                let mute = *state.global_mute.lock().unwrap();
                let policy = state.notif_policy.lock().unwrap().get(&id).cloned();
                let uri = state
                    .linux_pending_nav
                    .lock()
                    .unwrap()
                    .get(&label_for(&id))
                    .cloned()
                    .or_else(|| webview.uri().map(|u| u.to_string()));
                match uri {
                    Some(uri) => {
                        let origin = SecurityOrigin::for_uri(&uri);
                        if linux_notif_origin_allowed(mute, policy.as_deref()) {
                            context.initialize_notification_permissions(&[&origin], &[]);
                        } else {
                            context.initialize_notification_permissions(&[], &[&origin]);
                        }
                    }
                    None => {
                        context.initialize_notification_permissions(&[], &[]);
                    }
                }
            }
        }
        // The blank start ends here: navigate to the real
        // service page now that permissions are set.
        let pending = {
            let state = app.state::<AppState>();
            let taken = state
                .linux_pending_nav
                .lock()
                .unwrap()
                .remove(&label_for(&id));
            taken
        };
        if let Some(url) = pending {
            webview.load_uri(&url);
        }
    });
}

/// Whether a service origin initializes as allowed for
/// notifications on Linux: Mode Senyap wins, an explicit
/// deny or default policy disallows (WebKitGTK has no
/// prompt for default to defer to), anything else allows,
/// mirroring the Tauri permission handler's answers.
#[cfg(target_os = "linux")]
fn linux_notif_origin_allowed(mute: bool, policy: Option<&str>) -> bool {
    !mute && !matches!(policy, Some("deny") | Some("default"))
}

#[cfg(target_os = "linux")]
fn record_native_notification(app: &tauri::AppHandle, note: PageNotification) {
    let outcome = {
        let state = app.state::<AppState>();
        let mut list = state.page_notifications.lock().unwrap();
        let outcome = record_notification(&mut list, note.clone());
        if list.len() > 200 {
            let excess = list.len() - 200;
            list.drain(..excess);
        }
        outcome
    };
    match outcome {
        NotifRecord::Added => {
            let _ = app.emit_to(UI_LABEL, "notif-added", note);
            schedule_persist_notifications(app);
        }
        NotifRecord::Replaced => {
            let _ = app.emit_to(UI_LABEL, "notif-replaced", note);
            schedule_persist_notifications(app);
        }
        NotifRecord::Dropped => {}
    }
}

/// macOS bridge handler (porting jalur C): one Objective-C
/// object per service webview, conforming to
/// WKScriptMessageHandler. The ivars are the same pair the
/// Windows WebMessageReceived closure captures: the app
/// handle and the service id this webview belongs to. No
/// reference back to the webview or its user content
/// controller, so the controller retaining this handler
/// (the documented WKUserContentController behaviour, the
/// same retain wry relies on for its ipc handler) cannot
/// form a cycle.
#[cfg(target_os = "macos")]
struct MacBridgeHandlerIvars {
    app: tauri::AppHandle,
    id: String,
}

// define_class! takes bare protocol names only; a path
// with :: fails macro matching (CI run #320), so the two
// protocol traits are imported into scope first, the same
// shape wry's own delegate classes use.
#[cfg(target_os = "macos")]
use objc2_foundation::NSObjectProtocol;
#[cfg(target_os = "macos")]
use objc2_web_kit::WKScriptMessageHandler;

#[cfg(target_os = "macos")]
objc2::define_class!(
    #[unsafe(super(objc2::runtime::NSObject))]
    #[name = "SodiumBridgeHandler"]
    #[thread_kind = objc2::MainThreadOnly]
    #[ivars = MacBridgeHandlerIvars]
    struct MacBridgeHandler;

    unsafe impl NSObjectProtocol for MacBridgeHandler {}

    unsafe impl WKScriptMessageHandler for MacBridgeHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(
            &self,
            _controller: &objc2_web_kit::WKUserContentController,
            message: &objc2_web_kit::WKScriptMessage,
        ) {
            // A panic must never unwind across the
            // Objective-C boundary into WebKit. The
            // Windows handler relies on the COM boundary
            // behaving; here the guard is explicit and
            // cheap, one catch per bridge report.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                use objc2::DeclaredClass;
                let ivars = self.ivars();
                // Liveness before everything (v0.10.1),
                // exactly like the Windows handler: count
                // the RAW callback before the message is
                // extracted, let alone parsed.
                {
                    let state = ivars.app.state::<AppState>();
                    let mut contacts = state.bridge_contacts.lock().unwrap();
                    let contact = contacts.entry(ivars.id.clone()).or_default();
                    contact.count += 1;
                    contact.last_ms = unix_ms();
                }
                // Only our own handler name is a bridge
                // report. The user content controller is
                // shared with Tauri's ipc handler, and a
                // message that somehow arrives under
                // another name is not ours to parse.
                let name = unsafe { message.name() };
                if name.to_string() != "sodiumBridge" {
                    return;
                }
                // The bridge script always posts a JSON
                // string. Anything else (a page posting an
                // object or a number at the handler) is
                // dropped, and the byte length is checked
                // before converting, so a hostile page
                // cannot make Rust allocate a huge string
                // only for handle_bridge_message to refuse
                // it at the same 8192 cap.
                let body = unsafe { message.body() };
                let Ok(text) = body.downcast::<objc2_foundation::NSString>() else {
                    return;
                };
                if text.len() > 8192 {
                    return;
                }
                handle_bridge_message(&ivars.app, &ivars.id, &text.to_string());
            }));
        }
    }
);

/// Strong ownership for the macOS bridge handlers
/// (porting jalur C), keyed by webview label. The user
/// content controller retains its script message handlers,
/// so this map is belt and braces: it guarantees the
/// handler outlives the attach closure even if that retain
/// ever changes, and it lives in a thread local because
/// handlers are created, called and dropped on the main
/// thread only (the with_webview closure and WebKit both
/// run there), while clear_bridge_state can run on a
/// lifecycle thread and must never drop a main-thread-only
/// object. Entries are replaced when a label is created
/// again, which drops the previous incarnation's handler
/// on the main thread; a destroyed label that is never
/// recreated leaves one small handler in the map until
/// the app exits, bounded by the number of services.
#[cfg(target_os = "macos")]
thread_local! {
    static MAC_BRIDGE_HANDLERS: std::cell::RefCell<
        std::collections::HashMap<String, objc2::rc::Retained<MacBridgeHandler>>,
    > = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Attach the receiving end of the bridge to one service
/// webview on macOS (porting jalur C).
///
/// The channel is WKWebView's script message handler: the
/// page calls
/// window.webkit.messageHandlers.sodiumBridge.postMessage
/// and WebKit delivers it to MacBridgeHandler. The webview
/// comes from Tauri's with_webview platform inner handle,
/// cast to WKWebView; its configuration's user content
/// controller is the same controller wry registered
/// Tauri's ipc handler on (the configuration copy shares
/// the controller object), and sodiumBridge is added next
/// to ipc under its own name, so bridge reports and Tauri
/// IPC can never be mistaken for each other. No delegate
/// is touched: the navigation and UI delegates stay
/// wry's, exactly as the Windows path leaves WebView2's
/// own handlers alone.
///
/// Exactly-once uses the same v0.14.1 discipline as
/// Windows: the label is claimed synchronously in
/// bridge_attached before the closure is queued, and the
/// claim is released inside the closure when registration
/// actually fails, so ensure_bridge_attached can retry.
/// Registration failure here means an Objective-C
/// exception from addScriptMessageHandler (WebKit raises
/// when the name is already taken on that controller) or
/// a missing main thread marker; both are caught, never
/// propagated, because an exception crossing into Rust
/// would abort the process.
///
/// NOT field-tested: there is no Mac in the build
/// environment, so this path is verified by source audit
/// against objc2-web-kit 0.3.2 and wry 0.58.2 plus the
/// macOS CI compile, not by a running app. The tester
/// checklist in the packaging notes covers the first
/// real run.
/// Attach the receiving end of the bridge to one service
/// webview on macOS (porting jalur C).
///
/// The channel is WKWebView's script message handler: the
/// page calls
/// window.webkit.messageHandlers.sodiumBridge.postMessage
/// and WebKit delivers it to MacBridgeHandler. The webview
/// comes from Tauri's with_webview platform inner handle,
/// cast to WKWebView; its configuration's user content
/// controller is the same controller wry registered
/// Tauri's ipc handler on (the configuration copy shares
/// the controller object), and sodiumBridge is added next
/// to ipc under its own name, so bridge reports and Tauri
/// IPC can never be mistaken for each other. No delegate
/// is touched: the navigation and UI delegates stay
/// wry's, exactly as the Windows path leaves WebView2's
/// own handlers alone.
///
/// Exactly-once uses the same v0.14.1 discipline as
/// Windows: the label is claimed synchronously in
/// bridge_attached before the closure is queued, and the
/// claim is released inside the closure when registration
/// actually fails, so ensure_bridge_attached can retry.
/// Registration failure here means an Objective-C
/// exception from addScriptMessageHandler (WebKit raises
/// when the name is already taken on that controller) or
/// a missing main thread marker; both are caught, never
/// propagated, because an exception crossing into Rust
/// would abort the process.
///
/// NOT field-tested: there is no Mac in the build
/// environment, so this path is verified by source audit
/// against objc2-web-kit 0.3.2 and wry 0.58.2 plus the
/// macOS CI compile, not by a running app. The tester
/// checklist in the packaging notes covers the first
/// real run.
#[cfg(target_os = "macos")]
fn attach_bridge(app: &tauri::AppHandle, wv: &tauri::Webview, id: &str) {
    let app = app.clone();
    let id = id.to_string();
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
    // Kept outside the closure so a queueing failure can
    // release the claim below; the closure owns its clones.
    let claim_app = app.clone();
    let claim_id = id.clone();
    let queued = wv.with_webview(move |platform| {
        use objc2::rc::Retained;
        use objc2::runtime::ProtocolObject;
        let release_claim = |app: &tauri::AppHandle, id: &str| {
            let state = app.state::<AppState>();
            state.bridge_attached.lock().unwrap().remove(&label_for(id));
        };
        let inner = platform.inner();
        if inner.is_null() {
            release_claim(&app, &id);
            return;
        }
        // SAFETY: Tauri documents the macOS inner handle
        // as the WKWebView pointer, and the closure runs
        // on the main thread while the webview is alive.
        let view: &objc2_web_kit::WKWebView = unsafe { &*inner.cast() };
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            release_claim(&app, &id);
            return;
        };
        let handler = mtm
            .alloc::<MacBridgeHandler>()
            .set_ivars(MacBridgeHandlerIvars {
                app: app.clone(),
                id: id.clone(),
            });
        let handler: Retained<MacBridgeHandler> =
            unsafe { objc2::msg_send![super(handler), init] };
        let controller = unsafe { view.configuration().userContentController() };
        let proto = ProtocolObject::from_ref(&*handler);
        let name = objc2_foundation::NSString::from_str("sodiumBridge");
        // WebKit raises an Objective-C exception when the
        // name is already registered on this controller.
        // Catch it the way wry catches its own ipc
        // registration, and release the claim so the show
        // paths can retry instead of leaving the bridge
        // silently dead.
        let registered = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
            unsafe { controller.addScriptMessageHandler_name(proto, &name) };
        }));
        if registered.is_err() {
            release_claim(&app, &id);
            return;
        }
        MAC_BRIDGE_HANDLERS.with(|handlers| {
            handlers
                .borrow_mut()
                .insert(label_for(&id), handler);
        });
    });
    if queued.is_err() {
        // The closure never ran, so its claim release
        // never will either. Release here or the label
        // stays claimed with no handler behind it and
        // ensure_bridge_attached never retries.
        let state = claim_app.state::<AppState>();
        state
            .bridge_attached
            .lock()
            .unwrap()
            .remove(&label_for(&claim_id));
    }
}

/// Anywhere else the bridge receiver is absent and pages
/// cannot report notifications.
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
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
    // Linux: the destroyed webview's object pointer must
    // stop vouching for a source, or a later download
    // from a new webview reusing that address would be
    // attributed to the dead one. The context connection
    // itself stays: contexts live for the app lifetime
    // on Linux and the next webview on the same profile
    // reuses it.
    #[cfg(target_os = "linux")]
    state
        .dl_webview_sources
        .lock()
        .unwrap()
        .retain(|_, (s, _)| s != source);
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
        #[cfg(target_os = "linux")]
        {
            let mut requested = state.dl_cancel_requested.lock().unwrap();
            for id in &dropped {
                requested.remove(id);
            }
        }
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

/// Linux twin of the Windows download observer, with
/// the same observe-only discipline: wry owns the Save
/// As flow through its own download-started connection
/// (decide-destination sets the path or cancels), and
/// this observer never calls set_destination or cancel
/// on a download it merely watches. The authoritative
/// final path keeps arriving through the Tauri
/// download-finished event.
///
/// The one structural difference: WebKitGTK reports
/// downloads on the WebContext, not the webview, and
/// tauri-runtime-wry shares one context per data
/// directory for the app lifetime. A service and the
/// link popup on the same profile therefore share a
/// context, so the connection is made once per context
/// (dl_contexts_observed) and each download is
/// attributed through Download.web_view() against the
/// live webview pointers attach registered
/// (dl_webview_sources). A download whose webview is
/// unknown (its attach closure has not run yet, or the
/// webview is already gone) is left to the Tauri
/// start/finish flow alone rather than guessed at.
#[cfg(target_os = "linux")]
fn attach_download_observer(
    app: &tauri::AppHandle,
    wv: &tauri::Webview,
    source: &str,
    incarnation: Option<u64>,
) {
    use webkit2gtk::glib::object::ObjectType;
    use webkit2gtk::{DownloadExt, WebContextExt, WebViewExt};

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
        let webview = platform.inner();
        let Some(context) = webview.context() else {
            let state = app.state::<AppState>();
            state.dl_observed.lock().unwrap().remove(&label);
            return;
        };
        {
            let state = app.state::<AppState>();
            state.dl_webview_sources.lock().unwrap().insert(
                webview.as_ptr() as usize,
                (source.clone(), incarnation),
            );
            if !state
                .dl_contexts_observed
                .lock()
                .unwrap()
                .insert(context.as_ptr() as usize)
            {
                return; // this context already reports
            }
        }
        let handler_app = app.clone();
        context.connect_download_started(move |_context, download| {
            let origin = download
                .web_view()
                .map(|wv| wv.as_ptr() as usize)
                .and_then(|ptr| {
                    let state = handler_app.state::<AppState>();
                    let map = state.dl_webview_sources.lock().unwrap();
                    map.get(&ptr).cloned()
                });
            let Some((source, incarnation)) = origin else {
                return;
            };
            // Loading-bar correlation, like Windows: a
            // download that replaced a navigation must not
            // leave the bar hanging.
            if let Some(incarnation) = incarnation {
                if let Some(uri) = download.request().and_then(|req| {
                    use webkit2gtk::URIRequestExt;
                    req.uri()
                }) {
                    apply_load_event(
                        &handler_app,
                        &source,
                        incarnation,
                        LoadEvent::Download {
                            uri: uri.to_string(),
                        },
                    );
                }
            }
            register_download_linux(&handler_app, &source, download.clone());
        });
    });
}

/// macOS download observer (porting jalur C): audited,
/// deliberately not implemented, and the audit is the
/// deliverable.
///
/// Progress itself would be observable without touching
/// wry's delegate: WKDownload conforms to
/// NSProgressReporting, so its progress object supports
/// key-value observation of fractionCompleted and the
/// completed and total unit counts. The problem is
/// reaching the WKDownload object at all. WebKit hands it
/// to exactly one place, the navigation delegate's
/// webView:navigationAction:didBecomeDownload: and
/// webView:navigationResponse:didBecomeDownload:, and
/// that delegate is wry's: wry sets its own download
/// delegate on the WKDownload there, which decides the
/// destination through the Tauri download handler and
/// reports finish and failure. Replacing the navigation
/// delegate to intercept those two callbacks would take
/// over navigation policy, page load and process
/// termination handling with it, and wrapping wry's
/// delegate object from outside is not possible through
/// any public handle Tauri exposes. There is no public
/// path from a WKWebView to its in-flight downloads.
///
/// So macOS keeps the Tauri start and finish behaviour:
/// the Save As dialog, the download-started pill, the
/// download-finished history entry and toast, and the
/// session download recording all work through
/// make_download_handler exactly as they did before
/// v0.14.0. What macOS does not get is the live progress
/// row, the percentage, or pause, resume and cancel from
/// the drawer; the download commands say so plainly
/// instead of pretending. Two consequences to know: a
/// downloading service is not eviction-protected on
/// macOS (dl_ops stays empty, so evicting the service or
/// closing the popup can kill its download), and a
/// failed download reports through download-finished
/// with success false and no reason label. Neither is
/// claimed as equal to Windows; both are on the tester
/// checklist. If wry ever exposes the WKDownload or a
/// progress callback, the KVO route above is the way in,
/// observing only, never replacing the delegate.
#[cfg(target_os = "macos")]
fn attach_download_observer(
    _app: &tauri::AppHandle,
    _wv: &tauri::Webview,
    _source: &str,
    _incarnation: Option<u64>,
) {}

/// Anywhere else there is simply no download observer.
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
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

/// Linux twin of emit_nav_state: can_go_back /
/// can_go_forward / uri are WebKitGTK's own truth,
/// including single-page-app navigations the uri
/// property follows.
#[cfg(target_os = "linux")]
fn emit_nav_state(app: &tauri::AppHandle, id: &str, webview: &webkit2gtk::WebView) {
    use webkit2gtk::WebViewExt;
    let url = webview.uri().map(|u| u.to_string()).unwrap_or_default();
    let _ = app.emit_to(
        UI_LABEL,
        "nav-state",
        (
            id.to_string(),
            webview.can_go_back(),
            webview.can_go_forward(),
            url,
        ),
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

/// Linux loading-bar watchers: WebKitGTK load-changed
/// stages (Started / Redirected / Committed / Finished)
/// plus load-failed, fed into the same load_transition
/// the Windows navigation watchers feed. WebKitGTK has
/// no NavigationId, so the watcher mints one per Started
/// from a counter scoped to this webview incarnation;
/// redirects keep the minted id, exactly the shape
/// load_transition expects. When `nav` is set (services,
/// not the popup) every stage also reports the honest
/// nav state, so back/forward availability follows the
/// load instead of waiting for a uri change that may
/// never come (back to the same uri). Nothing here
/// writes back: load-failed returns false, so the
/// default error page still shows.
#[cfg(target_os = "linux")]
fn attach_load_watchers_linux(
    app: &tauri::AppHandle,
    webview: &webkit2gtk::WebView,
    label: &str,
    id: &str,
    incarnation: u64,
    nav: bool,
) -> bool {
    use webkit2gtk::{LoadEvent as WkLoadEvent, WebViewExt};

    let state = app.state::<AppState>();
    // The current minted navigation id, shared by the
    // two signal closures. Main thread only, like every
    // GTK signal in this file.
    let current = std::rc::Rc::new(std::cell::Cell::new(0u64));
    if claim_watcher(&state, label, "load-changed") {
        let handler_app = app.clone();
        let handler_id = id.to_string();
        let current = current.clone();
        webview.connect_load_changed(move |webview, event| {
            let uri = webview.uri().map(|u| u.to_string()).unwrap_or_default();
            match event {
                WkLoadEvent::Started => {
                    let navigation_id = current.get() + 1;
                    current.set(navigation_id);
                    apply_load_event(
                        &handler_app,
                        &handler_id,
                        incarnation,
                        LoadEvent::Starting {
                            navigation_id,
                            uri,
                            redirected: false,
                        },
                    );
                }
                WkLoadEvent::Redirected => {
                    apply_load_event(
                        &handler_app,
                        &handler_id,
                        incarnation,
                        LoadEvent::Starting {
                            navigation_id: current.get(),
                            uri,
                            redirected: true,
                        },
                    );
                }
                WkLoadEvent::Committed => {
                    apply_load_event(
                        &handler_app,
                        &handler_id,
                        incarnation,
                        LoadEvent::Content {
                            navigation_id: current.get(),
                        },
                    );
                }
                WkLoadEvent::Finished => {
                    apply_load_event(
                        &handler_app,
                        &handler_id,
                        incarnation,
                        LoadEvent::Completed {
                            navigation_id: current.get(),
                            success: true,
                        },
                    );
                }
                _ => {}
            }
            if nav {
                emit_nav_state(&handler_app, &handler_id, webview);
            }
        });
    }
    if claim_watcher(&state, label, "load-failed") {
        let handler_app = app.clone();
        let handler_id = id.to_string();
        webview.connect_load_failed(move |webview, _event, _uri, _error| {
            apply_load_event(
                &handler_app,
                &handler_id,
                incarnation,
                LoadEvent::Completed {
                    navigation_id: current.get(),
                    success: false,
                },
            );
            if nav {
                emit_nav_state(&handler_app, &handler_id, webview);
            }
            false
        });
    }
    // Signal connection cannot fail in the gir bindings
    // (no Result); the return shape mirrors the Windows
    // watcher for the callers.
    true
}

/// Linux twin of attach_service_watchers: web-process-
/// terminated for crash recovery, notify::uri for the
/// topbar buttons (SPA route changes included), and the
/// loading-bar watchers above. Same exactly-once claim
/// discipline and stale-incarnation guard as Windows.
/// There is no unresponsive-renderer signal in
/// WebKitGTK, so that Windows state has no Linux twin;
/// a hung page is the user's reload, as before v0.18.3.
#[cfg(target_os = "linux")]
fn attach_service_watchers(
    app: &tauri::AppHandle,
    wv: &tauri::Webview,
    id: &str,
    incarnation: u64,
) {
    use webkit2gtk::{WebProcessTerminationReason, WebViewExt};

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
        {
            let state = app.state::<AppState>();
            if load_incarnation(&state, &id) != Some(incarnation) {
                return;
            }
        }
        let webview = platform.inner();
        let state = app.state::<AppState>();
        if claim_watcher(&state, &label, "process-terminated") {
            let handler_app = app.clone();
            let handler_id = id.clone();
            webview.connect_web_process_terminated(move |_webview, reason| {
                let terminated_by_api =
                    reason == WebProcessTerminationReason::TerminatedByApi;
                if let Some(kind) = linux_crash_kind(terminated_by_api) {
                    handle_process_failed(&handler_app, &handler_id, kind);
                }
            });
        }
        if claim_watcher(&state, &label, "uri-notify") {
            let handler_app = app.clone();
            let handler_id = id.clone();
            webview.connect_uri_notify(move |webview| {
                emit_nav_state(&handler_app, &handler_id, webview);
            });
        }
        attach_load_watchers_linux(&app, &webview, &label, &id, incarnation, true);
        // First honest report, so the buttons do not wait
        // for the first navigation to learn their state.
        emit_nav_state(&app, &id, &webview);
    });
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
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

/// Linux twin of attach_popup_watchers: loading-bar
/// watchers only, no crash/nav watching.
#[cfg(target_os = "linux")]
fn attach_popup_watchers(app: &tauri::AppHandle, wv: &tauri::Webview, incarnation: u64) {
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
        let webview = platform.inner();
        attach_load_watchers_linux(
            &app,
            &webview,
            POPUP_LABEL,
            POPUP_LABEL,
            incarnation,
            false,
        );
    });
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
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

/// Register one freshly started Linux download with the
/// observer: mint its id, store the Download object for
/// Batal (and as the eviction protection marker), and
/// subscribe to its signals. The first progress row is
/// emitted on created-destination, not here: before the
/// Save As dialog answers there is no row, so backing
/// out of the dialog leaves no history trace, exactly
/// like Windows. Terminal bookkeeping lives in
/// settle_download_linux, claimed out of dl_ops so the
/// failed-then-finished signal pair settles once.
#[cfg(target_os = "linux")]
fn register_download_linux(app: &tauri::AppHandle, source: &str, download: webkit2gtk::Download) {
    use webkit2gtk::DownloadExt;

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
                op: DlOperation(download.clone()),
                source: source.to_string(),
                last_emit_ms: 0,
                last_received: -1,
                guard_armed: false,
            },
        );
        id
    };

    let created_app = app.clone();
    let created_id = id.clone();
    download.connect_created_destination(move |_download, _destination| {
        emit_download_progress_linux(&created_app, &created_id, true);
    });
    let data_app = app.clone();
    let data_id = id.clone();
    download.connect_received_data(move |_download, _length| {
        emit_download_progress_linux(&data_app, &data_id, false);
    });
    let failed_app = app.clone();
    let failed_id = id.clone();
    download.connect_failed(move |_download, error| {
        use webkit2gtk::DownloadError;
        let kind = if error.matches(DownloadError::CancelledByUser) {
            LinuxDlError::CancelledByUser
        } else if error.matches(DownloadError::Network) {
            LinuxDlError::Network
        } else if error.matches(DownloadError::Destination) {
            LinuxDlError::Destination
        } else {
            LinuxDlError::Other
        };
        let cancel_requested = {
            let state = failed_app.state::<AppState>();
            let requested = state.dl_cancel_requested.lock().unwrap();
            requested.contains(&failed_id)
        };
        let (status, reason) = linux_download_terminal(cancel_requested, kind);
        settle_download_linux(&failed_app, &failed_id, status, reason);
    });
    let finished_app = app.clone();
    download.connect_finished(move |_download| {
        // A failed download also finishes; settle claims
        // the entry, so whichever signal lands first owns
        // the terminal report and this one is a no-op
        // after a failure. Completed history itself
        // belongs to the Tauri download-finished event,
        // like Windows, so nothing is recorded here.
        settle_download_linux(&finished_app, &id, "completed", "");
    });
}

/// Read one tracked Linux download and report it to the
/// UI as "download-progress", throttled like Windows
/// (state changes pass force). Returns the payload it
/// emitted, or None when the entry is gone or the emit
/// was throttled. can_resume is always false: WebKitGTK
/// downloads cannot pause or resume.
#[cfg(target_os = "linux")]
fn emit_download_progress_linux(
    app: &tauri::AppHandle,
    id: &str,
    force: bool,
) -> Option<DownloadProgress> {
    use webkit2gtk::{DownloadExt, URIResponseExt};

    let state = app.state::<AppState>();
    let (download, source) = {
        let map = state.dl_ops.lock().unwrap();
        match map.get(id) {
            Some(e) => (e.op.0.clone(), e.source.clone()),
            None => return None,
        }
    };
    let received = i64::try_from(download.received_data_length()).unwrap_or(i64::MAX);
    let total = download
        .response()
        .map(|r| linux_download_total(r.content_length()))
        .unwrap_or(-1);
    let path = download
        .destination()
        .map(|d| d.to_string())
        .unwrap_or_default();
    let now = unix_ms();
    {
        let mut map = state.dl_ops.lock().unwrap();
        let entry = map.get_mut(id)?;
        if !force && now.saturating_sub(entry.last_emit_ms) < 240 && received != total {
            return None; // throttled, like Windows
        }
        entry.last_emit_ms = now;
        entry.last_received = received;
    }
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            download
                .response()
                .and_then(|r| r.suggested_filename())
                .map(|n| n.to_string())
        })
        .unwrap_or_default();
    let progress = DownloadProgress {
        id: id.to_string(),
        source,
        name,
        path,
        received,
        total,
        status: "downloading".to_string(),
        can_resume: false,
        reason: String::new(),
    };
    let _ = app.emit_to(UI_LABEL, "download-progress", progress.clone());
    Some(progress)
}

/// Settle one Linux download at a terminal status,
/// exactly once: claiming the entry out of dl_ops is
/// the idempotence latch, so the failed/finished pair
/// and any late signal settle nothing twice, and the
/// eviction protection ends with the claim. Cancelled
/// and interrupted partials are recorded for the drawer
/// before the emit (note_download_terminal, which also
/// clears a sodium-update pending path); completed
/// records nothing here because the Tauri
/// download-finished handler owns that history entry.
/// Returns false when the entry was already gone.
#[cfg(target_os = "linux")]
fn settle_download_linux(
    app: &tauri::AppHandle,
    id: &str,
    status: &str,
    reason: &str,
) -> bool {
    use webkit2gtk::{DownloadExt, URIResponseExt};

    let state = app.state::<AppState>();
    let entry = state.dl_ops.lock().unwrap().remove(id);
    let Some(entry) = entry else {
        return false;
    };
    state.dl_cancel_requested.lock().unwrap().remove(id);
    let download = entry.op.0.clone();
    let source = entry.source.clone();
    let received = i64::try_from(download.received_data_length()).unwrap_or(i64::MAX);
    let total = download
        .response()
        .map(|r| linux_download_total(r.content_length()))
        .unwrap_or(-1);
    let path = download
        .destination()
        .map(|d| d.to_string())
        .unwrap_or_default();
    if status != "completed" {
        note_download_terminal(app, &source, &path);
    }
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            download
                .response()
                .and_then(|r| r.suggested_filename())
                .map(|n| n.to_string())
        })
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
            can_resume: false,
            reason: reason.to_string(),
        },
    );
    settle_popup_close(app);
    true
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

/// Linux twin of with_dl_op: same reporting contract,
/// the handle is the WebKitGTK Download object.
#[cfg(target_os = "linux")]
fn with_dl_op(
    state: &AppState,
    id: &str,
    f: impl Fn(&webkit2gtk::Download) -> Result<(), String>,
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
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::DownloadExt;
        // Mark first: the failed signal this cancel
        // triggers must read "cancelled" even if its
        // error kind does not say so. The mark is
        // cleared by settle_download_linux.
        state
            .dl_cancel_requested
            .lock()
            .unwrap()
            .insert(id.clone());
        let r = with_dl_op(&state, &id, |op| {
            op.cancel();
            Ok(())
        });
        if r.is_err() {
            state.dl_cancel_requested.lock().unwrap().remove(&id);
            state.dl_ops.lock().unwrap().remove(&id);
            settle_popup_close(&app);
        }
        return r;
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    return Err("Kontrol unduhan ini belum tersedia di platform ini.".to_string());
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
    // WebKitGTK downloads have no pause (audited against
    // webkit2gtk 3.0.0 DownloadExt: cancel only), so this
    // fails honestly instead of pretending.
    #[cfg(target_os = "linux")]
    {
        let _ = (state, id);
        return Err("Jeda unduhan tidak didukung di Linux.".to_string());
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    return Err("Kontrol unduhan ini belum tersedia di platform ini.".to_string());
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
    // No resume either (see download_pause); can_resume
    // is always false on Linux, so the UI never offers
    // the button, and this is the honest backstop.
    #[cfg(target_os = "linux")]
    {
        let _ = (state, id);
        return Err("Lanjut unduhan tidak didukung di Linux.".to_string());
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    return Err("Kontrol unduhan ini belum tersedia di platform ini.".to_string());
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

/// What record_notification did with one report (v0.14.1).
enum NotifRecord {
    /// A genuinely new entry was appended.
    Added,
    /// A tagged entry was replaced by its update.
    Replaced,
    /// A duplicate report was refused; the store is unchanged.
    Dropped,
}

/// Insert one recorded notification into the store,
/// applying the v0.14.1 dedupe rules, and report what
/// happened. Live reports and the startup load both go
/// through here, so a store already holding doubled
/// entries cleans itself on the first start after the
/// update.
///
/// Why this exists: v0.14.0 and earlier could record one
/// visible notification twice — the root cause was double
/// handler registration (see attach_bridge), fixed there,
/// but the store takes no chances: a duplicate is refused
/// here however it arrived twice (double delivery, two
/// frames reporting the same event, a page calling both
/// hooked doors for one event).
///
/// Rules, in order:
/// - Tag (Notification API semantics): a report with a
///   non-empty tag whose tag matches the most recent entry
///   from the same service REPLACES that entry — contents
///   and time refreshed, the entry moves to the newest
///   position, the count is unchanged.
/// - Identical repeat: a report identical to one already
///   stored (same service, tag, title and body) whose
///   stored time is within the last 5 s is dropped. The
///   tag is part of the identity: the same text under a
///   different tag is a different notification (two chats
///   both saying "OK" seconds apart), never a duplicate.
///   A genuinely repeated message after the window is a
///   new entry, as it should be.
fn record_notification(list: &mut Vec<PageNotification>, note: PageNotification) -> NotifRecord {
    if !note.tag.is_empty() {
        if let Some(pos) = list
            .iter()
            .rposition(|n| n.service_id == note.service_id && n.tag == note.tag)
        {
            list.remove(pos);
            list.push(note);
            return NotifRecord::Replaced;
        }
    }
    let duplicate = list.iter().any(|n| {
        n.service_id == note.service_id
            && n.tag == note.tag
            && n.title == note.title
            && n.body == note.body
            && note.at_ms >= n.at_ms
            && note.at_ms - n.at_ms <= 5_000
    });
    if duplicate {
        return NotifRecord::Dropped;
    }
    list.push(note);
    NotifRecord::Added
}

/// Pure decision for the shared data guard (v0.19.5): the
/// named mutex already existing means the other Sodium
/// build is running on the same data folder.
fn data_guard_allows(already_exists: bool) -> bool {
    !already_exists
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
fn claim_data_guard(_app: &tauri::AppHandle) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    let handle = unsafe { CreateMutexW(None, false, w!("Local\\SodiumDataGuard")) };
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

/// Where the Unix data-guard lock file lives: the parent
/// of this build's app data folder, under one fixed name.
/// The identifier makes the data folder itself differ per
/// build (id.sodium.desktop beside id.sodium.dev, under
/// ~/.local/share on Linux and ~/Library/Application
/// Support on macOS), so a lock inside the data folder
/// would never meet the other build. The parent is the
/// one folder both builds share, and a fixed name there
/// mirrors the Windows named mutex: one Sodium per user,
/// whichever build claimed it first, even when a symlink
/// points both data folders at one place. Pure path
/// logic, unit-tested below.
#[cfg(unix)]
fn data_guard_lock_path(app_data_dir: &Path) -> Option<PathBuf> {
    app_data_dir
        .parent()
        .map(|parent| parent.join("sodium-data-guard.lock"))
}

/// The Unix half of the shared data guard: an exclusive
/// flock(2) on the shared lock file, held for the life of
/// the process. The kernel releases it when the process
/// dies, crash included, so there is no stale-lock or
/// dead-pid cleanup to get wrong, and no create_new race
/// between two builds starting together: one flock wins,
/// the other reads EWOULDBLOCK and refuses. The pid is
/// written into the file only after the lock is held, as
/// a diagnostic for whoever finds the file later; it
/// decides nothing. Like the Windows mutex failing to
/// create, any other failure here allows the start: the
/// guard is a safety net, not a gate.
#[cfg(unix)]
fn claim_data_guard(app: &tauri::AppHandle) -> bool {
    use std::os::unix::io::AsRawFd;
    // flock is per open file description, so a second
    // claim from this same process would refuse itself.
    // The single-instance plugin already keeps a second
    // launch of this build out of setup; this flag keeps
    // the guard honest if setup ever runs twice.
    static CLAIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if CLAIMED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return true;
    }
    let Ok(data_dir) = app.path().app_data_dir() else {
        return true;
    };
    let Some(lock_path) = data_guard_lock_path(&data_dir) else {
        return true;
    };
    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .open(&lock_path)
    {
        Ok(file) => file,
        Err(_) => return true,
    };
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        let errno = std::io::Error::last_os_error().raw_os_error();
        // EWOULDBLOCK (EWOULDBLOCK == EAGAIN on Linux and
        // macOS) is the one refusal: the other build holds
        // the lock. Anything else is a broken lock file or
        // filesystem, and must not brick the app.
        return !matches!(errno, Some(e) if e == libc::EWOULDBLOCK);
    }
    {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = &file;
        let _ = file.set_len(0);
        let _ = file.seek(SeekFrom::Start(0));
        let _ = writeln!(file, "{}", std::process::id());
    }
    // Leaked on purpose, like the Windows mutex handle:
    // closing the descriptor would drop the flock, and the
    // kernel releases it when the process dies.
    std::mem::forget(file);
    true
}

#[cfg(not(any(target_os = "windows", unix)))]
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
            w!("Sodium lain sedang berjalan dan memakai folder data yang sama. Tutup dulu aplikasi itu, lalu buka lagi."),
            w!("Sodium"),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// The same refusal off Windows: one line on stderr for
/// whoever launched from a terminal, then a native dialog
/// through rfd (already a dependency for the file
/// dialogs) because a double-click launch has no terminal
/// to read. The app window does not exist yet at that
/// point, and rfd needs none.
#[cfg(not(target_os = "windows"))]
fn data_guard_refused_message() {
    let text = "Sodium lain sedang berjalan dan memakai folder data yang sama. \
                Tutup dulu aplikasi itu, lalu buka lagi.";
    eprintln!("{text}");
    let _ = rfd::MessageDialog::new()
        .set_title("Sodium")
        .set_description(text)
        .set_level(rfd::MessageLevel::Info)
        .show();
}

/// Whether a page hook notification report records into
/// the panel on this platform (porting jalur C). True on
/// macOS only, where WKWebView offers no native
/// notification observation and the hook is the only
/// door. False on Windows, where native
/// NotificationReceived is the sole door since v0.19.6,
/// and false on Linux, where the native show-notification
/// signal records and the hook would double every entry.
/// A pure function of the target so the recording code
/// above compiles and is reviewed on every platform, and
/// the decision itself is unit-tested.
fn hook_notif_records() -> bool {
    cfg!(target_os = "macos")
}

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
            // Which door records depends on the platform
            // (see hook_notif_records). On Windows the
            // v0.19.6 rule stands: the page hook report
            // does not record, native NotificationReceived
            // is the sole door, because the v0.19.5 proof
            // showed it catches everything, service
            // worker notifications included, while the
            // hook only catches a subset. On Linux the
            // native show-notification signal is the door,
            // so the hook stays silent there too and one
            // notification is never recorded twice.
            //
            // macOS has neither door: WKWebView exposes no
            // NotificationReceived equivalent, so the page
            // hook is the only recording path there, the
            // pre-v0.19.6 arrangement. It records through
            // the same record_notification dedupe, the
            // same 200 entry cap and the same panel events
            // as the native door. The honest limit: the
            // hook sees only what the page calls, so a
            // notification raised purely inside a service
            // worker is missed, and a page whose
            // Notification constructor WKWebView does not
            // provide may not notify at all. That is a
            // subset of the Windows behaviour, recorded
            // as such in the packaging notes, never
            // claimed as equal.
            if hook_notif_records() {
                let clamp = |key: &str, max: usize| {
                    v.get(key)
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .chars()
                        .take(max)
                        .collect::<String>()
                };
                let note = PageNotification {
                    service_id: id.to_string(),
                    title: clamp("title", 300),
                    body: clamp("body", 1000),
                    at_ms: unix_ms(),
                    tag: clamp("tag", 200),
                    source: "hook".to_string(),
                };
                let outcome = {
                    let mut list = state.page_notifications.lock().unwrap();
                    let outcome = record_notification(&mut list, note.clone());
                    if list.len() > 200 {
                        let excess = list.len() - 200;
                        list.drain(..excess);
                    }
                    outcome
                };
                match outcome {
                    NotifRecord::Added => {
                        let _ = app.emit_to(UI_LABEL, "notif-added", note);
                        schedule_persist_notifications(app);
                    }
                    NotifRecord::Replaced => {
                        let _ = app.emit_to(UI_LABEL, "notif-replaced", note);
                        schedule_persist_notifications(app);
                    }
                    NotifRecord::Dropped => {}
                }
            }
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

/// Path of the durable notification store (v0.11.0): its own
/// file next to config.json, so the panel's history survives
/// restarts (and a config reset does not take it along).
fn notifications_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("notifications.json"))
}

/// Load the persisted notification store at startup. A missing
/// or damaged file is not an error: the panel simply starts
/// empty. The in-memory cap is re-applied, keeping the newest.
fn load_notifications(app: &tauri::AppHandle) -> Vec<PageNotification> {
    let Some(path) = notifications_path(app) else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(raw) = serde_json::from_str::<Vec<PageNotification>>(&text) else {
        return Vec::new();
    };
    // v0.14.1: stores written by older versions can hold
    // the doubled entries the duplicate bug produced. Run
    // them through the same dedupe as live reports (the
    // file is chronological, as written) so the panel
    // cleans itself on the first start after the update.
    let mut list = Vec::with_capacity(raw.len());
    for note in raw {
        record_notification(&mut list, note);
    }
    if list.len() > 200 {
        let excess = list.len() - 200;
        list.drain(..excess);
    }
    list
}

/// Write the notification store atomically (temp file +
/// rename), the same pattern as save_config.
fn persist_notifications(app: &tauri::AppHandle) {
    let Some(path) = notifications_path(app) else {
        return;
    };
    let Some(dir) = path.parent() else {
        return;
    };
    let state = app.state::<AppState>();
    let text = {
        let list = state.page_notifications.lock().unwrap();
        serde_json::to_string(&*list).unwrap_or_else(|_| "[]".to_string())
    };
    let _ = std::fs::create_dir_all(dir);
    let tmp = dir.join("notifications.json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Debounced persist (v0.11.0): notifications can arrive in
/// bursts (a chatty group chat), so each new entry only bumps
/// the generation and arms a single worker thread; the worker
/// snapshots whatever the store holds once the generation has
/// stayed quiet for a full debounce window (~400 ms). One
/// worker per burst, never one thread per entry (one-worker
/// pattern adopted from PR #2; same shape as
/// schedule_gate_check).
fn schedule_persist_notifications(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    state
        .notif_save_gen
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if state
        .notif_save_worker
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        let state = handle.state::<AppState>();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(400));
            let gen = state
                .notif_save_gen
                .load(std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(400));
            if state
                .notif_save_gen
                .load(std::sync::atomic::Ordering::SeqCst)
                == gen
            {
                // Release the worker slot BEFORE writing, so
                // the flag can never wedge shut if the write
                // panics; a later entry simply arms a fresh
                // worker.
                state
                    .notif_save_worker
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                persist_notifications(&handle);
                return;
            }
        }
    });
}

/// The notification panel's snapshot (v0.11.0): newest first,
/// the order the panel renders.
#[tauri::command]
fn notifications_list(state: State<'_, AppState>) -> Vec<PageNotification> {
    let list = state.page_notifications.lock().unwrap();
    list.iter().rev().cloned().collect()
}

/// Empty the notification store (v0.11.0) and its file. The
/// write goes out immediately, not on the debounce, so a
/// restart right after clearing cannot resurrect the list;
/// bumping the generation first retires any debounced writer
/// still in flight.
#[tauri::command]
fn notifications_clear(app: tauri::AppHandle, state: State<'_, AppState>) {
    state.page_notifications.lock().unwrap().clear();
    state
        .notif_save_gen
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    persist_notifications(&app);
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
        let _ = window.show();
        let _ = window.set_focus();
    }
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
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem};
    let open_item = MenuItem::with_id(app, "tray-open", "Buka Sodium", true, None::<&str>)?;
    let mute_item = CheckMenuItem::with_id(
        app,
        "tray-mute",
        "Mode Senyap",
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
        "Kunci Sodium",
        lock_configured,
        None::<&str>,
    )?;
    // "Bebaskan RAM" (v0.18.0): forwarded to the UI as an event,
    // exactly like tray-mute — the UI owns the action and its
    // toast (see the "free-ram" event).
    let free_ram_item = MenuItem::with_id(app, "tray-free-ram", "Bebaskan RAM", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "tray-quit", "Keluar", true, None::<&str>)?;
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
    let menu = make_tray_menu(app, false, false)?;
    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip(app_display_name(
            &app.config().identifier,
            app.config().product_name.as_deref(),
        ))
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
    *state.drawer_open.lock().unwrap() = open;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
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
        let (pos, size) = popup_bounds(&window, *state.drawer_open.lock().unwrap());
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
        let mut builder = WebviewBuilder::new(POPUP_LABEL, WebviewUrl::External(parsed))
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
        // macOS session isolation (porting jalur C): the
        // popup takes the identifier of the service the
        // link came from, mirroring the shared profile
        // folder above, so a call window opened from a
        // service is already logged in on macOS too. With
        // no origin service it keeps its own identifier,
        // the twin of its own folder. A popup that is
        // already alive keeps the profile it was created
        // with, exactly like the folder behaviour.
        builder = with_mac_profile(
            builder,
            profile_id.as_deref().unwrap_or("link-popup"),
        );
        let (pos, size) = popup_bounds(&window, *state.drawer_open.lock().unwrap());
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

/// Install the registered update package (v0.19.3,
/// cross-platform since the port). Takes no path: the
/// file is the one Rust recorded from the sodium-update
/// download, and it is used only when it is the package
/// kind for this platform (setup .exe, .AppImage, or
/// .dmg), its size matches the registration exactly, and
/// its SHA-256, computed here, matches too. A size or
/// hash failure clears the registration, so the way back
/// is always the same: check for updates and download
/// again, or download manually from the release page.
/// The small window between hashing and installing is
/// accepted and recorded in the blueprint; closing it
/// fully waits for code signing. Windows spawns the
/// setup and exits, Linux replaces the running AppImage
/// and relaunches (or leaves a verified executable file
/// when Sodium is not itself an AppImage), and macOS
/// opens the DMG for the manual drag to Applications.
/// The returned message is what the UI toasts when the
/// app stays open; the paths that exit never show it.
#[tauri::command]
fn run_installer(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<String, String> {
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
    // Only this platform's package kind may install. A
    // renamed download keeps its registration, so
    // renaming it back or downloading again recovers.
    if !installer_path_matches_os(std::env::consts::OS, &path) {
        let expected = installer_extension_for_os(std::env::consts::OS)
            .map(|ext| format!(".{ext}"))
            .unwrap_or_else(|| "platform ini".to_string());
        return Err(format!(
            "Berkas update bukan paket {expected} untuk platform ini. \
             Unduh ulang dari panel update."
        ));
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
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new(&path)
            .spawn()
            .map_err(|e| format!("Installer gagal dijalankan: {e}"))?;
        clear_pending_installer_if(&state, &pending);
        app.exit(0);
        return Ok(String::new());
    }
    #[cfg(target_os = "macos")]
    {
        // Opening the DMG mounts it in Finder; replacing
        // the app bundle is the user's drag, so Sodium
        // stays open and says what to do. Nothing here
        // runs code from the download.
        std::process::Command::new("open")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("DMG update gagal dibuka: {e}"))?;
        clear_pending_installer_if(&state, &pending);
        return Ok(
            "DMG update dibuka. Tutup Sodium, seret Sodium ke folder Applications, \
             lalu buka lagi."
                .into(),
        );
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let appimage_env = std::env::var("APPIMAGE").ok();
        match linux_install_plan(appimage_env.as_deref()) {
            LinuxInstallPlan::ManualFile => {
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("Paket update gagal dibuat bisa dijalankan: {e}"))?;
                clear_pending_installer_if(&state, &pending);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "AppImage".to_string());
                return Ok(format!(
                    "Update terverifikasi dan siap sebagai {name} di folder unduhan. \
                     Sodium ini tidak berjalan sebagai AppImage, jadi jalankan berkas \
                     itu untuk memasang versi baru."
                ));
            }
            LinuxInstallPlan::ReplaceCurrentAppImage => {
                let current = PathBuf::from(appimage_env.expect("plan checked the env"));
                let parent = current.parent().map(|p| p.to_path_buf()).ok_or_else(|| {
                    "Lokasi AppImage Sodium tidak dikenal. Unduh update dari halaman rilis."
                        .to_string()
                })?;
                // Copy beside the running AppImage first,
                // then rename over it: the rename is atomic
                // on one filesystem, the running process
                // keeps its old inode until it exits, and a
                // failed copy leaves the old version whole.
                let staged = parent.join(format!(
                    ".sodium-update-{}.AppImage",
                    std::process::id()
                ));
                let staged_result = (|| -> Result<(), String> {
                    std::fs::copy(&path, &staged).map_err(|e| e.to_string())?;
                    std::fs::set_permissions(
                        &staged,
                        std::fs::Permissions::from_mode(0o755),
                    )
                    .map_err(|e| e.to_string())?;
                    std::fs::rename(&staged, &current).map_err(|e| e.to_string())?;
                    Ok(())
                })();
                if let Err(e) = staged_result {
                    let _ = std::fs::remove_file(&staged);
                    return Err(format!(
                        "Update gagal dipasang menggantikan AppImage sekarang: {e}. \
                         Versi lama tidak berubah."
                    ));
                }
                // Relaunch after a short delay so this
                // process has exited and released the
                // single-instance and data guards before
                // the new build claims them. The path
                // travels as an argument, never inside the
                // shell text.
                std::process::Command::new("/bin/sh")
                    .args(["-c", "sleep 2; exec \"$1\"", "sodium-update"])
                    .arg(&current)
                    .spawn()
                    .map_err(|e| format!("Sodium versi baru gagal dijalankan: {e}"))?;
                clear_pending_installer_if(&state, &pending);
                app.exit(0);
                return Ok(String::new());
            }
        }
    }
    #[allow(unreachable_code)]
    Err("Update dalam aplikasi tidak tersedia di platform ini.".into())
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
    if let Some(tray) = app.tray_by_id("main-tray") {
        let muted = *state.global_mute.lock().unwrap();
        let lock_on = *state.lock_configured.lock().unwrap();
        if let Ok(menu) = make_tray_menu(app, muted, lock_on) {
            let _ = tray.set_menu(Some(menu));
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

/// Swap the two split panes: the companion becomes the main
/// service (Rust's active) and the main becomes the companion.
/// Both webviews already exist, so this is a pure relayout.
#[tauri::command]
fn split_swap(app: tauri::AppHandle, state: State<'_, AppState>) {
    let active = state.active.lock().unwrap().clone();
    let companion = state.companion.lock().unwrap().clone();
    if let (Some(a), Some(c)) = (active, companion) {
        *state.active.lock().unwrap() = Some(c);
        *state.companion.lock().unwrap() = Some(a);
    }
    *state.companion_picking.lock().unwrap() = false;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        layout_services(&app, &state, &window);
    }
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
                drawer_width(&window)
            } else {
                0.0
            };
            let content_w = size.width - SIDEBAR_W - drawer_w;
            if content_w <= DIVIDER_W + 2.0 {
                continue;
            }
            // cursor_position is relative to the window's client
            // area, in physical pixels: to logical content
            // coordinates, then to a (clamped) ratio.
            let x = pos.x / scale - SIDEBAR_W;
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
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::WebViewExt;
        let active = state.active.lock().unwrap().clone();
        if let Some(label) = active {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.with_webview(|platform| {
                    let webview = platform.inner();
                    if webview.can_go_back() {
                        webview.go_back();
                    }
                });
            }
        }
    }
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
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = (app, state);
    }
}

/// History forward on the active service (v0.18.3), the twin
/// of service_go_back.
#[tauri::command]
fn service_go_forward(app: tauri::AppHandle, state: State<'_, AppState>) {
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::WebViewExt;
        let active = state.active.lock().unwrap().clone();
        if let Some(label) = active {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.with_webview(|platform| {
                    let webview = platform.inner();
                    if webview.can_go_forward() {
                        webview.go_forward();
                    }
                });
            }
        }
    }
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
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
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
    #[cfg(target_os = "linux")]
    {
        let label = label_for(&id);
        match app.get_webview(&label) {
            Some(wv) => {
                let app2 = app.clone();
                let id2 = id.clone();
                let _ = wv.with_webview(move |platform| {
                    emit_nav_state(&app2, &id2, &platform.inner());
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
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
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

/// Read the durable settings file (config.json), if it exists.
/// The UI keeps its working copy in localStorage, which dies with
/// the webview profile data; this file survives that.
#[tauri::command]
fn load_config(app: tauri::AppHandle) -> Option<String> {
    let path = app.path().app_data_dir().ok()?.join("config.json");
    std::fs::read_to_string(path).ok()
}

/// Write the settings file atomically (temp file + rename), so a
/// crash mid-write cannot corrupt the only copy.
///
/// The app-lock credential (v0.15.0) lives in this same file
/// under the top-level "sodium.lock" key but is managed ONLY by
/// the lock commands — the UI's snapshot never contains it, so
/// without preservation every UI save would wipe the PIN. The
/// existing key is carried over verbatim; when the lock has
/// been disabled the key is absent from disk and nothing is
/// resurrected.
/// Write a config file only this user can read. On Unix
/// config.json carries the PIN credential blob, so the
/// temp file is created 0600 and tightened again in case
/// a loose temp file from an older version is reused;
/// the rename then lands a 0600 config.json with no
/// window where the credential sits world-readable.
/// Windows keeps the plain write: the DPAPI blob is
/// bound to the user by the OS, and ACLs are untouched.
fn write_private_file(path: &Path, data: &[u8]) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| e.to_string())?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        file.write_all(data).map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, data).map_err(|e| e.to_string())
    }
}

#[tauri::command]
fn save_config(app: tauri::AppHandle, data: String) -> Result<(), String> {
    // S27: serialize with write_lock_store — both write
    // config.json through the same .tmp file.
    // (E0716 fix: bind the state first so the guard's borrow
    // outlives the temporary `app.state::<AppState>()`.)
    let state = app.state::<AppState>();
    let _config_guard = state.config_lock.lock().unwrap();
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let data = preserve_lock_key(&dir.join("config.json"), data);
    let tmp = dir.join("config.json.tmp");
    write_private_file(&tmp, data.as_bytes())?;
    std::fs::rename(&tmp, dir.join("config.json")).map_err(|e| e.to_string())?;
    Ok(())
}

/// Carry the top-level "sodium.lock" entry of the on-disk
/// config over into an incoming UI snapshot that lacks it.
/// Any parse failure along the way leaves the incoming data
/// untouched (the pre-v0.15.0 behaviour).
fn preserve_lock_key(path: &std::path::Path, data: String) -> String {
    let Ok(mut incoming) = serde_json::from_str::<serde_json::Value>(&data) else {
        return data;
    };
    let Some(obj) = incoming.as_object_mut() else {
        return data;
    };
    if obj.contains_key("sodium.lock") {
        return data;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return data;
    };
    let Ok(existing) = serde_json::from_str::<serde_json::Value>(&text) else {
        return data;
    };
    if let Some(lock) = existing.get("sodium.lock") {
        obj.insert("sodium.lock".to_string(), lock.clone());
        if let Ok(out) = serde_json::to_string(&incoming) {
            return out;
        }
    }
    data
}

// ------------------------------------------------------------------
// App lock (v0.15.0) — Kunci Aplikasi PIN, Opsi B.
//
// The PIN is never stored and never hashed. Setting a PIN
// mints a random 32-byte token and encrypts it under the
// PIN (DPAPI with the PIN as optional entropy on Windows,
// a PBKDF2-derived key on Linux and macOS, see
// credential_protect); only the blob is kept, in this
// file's top-level "sodium.lock" key, managed ONLY by the
// commands below: the key never enters the UI's CFG_KEYS
// mirror (so it is never exported), imports ignore it, and
// save_config carries it over verbatim (see preserve_lock_key
// above). Unlocking = a trial decryption: the blob's
// integrity check makes a wrong PIN fail, a right one
// succeed. Windows Hello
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
// readable. A DPAPI blob is bound to this Windows user on
// this machine, useless copied elsewhere and openable by
// any process running as the same user; the Unix blob is
// weaker, because a copied blob can be attacked offline
// against its short PIN, slowed by the PBKDF2 rounds and
// kept from other local users by the 0600 config file.

/// The stored credential: platform blobs of one random token.
#[derive(serde::Serialize, serde::Deserialize)]
struct LockStore {
    v: u32,
    /// Base64 blob of the token, sealed under the PIN.
    pin: String,
    /// Base64 blob of the same token, no entropy, the
    /// Windows Hello path, gated by the OS verification.
    #[serde(default)]
    hello: Option<String>,
    #[serde(default)]
    hello_on: bool,
}

fn config_file_path(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("config.json"))
}

fn read_config_value(app: &tauri::AppHandle) -> serde_json::Value {
    let Some(path) = config_file_path(app) else {
        return serde_json::Value::Null;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return serde_json::Value::Null;
    };
    serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
}

fn write_config_value(app: &tauri::AppHandle, value: &serde_json::Value) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("config.json.tmp");
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    write_private_file(&tmp, text.as_bytes())?;
    std::fs::rename(&tmp, dir.join("config.json")).map_err(|e| e.to_string())?;
    Ok(())
}

fn read_lock_store(app: &tauri::AppHandle) -> Option<LockStore> {
    let cfg = read_config_value(app);
    serde_json::from_value(cfg.get("sodium.lock")?.clone()).ok()
}

fn write_lock_store(app: &tauri::AppHandle, store: Option<&LockStore>) -> Result<(), String> {
    // S27: serialize with save_config — both write config.json
    // through the same .tmp file. Callers must not hold
    // config_lock already (write_config_value does not take it).
    // (E0716 fix: bind the state first so the guard's borrow
    // outlives the temporary `app.state::<AppState>()`.)
    let state = app.state::<AppState>();
    let _config_guard = state.config_lock.lock().unwrap();
    let mut cfg = read_config_value(app);
    if !cfg.is_object() {
        cfg = serde_json::json!({});
    }
    let obj = cfg.as_object_mut().expect("config object");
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
fn credential_protect(data: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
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

/// The Unix credential blob, Linux and macOS. There is no
/// DPAPI here, and the keyring crate was weighed and set
/// aside for this port: its current release splits into
/// per-platform store crates that are not in Cargo.lock,
/// so it would add a new dependency tree for a screen
/// gate, with a Secret Service that may not even be
/// running on a given Linux desktop. Instead the same
/// token model is kept with the PIN itself as the key:
/// PBKDF2-HMAC-SHA256 (built on the sha2 crate already
/// locked for the update hash) stretches the PIN with a
/// random 16-byte salt, the token is XORed with a key
/// stream derived from that key, and an HMAC over the
/// whole blob makes a wrong PIN fail instead of returning
/// garbage, exactly the trial-decryption shape DPAPI
/// gives on Windows. Blob layout: magic "SDU1", salt,
/// MAC, ciphertext. The blob lives in config.json, which
/// Unix writes with 0600 permissions (see
/// write_private_file).
///
/// Honest difference from DPAPI, also stated in Settings:
/// a DPAPI blob copied to another machine or user is
/// useless, while this blob copied anywhere can be
/// attacked offline, and a 4 to 6 digit PIN has only ten
/// thousand to a million candidates. The iteration count
/// makes each guess cost real time, and 0600 keeps other
/// local users from reading the blob at all, but anyone
/// who can read it as this user can eventually recover
/// the PIN. That user can already read the service
/// profiles on disk, so the scope stays what it was: a
/// screen gate, not encryption. Moving the token into
/// Secret Service or Keychain remains the upgrade path if
/// that difference ever matters more than the dependency.
#[cfg(unix)]
const UNIX_CREDENTIAL_MAGIC: &[u8; 4] = b"SDU1";
#[cfg(unix)]
const UNIX_CREDENTIAL_SALT_BYTES: usize = 16;
#[cfg(unix)]
const UNIX_CREDENTIAL_MAC_BYTES: usize = 32;
/// PBKDF2 rounds for the PIN key. High enough that
/// offline guessing pays per candidate, low enough that
/// one unlock attempt still feels instant.
#[cfg(unix)]
const UNIX_CREDENTIAL_ITERATIONS: u32 = 310_000;

#[cfg(unix)]
fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    use sha2::Digest;
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let digest = sha2::Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0u8; 64];
    let mut opad = [0u8; 64];
    for (i, b) in key_block.iter().enumerate() {
        ipad[i] = b ^ 0x36;
        opad[i] = b ^ 0x5c;
    }
    let mut inner = sha2::Sha256::new();
    inner.update(ipad);
    for part in parts {
        inner.update(part);
    }
    let inner_digest = inner.finalize();
    let mut outer = sha2::Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    outer.finalize().into()
}

/// PBKDF2-HMAC-SHA256 with a 32-byte output (one block),
/// the only shape the credential blob needs. Checked
/// against the published test vectors in the unit tests.
#[cfg(unix)]
fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut block = salt.to_vec();
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha256(password, &[&block]);
    let mut out = u;
    for _ in 1..iterations.max(1) {
        u = hmac_sha256(password, &[&u]);
        for (o, x) in out.iter_mut().zip(u.iter()) {
            *o ^= x;
        }
    }
    out
}

#[cfg(unix)]
fn unix_credential_keys(pin: &[u8], salt: &[u8]) -> ([u8; 32], [u8; 32]) {
    use sha2::Digest;
    let key = pbkdf2_hmac_sha256(pin, salt, UNIX_CREDENTIAL_ITERATIONS);
    let mut enc = sha2::Sha256::new();
    enc.update(key);
    enc.update(b"sodium-lock-enc");
    let mut mac = sha2::Sha256::new();
    mac.update(key);
    mac.update(b"sodium-lock-mac");
    (enc.finalize().into(), mac.finalize().into())
}

#[cfg(unix)]
fn unix_credential_xor(enc_key: &[u8; 32], salt: &[u8], data: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    let mut out = Vec::with_capacity(data.len());
    for (index, chunk) in data.chunks(32).enumerate() {
        let mut hasher = sha2::Sha256::new();
        hasher.update(enc_key);
        hasher.update(salt);
        hasher.update((index as u32).to_be_bytes());
        let stream = hasher.finalize();
        out.extend(chunk.iter().zip(stream.iter()).map(|(a, b)| a ^ b));
    }
    out
}

/// Constant-time equality for the MAC check, so the
/// comparison itself does not leak how much of a guessed
/// blob was right.
#[cfg(unix)]
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(unix)]
fn credential_protect(data: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    // No entropy means the biometric opener blob, which
    // has no Unix equivalent yet: refusing here keeps
    // lock_hello_setup honest instead of storing a token
    // anyone could unwrap.
    let Some(pin) = entropy else {
        return Err(
            "Pembuka biometrik tidak tersedia di platform ini. Pakai PIN saja.".to_string(),
        );
    };
    let salt = random_bytes(UNIX_CREDENTIAL_SALT_BYTES)?;
    let (enc_key, mac_key) = unix_credential_keys(pin, &salt);
    let cipher = unix_credential_xor(&enc_key, &salt, data);
    let mac = hmac_sha256(&mac_key, &[UNIX_CREDENTIAL_MAGIC, &salt, &cipher]);
    let mut blob = Vec::with_capacity(
        UNIX_CREDENTIAL_MAGIC.len() + salt.len() + mac.len() + cipher.len(),
    );
    blob.extend_from_slice(UNIX_CREDENTIAL_MAGIC);
    blob.extend_from_slice(&salt);
    blob.extend_from_slice(&mac);
    blob.extend_from_slice(&cipher);
    Ok(blob)
}

#[cfg(not(any(windows, unix)))]
fn credential_protect(_data: &[u8], _entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    Err("Kredensial PIN tidak tersedia di platform ini.".to_string())
}

/// Trial decryption is the PIN check: DPAPI integrity makes a
/// wrong entropy fail instead of returning garbage.
#[cfg(windows)]
fn credential_unprotect(blob: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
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

/// Trial decryption on Unix: the MAC is checked first,
/// in constant time, so a wrong PIN fails the same way a
/// wrong DPAPI entropy fails on Windows.
#[cfg(unix)]
fn credential_unprotect(blob: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let Some(pin) = entropy else {
        return Err(
            "Pembuka biometrik tidak tersedia di platform ini. Pakai PIN saja.".to_string(),
        );
    };
    let header = UNIX_CREDENTIAL_MAGIC.len()
        + UNIX_CREDENTIAL_SALT_BYTES
        + UNIX_CREDENTIAL_MAC_BYTES;
    if blob.len() <= header || &blob[..UNIX_CREDENTIAL_MAGIC.len()] != UNIX_CREDENTIAL_MAGIC {
        return Err("Kredensial PIN rusak atau dari platform lain.".to_string());
    }
    let salt = &blob[UNIX_CREDENTIAL_MAGIC.len()
        ..UNIX_CREDENTIAL_MAGIC.len() + UNIX_CREDENTIAL_SALT_BYTES];
    let mac = &blob[UNIX_CREDENTIAL_MAGIC.len() + UNIX_CREDENTIAL_SALT_BYTES..header];
    let cipher = &blob[header..];
    let (enc_key, mac_key) = unix_credential_keys(pin, salt);
    let expected = hmac_sha256(&mac_key, &[UNIX_CREDENTIAL_MAGIC, salt, cipher]);
    if !constant_time_eq(mac, &expected) {
        return Err("PIN salah.".to_string());
    }
    Ok(unix_credential_xor(&enc_key, salt, cipher))
}

#[cfg(not(any(windows, unix)))]
fn credential_unprotect(_blob: &[u8], _entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    Err("Kredensial PIN tidak tersedia di platform ini.".to_string())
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

/// Random bytes from the kernel RNG. /dev/urandom is
/// the one source Linux and macOS share with no new
/// dependency; it never blocks after boot on either.
#[cfg(unix)]
fn random_bytes(count: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let mut buf = vec![0u8; count];
    let mut file = std::fs::File::open("/dev/urandom")
        .map_err(|e| format!("RNG sistem tidak bisa dibuka: {e}"))?;
    file.read_exact(&mut buf)
        .map_err(|e| format!("RNG sistem gagal dibaca: {e}"))?;
    Ok(buf)
}

#[cfg(unix)]
fn random_token() -> Result<Vec<u8>, String> {
    random_bytes(32)
}

#[cfg(not(any(windows, unix)))]
fn random_token() -> Result<Vec<u8>, String> {
    Err("RNG sistem tidak tersedia di platform ini.".to_string())
}

fn valid_pin(pin: &str) -> bool {
    (4..=6).contains(&pin.len()) && pin.bytes().all(|b| b.is_ascii_digit())
}

/// Recover the token with a PIN, or None when the PIN is wrong
/// (or the store is damaged). The length check keeps a fluke
/// decryption from ever counting as success.
fn unlock_token(store: &LockStore, pin: &str) -> Option<Vec<u8>> {
    let blob = b64_decode(&store.pin)?;
    let token = credential_unprotect(&blob, Some(pin.as_bytes())).ok()?;
    if token.len() == 32 {
        Some(token)
    } else {
        None
    }
}

#[derive(serde::Serialize)]
struct LockStatus {
    configured: bool,
    hello_on: bool,
}

/// Whether a PIN credential exists, and whether the Windows
/// Hello opener is armed. The UI asks at boot (the startup
/// gate) and whenever Settings → Umum is painted.
#[tauri::command]
fn lock_status(app: tauri::AppHandle) -> LockStatus {
    match read_lock_store(&app) {
        Some(s) => LockStatus {
            configured: true,
            hello_on: s.hello_on && s.hello.is_some(),
        },
        None => LockStatus {
            configured: false,
            hello_on: false,
        },
    }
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
    // R42: setup must not silently replace an existing PIN —
    // changing the PIN goes through lock_change (old PIN first).
    if read_lock_store(&app).is_some() {
        return Err("PIN sudah diatur — pakai Ganti PIN.".to_string());
    }
    let token = random_token()?;
    let blob = credential_protect(&token, Some(pin.as_bytes()))?;
    let store = LockStore {
        v: 1,
        pin: b64_encode(&blob),
        hello: None,
        hello_on: false,
    };
    write_lock_store(&app, Some(&store))?;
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
fn lock_change(app: tauri::AppHandle, old_pin: String, new_pin: String) -> Result<bool, String> {
    if !valid_pin(&new_pin) {
        return Err("PIN baru harus 4–6 digit angka.".to_string());
    }
    let Some(mut store) = read_lock_store(&app) else {
        return Ok(false);
    };
    let Some(token) = unlock_token(&store, &old_pin) else {
        return Ok(false);
    };
    store.pin = b64_encode(&credential_protect(&token, Some(new_pin.as_bytes()))?);
    write_lock_store(&app, Some(&store))?;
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
    let Some(store) = read_lock_store(&app) else {
        return Ok(false);
    };
    if unlock_token(&store, &pin).is_none() {
        return Ok(false);
    }
    write_lock_store(&app, None)?;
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
fn hello_verify_blocking(hwnd: windows::Win32::Foundation::HWND) -> bool {
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows_future::IAsyncOperation;
    (|| -> windows::core::Result<bool> {
        let interop: IUserConsentVerifierInterop =
            windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let message = windows::core::HSTRING::from("Buka kunci Sodium");
        let op: IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(hwnd, &message) }?;
        Ok(op.join()? == UserConsentVerificationResult::Verified)
    })()
    .unwrap_or(false)
}

#[cfg(not(windows))]
fn hello_verify_blocking(_hwnd: ()) -> bool {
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
fn lock_hello_setup(app: tauri::AppHandle, pin: String) -> Result<bool, String> {
    let Some(mut store) = read_lock_store(&app) else {
        return Ok(false);
    };
    let Some(token) = unlock_token(&store, &pin) else {
        return Ok(false);
    };
    store.hello = Some(b64_encode(&credential_protect(&token, None)?));
    store.hello_on = true;
    write_lock_store(&app, Some(&store))?;
    Ok(true)
}

/// Disarm Hello: the second blob is destroyed, not merely
/// flagged off, so nothing recoverable without the PIN stays
/// behind.
#[tauri::command]
fn lock_hello_disable(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(mut store) = read_lock_store(&app) {
        store.hello = None;
        store.hello_on = false;
        write_lock_store(&app, Some(&store))?;
    }
    Ok(())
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
        let verified = run_on_com_thread(move || {
            hello_verify_blocking(windows::Win32::Foundation::HWND(
                hwnd_raw as *mut std::ffi::c_void,
            ))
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
    let Some(blob) = b64_decode(&blob_b64) else {
        return false;
    };
    let ok = credential_unprotect(&blob, None)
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
fn set_app_locked(state: State<'_, AppState>, locked: bool) {
    *state.app_locked.lock().unwrap() = locked;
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
    let Some(path) = rfd::FileDialog::new()
        .set_file_name("sodium-config.json")
        .add_filter("JSON", &["json"])
        .save_file()
    else {
        return Ok(false);
    };
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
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
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size > 16 * 1024 * 1024 {
        return Err("Berkas terlalu besar (maks 16 MB).".to_string());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    Ok(Some(text))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Single instance: a second launch must not fight the first one
        // over the same WebView2 profile folders (they are locked per
        // process). Focus the existing window instead. This plugin has
        // to be registered first.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    use tauri_plugin_global_shortcut::{Code, Modifiers, ShortcutState};
                    if event.state() == ShortcutState::Pressed {
                        if shortcut.key == Code::Space && shortcut.mods == Modifiers::ALT {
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
                        } else if shortcut.key == Code::Comma
                            && shortcut.mods == primary_shortcut_modifier()
                        {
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
                        } else if shortcut.mods == primary_shortcut_modifier() {
                            if let Some(idx) = shortcut_index(shortcut.key) {
                                let _ = app.emit_to(UI_LABEL, "shortcut-switch", idx);
                            }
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
            ..Default::default()
        })
        .setup(|app| {
            // Shared data guard (v0.19.5): refuse to start
            // while the other Sodium build runs on the same
            // data folder. Runs after single-instance, so a
            // second launch of this same build never lands
            // here.
            if !claim_data_guard(app.handle()) {
                data_guard_refused_message();
                std::process::exit(0);
            }
            // The main window is built here as a plain `tauri::Window`
            // (tauri.conf.json declares no windows) because only `Window`
            // supports `add_child`; a config-created window is a
            // WebviewWindow, which cannot host service webviews.
            // The title names the build from its baked-in
            // identity alone: "Sodium Dev" for the Dev
            // identifier or productName, "Sodium" for the
            // standard build. No per-build hand edit.
            let window_title = app_display_name(
                &app.config().identifier,
                app.config().product_name.as_deref(),
            );
            let mut win_builder = tauri::window::WindowBuilder::new(app, "main")
                .title(window_title)
                .inner_size(1280.0, 800.0)
                .min_inner_size(900.0, 600.0);
            if let Some(saved) = load_window_state(app.handle()) {
                win_builder = win_builder.inner_size(saved.width, saved.height);
                if let (Some(x), Some(y)) = (saved.x, saved.y) {
                    win_builder = win_builder.position(x, y);
                }
            }
            let window = win_builder.build()?;
            {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                let _ = app
                    .handle()
                    .global_shortcut()
                    .register_multiple(focus_shortcuts());
            }
            let size = window.inner_size()?;
            let state = app.state::<AppState>();
            // The split gate's initial value, so the very first
            // layout decisions and the UI's first query agree.
            *state.gate_ok.lock().unwrap() = compute_split_gate(&window);
            // The notification panel's history (v0.11.0):
            // reload the persisted store so it survives the
            // restart. A missing or damaged file starts empty.
            let saved_notifs = load_notifications(app.handle());
            if !saved_notifs.is_empty() {
                *state.page_notifications.lock().unwrap() = saved_notifs;
            }
            // The UI webview gets the download handler too (source
            // "sodium-update") so update installers download inside
            // Sodium instead of opening the system browser.
            let ui_builder = WebviewBuilder::new(UI_LABEL, WebviewUrl::App("index.html".into()))
                .on_download(make_download_handler(
                    app.handle().clone(),
                    state.download_dir.clone(),
                    "sodium-update".to_string(),
                ));
            let ui_wv = window.add_child(ui_builder, LogicalPosition::new(0.0, 0.0), size)?;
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
            }
            // App lock (v0.15.0): seed the in-memory configured
            // flag from the credential store (the tray menu's
            // Kunci Sodium item and the idle watcher read it),
            // then start the auto-lock watcher. The tray menu
            // was built before this seeding, so rebuild it once
            // with the real lock state.
            if read_lock_store(app.handle()).is_some() {
                *state.lock_configured.lock().unwrap() = true;
                refresh_tray_menu(app.handle(), &state);
            }
            spawn_idle_watcher(app.handle().clone());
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
            app_identity,
            switch_service,
            focus_active_service,
            start_service_hidden,
            set_services_visible,
            set_services_parked,
            set_drawer_open,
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
            load_config,
            save_config,
            export_config,
            import_config,
            set_adblock_script,
            set_adblock_enabled,
            notifications_list,
            notifications_clear,
            lock_status,
            lock_setup,
            lock_verify,
            lock_change,
            lock_disable,
            lock_hello_available,
            lock_hello_setup,
            lock_hello_disable,
            lock_hello_verify,
            set_lock_idle,
            set_app_locked
        ])
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                match event {
                    // Ctrl+1..9, Alt+Space and Ctrl+, belong to Sodium only
                    // while its window is focused; release them when
                    // it blurs.
                    WindowEvent::Focused(true) => {
                        let _ = window
                            .app_handle()
                            .global_shortcut()
                            .register_multiple(focus_shortcuts());
                        // v0.18.0: re-run the layout pass on focus
                        // regain (alt-tab back, tray restore,
                        // restore from minimize). A restore first
                        // reports a tiny size and only later the
                        // real one; the degenerate pass is skipped
                        // inside apply_window_layout, and this
                        // pass restores the full bounds once the
                        // size is healthy again. Layout is
                        // idempotent, so the extra call is cheap.
                        apply_window_layout(&window.app_handle(), window);
                    }
                    WindowEvent::Focused(false) => {
                        let _ = window
                            .app_handle()
                            .global_shortcut()
                            .unregister_multiple(focus_shortcuts());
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
                apply_window_layout(&window.app_handle(), window);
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
        main_pane_size, modal_park_active, pane_rect_for, parse_unread,
        clamp_chars, data_guard_allows, download_guard_decision, download_guard_should_arm, hook_notif_records, linux_crash_kind, linux_download_terminal, linux_download_total, mac_profile_identifier, media_permission_response, record_notification, record_session_download, LinuxDlError, NotifRecord,
        session_download_allowed, PageNotification, split_pane_widths,
        unresponsive_should_mark, valid_id, valid_url, validate_installer_registration,
        app_display_name, installer_extension_for_os, installer_path_matches_os,
        is_dev_build, linux_install_plan, CrashAction, InstallerGate, LinuxInstallPlan,
        LoadEvent, LoadPhase, LoadState, LockAttempts,
        LogicalPosition, LogicalSize, PaneRect, INSTALLER_MAX_BYTES, INSTALLER_MIN_BYTES,
        PARK_POS,
    };
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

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
    fn linux_notification_text_clamps_by_chars() {
        assert_eq!(clamp_chars("halo", 300), "halo");
        assert_eq!(clamp_chars(&"a".repeat(400), 300).chars().count(), 300);
        // Multi-byte chars count once, never split.
        assert_eq!(clamp_chars("ééé", 2), "éé");
        assert_eq!(clamp_chars("", 200), "");
    }

    #[test]
    fn linux_download_terminal_statuses() {
        // Batal through Sodium and WebKitGTK's own
        // cancelled-by-user (Save As backed out of) both
        // read cancelled, with no reason label.
        assert_eq!(
            linux_download_terminal(true, LinuxDlError::Network),
            ("cancelled", "")
        );
        assert_eq!(
            linux_download_terminal(false, LinuxDlError::CancelledByUser),
            ("cancelled", "")
        );
        assert_eq!(
            linux_download_terminal(false, LinuxDlError::Network),
            ("interrupted", "Jaringan bermasalah")
        );
        assert_eq!(
            linux_download_terminal(false, LinuxDlError::Destination),
            ("interrupted", "Akses berkas ditolak")
        );
        assert_eq!(
            linux_download_terminal(false, LinuxDlError::Other),
            ("interrupted", "Terputus")
        );
    }

    #[test]
    fn linux_download_total_unknown_and_saturating() {
        assert_eq!(linux_download_total(0), -1);
        assert_eq!(linux_download_total(1), 1);
        assert_eq!(linux_download_total(5_000_000), 5_000_000);
        assert_eq!(linux_download_total(u64::MAX), i64::MAX);
    }

    #[test]
    fn linux_crash_kind_maps_to_reload_only() {
        // Crashed / memory-killed web process: render
        // kind, reload in place. Terminated by API is
        // Sodium destroying the webview: no recovery.
        assert_eq!(linux_crash_kind(false), Some(1));
        assert_eq!(linux_crash_kind(true), None);
        assert_eq!(
            crash_action(linux_crash_kind(false).unwrap()),
            CrashAction::Reload
        );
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

    #[test]
    fn native_record_dedupes_and_replaces_tag() {
        let note = |at: u64, tag: &str| PageNotification {
            service_id: "wa".to_string(),
            title: "Rizqi".to_string(),
            body: "dimatiin".to_string(),
            at_ms: at,
            tag: tag.to_string(),
            source: "native".to_string(),
        };
        let mut list = Vec::new();
        assert!(matches!(
            record_notification(&mut list, note(1000, "")),
            NotifRecord::Added
        ));
        // Identical repeat inside the dedupe window drops.
        assert!(matches!(
            record_notification(&mut list, note(2000, "")),
            NotifRecord::Dropped
        ));
        assert_eq!(list.len(), 1);
        // Same tag replaces instead of adding.
        assert!(matches!(
            record_notification(&mut list, note(3000, "chat-1")),
            NotifRecord::Added
        ));
        assert!(matches!(
            record_notification(&mut list, note(4000, "chat-1")),
            NotifRecord::Replaced
        ));
        assert_eq!(list.len(), 2);
        // Same text under a different tag is a different
        // notification, even inside the dedupe window.
        assert!(matches!(
            record_notification(&mut list, note(4500, "chat-2")),
            NotifRecord::Added
        ));
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn mac_profile_identifier_is_stable_and_separate() {
        // Same service, same identifier, every run: the
        // session survives restarts on macOS.
        assert_eq!(mac_profile_identifier("wa"), mac_profile_identifier("wa"));
        // Different services and clones never share a
        // store, and the popup fallback is its own.
        assert_ne!(mac_profile_identifier("wa"), mac_profile_identifier("wa-1"));
        assert_ne!(
            mac_profile_identifier("wa"),
            mac_profile_identifier("link-popup")
        );
        // Well-formed UUID shape: version 5, RFC 4122
        // variant, so NSUUID reads it as a UUID.
        let id = mac_profile_identifier("wa");
        assert_eq!(id[6] & 0xf0, 0x50);
        assert_eq!(id[8] & 0xc0, 0x80);
    }

    #[test]
    fn hook_notif_records_only_on_macos() {
        // Windows records through native
        // NotificationReceived, Linux through its native
        // signal; the hook door records on macOS only, so
        // no platform can double-record.
        assert_eq!(hook_notif_records(), cfg!(target_os = "macos"));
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

    #[test]
    fn dev_identity_comes_from_identifier_or_product_name() {
        assert!(is_dev_build("id.sodium.dev", Some("Sodium")));
        assert!(is_dev_build("id.sodium.desktop", Some("Sodium Dev")));
        assert!(is_dev_build("id.sodium.dev", Some("Sodium Dev")));
        assert!(!is_dev_build("id.sodium.desktop", Some("Sodium")));
        assert!(!is_dev_build("id.sodium.desktop", None));
        assert_eq!(
            app_display_name("id.sodium.dev", Some("Sodium")),
            "Sodium Dev"
        );
        assert_eq!(
            app_display_name("id.sodium.desktop", Some("Sodium")),
            "Sodium"
        );
        assert_eq!(app_display_name("id.sodium.desktop", None), "Sodium");
    }

    #[cfg(unix)]
    #[test]
    fn data_guard_lock_is_shared_between_builds() {
        use super::data_guard_lock_path;
        // Linux shape: identifier folders side by side
        // under one parent, one fixed lock name there.
        let standard = PathBuf::from("/home/user/.local/share/id.sodium.desktop");
        let dev = PathBuf::from("/home/user/.local/share/id.sodium.dev");
        assert_eq!(data_guard_lock_path(&standard), data_guard_lock_path(&dev));
        assert_eq!(
            data_guard_lock_path(&standard),
            Some(PathBuf::from(
                "/home/user/.local/share/sodium-data-guard.lock"
            ))
        );
        // macOS shape: Application Support parent.
        let mac = PathBuf::from(
            "/Users/user/Library/Application Support/id.sodium.dev",
        );
        assert_eq!(
            data_guard_lock_path(&mac),
            Some(PathBuf::from(
                "/Users/user/Library/Application Support/sodium-data-guard.lock"
            ))
        );
        assert_eq!(data_guard_lock_path(&PathBuf::from("/")), None);
    }

    #[test]
    fn installer_package_kind_matches_platform() {
        assert_eq!(installer_extension_for_os("windows"), Some("exe"));
        assert_eq!(installer_extension_for_os("linux"), Some("AppImage"));
        assert_eq!(installer_extension_for_os("macos"), Some("dmg"));
        assert_eq!(installer_extension_for_os("freebsd"), None);
        let exe = PathBuf::from("Sodium_0.20.0_x64-setup.exe");
        let appimage = PathBuf::from("Sodium_0.20.0_amd64.AppImage");
        let dmg = PathBuf::from("Sodium_0.20.0_universal.dmg");
        assert!(installer_path_matches_os("windows", &exe));
        assert!(installer_path_matches_os("linux", &appimage));
        assert!(installer_path_matches_os("macos", &dmg));
        // A package for another platform never installs.
        assert!(!installer_path_matches_os("linux", &exe));
        assert!(!installer_path_matches_os("macos", &appimage));
        assert!(!installer_path_matches_os("windows", &dmg));
        assert!(!installer_path_matches_os(
            "linux",
            &PathBuf::from("Sodium_0.20.0_amd64.deb")
        ));
        assert_eq!(
            linux_install_plan(Some("/home/user/Apps/Sodium.AppImage")),
            LinuxInstallPlan::ReplaceCurrentAppImage
        );
        assert_eq!(linux_install_plan(Some("")), LinuxInstallPlan::ManualFile);
        assert_eq!(linux_install_plan(None), LinuxInstallPlan::ManualFile);
    }

    #[cfg(unix)]
    #[test]
    fn unix_credential_roundtrip_and_wrong_pin() {
        use super::{credential_protect, credential_unprotect, pbkdf2_hmac_sha256};
        // Published PBKDF2-HMAC-SHA256 vectors (RFC 7914).
        let hex = |bytes: &[u8]| {
            bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        assert_eq!(
            hex(&pbkdf2_hmac_sha256(b"password", b"salt", 1)),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            hex(&pbkdf2_hmac_sha256(b"password", b"salt", 2)),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
        let token = [7u8; 32];
        let blob = credential_protect(&token, Some(b"1234")).unwrap();
        assert_eq!(
            credential_unprotect(&blob, Some(b"1234")).unwrap(),
            token.to_vec()
        );
        // Wrong PIN fails the MAC, never returns garbage.
        assert!(credential_unprotect(&blob, Some(b"9999")).is_err());
        // A tampered blob fails too.
        let mut tampered = blob.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(credential_unprotect(&tampered, Some(b"1234")).is_err());
        // No PIN is the biometric blob shape, refused on
        // Unix instead of storing an openable token.
        assert!(credential_protect(&token, None).is_err());
        assert!(credential_unprotect(&blob, None).is_err());
        // Two seals of one token differ: random salt.
        let again = credential_protect(&token, Some(b"1234")).unwrap();
        assert_ne!(blob, again);
    }
}
