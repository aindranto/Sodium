use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::webview::{
    DownloadEvent, NewWindowResponse, PageLoadEvent, PermissionKind, PermissionResponse,
    WebviewBuilder,
};
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl, WindowEvent};

mod autostart;

/// Width of the sidebar rendered by Sodium's own UI (ui/index.html).
const SIDEBAR_W: f64 = 76.0;

/// Height of the top bar rendered by Sodium's own UI (ui/index.html):
/// active service name, zoom controls and the "Hidup bareng" setting.
const TOPBAR_H: f64 = 42.0;
const RIGHT_RAIL_W: f64 = 52.0;

/// Height of the link bar the UI shows above the link popup.
const LINKBAR_H: f64 = 40.0;

/// Label of the link-popup webview. Deliberately not "service-"-prefixed:
/// it is not a service (no eviction, no profile-per-service rules).
const POPUP_LABEL: &str = "link-popup";

/// Label of the webview that renders Sodium's own UI inside the main window.
const UI_LABEL: &str = "ui";

static MAIN_HEARTBEAT_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
static MAIN_HEARTBEAT_STALE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Log tahap startup ke berkas startup.log di folder data
/// aplikasi (%APPDATA%\id.sodium.dev di Windows), append dan
/// flush tiap baris supaya tahap terakhir sebelum hang tetap
/// terbaca. Rotasi kecil: di atas 256 KB berkas lama menjadi
/// startup.log.old, juga saat proses berjalan lama. Isi hanya
/// nama tahap dan durasi; tidak ada isi config, PIN, token,
/// cookie, atau URL. Baris sebelum folder data dikenal
/// ditampung lalu ditulis saat init. Init hanya sesudah
/// data guard diklaim, jadi build lain yang ditolak tidak
/// merotasi atau menulis log proses yang sedang jalan.
/// Symlink/reparse point pada startup.log ditolak: proses
/// same-user lain tidak dapat mengarahkan append log ke
/// berkas lain lewat tautan yang ditanam di folder data.
const STARTUP_LOG_MAX_BYTES: u64 = 256 * 1024;
/// Cap keras baca config.json dari handle terbuka
/// no-follow: config raksasa/rusak atau symlink yang
/// ditanam same-user tidak dimuat tanpa batas dan
/// tidak diikuti ke berkas lain, di jalur load, save,
/// backup, bahasa, mode buka, dan kunci aplikasi.
const CONFIG_MAX_BYTES: u64 = 16 * 1024 * 1024;
struct StartupLogFile {
    file: std::fs::File,
    dir: PathBuf,
    bytes: u64,
}
static STARTUP_LOG: Mutex<Option<StartupLogFile>> = Mutex::new(None);
static STARTUP_LOG_PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
static STARTUP_LOG_ONCE: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
static STARTUP_LOG_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
static STARTUP_LOG_RETRY_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(u64::MAX);
static STARTUP_LOG_READY: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static STARTUP_LOG_DRAIN_SCHEDULED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static STARTUP_LOG_MONO_BASE: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Milidetik monotonik sejak log pertama: throttle retry
/// dan durasi hang tidak bergantung jam dinding Unix
/// (jam mundur/maju atau t_ms=0 sebelum epoch tidak
/// membuat retry langsung lolos atau tertahan selamanya).
fn startup_log_monotonic_ms() -> u64 {
    STARTUP_LOG_MONO_BASE
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as u64
}

/// Retry init paling cepat 5 detik sesudah percobaan
/// terakhir. u64::MAX berarti belum ada percobaan
/// tercatat; kegagalan init mencatat waktunya sendiri
/// sehingga baris ready yang gagal tidak memicu retry
/// seketika di thread yang sama.
fn startup_log_retry_due(last_ms: u64, now_ms: u64) -> bool {
    last_ms == u64::MAX || now_ms.saturating_sub(last_ms) >= 5000
}

fn startup_log_line(stage: &str) -> String {
    format!(
        "sodium startup t_ms={} mono_ms={} stage={}",
        epoch_ms(),
        startup_log_monotonic_ms(),
        stage
    )
}

fn path_is_symlink_or_reparse(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT: junction dan reparse
        // lain tidak selalu terbaca is_symlink.
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

/// Buka berkas tanpa mengikuti symlink/reparse, menutup
/// celah TOCTOU cek-lalu-buka: tautan yang ditanam
/// same-user di antara symlink_metadata dan open tidak
/// diikuti. Unix memakai O_NOFOLLOW, Windows membuka
/// reparse point-nya sendiri lalu handle diverifikasi
/// bukan reparse dan berkas biasa sebelum dipakai.
fn open_no_follow(path: &Path, options: &mut std::fs::OpenOptions) -> std::io::Result<std::fs::File> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0o400000); // O_NOFOLLOW
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0x0100); // O_NOFOLLOW
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "reparse point refused",
            ));
        }
    }
    Ok(file)
}

fn open_append_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    open_no_follow(path, std::fs::OpenOptions::new().create(true).append(true))
}

fn open_truncate_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    // Jangan truncate(true) di open: di Windows open dengan
    // FILE_FLAG_OPEN_REPARSE_POINT + truncate memotong
    // sebelum handle sempat diverifikasi bukan reparse,
    // jadi verifikasi sesudah open terlambat. Buka tulis
    // dulu, verifikasi handle di open_no_follow, baru
    // kosongkan berkas yang terbukti biasa itu.
    let file = open_no_follow(path, std::fs::OpenOptions::new().write(true))?;
    file.set_len(0)?;
    Ok(file)
}

/// Buat berkas baru saja: nama yang sudah ada (berkas,
/// symlink, junction) membuat open gagal, tidak pernah
/// mengikuti tautan yang ditanam sesudah pembersihan.
fn create_new_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    open_no_follow(path, std::fs::OpenOptions::new().create_new(true).write(true))
}

/// Berkas log aman dibuka append: belum ada, atau berkas
/// biasa bukan symlink/reparse. Direktori dan jenis lain
/// ditolak, metadata tautan tidak diikuti.
fn startup_log_path_safe(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.is_file() && !path_is_symlink_or_reparse(path),
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Hapus startup.log.old sebelum rotasi. Di Windows rename
/// gagal bila tujuan sudah ada, jadi .old lama wajib
/// dibersihkan dulu. Symlink .old dihapus tautannya saja,
/// targetnya tidak disentuh. Direktori biasa tidak dihapus.
fn remove_startup_log_old(dir: &Path) -> std::io::Result<()> {
    let old = dir.join("startup.log.old");
    let meta = match std::fs::symlink_metadata(&old) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if meta.is_dir() && !path_is_symlink_or_reparse(&old) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "startup.log.old is a directory",
        ));
    }
    std::fs::remove_file(&old).or_else(|_| std::fs::remove_dir(&old))
}

fn rotate_startup_log_file(dir: &Path) -> std::io::Result<()> {
    let path = dir.join("startup.log");
    if !startup_log_path_safe(&path) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "startup.log is not a regular file",
        ));
    }
    remove_startup_log_old(dir)?;
    std::fs::rename(&path, dir.join("startup.log.old"))
}

fn open_startup_log_file(dir: &Path) -> Option<StartupLogFile> {
    let path = dir.join("startup.log");
    if !startup_log_path_safe(&path) {
        return None;
    }
    // Ukuran dari symlink_metadata: tautan sudah ditolak di
    // atas, jadi angka ini milik berkas log sendiri.
    let existing = std::fs::symlink_metadata(&path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    if existing > STARTUP_LOG_MAX_BYTES {
        // Rotasi gagal (mis. .old terkunci) tidak boleh
        // membuat log tumbuh tanpa batas: potong berkas
        // log sendiri, tahap baru tetap tercatat.
        if rotate_startup_log_file(dir).is_err()
            && open_truncate_no_follow(&path).is_err()
        {
            // Rotasi dan potong sama-sama gagal (terkunci/
            // junction): jangan append tanpa batas ke berkas
            // raksasa. Penulis retry ter-throttle, pending
            // tetap antre urut.
            return None;
        }
    }
    if !startup_log_path_safe(&path) {
        return None;
    }
    let file = open_append_no_follow(&path).ok()?;
    // Metadata dari handle terbuka, bukan path: yang diukur
    // berkas yang benar-benar akan ditulis.
    let bytes = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    Some(StartupLogFile {
        file,
        dir: dir.to_path_buf(),
        bytes,
    })
}

fn startup_log_push_pending(line: String) {
    let mut pending = lock_recover(&STARTUP_LOG_PENDING);
    if pending.len() >= 200 {
        pending.remove(0);
    }
    pending.push(line);
}

fn startup_log_strip_ready(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .filter(|line| !line.ends_with("stage=startup_log_file_ready"))
        .collect()
}

fn startup_log_requeue_front(lines: Vec<String>) {
    // Baris ready batch yang gagal sebelum ready tertulis
    // tidak ikut requeue: transisi berikutnya mengumumkan
    // ready sekali lagi, bukan ready dobel di berkas.
    let lines = startup_log_strip_ready(lines);
    if lines.is_empty() {
        return;
    }
    let mut pending = lock_recover(&STARTUP_LOG_PENDING);
    for line in lines.into_iter().rev() {
        pending.insert(0, line);
    }
    while pending.len() > 200 {
        pending.remove(0);
    }
}

/// Satu thread penulis log saja. Pemanggil startup_log
/// (thread utama handler event, pemegang ops shortcut,
/// setup Tauri, worker plugin yang mungkin hang sesudah
/// log enter) hanya mengantre baris bertimestamp enqueue
/// dan menjadwalkan penulis: tidak ada open/rotate/
/// write/flush/fsync sinkron di pemanggil, tidak ada
/// try-lock slot yang menyerah, urutan baris persis
/// urutan antre, dan baris tidak tercampur penulis lain.
/// Kegagalan open/write (junction, izin, disk) di-retry
/// penulis yang sama ter-throttle monotonik 5 detik
/// selama pending belum kosong; pending tidak hilang
/// menunggu baris log berikutnya untuk memicu retry.
fn schedule_startup_log_flush() {
    if lock_recover(&STARTUP_LOG_DIR).is_none() {
        return;
    }
    // Spawn gagal/panic/open gagal mencatat throttle:
    // watchdog dan baris baru tidak mencoba spawn/open
    // lagi sebelum 5 detik. Watchdog menjadwalkan sesudah
    // throttle lewat walau tidak ada baris baru.
    if !startup_log_retry_due(
        STARTUP_LOG_RETRY_MS.load(std::sync::atomic::Ordering::SeqCst),
        startup_log_monotonic_ms(),
    ) {
        return;
    }
    if STARTUP_LOG_DRAIN_SCHEDULED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if std::thread::Builder::new()
        .name("sodium-startup-log-writer".to_string())
        .spawn(move || {
            // Panic penulis (IO/format) tidak boleh
            // meninggalkan scheduled=true selamanya:
            // pending akan didrain penulis berikutnya
            // sesudah throttle, pemanggil tetap nol IO.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loop {
                let retry = !startup_log_flush_once();
                if lock_recover(&STARTUP_LOG_PENDING).is_empty() {
                    STARTUP_LOG_DRAIN_SCHEDULED.store(false, std::sync::atomic::Ordering::SeqCst);
                    // Baris masuk tepat sesudah cek kosong:
                    // klaim lagi dan lanjut, atau penjadwal
                    // baru sudah mengklaim dan thread ini berhenti.
                    if lock_recover(&STARTUP_LOG_PENDING).is_empty()
                        || STARTUP_LOG_DRAIN_SCHEDULED
                            .swap(true, std::sync::atomic::Ordering::SeqCst)
                    {
                        return;
                    }
                    continue;
                }
                if retry {
                    // Throttle monotonik antar percobaan gagal.
                    while !startup_log_retry_due(
                        STARTUP_LOG_RETRY_MS.load(std::sync::atomic::Ordering::SeqCst),
                        startup_log_monotonic_ms(),
                    ) {
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                }
            }));
            if result.is_err() {
                STARTUP_LOG_DRAIN_SCHEDULED.store(false, std::sync::atomic::Ordering::SeqCst);
                STARTUP_LOG_RETRY_MS.store(
                    startup_log_monotonic_ms(),
                    std::sync::atomic::Ordering::SeqCst,
                );
                // Tanpa tidur di thread panic: throttle di
                // schedule menahan spawn baru, watchdog
                // menjadwalkan lagi sesudah 5 detik.
                schedule_startup_log_flush();
            }
        })
        .is_err()
    {
        // Spawn gagal: scheduled lepas dan throttle
        // tercatat; watchdog heartbeat menjadwalkan lagi
        // sesudah throttle walau tidak ada baris baru.
        STARTUP_LOG_DRAIN_SCHEDULED.store(false, std::sync::atomic::Ordering::SeqCst);
        STARTUP_LOG_RETRY_MS.store(
            startup_log_monotonic_ms(),
            std::sync::atomic::Ordering::SeqCst,
        );
    }
}

/// Tulis satu batch pending di thread penulis. True bila
/// pending terdrain; false bila open/write gagal dan
/// sisa baris kembali ke depan pending urut untuk retry
/// ter-throttle. Baris ready hanya sekali pada transisi
/// belum-ready ke ready, sesudah baris pra-init batch ini
/// dan sebelum baris yang masuk selama batch ditulis.
fn startup_log_flush_once() -> bool {
    use std::io::Write;
    let Some(dir) = lock_recover(&STARTUP_LOG_DIR).clone() else {
        return true;
    };
    let mut slot = lock_recover(&STARTUP_LOG);
    // Throttle open lintas penulis: writer yang keluar
    // saat pending kosong tidak membuat baris berikutnya
    // membuka ulang junction/izin gagal seketika.
    if slot.is_none()
        && !startup_log_retry_due(
            STARTUP_LOG_RETRY_MS.load(std::sync::atomic::Ordering::SeqCst),
            startup_log_monotonic_ms(),
        )
    {
        return false;
    }
    let mut announce_ready = false;
    if slot.is_none() {
        match open_startup_log_file(&dir) {
            Some(log) => {
                *slot = Some(log);
                announce_ready =
                    !STARTUP_LOG_READY.load(std::sync::atomic::Ordering::SeqCst);
            }
            None => {
                STARTUP_LOG_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                STARTUP_LOG_RETRY_MS.store(
                    startup_log_monotonic_ms(),
                    std::sync::atomic::Ordering::SeqCst,
                );
                return false;
            }
        }
    }
    let mut lines: Vec<String> = lock_recover(&STARTUP_LOG_PENDING).drain(..).collect();
    if announce_ready {
        lines.push(startup_log_line("startup_log_file_ready"));
    }
    for (idx, line) in lines.iter().enumerate() {
        // Rotasi saat berjalan di thread penulis: log
        // proses panjang terikat 256 KB + satu baris.
        let needs_rotate = slot
            .as_ref()
            .map(|log| log.bytes > 0 && log.bytes + line.len() as u64 + 1 > STARTUP_LOG_MAX_BYTES)
            .unwrap_or(false);
        if needs_rotate {
            if let Some(log) = slot.take() {
                let log_dir = log.dir.clone();
                drop(log.file);
                let _ = rotate_startup_log_file(&log_dir);
                *slot = open_startup_log_file(&log_dir);
            }
            if slot.is_none() {
                STARTUP_LOG_READY.store(false, std::sync::atomic::Ordering::SeqCst);
                STARTUP_LOG_RETRY_MS.store(
                    startup_log_monotonic_ms(),
                    std::sync::atomic::Ordering::SeqCst,
                );
                drop(slot);
                startup_log_requeue_front(lines[idx..].to_vec());
                return false;
            }
        }
        let mut written = false;
        for attempt in 0..2 {
            if let Some(log) = slot.as_mut() {
                // Satu write_all buffer utuh, tanpa cermin
                // eprintln: konsol/pipe lambat yang memblokir
                // penulis akan menahan seluruh antre log dan
                // watchdog tidak bisa menggantikannya karena
                // scheduled tetap true. Berkas adalah log.
                if log.file.write_all(format!("{line}\n").as_bytes()).is_ok() {
                    log.bytes += line.len() as u64 + 1;
                    written = true;
                    break;
                }
            }
            if attempt == 0 {
                // Tulis gagal: buka ulang sekali no-follow.
                *slot = open_startup_log_file(&dir);
                if slot.is_none() {
                    break;
                }
            }
        }
        if !written {
            *slot = None;
            STARTUP_LOG_READY.store(false, std::sync::atomic::Ordering::SeqCst);
            STARTUP_LOG_RETRY_MS.store(
                startup_log_monotonic_ms(),
                std::sync::atomic::Ordering::SeqCst,
            );
            drop(slot);
            startup_log_requeue_front(lines[idx..].to_vec());
            return false;
        }
    }
    let synced = match slot.as_mut() {
        Some(log) => {
            // fsync di thread penulis saja: disk lambat
            // tidak menahan pemanggil log/ops guard.
            log.file.flush().is_ok() && log.file.sync_data().is_ok()
        }
        None => false,
    };
    if !synced {
        // Baris sudah write_all tetapi belum tentu awet:
        // jangan klaim ready/retry bersih. Baris penanda
        // masuk pending supaya penulis retry flush/fsync
        // ter-throttle walau tidak ada baris baru.
        STARTUP_LOG_READY.store(false, std::sync::atomic::Ordering::SeqCst);
        STARTUP_LOG_RETRY_MS.store(
            startup_log_monotonic_ms(),
            std::sync::atomic::Ordering::SeqCst,
        );
        drop(slot);
        startup_log_push_pending(startup_log_line("startup_log_sync_failed"));
        return false;
    }
    STARTUP_LOG_READY.store(true, std::sync::atomic::Ordering::SeqCst);
    STARTUP_LOG_RETRY_MS.store(u64::MAX, std::sync::atomic::Ordering::SeqCst);
    true
}

fn startup_log_write(line: String) {
    startup_log_push_pending(line);
    schedule_startup_log_flush();
}

/// Init log dari setup Tauri: catat folder data lalu
/// jadwalkan thread penulis. Buka berkas, rotasi, drain
/// pending pra-init, dan fsync tidak menahan setup/
/// jendela bila disk lambat.
fn startup_log_init_async(dir: PathBuf) {
    *lock_recover(&STARTUP_LOG_DIR) = Some(dir);
    schedule_startup_log_flush();
}

/// Tahap sekali per proses untuk event yang berulang
/// (config save, navigasi pertama): log tetap kecil dan
/// tidak memuat URL atau isi config.
fn startup_log_once(stage: &'static str) {
    let fresh = {
        let mut seen = lock_recover(&STARTUP_LOG_ONCE);
        seen.get_or_insert_with(HashSet::new).insert(stage)
    };
    if fresh {
        startup_log(stage);
    }
}

fn startup_log(stage: &str) {
    startup_log_write(startup_log_line(stage));
}

fn startup_stage(stage: &str, started: std::time::Instant) {
    startup_log_write(format!(
        "{} ms={}",
        startup_log_line(stage),
        started.elapsed().as_millis()
    ));
}

#[tauri::command]
fn startup_log_command(stage: String, ms: Option<u64>) {
    // Hanya tahap yang dikenal UI; teks bebas tidak masuk log.
    const STAGES: &[&str] = &[
        "ui_init_enter", "render_first", "render_first_failed",
        "render_after_config", "config_applied",
        "split_gate_enter", "split_gate_done_or_timeout",
        "split_gate_late_done", "yt_script_push_enter",
        "yt_script_push_enabled_done", "yt_script_push_done",
        "yt_script_push_done_or_timeout", "yt_script_push_late_done",
        "restore_start", "restore_done",
        "shell_lite_off", "shell_responsive", "config_apply_done",
        "boot_lock_status_enter", "boot_lock_status_done",
        "boot_lock_status_timeout", "boot_set_locked_enter",
        "boot_set_locked_done", "boot_set_locked_timeout",
        "boot_invoke_stale", "quick_shortcut_apply_timeout",
        "quick_shortcut_worker_buffered", "quick_shortcut_state_stale",
    ];
    if STAGES.contains(&stage.as_str()) {
        match ms {
            Some(ms) if ms <= 600_000 => startup_log_write(format!(
                "{} ms={}",
                startup_log_line(&stage),
                ms
            )),
            _ => startup_log(&stage),
        }
    }
}

fn spawn_main_heartbeat_watchdog() {
    MAIN_HEARTBEAT_MS.store(epoch_ms(), std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(1));
        // Spawn penulis gagal/panic: pending tetap
        // dijadwalkan lagi dari watchdog, tidak menunggu
        // baris log berikutnya yang mungkin tidak datang.
        if !lock_recover(&STARTUP_LOG_PENDING).is_empty() {
            schedule_startup_log_flush();
        }
        let last = MAIN_HEARTBEAT_MS.load(std::sync::atomic::Ordering::SeqCst);
        let stale_ms = epoch_ms().saturating_sub(last);
        if stale_ms > 5000 {
            if !MAIN_HEARTBEAT_STALE.swap(true, std::sync::atomic::Ordering::SeqCst) {
                startup_log_write(format!(
                    "{} stale_ms={}",
                    startup_log_line("main_heartbeat_stale"),
                    stale_ms
                ));
            }
        } else if MAIN_HEARTBEAT_STALE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            startup_log("main_heartbeat_recovered");
        }
    });
}


/// Tulis berkas data atomik lewat .tmp di folder yang sama.
/// .tmp lama dibersihkan lalu dibuat create-new no-follow,
/// jadi tulisan tidak mengikuti tautan same-user ke berkas
/// lain walau tautan ditanam di tengah (TOCTOU). Isi
/// di-fsync sebelum rename mengganti tujuan.
static DATA_FILE_WRITE_LOCK: Mutex<()> = Mutex::new(());

fn write_data_file_atomic(dir: &Path, file_name: &str, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    // Satu penulis atomik dalam proses: config, backup,
    // notifikasi, dan window-state memakai pola .tmp
    // yang sama; dua penulis bersamaan (mis. persist
    // notifikasi debounce dan perintah hapus) tidak
    // boleh saling menghapus .tmp di tengah tulis.
    let _write_guard = lock_recover(&DATA_FILE_WRITE_LOCK);
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{file_name}.tmp"));
    // .tmp lama apa pun dibersihkan dulu (berkas biasa,
    // symlink, junction: tautannya saja yang hilang), lalu
    // dibuat create-new no-follow. Tautan yang ditanam
    // same-user sesudah pembersihan membuat open gagal,
    // bukan diikuti ke berkas lain (TOCTOU tertutup).
    if std::fs::symlink_metadata(&tmp).is_ok() {
        std::fs::remove_file(&tmp).or_else(|_| std::fs::remove_dir(&tmp))?;
    }
    {
        let mut file = create_new_no_follow(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.flush()?;
        // fsync sebelum rename: crash sesudah rename tidak
        // meninggalkan config kosong atau setengah tertulis.
        file.sync_all()?;
    }
    std::fs::rename(&tmp, dir.join(file_name))?;
    // fsync direktori supaya rename-nya sendiri tahan
    // crash; Windows tidak membuka direktori begini,
    // di sana rename + sync_all berkas yang berlaku.
    #[cfg(unix)]
    {
        if let Ok(dir_file) = std::fs::File::open(dir) {
            let _ = dir_file.sync_all();
        }
    }
    Ok(())
}

/// Baca teks pilihan pengguna dengan batas keras dari
/// handle terbuka: metadata path lalu read terpisah dapat
/// ditukar symlink same-user di antaranya dan melewati cap.
fn read_text_capped(path: &Path, max_bytes: u64) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    read_text_capped_handle(file, max_bytes)
}

/// Sama, dari handle yang sudah dibuka no-follow: backup
/// config tidak mengikuti symlink config.json ke berkas
/// lain dan tidak membaca tanpa batas ke memori.
fn read_text_capped_no_follow(path: &Path, max_bytes: u64) -> Result<String, String> {
    let file = open_no_follow(path, std::fs::OpenOptions::new().read(true))
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "file-not-found".to_string()
            } else {
                "file-unreadable".to_string()
            }
        })?;
    read_text_capped_handle(file, max_bytes)
}

/// Keadaan config.json dibedakan tegas: belum ada bukan
/// sama dengan ada tetapi tidak terbaca (terlalu besar,
/// symlink/reparse, izin, JSON rusak, bukan objek).
/// Yang kedua fail-closed di gerbang PIN dan save:
/// PIN tidak boleh hilang dari pandangan lalu shell
/// bebas, dan save tidak boleh menimpa config yang
/// belum terbukti isinya.
enum ConfigRead {
    Missing,
    Text(String),
    Unreadable,
}

fn read_config_state(dir: &Path) -> ConfigRead {
    match read_text_capped_no_follow(&dir.join("config.json"), CONFIG_MAX_BYTES) {
        Ok(text) => {
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(value) if value.is_object() => ConfigRead::Text(text),
                _ => ConfigRead::Unreadable,
            }
        }
        Err(err) if err == "file-not-found" => ConfigRead::Missing,
        Err(_) => ConfigRead::Unreadable,
    }
}

fn parse_config_object(text: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "config-unreadable".to_string())?;
    if value.is_object() {
        Ok(value)
    } else {
        Err("config-unreadable".to_string())
    }
}

/// Baca config.json di folder data dengan cap dan
/// no-follow. None berarti tidak ada, terlalu besar,
/// symlink/reparse, atau tidak terbaca: pemanggil
/// memakai bawaan aman, bukan isi berkas lain.
fn read_config_text(dir: &Path) -> Option<String> {
    read_text_capped_no_follow(&dir.join("config.json"), CONFIG_MAX_BYTES).ok()
}

fn read_text_capped_handle(file: std::fs::File, max_bytes: u64) -> Result<String, String> {
    use std::io::Read;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if size > max_bytes {
        return Err("file-too-large".to_string());
    }
    let mut text = String::new();
    file.take(max_bytes + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > max_bytes {
        return Err("file-too-large".to_string());
    }
    Ok(text)
}

/// Bahasa aktif untuk teks Rust (v0.23.0). Frontend yang
/// menyelesaikan auto/id/en; Rust hanya menerima id atau en.
fn lang_is_en(state: &AppState) -> bool {
    state.language.lock().unwrap().as_str() == "en"
}
fn pick<'a>(en: bool, id_text: &'a str, en_text: &'a str) -> &'a str {
    if en { en_text } else { id_text }
}
/// Terjemahkan pesan galat Rust yang dikenal ke bahasa aktif.
/// Pesan sistem dari OS diteruskan apa adanya.
fn localize_rust_error(en: bool, msg: String) -> String {
    if !en {
        return msg;
    }
    let mapped = match msg.as_str() {
        "PIN harus 4–6 digit angka." => "PIN must be 4–6 digits.",
        "PIN baru harus 4–6 digit angka." => "New PIN must be 4–6 digits.",
        "PIN sudah diatur — pakai Ganti PIN." => "PIN is already set. Use Change PIN.",
        "DPAPI hanya tersedia di Windows." => "DPAPI is only available on Windows.",
        "RNG sistem hanya tersedia di Windows." => "System RNG is only available on Windows.",
        "Hash installer tidak valid. Periksa pembaruan lagi, lalu unduh ulang installernya." => "Installer hash is not valid. Check for updates again, then download the installer again.",
        "Ukuran installer tidak wajar. Periksa pembaruan lagi, lalu unduh ulang installernya." => "Installer size is not plausible. Check for updates again, then download the installer again.",
        "Versi installer tidak dikenal. Periksa pembaruan lagi, lalu unduh ulang installernya." => "Installer version is not recognised. Check for updates again, then download the installer again.",
        "Versi installer tidak lebih baru dari Sodium yang berjalan. Periksa pembaruan lagi." => "Installer version is not newer than the running Sodium. Check for updates again.",
        "file terlalu besar untuk di-hash (maks 1 GiB)" => "file too large to hash (maximum 1 GiB)",
        "kombinasi tidak valid" => "invalid combination",
        _ => return msg,
    };
    mapped.to_string()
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
    /// Quick-switcher shortcut combo text (v0.19.10 gabungan):
    /// "Alt+Space" default, "Ctrl+Shift+K" style, or "off".
    /// Pushed by the UI from config; the global-shortcut
    /// handler compares against this, never a fixed combo.
    quick_shortcut: Mutex<String>,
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
    /// Bahasa aktif UI (v0.23.0): "id" atau "en", didorong UI
    /// lewat set_app_language sesudah pilihan auto/id/en
    /// diselesaikan di frontend. Kosong berarti Indonesia.
    /// Tray, dialog file, dan pesan sistem mengikuti nilai ini.
    language: Mutex<String>,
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
    /// Gerbang boot selesai dilaporkan UI (initLockGate).
    /// Mulai false: switch layanan dan popup ditolak Rust
    /// selama status PIN belum selesai diperiksa, walau UI
    /// entah bagaimana bisa diklik. set_app_locked dari
    /// gerbang boot (terkunci atau tidak) yang menyalakannya.
    boot_gate_done: Mutex<bool>,
    /// Generasi invoke gerbang boot tertinggi yang sudah
    /// diterapkan Rust. Invoke boot timeout di UI dapat
    /// mendarat terlambat sesudah retry keputusan
    /// berlawanan; generasi lebih tua ditolak atomik
    /// dengan flip gerbang, jadi invoke basi tidak
    /// membebaskan gerbang di bawah layar kunci dan
    /// tidak mengunci Rust di bawah shell bebas.
    boot_invoke_gen: Mutex<u64>,
    /// P1 forgot-PIN permit. Memory only, one use, granted
    /// only by lock_forgot_hello_verify from the lock screen.
    /// Holds the grant instant: it expires after
    /// LOCK_RESET_PERMIT_TTL, and lock_reset_pin takes it
    /// atomically (Option::take) so concurrent resets cannot
    /// both spend it. Cleared on lock, success, write
    /// failure, and process exit. Cancelling the form in the
    /// UI does not touch it.
    lock_reset_permit: Mutex<Option<Instant>>,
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
    /// Burst resize jendela dalam satu mutex protokol:
    /// generasi, preview, final, active, dan worker berubah
    /// atomik bersama. Atomik lepas punya race event terakhir
    /// masuk di antara cek generasi worker dan worker mati,
    /// sehingga layout final generasi baru hilang.
    resize_state: Mutex<ResizeState>,
    /// Pemilik tunggal semua pass layout. Mutex ini hanya
    /// menjaga klaim, generasi, dan permintaan trailing;
    /// mutex tidak pernah ditahan saat set_bounds, show,
    /// hide, emit, atau panggilan WebView2 lain berjalan.
    /// Handler yang datang saat pass berjalan menggabung
    /// permintaannya ke trailing dan langsung kembali,
    /// jadi thread utama tidak menunggu worker yang
    /// mungkin menunggu thread utama.
    layout_owner: Mutex<LayoutOwnerState>,
    /// Sinyal generasi layout selesai untuk worker yang
    /// memang harus menjaga urutan sesudah layout, misalnya
    /// final resize dan akhir drag. Handler thread utama
    /// tidak menunggu sinyal ini.
    layout_done: std::sync::Condvar,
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
    /// True while the notification reading preview owns
    /// the window: panes park off-screen at final size,
    /// like a modal, so a click outside the preview lands
    /// on the UI scrim and never reaches a service page.
    /// Separate from services_parked so closing the
    /// preview cannot unpark panes under a modal, and a
    /// modal closing cannot unpark them under the preview.
    preview_parked: Mutex<bool>,
    /// True from the moment the UI starts opening the
    /// reading preview, before the park invoke lands.
    /// The park runs through a UI queue, so a link popup
    /// invoke could otherwise overtake it, open, and make
    /// Rust refuse the park while the UI still showed the
    /// preview under the native popup. Intent blocks the
    /// popup gate from the first moment; the park itself
    /// still has to land before the preview shows.
    preview_intent: Mutex<bool>,
    /// Generasi intent/parkir preview terakhir yang
    /// diterima. UI menaikkan generasi tiap arm dan tiap
    /// disarm/close, dan semua invoke preview berjalan
    /// serial lewat satu antre UI. Token ini pertahanan
    /// kedua: intent atau parkir generasi lama yang
    /// entah bagaimana mendarat sesudah unpark generasi
    /// baru ditolak, jadi pane tidak pernah terdampar
    /// parkir sesudah switch, drawer tutup, modal,
    /// kunci, atau Senyap melepas arm. Generasi tidak
    /// pernah mundur, termasuk saat kunci membersihkan
    /// intent dan parkir.
    preview_gen: Mutex<u64>,
    /// Mutex gerbang visibilitas dan fokus: keputusan
    /// show/hide satu webview, cek gerbang + set_focus
    /// layanan, dan flip flag kunci/modal/popup berjalan
    /// atomik terhadap satu sama lain. Tanpa ini pass lama
    /// dapat membaca gerbang terbuka lalu show sesudah
    /// kunci naik, dan switch dapat mencuri fokus PIN ke
    /// layanan tersembunyi. Mutex ditahan per webview
    /// selama bounds/show/hide, atau selama cek, flip, dan
    /// satu set_focus; tidak pernah selama seluruh pass,
    /// hide massal, atau menunggu generasi layout.
    focus_gate: Mutex<()>,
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
    /// Shared strip width for both drawers (panel geser):
    /// last resize wins for notifications and downloads.
    /// Clamped 280..=360, 360 is the pre-feature maximum.
    drawer_w: Mutex<f64>,
    drawer_dragging: std::sync::atomic::AtomicBool,
    /// Lebar saat drag panel mulai, untuk Esc/pointercancel.
    drawer_drag_start_w: Mutex<f64>,
    /// Diisi drawer_drag_stop(cancel=true); thread polling
    /// mengembalikan lebar awal sebelum layout penuh akhir.
    drawer_drag_cancel: std::sync::atomic::AtomicBool,
    /// Sidebar rail width pushed by the UI (v0.19.10): 60 in the
    /// Sangat kecil icon mode, 76 otherwise. Zero (Default) reads
    /// as 76 through sidebar_w().
    sidebar_w: Mutex<f64>,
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
    /// Bawaan mode buka jendela yang diputuskan saat setup,
    /// sebelum UI sempat membuat config: pengguna lama
    /// "remember", instalasi baru "center". Pilihan eksplisit
    /// di config selalu menang atas bawaan ini.
    open_mode_default: Mutex<String>,
    /// Satu worker layout sesudah fokus kembali, supaya jalur
    /// show dari tray/taskbar tidak menunggu layout webview.
    focus_layout_worker: std::sync::atomic::AtomicBool,
    /// Generasi permintaan layout fokus. Worker wajib
    /// menyusul generasi yang masuk selama ia tidur atau
    /// layout, jadi wakeup fokus tidak hilang.
    focus_layout_gen: std::sync::atomic::AtomicU64,
    /// Keadaan fokus terakhir yang diminta handler event
    /// untuk shortcut fokus. Setup mendaftarkan shortcut
    /// dan menandai true, jadi Focused(true) pertama
    /// sesudah setup dilewati: register plugin memblokir
    /// menunggu thread utama, dan handler event adalah
    /// thread utama itu sendiri.
    focus_shortcut_desired: Mutex<bool>,
    /// Satu worker register/unregister shortcut fokus.
    /// Panggilan plugin dari worker mengantre ke thread
    /// utama dan menunggu di worker, bukan di handler.
    focus_shortcut_worker: std::sync::atomic::AtomicBool,
    /// Generasi permintaan shortcut fokus; worker wajib
    /// menyusul keadaan terakhir yang masuk selama ia
    /// menunggu thread utama.
    focus_shortcut_gen: std::sync::atomic::AtomicU64,
    /// Keadaan shortcut fokus yang benar-benar diterapkan
    /// plugin. None berarti register/unregister terakhir
    /// gagal sesudah retry: Focused berikutnya tidak
    /// dilewati walau desired sama, ia mencoba lagi.
    focus_shortcut_applied: Mutex<Option<bool>>,
    /// Serialisasi panggilan plugin register/unregister
    /// antara worker fokus dan command set_quick_shortcut:
    /// keduanya tidak boleh menyela di tengah swap combo,
    /// dan keadaan applied selalu cocok dengan combo yang
    /// benar benar terdaftar.
    focus_shortcut_ops: Mutex<()>,
    /// Urutan permintaan set_quick_shortcut dari UI.
    /// Invoke yang timeout di UI dapat mendarat terlambat
    /// sesudah permintaan lebih baru: seq yang lebih tua
    /// dari yang sudah diklaim ditolak sebelum menyentuh
    /// plugin, jadi combo basi tidak menimpa combo baru.
    quick_shortcut_seq: Mutex<u64>,
    /// True once a graceful shutdown has begun: further exit
    /// requests are no longer intercepted, so the exit scheduled by
    /// begin_graceful_shutdown can actually proceed.
    shutting_down: std::sync::atomic::AtomicBool,
    /// True while a restart request waits for the graceful
    /// shutdown flush. Claimed once by
    /// restart_app, consumed once by the shutdown thread, which
    /// then restarts into a new process instead of exiting.
    /// Tray quit clears it, so quitting stays quitting.
    restart_pending: std::sync::atomic::AtomicBool,
    /// The active YouTube adblock script: the newest copy the UI
    /// downloaded from the repo, or the bundled fallback. Injected
    /// into YouTube service webviews when they are created.
    adblock_script: Mutex<String>,
    /// Whether the YouTube adblock is switched on (UI setting,
    /// pushed to Rust at startup and whenever the switch flips).
    /// This is the extra YouTube script only.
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

/// Whether a progress report should arm the stuck-download
/// guard (v0.19.8): full bytes with a known total, or any
/// bytes with an unknown total (no Content-Length). The
/// unknown-total watcher never settles on silence alone; it
/// needs the exclusive-file proof below.
fn download_guard_should_arm(
    in_progress: bool,
    received: i64,
    total: i64,
    already_armed: bool,
) -> bool {
    in_progress
        && !already_armed
        && ((total > 0 && received >= total) || (total <= 0 && received > 0))
}

/// One guard observation, carried between checks so the
/// settle decision compares two readings, never one.
#[derive(Clone, Copy)]
struct DownloadGuardSnapshot {
    received: i64,
    total: i64,
    file_size: Option<i64>,
    mtime_ms: Option<i64>,
    exclusive: bool,
    temp_present: bool,
}

/// Unknown-total settle decision, pure for unit tests.
/// Silence is not proof: a slow network, a paused server
/// or an antivirus scan can all hold bytes still. Settle
/// only when two checks agree on received bytes, file size
/// equals received, mtime is unchanged, no temporary
/// sibling file remains, and the file opened exclusively
/// (share_mode 0) both times, which means the writer has
/// closed its handle. Pause/cancel/interrupted read as
/// not-in-progress and never settle here.
#[allow(clippy::too_many_arguments)]
fn download_unknown_total_decision(
    in_progress: bool,
    total: i64,
    received: i64,
    prev_received: i64,
    file_size: Option<i64>,
    prev_file_size: Option<i64>,
    mtime_ms: Option<i64>,
    prev_mtime_ms: Option<i64>,
    exclusive: bool,
    prev_exclusive: bool,
    temp_present: bool,
    already_settled: bool,
) -> bool {
    !already_settled
        && in_progress
        && total <= 0
        && received > 0
        && received == prev_received
        && file_size == Some(received)
        && prev_file_size == Some(received)
        && mtime_ms.is_some()
        && mtime_ms == prev_mtime_ms
        && exclusive
        && prev_exclusive
        && !temp_present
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

/// Final settle gate, pure for unit tests: the State
/// re-read immediately before settling must still read
/// IN_PROGRESS (guard proof) or COMPLETED (real signal).
/// Paused, cancelled and interrupted all read as neither
/// and abort the settle, so a pause/cancel landing while
/// the guard checked the file can never settle a partial
/// download as completed.
fn download_settle_allows(in_progress: bool, completed: bool) -> bool {
    in_progress || completed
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

/// Bounds for a service webview: right of the sidebar, below the top
/// bar.
/// Current rail width: only the two widths the UI offers, so a
/// stray value can never strand the service area off the rail.
fn sidebar_w(state: &AppState) -> f64 {
    let w = *lock_recover(&state.sidebar_w);
    if (w - 60.0).abs() < 0.5 {
        60.0
    } else if (w - 184.0).abs() < 0.5 {
        184.0
    } else {
        SIDEBAR_W
    }
}

fn service_bounds(window: &tauri::Window, rail_w: f64) -> (LogicalPosition<f64>, LogicalSize<f64>) {
    let size = logical_inner_size(window);
    let w = size.width.max(rail_w + 100.0);
    let h = size.height.max(TOPBAR_H + 100.0);
    (
        LogicalPosition::new(rail_w, TOPBAR_H),
        LogicalSize::new((w - rail_w - RIGHT_RAIL_W).max(0.0), h - TOPBAR_H),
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
    fn close_to(&self, other: &PaneRect) -> bool {
        (self.x - other.x).abs() <= 0.5
            && (self.y - other.y).abs() <= 0.5
            && (self.w - other.w).abs() <= 0.5
            && (self.h - other.h).abs() <= 0.5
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

/// Kunci yang pulih dari poison: panic satu pass tidak
/// boleh membuat handler berikutnya ikut panic di thread
/// utama hanya karena mutex pernah dipegang saat panic.
fn lock_recover<'a, T>(mutex: &'a Mutex<T>) -> std::sync::MutexGuard<'a, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Try-lock yang memulihkan poison seperti lock_recover:
/// penunggu ops shortcut dapat memeriksa apakah ia sudah
/// digantikan seq/generasi lebih baru selagi plugin hang
/// memegang ops, lalu pergi sebagai stale tanpa menumpuk
/// thread blocking untuk permintaan yang sudah kalah.
fn try_lock_recover<'a, T>(
    mutex: &'a Mutex<T>,
) -> Option<std::sync::MutexGuard<'a, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => {
            Some(poisoned.into_inner())
        }
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// Gerbang visibilitas layanan pada satu saat: kunci atau
/// popup menyembunyikan semua, modal memarkir pane.
/// Dibaca ulang tepat sebelum tiap show atau hide di pass
/// layout, karena flag dapat naik di tengah pass lama.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct VisibilityGate {
    blocked: bool,
    park_blocked: bool,
    /// Kunci atau modal mentah: popup link tidak boleh
    /// tampil selama salah satunya naik, walau blocked
    /// sudah true karena popup sendiri. Tanpa field ini
    /// perubahan kunci di bawah popup tidak terlihat
    /// sebagai perubahan gerbang dan trailing tidak jalan.
    popup_blocked: bool,
    link_open: bool,
}

fn visibility_gate(state: &AppState) -> VisibilityGate {
    // Kunci dan gerbang boot adalah gerbang itu sendiri,
    // bukan hanya flag services_hidden: unlock yang timeout
    // sesudah services_hidden terbalik false tidak boleh
    // membuat trailing pass menampilkan pane di atas layar
    // kunci, dan pane tidak tampil sebelum status PIN boot
    // terbukti. UI mengunci lagi di catch unlock; gerbang
    // ini menutup jeda sebelum catch itu mendarat.
    let lock_blocked = *lock_recover(&state.app_locked)
        || !*lock_recover(&state.boot_gate_done);
    let services_hidden = *lock_recover(&state.services_hidden) || lock_blocked;
    let link_open = *lock_recover(&state.link_open);
    let services_parked = *lock_recover(&state.services_parked);
    let preview_parked = *lock_recover(&state.preview_parked);
    let preview_intent = *lock_recover(&state.preview_intent);
    VisibilityGate {
        blocked: services_hidden || link_open,
        // Intent preview ikut memarkir: sejak intent
        // mendarat, pass layout mana pun wajib menaruh pane
        // di luar layar, bukan mengembalikannya ke layar
        // selama parkir efektif masih antre di UI. Tanpa
        // ini jeda intent-ke-parkir adalah celah klik
        // native ke halaman layanan.
        park_blocked: modal_park_active(
            services_hidden,
            link_open,
            services_parked || preview_parked || preview_intent,
        ),
        popup_blocked: services_hidden || services_parked || preview_parked || preview_intent,
        link_open,
    }
}

/// Keputusan tampil satu webview layanan dari gerbang
/// terbaru. Pane hanya tampil di layar bila tidak ada
/// kunci, popup, atau modal. Layanan parkir tetap tampil
/// di luar layar selama modal, tetapi tidak pernah tampil
/// selama kunci atau popup.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ShowDecision {
    OnScreen,
    ParkedShown,
    Hidden,
}

fn show_decision(gate: VisibilityGate, is_pane: bool) -> ShowDecision {
    if gate.blocked {
        ShowDecision::Hidden
    } else if is_pane && gate.park_blocked {
        ShowDecision::ParkedShown
    } else if is_pane {
        ShowDecision::OnScreen
    } else {
        ShowDecision::ParkedShown
    }
}

/// Parkir preview efektif hanya bila diminta dan tidak
/// ada kunci atau popup tautan. UI wajib menerima nilai
/// ini: parkir yang ditolak tidak boleh tetap menampilkan
/// preview, karena klik luar akan mendarat di halaman
/// layanan atau popup native, bukan di scrim UI.
fn preview_park_effective(parked: bool, services_hidden: bool, link_open: bool) -> bool {
    parked && !services_hidden && !link_open
}

/// Operasi preview hanya boleh jalan bila generasinya
/// tidak lebih tua dari generasi terakhir yang diterima:
/// disarm/close menaikkan generasi, jadi intent terbang
/// dari arm lama tidak dapat memarkir pane sesudah
/// unpark-nya sendiri mendarat.
fn preview_gen_fresh(gen: u64, stored: u64) -> bool {
    gen >= stored
}

/// Popup link hanya tampil bila memang terbuka dan tidak
/// ada kunci atau modal. Keputusan ini milik pass layout
/// pemilik: perintah unlock, unpark, dan open popup tidak
/// lagi show popup sendiri di luar pemilik, jadi show
/// tidak dapat mendarat sesudah kunci atau modal naik.
fn popup_showable(gate: VisibilityGate) -> bool {
    gate.link_open && !gate.popup_blocked
}

/// Fokus layanan hanya bila pane benar-benar di layar.
/// Switch atau focus_active saat kunci, popup, atau modal
/// tidak boleh mencuri fokus PIN atau panel modal.
fn service_focus_allowed(gate: VisibilityGate) -> bool {
    !gate.blocked && !gate.park_blocked
}

/// Beri fokus OS ke layanan hanya bila gerbang terbaru
/// mengizinkan tepat sebelum set_focus, atomik terhadap
/// transisi kunci, modal, dan popup. Transisi yang naik
/// sesudah grant ini wajib mengembalikan fokus ke UI
/// (lihat transition_focus_gate), jadi fokus lama tidak
/// pernah mendarat sesudah PIN atau panel fokus.
fn grant_service_focus<F: FnOnce(), G: FnOnce()>(
    state: &AppState,
    set_focus: F,
    refocus_ui: G,
) -> bool {
    // Keputusan di bawah kunci, set_focus WebView2 di luar
    // kunci: operasi itu dapat menunggu thread utama, dan
    // thread utama tidak boleh menunggu focus_gate yang
    // dipegang worker (siklus deadlock Aurum). Gerbang
    // dicek ulang sesudahnya; bila kunci/modal/popup naik
    // di tengah, fokus dikembalikan ke UI sekarang juga.
    let allowed = with_gate_lock(state, || service_focus_allowed(visibility_gate(state)));
    if !allowed {
        return false;
    }
    set_focus();
    if !service_focus_allowed(visibility_gate(state)) {
        refocus_ui();
        return false;
    }
    true
}

/// Flip flag gerbang atomik terhadap grant fokus layanan.
/// Closure flip flag dan, saat gerbang naik, mengembalikan
/// fokus OS ke webview UI supaya DOM fokus PIN atau panel
/// benar-benar menerima ketikan. Fokus layanan tertunda
/// yang datang sesudah flip membaca gerbang tertutup dan
/// batal; yang sedang berjalan selesai dulu, lalu flip
/// dan fokus UI ini menang terakhir.
fn transition_focus_gate<T, F: FnOnce() -> T>(state: &AppState, flip: F) -> T {
    let _guard = lock_recover(&state.focus_gate);
    flip()
}

/// Jalankan keputusan show/hide satu webview atomik
/// terhadap flip gerbang: gerbang yang dibaca di dalam
/// closure adalah gerbang yang berlaku saat show atau
/// hide mendarat, tidak ada celah keputusan basi.
fn with_gate_lock<T, F: FnOnce() -> T>(state: &AppState, apply: F) -> T {
    let _guard = lock_recover(&state.focus_gate);
    apply()
}

/// Switch/popup hanya sesudah gerbang boot selesai dan
/// aplikasi tidak terkunci. Fail-closed di Rust, bukan
/// hanya inert di UI.
fn boot_gate_open(state: &AppState) -> bool {
    *lock_recover(&state.boot_gate_done) && !*lock_recover(&state.app_locked)
}

/// Klaim generasi invoke boot: generasi lebih tua dari
/// yang sudah diterapkan adalah invoke basi (timeout UI
/// yang mendarat sesudah retry) dan ditolak. Generasi
/// sama adalah invoke berikutnya percobaan yang sama
/// (set_app_locked lalu bukti hide). None adalah invoke
/// non-boot (lock/unlock sesudah gerbang) dan selalu
/// diterima. Pemanggil yang membalik flag gerbang wajib
/// mengklaim di dalam transition_focus_gate yang sama
/// dengan flip-nya: klaim dan flip atomik, jadi urutan
/// eksekusi thread pool tidak dapat membalik keputusan
/// generasi tertinggi.
fn claim_boot_gen(state: &AppState, boot_gen: Option<u64>) -> bool {
    let Some(gen) = boot_gen else { return true };
    let mut highest = lock_recover(&state.boot_invoke_gen);
    if gen < *highest {
        return false;
    }
    *highest = gen;
    true
}

fn focus_ui_webview(app: &tauri::AppHandle) -> bool {
    // Hasil fokus dilaporkan, bukan ditelan: jalur kunci
    // mengklaim ketikan masuk PIN hanya sesudah fokus OS
    // terbukti pindah ke webview UI.
    match app.get_webview(UI_LABEL) {
        Some(wv) => wv.set_focus().is_ok(),
        None => false,
    }
}

/// Rect pane yang disembunyikan gerbang: keluar layar
/// pada ukuran akhir, bukan rect layar dengan visible
/// false. Show liar apa pun sesudahnya tidak dapat
/// menampilkan pane di atas kunci, popup, atau modal;
/// restore adalah pindah posisi saja, tanpa reflow.
fn hidden_pane_rect(rect: PaneRect) -> PaneRect {
    PaneRect { x: PARK_POS, y: PARK_POS, w: rect.w, h: rect.h }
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

/// Width of a right-side drawer (v0.11.1 for the
/// notification drawer; shared with the downloads drawer
/// since v0.14.0): mirrors the CSS drawer width, computed from the window's logical
/// inner width (the UI webview spans the whole window, so
/// its 100vw is the inner width). The layout pass shrinks
/// the active service by exactly this much while a drawer
/// is open, so the HTML drawer and the native service never
/// overlap.
const DRAWER_W_MIN: f64 = 280.0;
const DRAWER_W_MAX: f64 = 360.0;
fn clamp_drawer_width(w: f64) -> f64 {
    if w.is_finite() { w.clamp(DRAWER_W_MIN, DRAWER_W_MAX) } else { DRAWER_W_MAX }
}
/// Lebar drag berikutnya dari posisi kursor. Dibulatkan ke
/// piksel logis utuh dan None bila sama dengan lebar kini,
/// jadi polling tidak memicu layout untuk gerakan subpiksel
/// atau kursor diam. Polling membaca posisi terbaru saja:
/// tidak ada antrean lebar lama yang harus dikejar.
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

/// Jenis permintaan layout. Semua jalur masuk ke pemilik
/// yang sama: resize preview dan final, drawer, split,
/// gate, fokus, modal, kunci, popup, dan switch layanan.
/// Tidak ada handler yang menjalankan pass sendiri di luar
/// antrean ini.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LayoutRequest {
    WindowFull,
    WindowPreview,
    ServicesFull,
    ServicesPreview,
}

impl LayoutRequest {
    /// Gabung dua permintaan trailing. Pass yang lebih kuat
    /// menang, jadi preview tidak pernah menelan final dan
    /// permintaan layanan penuh tidak hilang di belakang
    /// preview jendela. Hasil gabungan tetap membaca
    /// keadaan terbaru saat trailing dijalankan.
    fn merged(self, other: LayoutRequest) -> LayoutRequest {
        use LayoutRequest::*;
        match (self, other) {
            (WindowFull, _) | (_, WindowFull) => WindowFull,
            (WindowPreview, ServicesFull) | (ServicesFull, WindowPreview) => WindowFull,
            (WindowPreview, _) | (_, WindowPreview) => WindowPreview,
            (ServicesFull, _) | (_, ServicesFull) => ServicesFull,
            _ => ServicesPreview,
        }
    }
}

/// Protokol pemilik layout dalam satu mutex pendek.
/// `running` adalah klaim pemilik, bukan lock yang ditahan
/// selama pass. Permintaan yang datang selama pass berjalan
/// naikkan generasi dan gabung ke `pending`; pemilik wajib
/// menjalankan trailing itu sebelum melepas klaim. Dengan
/// begitu pass lama tidak dapat mendarat sesudah pass baru,
/// dan perubahan modal, kunci, drawer, split, gate, atau
/// fokus di tengah pass selalu disusul pass yang membaca
/// keadaan terbaru.
#[derive(Default)]
struct LayoutOwnerState {
    requested_gen: u64,
    applied_gen: u64,
    /// Generasi yang pass-nya sudah selesai diproses,
    /// termasuk pass degenerate yang dilewati dan pass
    /// yang panic. Waiter menunggu ini, bukan applied,
    /// supaya ia tidak menggantung dan tidak mengira
    /// layout degenerate benar-benar diterapkan.
    settled_gen: u64,
    running: bool,
    owner_thread: Option<std::thread::ThreadId>,
    pending: Option<(u64, LayoutRequest)>,
}

impl LayoutOwnerState {
    /// Daftarkan permintaan. True berarti pemanggil menjadi
    /// pemilik dan wajib menjalankan loop pass. False berarti
    /// permintaan sudah digabung ke trailing pemilik lain,
    /// termasuk permintaan reentrant dari callback selama
    /// pemilik yang sama sedang di dalam WebView2.
    fn request(
        &mut self,
        request: LayoutRequest,
        thread: std::thread::ThreadId,
    ) -> (u64, bool) {
        self.requested_gen += 1;
        let gen = self.requested_gen;
        if self.running {
            self.pending = Some(match self.pending {
                Some((_, queued)) => (gen, queued.merged(request)),
                None => (gen, request),
            });
            (gen, false)
        } else {
            self.running = true;
            self.owner_thread = Some(thread);
            (gen, true)
        }
    }

    /// Satu pass selesai. Kembalikan trailing berikutnya
    /// bila ada; klaim tetap milik thread yang sama. Tanpa
    /// trailing, klaim dilepas atomik bersama generasi
    /// selesai, jadi permintaan berikutnya menjadi pemilik
    /// baru dan tidak ada generasi yang hilang di celah.
    fn finish(&mut self, gen: u64, applied: bool) -> Option<(u64, LayoutRequest)> {
        if applied {
            self.applied_gen = self.applied_gen.max(gen);
        }
        self.settled_gen = self.settled_gen.max(gen);
        match self.pending.take() {
            Some(next) => Some(next),
            None => {
                self.running = false;
                self.owner_thread = None;
                None
            }
        }
    }
}

/// Jalankan satu pass pemilik. Fungsi ini hanya dipanggil
/// dari loop request_layout. Semua set_bounds, show, hide,
/// dan schedule gate di sini berjalan tanpa mutex pemilik,
/// tanpa mutex resize, dan tanpa mutex keadaan layout.
fn run_layout_pass(
    app: &tauri::AppHandle,
    state: &AppState,
    window: &tauri::Window,
    request: LayoutRequest,
) -> bool {
    if layout_is_degenerate(window) {
        return false;
    }
    match request {
        LayoutRequest::WindowFull | LayoutRequest::WindowPreview => {
            let (ui_pos, ui_size) = full_bounds(window);
            if let Some(wv) = app.get_webview(UI_LABEL) {
                set_bounds_logical(&wv, ui_pos, ui_size);
            }
            layout_services_pass(
                app,
                state,
                window,
                request == LayoutRequest::WindowPreview,
            );
            if request == LayoutRequest::WindowFull {
                schedule_gate_check(app);
            }
        }
        LayoutRequest::ServicesFull => {
            layout_services_pass(app, state, window, false);
        }
        LayoutRequest::ServicesPreview => {
            layout_services_pass(app, state, window, true);
        }
    }
    true
}

fn lock_layout_owner(
    state: &AppState,
) -> std::sync::MutexGuard<'_, LayoutOwnerState> {
    state
        .layout_owner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Pintu tunggal layout berseri. Pemanggil pertama menjadi
/// pemilik dan menjalankan pass-nya sendiri, lalu trailing
/// apa pun yang masuk selama pass itu. Pemanggil lain tidak
/// menunggu: permintaannya digabung, generasi trailing
/// tetap, dan pemilik yang berjalan menyusulnya. Ini yang
/// mencegah deadlock thread utama melawan worker resize,
/// drawer, split, gate, atau fokus yang set_bounds-nya
/// mungkin menunggu thread utama.
fn request_layout(
    app: &tauri::AppHandle,
    state: &AppState,
    window: &tauri::Window,
    request: LayoutRequest,
) -> u64 {
    let (mut gen, owner) =
        lock_layout_owner(state).request(request, std::thread::current().id());
    if !owner {
        return gen;
    }
    let mut next = Some((gen, request));
    while let Some((pass_gen, pass_request)) = next {
        gen = pass_gen;
        // Jendela dibaca ulang tiap pass: trailing memakai
        // geometri dan keadaan terbaru, bukan salinan basi
        // dari saat permintaan pertama masuk.
        // Panic satu pass tidak boleh mengunci klaim selamanya
        // atau menelan trailing modal dan kunci. Seluruh isi
        // iterasi, termasuk klon jendela, di dalam catch:
        // finish selalu jalan, klaim selalu lepas atau lanjut
        // ke trailing, dan waiter selalu dibangunkan.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let pass_window = lock_recover(&state.main_window)
                .clone()
                .unwrap_or_else(|| window.clone());
            run_layout_pass(app, state, &pass_window, pass_request)
        }));
        let applied = match result {
            Ok(applied) => applied,
            Err(_) => {
                startup_log("layout_pass_panicked");
                false
            }
        };
        next = lock_layout_owner(state).finish(pass_gen, applied);
        state.layout_done.notify_all();
    }
    gen
}

/// Tunggu generasi layout benar-benar selesai. Hanya untuk
/// worker dan perintah async yang urutan sesudah layout
/// memang harus dijaga. Jangan panggil dari handler thread
/// utama: pemilik worker dapat menunggu thread utama di
/// dalam WebView2. Pemilik yang meminta dari callback
/// reentrant juga tidak menunggu, karena trailing-nya
/// berjalan sesudah pass kini kembali.
/// True hanya bila generasi benar-benar settled. Timeout
/// BUKAN sukses: pemanggil gerbang (kunci, modal, preview,
/// popup) wajib fail-closed, bukan menampilkan layar atau
/// membuka parkir seolah layout sudah mendarat.
fn wait_layout_applied(state: &AppState, gen: u64) -> bool {
    wait_layout_applied_timeout(state, gen, Duration::from_secs(5))
}

fn wait_layout_applied_timeout(state: &AppState, gen: u64, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let mut owner = lock_layout_owner(state);
    if owner.owner_thread == Some(std::thread::current().id()) {
        return owner.settled_gen >= gen;
    }
    while owner.settled_gen < gen {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
startup_log("layout_wait_timeout");
            return false;
        };
        let (next, timed_out) = state
            .layout_done
            .wait_timeout(owner, remaining)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        owner = next;
        if timed_out.timed_out() && owner.settled_gen < gen {
startup_log("layout_wait_timeout");
            return false;
        }
    }
    true
}

/// The one layout pass for the whole window (v0.18.0): the UI
/// webview to the full window, and the service webviews — plus
/// the link popup, which shares their drawer-aware bounds.
/// Skipped whole while the size is degenerate (see
/// layout_is_degenerate). Runs on Resized and on focus regain,
/// so a restore that first reports a tiny size and only later
/// the real one can no longer strand the webviews small.
fn apply_window_layout(app: &tauri::AppHandle, window: &tauri::Window) -> u64 {
    let state = app.state::<AppState>();
    request_layout(app, &state, window, LayoutRequest::WindowFull)
}

const RESIZE_FRAME_MS: u64 = 14;
const RESIZE_FINAL_QUIET_MS: u64 = 96;

fn resize_preview_due(last_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(last_ms) >= RESIZE_FRAME_MS
}
fn resize_final_due(quiet_ms: u64) -> bool {
    quiet_ms >= RESIZE_FINAL_QUIET_MS
}
fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Preview resize: UI dan pane terlihat saja. Webview parkir
/// tidak disentuh; layout penuh akhir menyusul ukurannya.
/// Keadaan modal, kunci, popup, atau pane berubah membuat
/// pass preview menyerah ke layout penuh.
fn apply_window_layout_preview(app: &tauri::AppHandle, window: &tauri::Window) -> u64 {
    let state = app.state::<AppState>();
    request_layout(app, &state, window, LayoutRequest::WindowPreview)
}

/// Keadaan burst resize. Semua transisi lewat mutex ini;
/// layout dan emit selalu di luar lock, supaya event di
/// thread utama tidak menunggu layout worker yang mungkin
/// menunggu thread utama.
#[derive(Default)]
struct ResizeState {
    gen: u64,
    preview_applied_gen: u64,
    final_applied_gen: u64,
    active: bool,
    worker: bool,
    /// Maximize/snap menunggu layout final oleh worker.
    /// Handler event thread utama tidak menjalankan pass
    /// sendiri: set_bounds WebView2 sinkron di handler
    /// dapat mengunci thread utama pada startup
    /// maximized (bukti startup.log 28 Des: heartbeat
    /// basi tepat sesudah setup_done).
    final_pending: bool,
    last_event_ms: u64,
    last_preview_ms: u64,
}

enum ResizeAction {
    Wait,
    Preview(u64),
    Final(u64),
    Exit,
}

impl ResizeState {
    /// Event resize biasa: generasi naik, class menyala,
    /// worker dipastikan ada. Kembalikan (generasi, emit
    /// class true, spawn worker). Event yang masuk saat
    /// worker menerapkan layout final melihat worker masih
    /// true, dan worker itu wajib menyusul generasi baru
    /// karena finish_final menolak keluar.
    fn on_event(&mut self, now_ms: u64) -> (u64, bool, bool) {
        self.gen += 1;
        self.last_event_ms = now_ms;
        // Resize biasa sesudah maximize kembali ke jalur
        // preview per frame lalu final sesudah diam.
        self.final_pending = false;
        let emit_true = !self.active;
        self.active = true;
        let spawn = !self.worker;
        self.worker = true;
        (self.gen, emit_true, spawn)
    }

    /// Maximize atau snap adalah keadaan final, tetapi
    /// layout finalnya utang worker, bukan handler event:
    /// handler thread utama hanya mencatat generasi dan
    /// memastikan worker ada. Ukuran dibaca worker saat
    /// pass jalan, jadi ukuran terakhir yang menang.
    /// Bila worker masih jalan, final generasi ini tetap
    /// utang worker yang sama, supaya layout worker yang
    /// basi tidak mendarat sesudah layout maximize.
    fn on_maximize(&mut self, now_ms: u64) -> (u64, bool, bool) {
        self.gen += 1;
        self.last_event_ms = now_ms;
        self.preview_applied_gen = self.gen;
        self.final_pending = true;
        let emit_false = self.active;
        self.active = false;
        let spawn = !self.worker;
        self.worker = true;
        (self.gen, emit_false, spawn)
    }

    fn claim_preview(&mut self, now_ms: u64) -> bool {
        if resize_preview_due(self.last_preview_ms, now_ms) {
            self.last_preview_ms = now_ms;
            true
        } else {
            false
        }
    }

    fn mark_preview(&mut self, gen: u64) {
        self.preview_applied_gen = self.preview_applied_gen.max(gen);
    }

    /// Keputusan worker dalam lock yang sama dengan event:
    /// keluar hanya bila final generasi terakhir selesai.
    /// Event sesudah keputusan keluar melihat worker false
    /// dan spawn worker baru; event sebelum keputusan itu
    /// membuat generasi naik sehingga worker tidak keluar.
    fn worker_action(&mut self, now_ms: u64) -> ResizeAction {
        if self.final_applied_gen >= self.gen {
            self.active = false;
            self.worker = false;
            return ResizeAction::Exit;
        }
        if self.final_pending
            || resize_final_due(now_ms.saturating_sub(self.last_event_ms))
        {
            return ResizeAction::Final(self.gen);
        }
        if self.gen > self.preview_applied_gen && self.claim_preview(now_ms) {
            return ResizeAction::Preview(self.gen);
        }
        ResizeAction::Wait
    }

    /// Selesai layout final satu generasi. True berarti
    /// tidak ada event lebih baru: active dan worker mati
    /// atomik di sini, class false boleh di-emit. False
    /// berarti event baru masuk selama layout; worker tetap
    /// hidup dan menyusul preview atau final generasi baru.
    fn finish_final(&mut self, claimed_gen: u64) -> bool {
        self.final_applied_gen = self.final_applied_gen.max(claimed_gen);
        self.preview_applied_gen = self.preview_applied_gen.max(claimed_gen);
        if self.gen == claimed_gen {
            self.active = false;
            self.worker = false;
            self.final_pending = false;
            true
        } else {
            false
        }
    }
}

/// Class resizing UI membawa generasi transisinya, jadi
/// emit false lama yang tiba terlambat tidak mematikan
/// class burst baru di UI.
#[derive(Clone, serde::Serialize)]
struct ResizeClassEvent {
    on: bool,
    gen: u64,
}

fn emit_resize_class(app: &tauri::AppHandle, on: bool, gen: u64) {
    let _ = app.emit_to(UI_LABEL, "window-resizing", ResizeClassEvent { on, gen });
}

/// Satu worker resize: preview per frame dan layout
/// final, termasuk final maximize/snap. Handler event
/// thread utama tidak pernah menjalankan pass layout
/// sendiri, karena set_bounds WebView2 sinkron di handler
/// dapat menunggu antrean pesan yang sama dan mengunci
/// thread utama (startup maximized, bukti startup.log
/// 28 Des). Ukuran dibaca dari jendela saat worker
/// menjalankan pass, jadi ukuran terakhir yang menang.
fn spawn_resize_worker(app: &tauri::AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(16));
        let state = handle.state::<AppState>();
        let action = state.resize_state.lock().unwrap().worker_action(epoch_ms());
        match action {
            ResizeAction::Exit => return,
            ResizeAction::Wait => continue,
            ResizeAction::Preview(gen) => {
                if let Some(window) = lock_recover(&state.main_window).clone() {
                    apply_window_layout_preview(&handle, &window);
                }
                state.resize_state.lock().unwrap().mark_preview(gen);
            }
            ResizeAction::Final(gen) => {
                // Layout penuh sekali: parkir menyusul ukuran
                // akhir, gate dicek, geometri final persis.
                if let Some(window) = lock_recover(&state.main_window).clone() {
                    let layout_gen = apply_window_layout(&handle, &window);
                    // Final resize hanya selesai sesudah pass
                    // pemilik atau trailing-nya benar-benar
                    // mendarat. Worker ini bukan thread utama,
                    // jadi menunggu tidak mengunci handler.
                    wait_layout_applied(&state, layout_gen);
                }
                let done = state.resize_state.lock().unwrap().finish_final(gen);
                if done {
                    emit_resize_class(&handle, false, gen);
                    return;
                }
                // Event baru masuk selama layout final:
                // worker tetap hidup, trailing event itu
                // disusul preview per frame dan final diam.
            }
        }
    });
}

/// Event Resized digabung per frame, ukuran terakhir menang.
/// Handler hanya mencatat generasi, emit class resizing,
/// dan memastikan worker ada; preview dan final keduanya
/// oleh worker. Maximize dan snap menandai final pending
/// yang worker ambil pada putaran berikutnya tanpa
/// menunggu diam 96 ms. Keadaan modal, kunci, dan popup
/// membuat preview menyerah ke layout penuh di
/// layout_services_drag_preview, dan layout final selalu
/// penuh termasuk webview parkir.
fn handle_window_resized(app: &tauri::AppHandle, window: &tauri::Window) {
    if layout_is_degenerate(window) {
        return;
    }
    let state = app.state::<AppState>();
    if window.is_maximized().unwrap_or(false) {
        startup_log_once("window_event_resized_maximized_enter");
        let (gen, emit_false, spawn) = state
            .resize_state
            .lock()
            .unwrap()
            .on_maximize(epoch_ms());
        if emit_false {
            emit_resize_class(app, false, gen);
        }
        if spawn {
            spawn_resize_worker(app);
        }
        startup_log_once("window_event_resized_maximized_done");
        return;
    }
    let (gen, emit_true, spawn) = state.resize_state.lock().unwrap().on_event(epoch_ms());
    if emit_true {
        emit_resize_class(app, true, gen);
    }
    if spawn {
        spawn_resize_worker(app);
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
/// active service, or it would cover the drawer. This pass
/// owns its visibility too: bounds and show only while it
/// is open without lock or modal, hide off-screen else.
fn layout_services(app: &tauri::AppHandle, state: &AppState, window: &tauri::Window) -> u64 {
    request_layout(app, state, window, LayoutRequest::ServicesFull)
}

/// Layout pratinjau selama drag lebar panel: hanya pane
/// terlihat (layanan utama dan companion split) plus popup
/// yang diubah bounds-nya. Webview parkir tidak di-resize
/// dan tidak di-show berulang; ukuran parkirnya disusul
/// layout penuh sekali saat drag lepas. Bila keadaan berubah
/// di tengah drag (layanan berganti, kunci, modal, popup
/// menyembunyikan layanan), pratinjau menyerah ke layout
/// penuh supaya tidak ada pane basi yang tertinggal.
fn layout_services_drag_preview(
    app: &tauri::AppHandle,
    state: &AppState,
    window: &tauri::Window,
) -> u64 {
    request_layout(app, state, window, LayoutRequest::ServicesPreview)
}

fn layout_services_pass(
    app: &tauri::AppHandle,
    state: &AppState,
    window: &tauri::Window,
    drag_preview: bool,
) {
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
    // Snapshot both pane slots while holding both locks
    // (active before companion, the order split_swap
    // flips them in): a swap can never be read half done.
    let (active, companion) = {
        let active = lock_recover(&state.active);
        let companion = lock_recover(&state.companion);
        (active.clone(), companion.clone())
    };
    let split = *lock_recover(&state.split_mode) && *lock_recover(&state.gate_ok);
    let picking = *lock_recover(&state.companion_picking);
    let drawer = *lock_recover(&state.drawer_open);
    // Salinan awal hanya untuk geometri dan pratinjau.
    // Keputusan show atau hide tiap webview membaca ulang
    // gerbang tepat sebelum aksinya, jadi pass lama tidak
    // menampilkan layanan sesudah kunci, popup, atau modal
    // naik di tengah pass.
    let gate0 = visibility_gate(state);
    let blocked = gate0.blocked;
    let park_blocked = gate0.park_blocked;
    // Crashed services (v0.18.3) park like inactive ones,
    // whatever slot they hold: the UI's recovery panel owns
    // their pane until a reload succeeds.
    let crashed = lock_recover(&state.crashed).clone();
    let drawer_w = if drawer { drawer_width(window, sidebar_w(state), *lock_recover(&state.drawer_w)) } else { 0.0 };
    let ratio = *lock_recover(&state.split_ratio);
    // Popup lama maupun baru tidak pernah dibiarkan di
    // bounds layar saat gerbang menutupnya: hide dan
    // pindah keluar layar di awal pass, sebelum pane
    // mana pun diproses. Popup yang boleh tampil baru
    // diberi bounds dan di-show di akhir pass, sesudah
    // layanan sembunyi, dari gerbang paling baru.
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        // Keputusan di bawah kunci, operasi WebView2 di luar
        // kunci: worker layout tidak menahan focus_gate
        // selama hide atau set_position menunggu thread utama.
        let hide_popup = with_gate_lock(state, || !popup_showable(visibility_gate(state)));
        if hide_popup {
            let _ = wv.hide();
            let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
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
    let was_visible = lock_recover(&state.layout_visible).clone();
    let last_rects = lock_recover(&state.layout_rects).clone();
    // Pratinjau hanya aman bila pane terlihat tidak berubah
    // dan tidak ada keadaan sembunyi/parkir modal. Selain
    // itu layout penuh yang memutuskan.
    let preview = drag_preview
        && !blocked
        && !park_blocked
        && desired.iter().map(|(label, _)| label.clone()).collect::<HashSet<String>>()
            == was_visible;
    // Every alive service webview, by label. The map is
    // only a lookup here; layout_order decides the
    // sequence, so HashMap order never reaches the screen.
    // Pratinjau drag cukup mengambil pane terlihat; webview
    // parkir tidak disentuh sama sekali.
    let webviews: HashMap<String, tauri::Webview> = if preview {
        desired
            .iter()
            .filter_map(|(label, _)| app.get_webview(label).map(|wv| (label.clone(), wv)))
            .collect()
    } else {
        app.webviews()
            .into_iter()
            .filter(|(label, _)| label.starts_with("service-"))
            .collect()
    };
    desired.retain(|(label, _)| webviews.contains_key(label));
    let desired_labels: HashSet<String> =
        desired.iter().map(|(label, _)| label.clone()).collect();
    let parked: Vec<String> = if preview {
        Vec::new()
    } else {
        webviews
            .keys()
            .filter(|label| !desired_labels.contains(*label))
            .cloned()
            .collect()
    };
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
    // Pratinjau mempertahankan rect parkir terakhir apa
    // adanya; layout penuh saat lepas yang menyusul ukuran
    // parkir ke lebar panel akhir.
    let mut applied: HashMap<String, PaneRect> = if preview {
        last_rects.clone()
    } else {
        HashMap::new()
    };
    // Gerbang berubah di tengah pass berarti keadaan akhir
    // pass ini campuran: trailing penuh wajib menyusul dan
    // membaca keadaan terbaru, siapa pun yang mengubah flag.
    let mut gate_changed = false;
    // Sembunyikan atau parkir dulu, tampilkan kemudian:
    // parked_first dan parked_last yang terhalang gerbang
    // terbaru di-hide sebelum pane mana pun di-show, dan
    // pane yang terhalang tidak pernah di-show di layar.
    let mut park = |label: &str,
                    move_first: bool,
                    applied: &mut HashMap<String, PaneRect>,
                    gate_changed: &mut bool| {
        let Some(wv) = webviews.get(label) else { return };
        // Keputusan di bawah kunci, terapkan di luar kunci.
        let (gate, decision) = with_gate_lock(state, || {
            let gate = visibility_gate(state);
            (gate, show_decision(gate, false))
        });
        if gate != gate0 {
            *gate_changed = true;
        }
        if decision == ShowDecision::ParkedShown
            && !was_visible.contains(label)
            && last_rects.get(label).map(|r| r.close_to(&park_rect)).unwrap_or(false)
        {
            applied.insert(label.to_string(), park_rect);
            return;
        }
        if move_first {
            let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
        }
        set_bounds_logical(wv, park_rect.pos(), park_rect.size());
        // Cek ulang gerbang sesudah bounds, tetap di luar
        // kunci saat show atau hide diterapkan.
        let gate = with_gate_lock(state, || visibility_gate(state));
        if gate != gate0 {
            *gate_changed = true;
        }
        if show_decision(gate, false) == ShowDecision::Hidden {
            let _ = wv.hide();
        } else {
            let _ = wv.show();
            // Gerbang yang naik tepat sesudah show dikoreksi
            // sekarang juga; trailing di akhir pass menyusul.
            let gate = with_gate_lock(state, || visibility_gate(state));
            if gate != gate0 {
                *gate_changed = true;
            }
            if show_decision(gate, false) == ShowDecision::Hidden {
                let _ = wv.hide();
            }
        }
        applied.insert(label.to_string(), park_rect);
    };
    for label in &parked_first {
        park(label, false, &mut applied, &mut gate_changed);
    }
    for (label, rect) in &panes {
        let Some(wv) = webviews.get(label) else { continue };
        let (gate, decision) = with_gate_lock(state, || {
            let gate = visibility_gate(state);
            (gate, show_decision(gate, true))
        });
        if gate != gate0 {
            gate_changed = true;
        }
        let rect = match decision {
            ShowDecision::OnScreen => *rect,
            ShowDecision::ParkedShown => pane_rect_for(*rect, true),
            ShowDecision::Hidden => hidden_pane_rect(*rect),
        };
        let unchanged = decision == ShowDecision::OnScreen
            && was_visible.contains(label)
            && last_rects.get(label).map(|r| r.close_to(&rect)).unwrap_or(false);
        if unchanged {
            applied.insert(label.clone(), rect);
            continue;
        }
        if decision != ShowDecision::OnScreen {
            let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            if decision == ShowDecision::Hidden {
                let _ = wv.hide();
            }
        }
        set_bounds_logical(wv, rect.pos(), rect.size());
        let gate = with_gate_lock(state, || visibility_gate(state));
        if gate != gate0 {
            gate_changed = true;
        }
        match show_decision(gate, true) {
            ShowDecision::OnScreen => {
                let _ = wv.show();
                applied.insert(label.clone(), rect);
                let gate = with_gate_lock(state, || visibility_gate(state));
                if gate != gate0 {
                    gate_changed = true;
                }
                match show_decision(gate, true) {
                    ShowDecision::OnScreen => {}
                    ShowDecision::ParkedShown => {
                        let parked_rect = pane_rect_for(rect, true);
                        let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
                        set_bounds_logical(wv, parked_rect.pos(), parked_rect.size());
                        applied.insert(label.clone(), parked_rect);
                    }
                    ShowDecision::Hidden => {
                        let hidden_rect = hidden_pane_rect(rect);
                        let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
                        let _ = wv.hide();
                        set_bounds_logical(wv, hidden_rect.pos(), hidden_rect.size());
                        applied.insert(label.clone(), hidden_rect);
                    }
                }
            }
            ShowDecision::ParkedShown => {
                let parked_rect = pane_rect_for(rect, true);
                set_bounds_logical(wv, parked_rect.pos(), parked_rect.size());
                let _ = wv.show();
                applied.insert(label.clone(), parked_rect);
                let gate = with_gate_lock(state, || visibility_gate(state));
                if gate != gate0 {
                    gate_changed = true;
                }
                if show_decision(gate, true) == ShowDecision::Hidden {
                    let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
                    let _ = wv.hide();
                }
            }
            ShowDecision::Hidden => {
                let hidden_rect = hidden_pane_rect(rect);
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
                let _ = wv.hide();
                set_bounds_logical(wv, hidden_rect.pos(), hidden_rect.size());
                applied.insert(label.clone(), hidden_rect);
            }
        }
    }
    for label in &parked_last {
        park(label, true, &mut applied, &mut gate_changed);
    }
    // Popup diputuskan terakhir oleh pemilik yang sama,
    // dari gerbang paling baru: bounds layar dan show
    // hanya bila terbuka tanpa kunci atau modal. Selain
    // itu hide dan keluar layar, walau perintah unlock,
    // unpark, atau open popup berjalan bersamaan.
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        let gate = with_gate_lock(state, || visibility_gate(state));
        if gate != gate0 {
            gate_changed = true;
        }
        if popup_showable(gate) {
            let (ppos, psize) = popup_bounds(window, drawer, sidebar_w(state), *lock_recover(&state.drawer_w));
            set_bounds_logical(&wv, ppos, psize);
            let gate = with_gate_lock(state, || visibility_gate(state));
            if gate != gate0 {
                gate_changed = true;
            }
            if popup_showable(gate) {
                let _ = wv.show();
                let gate = with_gate_lock(state, || visibility_gate(state));
                if gate != gate0 {
                    gate_changed = true;
                }
                if !popup_showable(gate) {
                    let _ = wv.hide();
                    let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
                }
            } else {
                let _ = wv.hide();
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
        } else {
            let _ = wv.hide();
            let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
        }
    }
    *lock_recover(&state.layout_rects) = applied;
    let gate_end = visibility_gate(state);
    if gate_end != gate0 {
        gate_changed = true;
    }
    *lock_recover(&state.layout_visible) = if gate_end.blocked || gate_end.park_blocked {
        HashSet::new()
    } else {
        desired_labels
    };
    if gate_changed {
        // Trailing wajib: permintaan ini masuk pending
        // pemilik yang sama dan berjalan sesudah pass ini,
        // membaca flag terbaru. Pengubah flag yang sudah
        // mengantre layout hanya tergabung, tidak dobel.
        layout_services(app, state, window);
    }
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
        let layout_gen = layout_services(app, &state, &window);
        wait_layout_applied(&state, layout_gen);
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
                let en = lang_is_en(&app.state::<AppState>());
                let mut dialog = rfd::FileDialog::new()
                    .set_title(pick(en, "Simpan unduhan", "Save download"))
                    .set_file_name(&suggested);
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

/// Global shortcuts owned by Sodium: Ctrl+1..9 (switch service),
/// Ctrl+Tab / Ctrl+Shift+Tab (step through services in sidebar
/// order, v0.18.0), Alt+Space (quick switcher), Ctrl+, (settings
/// panel, v0.12.0) and Alt+Shift+L (lock the app, v0.15.0 — the
/// Rambox pattern). They are registered only while the
/// Sodium window is focused (and released on blur, so other apps keep
/// their keys): keydown events inside a service webview never reach
/// Sodium's own UI, so without this the shortcuts would be dead
/// exactly while the user is chatting.
/// Parse the UI's quick-switcher combo text into a Shortcut.
/// None means off or invalid. Reserved Sodium combos are
/// refused here too, so a hand-edited config cannot steal
/// Ctrl+1..9, Ctrl+Tab, Ctrl+comma, or Alt+Shift+L.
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

/// Combo tersimpan config untuk setup: Rust tidak boleh
/// mendaftarkan bawaan Alt+Space bila pengguna menyimpan
/// combo lain atau off (mencuri Alt+Space aplikasi lain
/// sampai UI mendorong combo, dan status startup salah
/// bila swap kemudian gagal). Config tidak terbaca atau
/// combo tidak sah/reserved: off sampai UI membuktikan
/// combo sah lewat set_quick_shortcut.
struct SavedQuickShortcut {
    effective: String,
    display: String,
    invalid: bool,
}

/// Murni dari keadaan config: effective yang boleh
/// didaftarkan, display label apa adanya untuk combo
/// reserved/tersimpan, invalid untuk status failed UI.
/// Unreadable/rusak tidak runtuh diam-diam jadi off
/// sukses: effective off, invalid true.
fn saved_quick_shortcut_from(state: &ConfigRead) -> SavedQuickShortcut {
    let off_invalid = |display: &str| SavedQuickShortcut {
        effective: "off".to_string(),
        display: display.to_string(),
        invalid: true,
    };
    let text = match state {
        ConfigRead::Missing => return SavedQuickShortcut {
            effective: "Alt+Space".to_string(),
            display: "Alt+Space".to_string(),
            invalid: false,
        },
        ConfigRead::Unreadable => return off_invalid("off"),
        ConfigRead::Text(text) => text,
    };
    let Ok(value) = parse_config_object(text) else { return off_invalid("off") };
    let Some(data) = value.get("data") else {
        return SavedQuickShortcut { effective: "Alt+Space".to_string(), display: "Alt+Space".to_string(), invalid: false };
    };
    let Some(data) = data.as_object() else { return off_invalid("off") };
    match data.get("sodium.quickShortcut") {
        None => SavedQuickShortcut { effective: "Alt+Space".to_string(), display: "Alt+Space".to_string(), invalid: false },
        Some(v) => match v.as_str() {
            Some("off") => SavedQuickShortcut { effective: "off".to_string(), display: "off".to_string(), invalid: false },
            Some(combo) if canonical_quick_shortcut(combo).is_some() => {
                let canonical = canonical_quick_shortcut(combo).unwrap();
                SavedQuickShortcut {
                    effective: canonical.clone(), display: canonical, invalid: false,
                }
            }
            // Reserved/tidak sah: label apa adanya (dipotong,
            // tanpa karakter kontrol) + failed, effective off
            // supaya Alt+Space bawaan tidak dicuri.
            Some(combo) => {
                let display: String = combo.trim().chars()
                    .filter(|c| !c.is_control()).take(40).collect();
                off_invalid(if display.is_empty() { "off" } else { &display })
            }
            None => off_invalid("off"),
        },
    }
}

fn saved_quick_shortcut(app: &tauri::AppHandle) -> String {
    let Ok(dir) = app.path().app_data_dir() else {
        return "off".to_string();
    };
    saved_quick_shortcut_from(&read_config_state(&dir)).effective
}

fn focus_shortcuts(
    quick: Option<tauri_plugin_global_shortcut::Shortcut>,
) -> Vec<tauri_plugin_global_shortcut::Shortcut> {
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
    if let Some(q) = quick {
        list.push(q);
    }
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
/// Sodium reopens where and how big the user left it. The maximized
/// flag rides separately: the stored bounds are always the NORMAL
/// bounds, never the maximized rectangle, so restore lands on a sane
/// window. Old files without the flag read as not maximized.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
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
    let path = app.path().app_data_dir().ok()?.join("window-state.json");
    let text = read_text_capped_no_follow(&path, 64 * 1024).ok()?;
    // Damaged numbers are not rejected here; clamp_window_geometry
    // decides the safe fallback in one place.
    serde_json::from_str(&text).ok()
}

/// Mode buka tersimpan dari config.json, dibaca sebelum
/// window dibuat. Kembalikan (mode efektif, bawaan).
/// Pengguna lama dikenali dari window-state atau config
/// yang sudah ada sebelum UI jalan; instalasi baru belum
/// punya keduanya dan mulai tengah 50%.
fn saved_window_open_mode(
    app: &tauri::AppHandle,
    has_saved_state: bool,
) -> (WindowOpenMode, WindowOpenMode) {
    let config_text = app
        .path()
        .app_data_dir()
        .ok()
        .and_then(|dir| read_config_text(&dir));
    let explicit = config_text.as_deref().and_then(|text| {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        WindowOpenMode::parse(value.get("data")?.get("sodium.windowOpenMode")?.as_str())
    });
    let default = default_open_mode(has_saved_state || config_text.is_some());
    (explicit.unwrap_or(default), default)
}

/// Mode buka efektif untuk Pengaturan: pilihan eksplisit di
/// config menang, selain itu bawaan yang diputuskan setup.
#[tauri::command]
fn window_open_mode(app: tauri::AppHandle, state: State<'_, AppState>) -> String {
    let has_saved_state = load_window_state(&app).is_some();
    let (mode, _) = saved_window_open_mode(&app, has_saved_state);
    let explicit = app
        .path()
        .app_data_dir()
        .ok()
        .and_then(|dir| read_config_text(&dir))
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| {
            WindowOpenMode::parse(value.get("data")?.get("sodium.windowOpenMode")?.as_str())
        });
    if explicit.is_some() {
        return mode.as_str().to_string();
    }
    let captured = state.open_mode_default.lock().unwrap().clone();
    if captured.is_empty() {
        mode.as_str().to_string()
    } else {
        captured
    }
}

fn save_window_state(app: &tauri::AppHandle, window: &tauri::Window) {
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let saved = if maximized {
        // Keep the previous NORMAL bounds; only the flag changes.
        // Saving the maximized rectangle as normal bounds is what
        // reopened Sodium huge and half off-screen.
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
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(text) = serde_json::to_string(&saved) {
            let _ = write_data_file_atomic(&dir, "window-state.json", &text);
        }
    }
}

/// Caption buttons of the custom title bar (varian A). The UI owns
/// the buttons; Rust owns the window. Returns the maximized state
/// after the action so the icon can flip to restore. Close goes
/// through the normal CloseRequested path (hide to tray).
#[tauri::command]
fn window_control(state: State<'_, AppState>, action: String) -> bool {
    let Some(window) = state.main_window.lock().unwrap().clone() else {
        return false;
    };
    match action.as_str() {
        "minimize" => {
            let _ = window.minimize();
        }
        "toggle-maximize" => {
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
        }
        "close" => {
            let _ = window.close();
        }
        _ => {}
    }
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
fn window_is_maximized(state: State<'_, AppState>) -> bool {
    state
        .main_window
        .lock()
        .unwrap()
        .clone()
        .map(|w| w.is_maximized().unwrap_or(false))
        .unwrap_or(false)
}

/// Drag the window from an empty title-bar area. Native caption hit
/// testing is not clean here: the UI webview covers the whole client
/// area, so Windows never sees the HTML maximize button as a caption
/// button and the Windows 11 snap flyout on hover does not appear.
/// Win+arrow snapping and drag-to-edge snapping stay with the OS.
#[tauri::command]
fn window_drag_start(state: State<'_, AppState>) {
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        let _ = window.start_dragging();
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

/// Apply the shared browser arguments to one builder.
/// Every environment (UI, service, popup) must receive the
/// same string; WebView2 rejects different arguments for one
/// user-data folder. Default wry mematikan
/// msSmartScreenProtection, jadi Sodium memasang argumen
/// sendiri tanpa fitur itu: SmartScreen Protection tetap
/// aktif. msWebOOUI dan msPdfOOUI tetap mati seperti
/// default wry, autoplay tetap seperti default wry.
/// Tidak ada argumen DNS: resolver mengikuti sistem.
fn with_browser_args(builder: WebviewBuilder<tauri::Wry>) -> WebviewBuilder<tauri::Wry> {
    builder.additional_browser_args(
        "--disable-features=msWebOOUI,msPdfOOUI \
         --autoplay-policy=no-user-gesture-required",
    )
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
    builder = with_browser_args(builder);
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
    // Webview baru lahir visible di luar layar. Selama
    // kunci atau popup ia wajib hidden sejak lahir, bukan
    // menunggu pass layout berikutnya.
    if visibility_gate(state).blocked {
        let _ = wv.hide();
    }
    attach_bridge(app, &wv, id, incarnation);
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
fn attach_bridge(app: &tauri::AppHandle, wv: &tauri::Webview, id: &str, incarnation: u64) {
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
        // Closure antre dari webview lama yang sudah dihancur
        // dan dibuat ulang tidak boleh mendaftar handler
        // incarnation basi atau mencuri klaim yang baru.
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
                // Release the claim so the show paths can
                // retry instead of leaving the bridge dead.
                // Hanya bila incarnation ini masih yang hidup.
                let state = app.state::<AppState>();
                if load_incarnation(&state, &id) == Some(incarnation) {
                    state
                        .bridge_attached
                        .lock()
                        .unwrap()
                        .remove(&label_for(&id));
                }
                return;
            }
        };
        let label = label_for(&id);
        let handler_app = app.clone();
        let handler_id = id.clone();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
            // Event webview lama sesudah recreate diabaikan.
            {
                let state = handler_app.state::<AppState>();
                if load_incarnation(&state, &handler_id) != Some(incarnation) {
                    return Ok(());
                }
            }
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
        // records. The event is marked handled only while
        // Mode Senyap, the app lock, or a per-service deny
        // must hold the toast back (a permission granted
        // earlier cannot be revoked, so Deny on the next
        // request alone never silenced WhatsApp); otherwise
        // the toast and its click behave exactly as before.
        {
            use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_24;
            use webview2_com::NotificationReceivedEventHandler;
            use windows::core::Interface;
            if let Ok(core24) = core.cast::<ICoreWebView2_24>() {
                let native_app = app.clone();
                let native_id = id.clone();
                let native_handler =
                    NotificationReceivedEventHandler::create(Box::new(move |_sender, args| {
                        {
                            let state = native_app.state::<AppState>();
                            if load_incarnation(&state, &native_id) != Some(incarnation) {
                                return Ok(());
                            }
                        }
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let (quiet, denied) = {
                            let state = native_app.state::<AppState>();
                            let quiet = *state.global_mute.lock().unwrap()
                                || *state.app_locked.lock().unwrap();
                            let denied = state
                                .notif_policy
                                .lock()
                                .unwrap()
                                .get(&native_id)
                                .map(String::as_str)
                                == Some("deny");
                            (quiet, denied)
                        };
                        if quiet || denied {
                            let _ = unsafe { args.SetHandled(true) };
                        }
                        if denied {
                            // A denied service keeps no history
                            // either: nothing is recorded.
                            return Ok(());
                        }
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
            if load_incarnation(&state, &id) == Some(incarnation) {
                state.bridge_attached.lock().unwrap().remove(&label);
            }
        }
    });
}

/// Sodium ships for Windows only; anywhere else the bridge is
/// simply absent and pages cannot report notifications.
#[cfg(not(target_os = "windows"))]
fn attach_bridge(_app: &tauri::AppHandle, _wv: &tauri::Webview, _id: &str, _incarnation: u64) {}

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
    if let (Some(wv), Some(incarnation)) =
        (app.get_webview(&label), load_incarnation(state, id))
    {
        attach_bridge(app, &wv, id, incarnation);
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
        // Closure antre incarnation lama tidak mendaftar
        // observer basi dan tidak menghapus klaim baru.
        if let Some(incarnation) = incarnation {
            let state = app.state::<AppState>();
            if load_incarnation(&state, &source) != Some(incarnation) {
                return;
            }
        }
        let controller = platform.controller();
        let core: ICoreWebView2 = match unsafe { controller.CoreWebView2() } {
            Ok(c) => c,
            Err(_) => {
                let state = app.state::<AppState>();
                if incarnation
                    .map(|inc| load_incarnation(&state, &source) == Some(inc))
                    .unwrap_or(true)
                {
                    state.dl_observed.lock().unwrap().remove(&label);
                }
                return;
            }
        };
        let core4: ICoreWebView2_4 = match core.cast() {
            Ok(c) => c,
            Err(_) => {
                let state = app.state::<AppState>();
                if incarnation
                    .map(|inc| load_incarnation(&state, &source) == Some(inc))
                    .unwrap_or(true)
                {
                    state.dl_observed.lock().unwrap().remove(&label);
                }
                return;
            }
        };
        let handler_app = app.clone();
        let handler_source = source.clone();
        let handler = DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
            if let Some(incarnation) = incarnation {
                let state = handler_app.state::<AppState>();
                if load_incarnation(&state, &handler_source) != Some(incarnation) {
                    return Ok(());
                }
            }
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
            if incarnation
                .map(|inc| load_incarnation(&state, &source) == Some(inc))
                .unwrap_or(true)
            {
                state.dl_observed.lock().unwrap().remove(&label);
            }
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
                startup_log_once("webview2_navigation_first_start");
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
                startup_log_once(if success.as_bool() {
                    "webview2_navigation_first_done"
                } else {
                    "webview2_navigation_first_failed"
                });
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
                {
                    let state = handler_app.state::<AppState>();
                    if load_incarnation(&state, &handler_id) != Some(incarnation) {
                        return Ok(());
                    }
                }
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
                {
                    let state = handler_app.state::<AppState>();
                    if load_incarnation(&state, &handler_id) != Some(incarnation) {
                        return Ok(());
                    }
                }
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
                {
                    let state = handler_app.state::<AppState>();
                    if load_incarnation(&state, &handler_id) != Some(incarnation) {
                        return Ok(());
                    }
                }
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
    let layout_gen = layout_services(&app, &state, &window);
    wait_layout_applied(state, layout_gen);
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
        startup_log("download_progress_subscription_failed");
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
            startup_log("download_state_read_failed");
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
        startup_log("download_state_subscription_failed");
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
fn spawn_download_guard(app: &tauri::AppHandle, id: &str, armed: DownloadGuardSnapshot) {
    let app = app.clone();
    let id = id.to_string();
    std::thread::spawn(move || {
        if armed.total <= 0 {
            // Unknown total: poll until the exclusive-file
            // proof holds twice, the state moves on, or an
            // hour passes. Giving up after two checks would
            // strand exactly the finished-but-unreported
            // download this guard exists for, because no
            // further progress event may ever arrive.
            let mut snapshot = Some(armed);
            for _ in 0..720 {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let (keep, next) =
                    download_watch_check_on_main(&app, &id, snapshot, false, false);
                if !keep {
                    return;
                }
                snapshot = next;
            }
            clear_download_guard(&app, &id);
            return;
        }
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
        let mut armed: Option<DownloadGuardSnapshot> = None;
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
    armed: Option<DownloadGuardSnapshot>,
    final_check: bool,
    watch: bool,
) -> (bool, Option<DownloadGuardSnapshot>) {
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

/// Re-read the operation State immediately before a
/// settle (race guard): Some(true) only for IN_PROGRESS
/// or COMPLETED, Some(false) for paused/cancelled/
/// interrupted, None when the State cannot be read.
#[cfg(target_os = "windows")]
fn download_state_allows_settle(
    op: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DownloadOperation,
) -> Option<bool> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    };
    let mut st = Default::default();
    if unsafe { op.State(&mut st) }.is_err() {
        return None;
    }
    Some(download_settle_allows(
        st == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
        st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    ))
}

/// Paused/cancelled/interrupted outcome for one guard/
/// watch check: report the state, mirror the state
/// handler's terminal bookkeeping, and say whether the
/// watcher keeps polling. Shared by the first State read
/// and the pre-settle re-read, so a pause/cancel landing
/// mid-check takes exactly this path, never the settle.
#[cfg(target_os = "windows")]
fn download_interrupted_outcome(
    app: &tauri::AppHandle,
    id: &str,
    source: &str,
    path: &str,
    reason: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON,
    can_resume: bool,
    watch: bool,
) -> (bool, Option<DownloadGuardSnapshot>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED,
    };
    let terminal_partial = reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED
        || (reason != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED && !can_resume);
    if terminal_partial {
        note_download_terminal(app, source, path);
    }
    emit_download_progress(app, id, true);
    if terminal_partial {
        remove_dl_op(app, id);
        settle_popup_close(app);
        return (false, None);
    }
    // Paused or resumable: the entry and its eviction
    // protection stay. The guard stops here (the state
    // handler owns the rest, and a pause at 100 percent
    // must never be settled); a watch poller keeps going
    // because its subscriptions are dead and nothing else
    // will report the resume.
    if !watch {
        clear_download_guard(app, id);
        return (false, None);
    }
    (true, None)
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
    armed: Option<DownloadGuardSnapshot>,
    final_check: bool,
    watch: bool,
) -> (bool, Option<DownloadGuardSnapshot>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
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
        // settle_download_completed re-reads State as its
        // final gate; a refusal (state moved on, or the
        // entry was already claimed) keeps the watcher
        // alive for one more look instead of stranding
        // the row.
        if settle_download_completed(app, id) {
            return (false, None);
        }
        return (true, armed);
    }
    if st != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
        return download_interrupted_outcome(
            app,
            id,
            &source,
            &path,
            reason,
            can.as_bool(),
            watch,
        );
    }
    // Still IN_PROGRESS. The watch poller doubles as the
    // progress source when its subscriptions failed; the
    // emit is throttled and cannot re-arm (slot claimed).
    emit_download_progress(app, id, false);
    let metadata = std::fs::metadata(&path).ok();
    let file_size = metadata
        .as_ref()
        .and_then(|m| i64::try_from(m.len()).ok());
    let mtime_ms = metadata
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    let temp_present = !path.is_empty()
        && std::path::Path::new(&format!("{path}.crdownload")).exists();
    // Exclusive-open proof, unknown total only, and only
    // once the file already matches the received count:
    // share_mode(0) succeeds only when no other handle
    // (the WebView2 writer, an antivirus scanner) holds
    // the file. The handle closes at once.
    let exclusive = total <= 0
        && received > 0
        && file_size == Some(received)
        && !temp_present
        && download_file_exclusive(&path);
    if let Some(prev) = armed {
        let known = download_guard_decision(
            true,
            received,
            total,
            prev.received,
            file_size,
            false,
        );
        let unknown = download_unknown_total_decision(
            true,
            total,
            received,
            prev.received,
            file_size,
            prev.file_size,
            mtime_ms,
            prev.mtime_ms,
            exclusive,
            prev.exclusive,
            temp_present,
            false,
        );
        if known || unknown {
            // Race guard: State was read once at the top
            // of this check, before the emit, metadata and
            // exclusive-open proof. A pause/cancel landing
            // in that window must abort the settle, never
            // complete a partial file. Re-read State (and
            // the interrupt details) right before settling.
            match download_state_allows_settle(&op) {
                Some(true) => {
                    if settle_download_completed(app, id) {
                        return (false, None);
                    }
                    // Final gate inside settle refused or
                    // the entry was claimed: look again on
                    // the next poll rather than stranding.
                    return (true, Some(prev));
                }
                Some(false) => {
                    let mut reason2 = Default::default();
                    let mut can2 = BOOL::default();
                    unsafe {
                        let _ = op.InterruptReason(&mut reason2);
                        let _ = op.CanResume(&mut can2);
                    }
                    return download_interrupted_outcome(
                        app,
                        id,
                        &source,
                        &path,
                        reason2,
                        can2.as_bool(),
                        watch,
                    );
                }
                None => {
                    // State unreadable at the gate: do not
                    // settle on stale proof. Keep watching
                    // unless this was the guard's last look.
                    if final_check {
                        clear_download_guard(app, id);
                        return (false, None);
                    }
                    return (true, Some(prev));
                }
            }
        }
    }
    if final_check {
        clear_download_guard(app, id);
        return (false, None);
    }
    let full = if (total > 0 && received >= total) || (total <= 0 && received > 0) {
        Some(DownloadGuardSnapshot {
            received,
            total,
            file_size,
            mtime_ms,
            exclusive,
            temp_present,
        })
    } else {
        None
    };
    (true, full)
}

/// True when the file opens with share_mode(0) on
/// Windows: no writer or scanner handle remains. Read
/// access only, closed immediately, never truncates.
#[cfg(target_os = "windows")]
fn download_file_exclusive(path: &str) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    if path.is_empty() {
        return false;
    }
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .is_ok()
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
    // Final race gate, immediately before claiming the
    // entry: re-read State on the live operation. Only
    // IN_PROGRESS (guard proof) or COMPLETED (real
    // signal) may settle; paused/cancelled/interrupted
    // abort with the entry untouched, so the state
    // handler or watcher still owns the row. An
    // unreadable State also refuses: never settle a
    // possibly partial file on stale proof.
    let op_gate = {
        let map = state.dl_ops.lock().unwrap();
        match map.get(id) {
            Some(e) => e.op.0.clone(),
            None => return false,
        }
    };
    if download_state_allows_settle(&op_gate) != Some(true) {
        return false;
    }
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
    en: bool,
) -> String {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    let text = if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST
    {
        pick(en, "Jaringan bermasalah", "Network problem")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN
    {
        pick(en, "Server menolak akses", "Server refused access")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_NO_RANGE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CROSS_ORIGIN_REDIRECT
    {
        pick(en, "Server bermasalah", "Server problem")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE {
        pick(en, "Ruang disk habis", "Disk space ran out")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY
    {
        pick(en, "Akses berkas ditolak", "File access denied")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS
        || reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED
    {
        pick(en, "Diblokir pemeriksaan keamanan", "Blocked by security check")
    } else if reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN {
        pick(en, "Aplikasi ditutup", "App closed")
    } else {
        pick(en, "Terputus", "Interrupted")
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
    let mut guard_snapshot: Option<DownloadGuardSnapshot> = None;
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
            guard_snapshot = Some(DownloadGuardSnapshot {
                received,
                total,
                file_size: None,
                mtime_ms: None,
                exclusive: false,
                temp_present: false,
            });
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
                dl_reason_label(reason, lang_is_en(&app.state::<AppState>()))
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
        None => Err(pick(lang_is_en(state), "Unduhan sudah tidak berjalan.", "Download is no longer running.").to_string()),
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
    return Err(pick(lang_is_en(&state), "Unduhan tidak didukung di platform ini.", "Downloads are not supported on this platform.").to_string());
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
    return Err(pick(lang_is_en(&state), "Unduhan tidak didukung di platform ini.", "Downloads are not supported on this platform.").to_string());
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
    return Err(pick(lang_is_en(&state), "Unduhan tidak didukung di platform ini.", "Downloads are not supported on this platform.").to_string());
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
fn claim_data_guard() -> bool {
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

#[cfg(not(target_os = "windows"))]
fn claim_data_guard() -> bool {
    true
}

/// Native message box for the data guard refusal. The app
/// window does not exist yet at that point.
#[cfg(target_os = "windows")]
fn data_guard_refused_message(en: bool) {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    let text = HSTRING::from(pick(
        en,
        "Sodium lain sedang berjalan dan memakai folder data yang sama. Tutup dulu aplikasi itu, lalu buka lagi.",
        "Another Sodium is running and using the same data folder. Close that app first, then open again.",
    ));
    let title = HSTRING::from("Sodium Dev");
    unsafe {
        MessageBoxW(None, &text, &title, MB_OK | MB_ICONINFORMATION);
    }
}

#[cfg(not(target_os = "windows"))]
fn data_guard_refused_message(_en: bool) {}

/// Bahasa tersimpan di config.json untuk pesan sebelum UI
/// hidup (v0.23.0). Hanya "en" eksplisit yang menjadi Inggris;
/// auto diselesaikan frontend, jadi penjaga data memakai
/// Indonesia sampai UI mendorong bahasa aktif.
fn saved_language_en(app: &tauri::AppHandle) -> bool {
    let Ok(dir) = app.path().app_data_dir() else {
        return false;
    };
    let Some(text) = read_config_text(&dir) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    value
        .get("data")
        .and_then(|d| d.get("sodium.language"))
        .and_then(|v| v.as_str())
        == Some("en")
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
    let Ok(text) = read_text_capped_no_follow(&path, 4 * 1024 * 1024) else {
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
    let _ = write_data_file_atomic(dir, "notifications.json", &text);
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

/// Delete one stored notification (intip notifikasi). Exact
/// identity match; persists immediately like clear.
#[tauri::command]
fn notifications_delete(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    service_id: String,
    at_ms: u64,
    tag: String,
    title: String,
    body: String,
) -> bool {
    let removed = {
        let mut list = state.page_notifications.lock().unwrap();
        let pos = list.iter().rposition(|n| {
            n.service_id == service_id && n.at_ms == at_ms && n.tag == tag
                && n.title == title && n.body == body
        });
        match pos {
            Some(i) => { list.remove(i); true }
            None => false,
        }
    };
    if removed {
        state.notif_save_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        persist_notifications(&app);
    }
    removed
}

/// Delete every stored notification of one service (service
/// deleted in the UI). Persists immediately like clear, so a
/// restart cannot resurrect the history.
#[tauri::command]
fn notifications_delete_service(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    service_id: String,
) -> usize {
    let removed = {
        let mut list = state.page_notifications.lock().unwrap();
        let before = list.len();
        list.retain(|n| n.service_id != service_id);
        before - list.len()
    };
    if removed > 0 {
        state.notif_save_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        persist_notifications(&app);
    }
    removed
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
    if !boot_gate_open(&state) {
        return Err("gate-blocked".to_string());
    }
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
        // Layanan baru tidak pernah di-show selama kunci
        // atau popup, walau posisinya di luar layar.
        if visibility_gate(&state).blocked {
            let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            let _ = wv.hide();
        } else {
            park_webview(&wv);
        }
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
    let layout_gen = layout_services(&app, &state, &window);
    if !wait_layout_applied(&state, layout_gen) {
        return Err("layout-timeout".to_string());
    }
    Ok(())
}

/// Error operasi window dicatat, tidak ditelan diam-diam:
/// kegagalan show dari tray harus terlihat di log.
fn log_window_op(_op: &str, result: tauri::Result<()>) {
    if result.is_err() {
        startup_log("window_op_failed");
    }
}

fn apply_window_geometry(window: &tauri::Window, geo: (f64, f64, f64, f64)) {
    let (x, y, w, h) = geo;
    log_window_op("set_size", window.set_size(LogicalSize::new(w, h)));
    log_window_op(
        "set_position",
        window.set_position(LogicalPosition::new(x, y)),
    );
}

/// Jepit geometri window yang ada ke area kerja sebelum
/// ditampilkan. Maximized tidak disentuh. Hanya operasi
/// window dan query monitor: jalur show tidak mengambil
/// lock lifecycle atau antre layanan,
/// jadi tray dan taskbar tetap responsif walau layanan
/// atau layanan sedang sibuk.
fn repair_window_geometry(app: &tauri::AppHandle, window: &tauri::Window) {
    if window.is_maximized().unwrap_or(false) {
        return;
    }
    let (Ok(size), Ok(pos)) = (window.inner_size(), window.outer_position()) else {
        startup_log("window_geometry_read_failed");
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let rect = (
        pos.x as f64 / scale,
        pos.y as f64 / scale,
        size.width as f64 / scale,
        size.height as f64 / scale,
    );
    let (areas, primary) = monitor_work_areas(app);
    if let Some(geo) = repair_show_geometry(rect, &areas, primary) {
        startup_log("window_geometry_repaired");
        apply_window_geometry(window, geo);
    }
}

/// Satu jalur tampil tepercaya untuk klik kiri tray, menu
/// Buka, peluncuran kedua tanpa --tray, dan pemulihan
/// startup tanpa tray. Window terkunci tetap tampil layar
/// PIN: fungsi ini hanya menampilkan window, tidak
/// menyentuh keadaan kunci atau layanan tersembunyi.
fn show_main_window(app: &tauri::AppHandle) {
    let started = std::time::Instant::now();
    let Some(window) = app.get_window("main") else {
        startup_log("show_main_window_missing");
        return;
    };
    let minimized = window.is_minimized().unwrap_or(false);
    if minimized {
        // Koordinat minimized tidak nyata, jadi unminimize
        // dulu; geometri diperbaiki sesudah show di bawah.
        log_window_op("unminimize", window.unminimize());
    } else {
        repair_window_geometry(app, &window);
    }
    log_window_op("show", window.show());
    if minimized {
        repair_window_geometry(app, &window);
    }
    // Bawa ke depan: always-on-top sesaat lalu lepas lagi.
    log_window_op("always_on_top_on", window.set_always_on_top(true));
    log_window_op("set_focus", window.set_focus());
    log_window_op("always_on_top_off", window.set_always_on_top(false));
    let visible = window.is_visible().unwrap_or(false);
    let still_minimized = window.is_minimized().unwrap_or(false);
    if !visible || still_minimized {
        startup_log("show_main_window_retry");
        log_window_op("unmaximize", window.unmaximize());
        let (areas, primary) = monitor_work_areas(app);
        if let Some(area) = areas.get(primary).or_else(|| areas.first()) {
            apply_window_geometry(&window, center50_geometry(*area));
        }
        log_window_op("retry_unminimize", window.unminimize());
        log_window_op("retry_show", window.show());
        log_window_op("retry_set_focus", window.set_focus());
        startup_log("show_main_window_after_retry");
    }
    startup_stage("show_main_window_done", started);
}

/// Register/unregister shortcut fokus di luar handler
/// event. Panggilan plugin global-shortcut mengantre ke
/// thread utama dan memblokir pemanggil sampai selesai;
/// dari handler Focused (thread utama) itu menunggu
/// dirinya sendiri pada startup. Keadaan fokus yang
/// belum berubah dilewati seluruhnya: setup sudah
/// mendaftarkan shortcut, jadi Focused(true) pertama
/// tidak memanggil plugin sama sekali. Worker tunggal
/// menyusul keadaan terakhir yang masuk selama ia
/// menunggu, jadi blur/fokus cepat berakhir di keadaan
/// fokus yang benar.
/// Focused dilewati hanya bila keadaan yang diminta sama
/// dan benar-benar sudah diterapkan plugin. Register yang
/// gagal sesudah retry meninggalkan applied None, jadi
/// alt-tab kembali mencoba lagi, bukan shortcut mati
/// sampai blur/fokus berikutnya mengubah desired.
/// Klaim seq set_quick_shortcut: hanya seq yang tidak
/// lebih tua dari klaim terakhir yang boleh jalan.
/// Seq sama (retry percobaan yang sama) diterima.
fn claim_quick_shortcut_seq(claimed: &mut u64, seq: u64) -> bool {
    if seq < *claimed {
        return false;
    }
    *claimed = seq;
    true
}

/// Daftarkan set shortcut satu per satu, idempoten.
/// register_multiple plugin berhenti di kegagalan pertama
/// dan meninggalkan pendaftaran sebagian tanpa tanda:
/// combo yang sudah terdaftar (swap baru saja
/// mendaftarkannya) membuat seluruh set gagal, sisanya
/// tidak pernah dicoba. Di sini yang sudah terdaftar
/// dilewati, kegagalan satu tidak menghentikan yang
/// lain, dan hasil akhir dibaca dari is_registered
/// plugin (peta handler plugin hanya berisi yang
/// benar-benar diterima OS).
fn register_shortcut_set(
    app: &tauri::AppHandle,
    shortcuts: &[tauri_plugin_global_shortcut::Shortcut],
) -> bool {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let gs = app.global_shortcut();
    for shortcut in shortcuts {
        if !gs.is_registered(*shortcut) {
            let _ = gs.register(*shortcut);
        }
    }
    shortcuts.iter().all(|shortcut| gs.is_registered(*shortcut))
}

/// Lepas set shortcut satu per satu, idempoten.
/// unregister_multiple Windows berhenti di error pertama:
/// satu combo yang memang belum terdaftar (combo baru
/// hasil StoreOnly) membuat sisa set bocor tetap hidup
/// di aplikasi lain dan peta handler plugin tidak
/// dibersihkan. Di sini yang belum terdaftar dilewati,
/// kegagalan satu tidak menghentikan yang lain.
fn unregister_shortcut_set(
    app: &tauri::AppHandle,
    shortcuts: &[tauri_plugin_global_shortcut::Shortcut],
) -> bool {
    use tauri_plugin_global_shortcut::GlobalShortcutExt;
    let gs = app.global_shortcut();
    for shortcut in shortcuts {
        if gs.is_registered(*shortcut) {
            let _ = gs.unregister(*shortcut);
        }
    }
    shortcuts
        .iter()
        .all(|shortcut| !gs.is_registered(*shortcut))
}

fn focus_shortcut_skip(desired: bool, applied: Option<bool>, focused: bool) -> bool {
    desired == focused && applied == Some(focused)
}

fn schedule_focus_shortcuts(app: &tauri::AppHandle, focused: bool) {
    schedule_focus_shortcuts_if_gen(app, focused, None);
}

/// Jadwalkan worker hanya bila generasi desired belum
/// bergerak sejak keputusan dibuat di bawah ops lock:
/// blur/fokus yang masuk selama swap tidak boleh
/// ditimpa jadwal basi dari command yang selesai
/// belakangan (combo terdaftar lagi di aplikasi lain).
/// Generasi naik di bawah desired lock yang sama,
/// jadi cek dan jadwal atomik terhadap event fokus.
fn schedule_focus_shortcuts_if_gen(
    app: &tauri::AppHandle,
    focused: bool,
    expected_gen: Option<u64>,
) {
    let state = app.state::<AppState>();
    {
        let mut desired = lock_recover(&state.focus_shortcut_desired);
        if let Some(gen) = expected_gen {
            if state
                .focus_shortcut_gen
                .load(std::sync::atomic::Ordering::SeqCst)
                != gen
            {
                return;
            }
        }
        let applied = *lock_recover(&state.focus_shortcut_applied);
        if focus_shortcut_skip(*desired, applied, focused) {
            return;
        }
        *desired = focused;
        state
            .focus_shortcut_gen
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    if state
        .focus_shortcut_worker
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    let handle = app.clone();
    let spawn_result = std::thread::Builder::new()
        .name("sodium-focus-shortcut-worker".to_string())
        .spawn(move || {
            // Panic plugin/worker tidak meninggalkan flag
            // worker=true dan applied basi selamanya:
            // applied dikosongkan, lalu desired dijadwalkan
            // lagi sesudah jeda supaya panic berulang tidak
            // memutar thread tanpa henti.
            let panic_handle = handle.clone();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || loop {
                let state = handle.state::<AppState>();
                // Desired + generasi dibaca atomik di bawah lock
                // yang sama dengan penjadwal menaikkan generasi:
                // pasangan basi (gen lama, desired baru) tidak
                // membuat worker menerapkan keadaan yang salah.
                let (focused, seen) = {
                    let desired = lock_recover(&state.focus_shortcut_desired);
                    (
                        *desired,
                        state
                            .focus_shortcut_gen
                            .load(std::sync::atomic::Ordering::SeqCst),
                    )
                };
                // Retry terbatas: register dapat gagal sesaat
                // (konflik shortcut aplikasi lain, plugin belum
                // siap) dan hasil gagal tidak boleh ditelan.
                // Register ulang membersihkan pendaftaran sebagian
                // dulu. Generasi bergerak di tengah retry berarti
                // keadaan fokus baru menang, retry lama berhenti.
                let mut applied_ok = false;
                let mut worker_combo = String::new();
                let mut worker_seq = 0u64;
                for attempt in 0..3 {
                    if attempt > 0 {
                        std::thread::sleep(std::time::Duration::from_millis(150 * attempt));
                        if state
                            .focus_shortcut_gen
                            .load(std::sync::atomic::Ordering::SeqCst)
                            != seen
                        {
                            break;
                        }
                    }
                    // Ops lock per percobaan saja, tidak selama
                    // tidur backoff: command set_quick_shortcut
                    // menunggu percobaan ini selesai, bukan retry.
                    // Menunggu ops dengan try-lock: plugin hang
                    // memegang ops, generasi fokus yang bergerak
                    // membatalkan percobaan basi ini tanpa
                    // menumpuk worker untuk keadaan yang kalah.
                    let _ops_guard = loop {
                        if state
                            .focus_shortcut_gen
                            .load(std::sync::atomic::Ordering::SeqCst)
                            != seen
                        {
                            break None;
                        }
                        match try_lock_recover(&state.focus_shortcut_ops) {
                            Some(guard) => break Some(guard),
                            None => std::thread::sleep(std::time::Duration::from_millis(25)),
                        }
                    };
                    if _ops_guard.is_none() {
                        break;
                    }
                    // Blur/fokus bisa masuk tepat sesudah ops
                    // didapat: jangan daftar set fokus ke aplikasi
                    // lain untuk generasi yang sudah kalah.
                    if state
                        .focus_shortcut_gen
                        .load(std::sync::atomic::Ordering::SeqCst)
                        != seen
                    {
                        break;
                    }
                    // Combo + seq yang benar-benar dicoba worker:
                    // event hasil basi (combo sudah diganti UI
                    // sesudah percobaan ini) dikenali dan dibuang
                    // UI, tidak menimpa status/toast yang baru.
                    worker_combo = lock_recover(&state.quick_shortcut).clone();
                    worker_seq = *lock_recover(&state.quick_shortcut_seq);
                    let quick = parse_quick_shortcut(&worker_combo);
                    let set = focus_shortcuts(quick);
                    // Satu per satu dan idempoten: pendaftaran
                    // sebagian dari percobaan gagal sebelumnya
                    // atau combo hasil swap tidak membuat set
                    // gagal total, dan unregister tidak berhenti
                    // di combo yang belum terdaftar.
                    startup_log(if focused {
                        "focus_shortcut_worker_register_enter"
                    } else {
                        "focus_shortcut_worker_unregister_enter"
                    });
                    applied_ok = if focused {
                        register_shortcut_set(&handle, &set)
                    } else {
                        unregister_shortcut_set(&handle, &set)
                    };
                    startup_log(if focused {
                        "focus_shortcut_worker_register_done"
                    } else {
                        "focus_shortcut_worker_unregister_done"
                    });
                    if applied_ok {
                        break;
                    }
                }
                if state
                    .focus_shortcut_gen
                    .load(std::sync::atomic::Ordering::SeqCst)
                    == seen
                {
                    *lock_recover(&state.focus_shortcut_applied) =
                        if applied_ok { Some(focused) } else { None };
                    if !applied_ok {
                        startup_log(if focused {
                            "focus_shortcut_register_failed"
                        } else {
                            "focus_shortcut_unregister_failed"
                        });
                    }
                    // UI wajib tahu hasil akhir worker: combo yang
                    // disimpan saat blur atau retry yang gagal
                    // tidak boleh tampil sebagai sukses di
                    // Pengaturan. Tanpa combo di payload/log.
                    let _ = handle.emit_to(
                        UI_LABEL,
                        "quick-shortcut-worker",
                        serde_json::json!({
                            "focused": focused,
                            "ok": applied_ok,
                            "combo": worker_combo,
                            "seq": worker_seq,
                        }),
                    );
                }
                if state
                    .focus_shortcut_gen
                    .load(std::sync::atomic::Ordering::SeqCst)
                    != seen
                {
                    continue;
                }
                state
                    .focus_shortcut_worker
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                // Permintaan yang masuk tepat sesudah cek terakhir:
                // generasi bergerak dan klaim bebas berarti worker
                // ini lanjut; penjadwal baru yang sudah mengklaim
                // berarti worker ini berhenti.
                if state
                    .focus_shortcut_gen
                    .load(std::sync::atomic::Ordering::SeqCst)
                    == seen
                    || state
                        .focus_shortcut_worker
                        .swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    return;
                }
            }));
            if result.is_err() {
                let state = panic_handle.state::<AppState>();
                state
                    .focus_shortcut_worker
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                *lock_recover(&state.focus_shortcut_applied) = None;
                startup_log("focus_shortcut_worker_panicked");
                std::thread::sleep(std::time::Duration::from_secs(5));
                // Desired dibaca sesudah jeda, bukan sebelum:
                // blur/fokus selama jeda tidak ditimpa jadwal
                // basi (combo terdaftar lagi di aplikasi lain
                // sesudah blur, atau mati sesudah fokus).
                let (desired, gen) = {
                    let state = panic_handle.state::<AppState>();
                    let desired = lock_recover(&state.focus_shortcut_desired);
                    (
                        *desired,
                        state
                            .focus_shortcut_gen
                            .load(std::sync::atomic::Ordering::SeqCst),
                    )
                };
                schedule_focus_shortcuts_if_gen(&panic_handle, desired, Some(gen));
            }
        });
    if spawn_result.is_err() {
        state
            .focus_shortcut_worker
            .store(false, std::sync::atomic::Ordering::SeqCst);
        *lock_recover(&state.focus_shortcut_applied) = None;
        startup_log("focus_shortcut_worker_spawn_failed");
        // Spawn gagal tidak menunggu blur/fokus berikutnya:
        // retry tertunda membaca desired segar. Bila thread
        // retry pun gagal spawn, applied None membuat event
        // fokus/blur berikutnya mencoba lagi (tidak skip).
        let retry_handle = app.clone();
        let _ = std::thread::Builder::new()
            .name("sodium-focus-shortcut-retry".to_string())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let (desired, gen) = {
                    let state = retry_handle.state::<AppState>();
                    let desired = lock_recover(&state.focus_shortcut_desired);
                    (
                        *desired,
                        state
                            .focus_shortcut_gen
                            .load(std::sync::atomic::Ordering::SeqCst),
                    )
                };
                schedule_focus_shortcuts_if_gen(&retry_handle, desired, Some(gen));
            });
    }
}

/// Layout sesudah fokus kembali ditunda ke worker tunggal:
/// restore dari taskbar atau tray tidak boleh menunggu
/// set_bounds semua webview di jalur event fokus. Ukuran
/// dibaca saat worker jalan, jadi ukuran final yang menang.
fn schedule_focus_layout(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    // Generasi dulu, klaim kemudian: permintaan yang masuk
    // selama worker tidur atau layout terlihat worker dan
    // disusul, tidak hilang di celah store false.
    state
        .focus_layout_gen
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if state
        .focus_layout_worker
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(60));
        let state = handle.state::<AppState>();
        let seen = state
            .focus_layout_gen
            .load(std::sync::atomic::Ordering::SeqCst);
        if let Some(window) = lock_recover(&state.main_window).clone() {
            apply_window_layout(&handle, &window);
        }
        if state
            .focus_layout_gen
            .load(std::sync::atomic::Ordering::SeqCst)
            != seen
        {
            continue;
        }
        state
            .focus_layout_worker
            .store(false, std::sync::atomic::Ordering::SeqCst);
        // Permintaan yang masuk tepat sesudah cek terakhir:
        // bila generasi bergerak dan klaim masih bebas,
        // worker ini lanjut; bila penjadwal baru sudah
        // mengklaim, worker ini berhenti.
        if state
            .focus_layout_gen
            .load(std::sync::atomic::Ordering::SeqCst)
            == seen
            || state
                .focus_layout_worker
                .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
    });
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
/// Claim the one restart slot. False when a restart is already
/// pending or a shutdown is already under way, so a double
/// Restart now click and a restart after tray quit both do
/// nothing extra.
fn claim_restart_pending(
    pending: &std::sync::atomic::AtomicBool,
    shutting_down: &std::sync::atomic::AtomicBool,
) -> bool {
    if shutting_down.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    !pending.swap(true, std::sync::atomic::Ordering::SeqCst)
}

/// Consume the restart slot exactly once. The shutdown thread
/// calls this after the flush: true means restart into a new
/// process, false means exit for real. A consumed or cancelled
/// slot can never relaunch a later ordinary quit.
fn consume_restart_pending(pending: &std::sync::atomic::AtomicBool) -> bool {
    pending.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// A system exit (Windows shutdown or logoff, or an ordinary
/// app.exit) that lands while a Restart now flush is pending
/// must not relaunch: cancel the restart slot so the shutdown
/// thread exits instead. Tauri marks its own restart request
/// with RESTART_EXIT_CODE; that one keeps the slot. Returns
/// true when a pending restart was cancelled.
fn cancel_restart_for_system_exit(
    pending: &std::sync::atomic::AtomicBool,
    code: Option<i32>,
) -> bool {
    if code == Some(tauri::RESTART_EXIT_CODE) {
        return false;
    }
    consume_restart_pending(pending)
}

fn begin_graceful_shutdown(app: &tauri::AppHandle) {
    let state = app.state::<AppState>();
    if state
        .shutting_down
        .swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    // Close every webview, UI included: the UI webview holds
    // the WebView2 environment alive, and a restart that only
    // closed services could relaunch onto the old browser
    // process.
    for wv in app.webviews().values() {
        let _ = wv.close();
    }
    // Give WebView2 a window to flush the profiles it just closed
    // before the process goes away; ~1.2 s still fits inside the
    // grace Windows grants apps while the machine shuts down.
    // A pending restart is consumed here, after the flush, so
    // Restart now also closes service webviews gracefully and
    // only then starts the new process. Tauri's restart request
    // cannot be prevented, so calling app.restart() first would
    // skip this flush entirely.
    let handle = app.clone();
    std::thread::spawn(move || {
        // Wait for the old WebView2 browser process to die
        // before relaunching, so the new process creates a
        // fresh environment instead of attaching to the old
        // one. Poll the webview registry
        // until empty, bounded so shutdown never hangs.
        for _ in 0..50 {
            if handle.webviews().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let state = handle.state::<AppState>();
        if consume_restart_pending(&state.restart_pending) {
            // Restart never lands in the tray: Tauri restart would
            // replay --tray, so spawn a waiter that starts normal
            // once this process is gone (single-instance safe).
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe)
                    .arg(format!("--restart-after={}", std::process::id()))
                    .spawn();
            }
            handle.exit(0);
        } else {
            handle.exit(0);
        }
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
    en: bool,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{CheckMenuItem, MenuBuilder, MenuItem};
    let open_item = MenuItem::with_id(app, "tray-open", pick(en, "Buka Sodium Dev", "Open Sodium Dev"), true, None::<&str>)?;
    let mute_item = CheckMenuItem::with_id(
        app,
        "tray-mute",
        pick(en, "Mode Senyap", "Quiet mode"),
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
        pick(en, "Kunci Sodium Dev", "Lock Sodium Dev"),
        lock_configured,
        None::<&str>,
    )?;
    // "Bebaskan RAM" (v0.18.0): forwarded to the UI as an event,
    // exactly like tray-mute — the UI owns the action and its
    // toast (see the "free-ram" event).
    let free_ram_item = MenuItem::with_id(app, "tray-free-ram", pick(en, "Bebaskan RAM", "Free up RAM"), true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "tray-quit", pick(en, "Keluar", "Quit"), true, None::<&str>)?;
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
    let menu = make_tray_menu(app, false, false, false)?;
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
            // Tray quit is an ordinary exit, never a relaunch:
            // clear any restart still waiting for its flush.
            "tray-quit" => {
                app.state::<AppState>()
                    .restart_pending
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                begin_graceful_shutdown(app);
            }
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
    // Gerbang boot/PIN fail-closed di Rust: switch sebelum
    // initLockGate selesai atau saat terkunci ditolak utuh,
    // webview tidak dibuat dan slot aktif tidak berubah.
    // Inert di UI saja tidak cukup untuk invoke langsung.
    if !boot_gate_open(&state) {
        return Err("gate-blocked".to_string());
    }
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
    let layout_gen = layout_services(&app, &state, &window);
    if !wait_layout_applied(&state, layout_gen) {
        // Layout belum terbukti mendarat: jangan beri fokus,
        // jangan klaim switch sukses ke UI.
        return Err("layout-timeout".to_string());
    }
    // Ganti layanan saat kunci, popup, atau modal hanya
    // mengganti slot aktif; fokus tidak dicuri dari PIN
    // atau panel, dan pane tidak di-show oleh fokus.
    grant_service_focus(
        &state,
        || {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.set_focus();
            }
        },
        || { focus_ui_webview(&app); },
    );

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
async fn focus_active_service(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let label = state.active.lock().unwrap().clone();
    if let Some(label) = label {
        grant_service_focus(
            &state,
            || {
                if let Some(wv) = app.get_webview(&label) {
                    let _ = wv.set_focus();
                }
            },
            || { focus_ui_webview(&app); },
        );
    }
    Ok(())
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
/// Async dan menunggu layout mendarat: await di UI
/// berarti flag sudah diterapkan pass pemilik, bukan
/// sekadar terdaftar. Pemilik yang berjalan di thread
/// utama tetap bebas menyelesaikan pass-nya, karena
/// perintah ini menunggu di thread pool.
#[tauri::command]
async fn set_services_visible(app: tauri::AppHandle, state: State<'_, AppState>, visible: bool, boot_gen: Option<u64>) -> Result<(), String> {
    // Show ditolak selama terkunci atau gerbang boot belum
    // selesai: satu-satunya jalan show adalah unlock yang
    // membuka gerbang Rust lebih dulu. Hide selalu boleh.
    if visible && !boot_gate_open(&state) {
        return Err("gate-blocked".to_string());
    }
    // Flip flag di bawah kunci, fokus WebView2 di luar
    // kunci (anti siklus deadlock thread utama). Klaim
    // generasi boot di dalam kunci yang sama: hide basi
    // percobaan lama tidak menyembunyikan layanan sesudah
    // retry/unlock menampilkan lagi.
    let gen_ok = transition_focus_gate(&state, || {
        if !claim_boot_gen(&state, boot_gen) {
            return false;
        }
        *lock_recover(&state.services_hidden) = !visible;
        if !visible {
            *lock_recover(&state.services_parked) = false;
            *lock_recover(&state.preview_parked) = false;
            *lock_recover(&state.preview_intent) = false;
        }
        true
    });
    if !gen_ok {
        startup_log("boot_invoke_stale_rejected");
        return Err("boot-invoke-stale".to_string());
    }
    let mut focus_ok = true;
    if !visible {
        focus_ok = focus_ui_webview(&app);
    }
    let link_open = *lock_recover(&state.link_open);
    if !visible || link_open {
        let mut hide_ok = true;
        for wv in app.webviews().values() {
            if wv.label().starts_with("service-") {
                hide_ok &= wv.hide().is_ok();
            } else if wv.label() == POPUP_LABEL {
                // Popup tidak di-show di sini. Pass pemilik
                // di bawah yang memutuskan dari gerbang
                // terbaru, jadi unlock bersamaan modal atau
                // kunci baru tidak menampilkan popup di atasnya.
                hide_ok &= wv.hide().is_ok();
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
        }
        if !hide_ok {
            return Err("hide-failed".to_string());
        }
        if !focus_ok {
            return Err("focus-failed".to_string());
        }
        // Hide langsung di atas hanya lapisan pertama. Pass
        // pemilik yang sedang berjalan membaca ulang gerbang
        // sebelum tiap show, dan trailing layout di sini
        // wajib menyusul dengan keadaan terbaru. Tunggu
        // trailing itu sebelum menjawab UI.
        // Tanpa window utama tidak ada layout yang bisa
        // dibuktikan mendarat: Err fail-closed, bukan Ok
        // kosong yang diklaim UI sebagai hide terbukti.
        let Some(window) = lock_recover(&state.main_window).clone() else {
            return Err("layout-unavailable".to_string());
        };
        let layout_gen = layout_services(&app, &state, &window);
        if !wait_layout_applied(&state, layout_gen) {
            return Err("layout-timeout".to_string());
        }
        // Fokus dibuktikan terakhir, sesudah layout hide
        // mendarat: set_focus sebelum pass tidak membuktikan
        // fokus OS masih di UI sesudah pass selesai.
        if !focus_ui_webview(&app) {
            return Err("focus-failed".to_string());
        }
        return Ok(());
    }
    let Some(window) = lock_recover(&state.main_window).clone() else {
        // Show tanpa window tidak terbukti: sembunyikan
        // lagi dan Err, UI tetap terkunci.
        transition_focus_gate(&state, || {
            *lock_recover(&state.services_hidden) = true;
        });
        for wv in app.webviews().values() {
            if wv.label().starts_with("service-") || wv.label() == POPUP_LABEL {
                let _ = wv.hide();
            }
        }
        return Err("layout-unavailable".to_string());
    };
    {
        let layout_gen = layout_services(&app, &state, &window);
        if !wait_layout_applied(&state, layout_gen) {
            // Show belum terbukti = belum unlock. Sembunyikan
            // lagi di Rust sekarang juga: UI tetap terkunci
            // dan mengunci ulang, trailing pass berikutnya
            // membaca gerbang tertutup, bukan menampilkan
            // pane di atas layar kunci.
            transition_focus_gate(&state, || {
                *lock_recover(&state.services_hidden) = true;
            });
            for wv in app.webviews().values() {
                if wv.label().starts_with("service-") || wv.label() == POPUP_LABEL {
                    let _ = wv.hide();
                }
            }
            layout_services(&app, &state, &window);
            return Err("layout-timeout".to_string());
        }
    }
    // Unlock tidak hide popup sendiri: pass pemilik di
    // atas sudah memutuskan dari gerbang terbaru. Hide
    // tanpa syarat di sini dapat mendarat sesudah popup
    // yang baru dibuka tampil, meninggalkan popup terbuka
    // tetapi tersembunyi tanpa layout penyusul.
    Ok(())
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
/// Async dan menunggu layout mendarat, seperti
/// set_services_visible: panel modal di UI baru tampil
/// sesudah await ini, jadi pane wajib sudah parkir.
#[tauri::command]
async fn set_services_parked(app: tauri::AppHandle, state: State<'_, AppState>, parked: bool) -> Result<(), String> {
    // Kunci menang atas modal: park yang mendarat sesudah
    // kunci naik (openPanel yang sedang await) ditolak,
    // supaya unlock tidak mewarisi park tanpa modal.
    let parked = transition_focus_gate(&state, || {
        let effective = parked && !*lock_recover(&state.services_hidden);
        *lock_recover(&state.services_parked) = effective;
        effective
    });
    if parked {
        focus_ui_webview(&app);
    }
    if parked {
        if let Some(wv) = app.get_webview(POPUP_LABEL) {
            let _ = wv.hide();
        }
        // Pindahkan pane keluar layar sekarang juga, tetap
        // tampil pada ukuran akhirnya. Pass lama yang sudah
        // memproses pane tidak dapat menampilkannya lagi di
        // atas modal, dan pass yang belum memproses membaca
        // gerbang modal sebelum show. Layout trailing lalu
        // menetapkan rect parkir yang persis.
        for label in [
            lock_recover(&state.active).clone(),
            lock_recover(&state.companion).clone(),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
        }
    }
    if let Some(window) = lock_recover(&state.main_window).clone() {
        let layout_gen = layout_services(&app, &state, &window);
        if !wait_layout_applied(&state, layout_gen) {
            return Err("layout-timeout".to_string());
        }
    }
    // Unpark tidak show popup sendiri: pass pemilik di
    // atas sudah mengembalikan popup hanya bila masih
    // terbuka tanpa kunci atau modal.
    Ok(())
}

/// Park or restore the panes while the notification
/// reading preview is open. The preview is modal over
/// the whole window: panes park off-screen at final
/// size so the UI scrim, not a service page, receives
/// the outside click that closes the preview. Its own
/// flag, separate from the modal park, so neither
/// owner can unpark the panes under the other. Lock
/// and link popup win: a park landing after either
/// rose is refused, and locking clears the flag, so
/// unlock never inherits a preview park. Async and
/// waits for the layout, like set_services_parked:
/// the preview only shows after the panes are parked.
#[tauri::command]
async fn set_preview_parked(app: tauri::AppHandle, state: State<'_, AppState>, parked: bool, gen: u64) -> Result<bool, String> {
    let parked = transition_focus_gate(&state, || {
        // Generasi lama: operasi ini sudah dibatalkan
        // disarm/close yang lebih baru. Jangan sentuh
        // flag generasi baru, jangan parkir, jangan
        // unpark di bawah pemilik yang lebih baru.
        if !preview_gen_fresh(gen, *lock_recover(&state.preview_gen)) {
            return false;
        }
        *lock_recover(&state.preview_gen) = gen;
        let effective = preview_park_effective(
            parked,
            *lock_recover(&state.services_hidden),
            *lock_recover(&state.link_open),
        );
        *lock_recover(&state.preview_parked) = effective;
        // Intent mengikuti hasil akhir: parkir ditolak atau
        // preview tutup melepas blokir popup, parkir yang
        // mendarat mempertahankannya selama preview hidup.
        *lock_recover(&state.preview_intent) = effective;
        effective
    });
    if parked {
        focus_ui_webview(&app);
    }
    if parked {
        // Move the panes off-screen now, still shown at
        // final size; the owner pass below settles the
        // exact parked rects, and a pass already running
        // re-reads the gate before any show.
        let (active, companion) = {
            let active = lock_recover(&state.active);
            let companion = lock_recover(&state.companion);
            (active.clone(), companion.clone())
        };
        for label in [active, companion].into_iter().flatten() {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
        }
    }
    if let Some(window) = lock_recover(&state.main_window).clone() {
        let layout_gen = layout_services(&app, &state, &window);
        if !wait_layout_applied(&state, layout_gen) {
            // Parkir atau unpark belum terbukti: Err, bukan
            // Ok(false) yang ambigu dengan unpark sukses.
            // Preview tidak tampil, switch tidak lanjut ke
            // pane yang mungkin masih parkir. Lepas flag
            // supaya pane tidak terdampar dan trailing
            // layout mengembalikan keadaan.
            transition_focus_gate(&state, || {
                *lock_recover(&state.preview_parked) = false;
                *lock_recover(&state.preview_intent) = false;
            });
            layout_services(&app, &state, &window);
            return Err("layout-timeout".to_string());
        }
    }
    // Nilai efektif untuk UI: false berarti parkir ditolak
    // (kunci atau popup tautan menang) dan preview tidak
    // boleh tampil sama sekali.
    Ok(parked)
}

/// Tandai niat membuka preview sebelum parkir antre di
/// UI. Intent yang mendarat memblokir popup tautan lewat
/// gerbang, jadi invoke popup tidak dapat menyalip antre
/// parkir lalu membatalkan parkir efektif. Intent juga
/// memarkir pane di gerbang layout dan memindahkannya
/// keluar layar di dalam mutex gerbang yang sama, jadi
/// tidak ada jeda intent-ke-parkir tempat klik native
/// masih mendarat di halaman layanan, dan pass layout
/// lama tidak dapat menampilkan pane lagi sesudah flip.
/// Intent ditolak bila kunci atau popup sudah menang;
/// UI membatalkan pembukaan dan membersihkan isi.
/// Menutup intent selalu boleh dan layout pemilik
/// mengembalikan pane bila tidak ada pemilik parkir lain.
#[tauri::command]
async fn set_preview_intent(app: tauri::AppHandle, state: State<'_, AppState>, open: bool, gen: u64) -> Result<bool, String> {
    let ok = transition_focus_gate(&state, || {
        // Intent generasi lama yang mendarat sesudah
        // unpark generasi baru ditolak utuh: tanpa ini
        // intent memarkir pane sesudah UI off dan scrim
        // hilang, konten kosong tanpa jalan pulih.
        if !preview_gen_fresh(gen, *lock_recover(&state.preview_gen)) {
            return false;
        }
        *lock_recover(&state.preview_gen) = gen;
        if !open {
            *lock_recover(&state.preview_intent) = false;
            return true;
        }
        let ok = preview_park_effective(
            true,
            *lock_recover(&state.services_hidden),
            *lock_recover(&state.link_open),
        );
        if ok {
            *lock_recover(&state.preview_intent) = true;
        }
        ok
    });
    if ok && open {
        // Flip sudah mendarat; operasi WebView2 di luar
        // focus_gate. Pass layout lama membaca intent dan
        // tidak menampilkan pane lagi; trailing di bawah
        // menetapkan rect parkir persis.
        focus_ui_webview(&app);
        let (active, companion) = {
            let active = lock_recover(&state.active);
            let companion = lock_recover(&state.companion);
            (active.clone(), companion.clone())
        };
        for label in [active, companion].into_iter().flatten() {
            if let Some(wv) = app.get_webview(&label) {
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
            }
        }
    }
    if let Some(window) = lock_recover(&state.main_window).clone() {
        layout_services(&app, &state, &window);
    }
    Ok(ok)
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
async fn set_drawer_open(app: tauri::AppHandle, state: State<'_, AppState>, open: bool) -> Result<(), String> {
    *state.drawer_open.lock().unwrap() = open;
    if let Some(window) = state.main_window.lock().unwrap().clone() {
        let layout_gen = layout_services(&app, &state, &window);
        // Strip belum terbukti mendarat: UI tidak membuka
        // panel/fokus di geometri lama dan mengulang sync.
        if !wait_layout_applied(&state, layout_gen) {
            return Err("layout-timeout".to_string());
        }
    }
    Ok(())
}

/// Set the shared drawer strip width (panel geser). The UI
/// persists the preference; Rust only clamps and relayouts so
/// the active service widens as the panel narrows.
#[tauri::command]
fn set_drawer_width(app: tauri::AppHandle, state: State<'_, AppState>, width: f64) {
    // Selama drag, thread polling Rust pemilik lebar.
    // Perintah lain tidak ikut antre layout native.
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
/// owner: the UI pointermove path no longer invokes layout,
/// because two drivers queued full layouts faster than
/// WebView2 could apply them and the app went not
/// responding. This thread polls the cursor about once per
/// frame, reads only the latest position (no queue of stale
/// widths), ignores unchanged widths, and runs the preview
/// layout that touches visible panes and the popup only.
/// The full layout runs once when the drag ends, so parked
/// webviews catch up to the final parked size exactly once.
/// Width is measured from the strip's right edge (window
/// inner right minus the right rail) to the cursor, plus
/// the grab offset inside the handle so the edge does not
/// jump. Esc/pointercancel arrive through
/// drawer_drag_stop(cancel=true) and restore the start width.
#[tauri::command]
fn drawer_drag_start(app: tauri::AppHandle, state: State<'_, AppState>, grab_offset: f64) {
    if state.drawer_dragging.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    state
        .drawer_drag_cancel
        .store(false, std::sync::atomic::Ordering::SeqCst);
    *state.drawer_drag_start_w.lock().unwrap() = *state.drawer_w.lock().unwrap();
    let grab = if grab_offset.is_finite() { grab_offset.clamp(0.0, 24.0) } else { 0.0 };
    std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        // Denyut sesi untuk watchdog UI: event lebar hanya
        // dikirim saat lebar berubah, jadi drag sah yang
        // ditahan diam tanpa denyut akan dibunuh watchdog
        // 15 detik di UI. Denyut hanya jalan selama tombol
        // masih ditahan dan panel masih terbuka, karena
        // keadaan stop di bawah mengakhiri thread lebih dulu.
        let mut last_alive = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(16));
            let state = app.state::<AppState>();
            let stop = !state.drawer_dragging.load(std::sync::atomic::Ordering::SeqCst)
                || !left_button_down()
                || !*state.drawer_open.lock().unwrap()
                || std::time::Instant::now() > deadline;
            if stop {
                state.drawer_dragging.store(false, std::sync::atomic::Ordering::SeqCst);
                if state
                    .drawer_drag_cancel
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    *state.drawer_w.lock().unwrap() =
                        clamp_drawer_width(*state.drawer_drag_start_w.lock().unwrap());
                }
                let w = *state.drawer_w.lock().unwrap();
                // Layout penuh sekali di akhir: webview parkir
                // menyusul ukuran akhir, pane terlihat final.
                if let Some(window) = state.main_window.lock().unwrap().clone() {
                    let layout_gen = layout_services(&app, &state, &window);
                    wait_layout_applied(&state, layout_gen);
                }
                let _ = app.emit_to(UI_LABEL, "drawer-drag-end", w);
                return;
            }
            let window = match state.main_window.lock().unwrap().clone() {
                Some(w) => w,
                None => continue,
            };
            let Ok(pos) = window.cursor_position() else { continue };
            let scale = window.scale_factor().unwrap_or(1.0);
            if scale <= 0.0 { continue; }
            let size = logical_inner_size(&window);
            let x = pos.x / scale;
            let current = *state.drawer_w.lock().unwrap();
            if let Some(w) = drawer_drag_next_width(current, size.width, x, grab) {
                *state.drawer_w.lock().unwrap() = w;
                let layout_gen = layout_services_drag_preview(&app, &state, &window);
                wait_layout_applied(&state, layout_gen);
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
    state.drawer_dragging.store(false, std::sync::atomic::Ordering::SeqCst);
}
/// Rail width from the UI sidebar mode (v0.20.0): 60 for
/// Ringkas Sangat kecil, 76 for Ringkas, 184 for Lengkap.
/// Anything else is ignored so native bounds match the rail.
#[tauri::command]
fn set_sidebar_width(app: tauri::AppHandle, state: State<'_, AppState>, width: f64) {
    let w = if (width - 60.0).abs() < 0.5 {
        60.0
    } else if (width - 184.0).abs() < 0.5 {
        184.0
    } else {
        SIDEBAR_W
    };
    let changed = {
        let mut cur = state.sidebar_w.lock().unwrap();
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

/// Rencana swap combo quick shortcut terhadap keadaan
/// fokus worker. Combo sama yang sudah diterapkan tidak
/// disentuh sama sekali: UI mendorong combo tersimpan
/// tiap startup, unregister+register ulang di jalur boot
/// hanya membuka celah hang/flash tanpa guna. Combo baru
/// saat jendela tidak fokus hanya disimpan: mendaftarkan
/// combo baru sementara shortcut lain dilepas karena blur
/// membuat combo itu hidup di aplikasi lain. Worker
/// mendaftarkannya pada Focused(true) berikutnya.
#[derive(Debug, PartialEq, Eq)]
enum QuickShortcutPlan {
    Noop,
    StoreOnly,
    SwapRegistered,
    RetryWorker,
}

fn quick_shortcut_plan(
    same_combo: bool,
    desired_focused: bool,
    applied: Option<bool>,
) -> QuickShortcutPlan {
    if same_combo {
        if applied == Some(desired_focused) {
            QuickShortcutPlan::Noop
        } else {
            QuickShortcutPlan::RetryWorker
        }
    } else if desired_focused {
        QuickShortcutPlan::SwapRegistered
    } else {
        QuickShortcutPlan::StoreOnly
    }
}

/// Hasil set_quick_shortcut yang jujur ke UI: combo hanya
/// "registered" bila plugin membuktikan terdaftar,
/// "stored" bila disimpan saat jendela tidak fokus dan
/// baru didaftarkan worker pada fokus berikutnya,
/// "pending" bila worker retry yang menentukan hasil
/// akhir (event quick-shortcut-worker), "stale" bila
/// permintaan ini sudah digantikan yang lebih baru.
#[derive(serde::Serialize)]
struct QuickShortcutOutcome {
    status: &'static str,
}

/// Set the quick-switcher shortcut (v0.19.10 gabungan). The
/// new combo is registered for real: if another app already
/// owns it, registration fails, the old combo is restored,
/// and the error reaches the UI instead of failing silently.
/// "off" unregisters and stores the off state.
/// Async + spawn_blocking: panggilan plugin mengantre ke
/// thread utama dan memblokir pemanggil, command sinkron
/// di thread utama menunggu dirinya sendiri. Swap
/// diserialisasi dengan worker fokus lewat
/// focus_shortcut_ops dan memperbarui applied, jadi
/// keadaan worker tidak basi sesudah combo diganti.
/// Seq dari UI menolak invoke basi yang mendarat
/// terlambat sesudah timeout UI. Bukti terdaftar/lepas
/// dibaca dari is_registered plugin, bukan dari Ok
/// panggilan yang dapat berhenti di tengah set.
#[derive(serde::Serialize)]
struct QuickShortcutState {
    combo: String,
    display: String,
    invalid: bool,
    status: &'static str,
}

/// Combo yang benar-benar dipegang Rust dari config
/// startup: UI menyinkronkan variabel/label/lokal dari
/// sini, bukan mendorong combo lokal basi menimpanya.
#[tauri::command]
async fn quick_shortcut_state(app: tauri::AppHandle) -> QuickShortcutState {
    // Baca config disk di spawn_blocking: command sinkron
    // membaca berkas di thread utama adalah kelas hang
    // startup yang sama. Combo effective Rust tetap
    // sumber pendaftaran; display/invalid dari config
    // supaya label reserved dan status failed jujur.
    let handle = app.clone();
    let saved = tauri::async_runtime::spawn_blocking(move || {
        match handle.path().app_data_dir() {
            Ok(dir) => saved_quick_shortcut_from(&read_config_state(&dir)),
            Err(_) => SavedQuickShortcut {
                effective: "off".to_string(),
                display: "off".to_string(),
                invalid: true,
            },
        }
    })
    .await
    .unwrap_or(SavedQuickShortcut {
        effective: "off".to_string(),
        display: "off".to_string(),
        invalid: true,
    });
    let state = app.state::<AppState>();
    let combo = lock_recover(&state.quick_shortcut).clone();
    let desired = *lock_recover(&state.focus_shortcut_desired);
    let applied = *lock_recover(&state.focus_shortcut_applied);
    // Pengguna sudah mengganti combo sesudah startup:
    // combo Rust menang atas display config lama.
    let (display, invalid) = if combo != saved.effective {
        (combo.clone(), false)
    } else {
        (saved.display, saved.invalid)
    };
    let status = if invalid { "failed" }
        else if combo == "off" { "stored" }
        else if applied == Some(true) && desired { "registered" }
        else if applied == Some(false) && !desired { "stored" }
        else { "pending" };
    QuickShortcutState { combo, display, invalid, status }
}

#[tauri::command]
async fn set_quick_shortcut(
    app: tauri::AppHandle,
    _state: State<'_, AppState>,
    combo: String,
    seq: u64,
) -> Result<QuickShortcutOutcome, String> {
    startup_log("quick_shortcut_set_enter");
    // Kanonik sejak pintu masuk: invoke langsung
    // nonkanonik tidak menyimpan string berbeda untuk
    // shortcut sama, duplikat/reserved ditolak.
    let Some(combo) = canonical_quick_shortcut(&combo) else {
        startup_log("quick_shortcut_set_failed");
        return Err("quick-shortcut-invalid".to_string());
    };
    let handle = app.clone();
    // Ok((status, jadwalkan_worker_desired)) atau
    // Err((kode_error, jadwalkan_worker_desired)).
    let outcome = tauri::async_runtime::spawn_blocking(
        move || -> Result<(&'static str, Option<(bool, u64)>), (String, Option<(bool, u64)>)> {
            use tauri_plugin_global_shortcut::GlobalShortcutExt;
            let state = handle.state::<AppState>();
            // Klaim seq sebelum menunggu ops: permintaan
            // lebih baru yang datang selama swap lama
            // berjalan membuat swap lama basi, dan cek
            // ulang di bawah ops menolaknya sebelum
            // menyentuh plugin.
            if !claim_quick_shortcut_seq(
                &mut lock_recover(&state.quick_shortcut_seq),
                seq,
            ) {
                return Ok(("stale", None));
            }
            // Log sebelum/sesudah ops: enter tanpa
            // ops_acquired = antre worker/plugin hang,
            // ops_acquired tanpa done = plugin hang di swap.
            startup_log("quick_shortcut_set_waiting_ops");
            // Plugin hang memegang ops tidak bisa
            // dibatalkan, tetapi permintaan yang sudah
            // digantikan seq lebih baru pergi sebagai
            // stale: hanya apply terbaru yang menunggu
            // ops, thread blocking lama tidak menumpuk.
            let _ops_guard = loop {
                if seq < *lock_recover(&state.quick_shortcut_seq) {
                    return Ok(("stale", None));
                }
                match try_lock_recover(&state.focus_shortcut_ops) {
                    Some(guard) => break guard,
                    None => std::thread::sleep(
                        std::time::Duration::from_millis(25),
                    ),
                }
            };
            startup_log("quick_shortcut_set_ops_acquired");
            if seq < *lock_recover(&state.quick_shortcut_seq) {
                return Ok(("stale", None));
            }
            let gs = handle.global_shortcut();
            let old_combo = canonical_quick_shortcut(
                &lock_recover(&state.quick_shortcut).clone(),
            )
            .unwrap_or_else(|| lock_recover(&state.quick_shortcut).clone());
            let (desired, desired_gen) = {
                let desired = lock_recover(&state.focus_shortcut_desired);
                (
                    *desired,
                    state
                        .focus_shortcut_gen
                        .load(std::sync::atomic::Ordering::SeqCst),
                )
            };
            let applied = *lock_recover(&state.focus_shortcut_applied);
            match quick_shortcut_plan(old_combo == combo, desired, applied) {
                QuickShortcutPlan::Noop => Ok((
                    if desired { "registered" } else { "stored" },
                    None,
                )),
                QuickShortcutPlan::RetryWorker => Ok(("pending", Some((desired, desired_gen)))),
                QuickShortcutPlan::StoreOnly => {
                    // Combo lama bisa masih terdaftar bila
                    // unregister blur belum jalan/gagal:
                    // lepas dan buktikan lepas sebelum combo
                    // baru disimpan. Masih terdaftar berarti
                    // combo lama tetap yang berlaku di Rust
                    // dan UI, worker blur menyusul melepas
                    // set penuh; combo baru tidak disimpan
                    // diam-diam di atas kebocoran itu.
                    if let Some(old) = parse_quick_shortcut(&old_combo) {
                        if gs.is_registered(old) {
                            let _ = gs.unregister(old);
                        }
                        if gs.is_registered(old) {
                            *lock_recover(&state.focus_shortcut_applied) = None;
                            startup_log("quick_shortcut_store_old_still_registered");
                            return Err((
                                "quick-shortcut-old-still-registered".to_string(),
                                Some((false, desired_gen)),
                            ));
                        }
                    }
                    *lock_recover(&state.quick_shortcut) = combo;
                    startup_log("quick_shortcut_stored_unfocused");
                    // Fokus bisa kembali selama unregister
                    // lama: jadwal/status mengikuti desired
                    // segar, bukan desired basi awal swap.
                    let (now_desired, now_gen) = {
                        let desired = lock_recover(&state.focus_shortcut_desired);
                        (
                            *desired,
                            state
                                .focus_shortcut_gen
                                .load(std::sync::atomic::Ordering::SeqCst),
                        )
                    };
                    if now_desired {
                        Ok(("pending", Some((true, now_gen))))
                    } else if applied == Some(false) && now_gen == desired_gen {
                        Ok(("stored", None))
                    } else {
                        Ok(("pending", Some((false, now_gen))))
                    }
                }
                QuickShortcutPlan::SwapRegistered => {
                    let old_shortcut = parse_quick_shortcut(&old_combo);
                    let new_shortcut = if combo == "off" {
                        None
                    } else {
                        parse_quick_shortcut(&combo)
                    };
                    if let Some(old) = old_shortcut {
                        if gs.is_registered(old) {
                            let _ = gs.unregister(old);
                        }
                        if gs.is_registered(old) {
                            // Combo lama tidak bisa dilepas:
                            // jangan daftarkan combo baru di
                            // atasnya (dua combo hidup) dan
                            // jangan klaim combo baru berlaku.
                            *lock_recover(&state.focus_shortcut_applied) = None;
                            startup_log("quick_shortcut_swap_old_still_registered");
                            return Err((
                                "quick-shortcut-old-still-registered".to_string(),
                                Some((true, desired_gen)),
                            ));
                        }
                    }
                    // Blur selama unregister lama: combo baru
                    // disimpan saja, jangan didaftarkan ke
                    // aplikasi lain walau sesaat. Worker blur
                    // melepas sisa set dan melapor ke UI.
                    let (now_desired, now_gen) = {
                        let desired = lock_recover(&state.focus_shortcut_desired);
                        (
                            *desired,
                            state
                                .focus_shortcut_gen
                                .load(std::sync::atomic::Ordering::SeqCst),
                        )
                    };
                    if !now_desired && new_shortcut.is_some() {
                        *lock_recover(&state.quick_shortcut) = combo;
                        *lock_recover(&state.focus_shortcut_applied) = None;
                        startup_log("quick_shortcut_stored_blur_during_swap");
                        return Ok(("pending", Some((false, now_gen))));
                    }
                    if let Some(new_s) = new_shortcut {
                        if !gs.is_registered(new_s) {
                            let _ = gs.register(new_s);
                        }
                        if !gs.is_registered(new_s) {
                            // Combo baru ditolak OS (dipakai
                            // aplikasi lain): pulihkan combo
                            // lama dan buktikan. Gagal pulih
                            // dilaporkan apa adanya ke UI,
                            // bukan janji combo lama berlaku.
                            // Blur selama register baru gagal:
                            // combo lama jangan dipulihkan ke
                            // aplikasi lain. Ia tetap combo
                            // tersimpan, worker blur/fokus
                            // berikutnya yang menentukan.
                            let (now_desired, now_gen) = {
                                let desired =
                                    lock_recover(&state.focus_shortcut_desired);
                                (
                                    *desired,
                                    state
                                        .focus_shortcut_gen
                                        .load(std::sync::atomic::Ordering::SeqCst),
                                )
                            };
                            if !now_desired {
                                *lock_recover(&state.focus_shortcut_applied) = None;
                                startup_log("quick_shortcut_swap_failed_blur");
                                return Err((
                                    "quick-shortcut-swap-failed-restored-pending"
                                        .to_string(),
                                    Some((false, now_gen)),
                                ));
                            }
                            let restored = match old_shortcut {
                                Some(old) => {
                                    if !gs.is_registered(old) {
                                        let _ = gs.register(old);
                                    }
                                    gs.is_registered(old)
                                }
                                None => true,
                            };
                            *lock_recover(&state.focus_shortcut_applied) =
                                if restored && applied == Some(true) {
                                    Some(true)
                                } else {
                                    None
                                };
                            startup_log("quick_shortcut_swap_failed");
                            return if restored {
                                Err((
                                    if applied == Some(true) {
                                        "quick-shortcut-swap-failed-restored"
                                    } else {
                                        "quick-shortcut-swap-failed-restored-pending"
                                    }
                                    .to_string(),
                                    if applied == Some(true) {
                                        None
                                    } else {
                                        Some((true, desired_gen))
                                    },
                                ))
                            } else {
                                Err((
                                    "quick-shortcut-swap-failed-unrestored".to_string(),
                                    Some((true, desired_gen)),
                                ))
                            };
                        }
                    }
                    *lock_recover(&state.quick_shortcut) = combo;
                    if applied == Some(true) {
                        // Set fokus lain sudah terbukti
                        // terdaftar dan combo baru terbukti
                        // di atas: hasil akhir terbukti.
                        *lock_recover(&state.focus_shortcut_applied) = Some(true);
                        Ok(("registered", None))
                    } else {
                        // Set fokus lain belum terbukti
                        // (applied None/false): worker
                        // mendaftarkan set penuh satu per
                        // satu, combo baru yang sudah
                        // terdaftar dilewati, hasil akhir
                        // dilaporkan event worker ke UI.
                        Ok(("pending", Some((true, desired_gen))))
                    }
                }
            }
        },
    )
    .await
    .map_err(|e| {
        // Panic spawn_blocking/plugin: log failed tetap
        // tercatat, ops poison dipulihkan try_lock_recover
        // pada apply berikut.
        startup_log("quick_shortcut_set_failed");
        e.to_string()
    })?;
    match outcome {
        Ok((status, schedule)) => {
            startup_log("quick_shortcut_set_done");
            if let Some((desired, gen)) = schedule {
                schedule_focus_shortcuts_if_gen(&app, desired, Some(gen));
            }
            Ok(QuickShortcutOutcome { status })
        }
        Err((code, schedule)) => {
            startup_log("quick_shortcut_set_failed");
            if let Some((desired, gen)) = schedule {
                schedule_focus_shortcuts_if_gen(&app, desired, Some(gen));
            }
            Err(code)
        }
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
    if !boot_gate_open(&state) {
        return Err("gate-blocked".to_string());
    }
    let gate_ok = transition_focus_gate(&state, || {
        let gate = visibility_gate(&state);
        if gate.popup_blocked && !gate.link_open {
            return false;
        }
        *lock_recover(&state.link_open) = true;
        true
    });
    if !gate_ok {
        return Err("gate-blocked".to_string());
    }
    focus_ui_webview(&app);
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
        // Popup lama disembunyikan dan dikeluarkan layar
        // sebelum navigasi. Bounds layar dan show hanya
        // dari pass pemilik di akhir perintah ini, sesudah
        // layanan sembunyi dan gerbang dibaca ulang.
        // Hide/park/navigate di luar focus_gate; gerbang
        // dicek ulang sesudahnya dan trailing layout di
        // akhir perintah memutuskan show dari gerbang baru.
        let _ = wv.hide();
        let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
        let _ = wv.navigate(parsed);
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
        let mut builder = WebviewBuilder::new(POPUP_LABEL, WebviewUrl::External(parsed.clone()))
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
        builder = with_browser_args(builder);
        let (_pos, size) = popup_bounds(&window, *lock_recover(&state.drawer_open), sidebar_w(&state), *lock_recover(&state.drawer_w));
        // Initial load state before add_child (v0.19.1),
        // like services: the first NavigationStarting may
        // fire before the watchers attach.
        let incarnation = begin_load_state(&app, &state, POPUP_LABEL, &url);
        popup_incarnation_slot
            .store(incarnation, std::sync::atomic::Ordering::SeqCst);
        // Popup pertama lahir di luar layar pada ukuran
        // akhirnya, lalu langsung hidden. Ia tidak pernah
        // tampil di bounds layar sebelum gerbang pemilik
        // memutuskan di akhir perintah ini.
        // add_child + hide atomik terhadap flip gerbang:
        // pass layout tidak dapat show popup pertama sebelum
        // hide ini, dan kunci yang naik menunggu lalu
        // menyembunyikannya lewat jalur kunci.
        // add_child di luar focus_gate: pembuatan WebView2
        // dapat menunggu thread utama. Popup lahir di luar
        // layar dan langsung hide; pass pemilik trailing
        // yang memutuskan show dari gerbang terbaru.
        let wv = match window.add_child(
            builder,
            LogicalPosition::new(PARK_POS, PARK_POS),
            size,
        ) {
            Ok(wv) => {
                let _ = wv.hide();
                let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
                wv
            }
            Err(e) => {
                clear_load_state(&app, &state, POPUP_LABEL, Some(incarnation));
                return Err(e.to_string());
            }
        };
        attach_popup_watchers(&app, &wv, incarnation);
        // Download observer (v0.14.0), same as the services.
        attach_download_observer(&app, &wv, "link-popup", Some(incarnation));
    }
    // Popup terbuka mengubah layanan menjadi terhalang.
    // Trailing layout wajib ada supaya pass lama yang sedang
    // berjalan tidak show layanan di atas popup sesudah
    // hide langsung di atas. Perintah ini async, jadi aman
    // menunggu generasi itu selesai sebelum kembali.
    let layout_gen = layout_services(&app, &state, &window);
    if !wait_layout_applied(&state, layout_gen) {
        // Layout popup belum terbukti: tutup gerbang popup
        // dan sembunyikan, jangan klaim terbuka.
        transition_focus_gate(&state, || {
            *lock_recover(&state.link_open) = false;
        });
        if let Some(wv) = app.get_webview(POPUP_LABEL) {
            let _ = wv.hide();
            let _ = wv.set_position(LogicalPosition::new(PARK_POS, PARK_POS));
        }
        layout_services(&app, &state, &window);
        return Err("layout-timeout".to_string());
    }
    // Webview popup pertama dapat mengambil fokus OS saat
    // dibuat walau langsung hidden. Kembalikan ke UI di
    // akhir; bila kunci atau modal naik selama perintah
    // ini, fokus UI juga yang benar untuk PIN atau panel.
    focus_ui_webview(&app);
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
async fn close_link_popup(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    transition_focus_gate(&state, || {
        *lock_recover(&state.link_open) = false;
    });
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
        if let Some(window) = lock_recover(&state.main_window).clone() {
            let layout_gen = layout_services(&app, &state, &window);
            if !wait_layout_applied(&state, layout_gen) {
                return Err("layout-timeout".to_string());
            }
        }
        return Ok(());
    }
    if let Some(wv) = app.get_webview(POPUP_LABEL) {
        let _ = wv.close();
    }
    // The popup webview is destroyed: its download-observer
    // registration must not outlive it, or a re-opened popup
    // would never be observed again (v0.14.0).
    clear_download_state(&app, &state, POPUP_LABEL, "link-popup");
    clear_popup_load_state(&app, &state);
    if let Some(window) = lock_recover(&state.main_window).clone() {
        let layout_gen = layout_services(&app, &state, &window);
        if !wait_layout_applied(&state, layout_gen) {
            return Err("layout-timeout".to_string());
        }
    }
    Ok(())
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
    validate_installer_registration(&sha256, size, &version, env!("CARGO_PKG_VERSION"))
        .map_err(|e| localize_rust_error(lang_is_en(&state), e))?;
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
    let en = lang_is_en(&state);
    let pending = state.pending_installer.lock().unwrap().clone();
    let Some(pending) = pending else {
        return Err(
            pick(en, "Belum ada installer pembaruan yang terdaftar. \
             Periksa pembaruan lagi, lalu unduh installernya.", "No update installer is registered yet. Check for updates again, then download the installer.")
                .into(),
        );
    };
    let Some(path) = pending.path.clone() else {
        return Err(
            pick(en, "Installer pembaruan belum selesai diunduh. Unduh installernya dulu.", "The update installer has not finished downloading. Download the installer first.").into(),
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
            pick(en, "Berkas installer bukan .exe. Unduh ulang installernya dari panel pembaruan.", "Installer file is not an .exe. Download the installer again from the update panel.")
                .into(),
        );
    }
    let Ok(meta) = std::fs::metadata(&path) else {
        return Err(
            pick(en, "Berkas installer tidak ditemukan, mungkin sudah dipindah atau dihapus. \
             Unduh ulang installernya.", "Installer file was not found, it may have been moved or deleted. Download the installer again.")
                .into(),
        );
    };
    if !meta.is_file() {
        return Err(
            pick(en, "Berkas installer tidak ditemukan, mungkin sudah dipindah atau dihapus. \
             Unduh ulang installernya.", "Installer file was not found, it may have been moved or deleted. Download the installer again.")
                .into(),
        );
    }
    let size_ok = meta.len() == pending.size;
    if !size_ok {
        clear_pending_installer_if(&state, &pending);
        return Err(
            pick(en, "Ukuran installer tidak cocok dengan data rilis. \
             Periksa pembaruan lagi, lalu unduh ulang installernya.", "Installer size does not match the release data. Check for updates again, then download the installer again.")
                .into(),
        );
    }
    let hash_ok = sha256_file(&path)
        .map(|hash| hash == pending.sha256)
        .unwrap_or(false);
    if installer_gate(true, true, size_ok, hash_ok) != InstallerGate::Allow {
        clear_pending_installer_if(&state, &pending);
        return Err(
            pick(en, "Hash installer tidak cocok dengan data rilis, berkasnya mungkin rusak \
             atau sudah diganti. Periksa pembaruan lagi, lalu unduh ulang installernya.", "Installer hash does not match the release data, the file may be damaged or replaced. Check for updates again, then download the installer again.")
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
        .map_err(|e| format!("{}: {e}", pick(en, "Installer gagal dijalankan", "Installer failed to run")))?;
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
/// Bahasa aktif dari UI (v0.23.0): tray dibangun ulang supaya
/// labelnya langsung mengikuti, tanpa restart.
#[tauri::command]
fn set_app_language(app: tauri::AppHandle, state: State<'_, AppState>, language: String) {
    let clean = if language == "en" { "en" } else { "id" };
    let changed = {
        let mut flag = state.language.lock().unwrap();
        let changed = flag.as_str() != clean;
        *flag = clean.to_string();
        changed
    };
    if changed {
        refresh_tray_menu(&app, &state);
    }
}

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
        if let Ok(menu) = make_tray_menu(app, muted, lock_on, lang_is_en(state)) {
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
        let layout_gen = layout_services(&app, &state, &window);
        if !wait_layout_applied(&state, layout_gen) {
            return Err("layout-timeout".to_string());
        }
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
        // Pendamping baru sama seperti switch: gerbang
        // boot/PIN menolak sebelum webview dibuat.
        if !boot_gate_open(&state) {
            return Err("gate-blocked".to_string());
        }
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
    let layout_gen = layout_services(&app, &state, &window);
    if !wait_layout_applied(&state, layout_gen) {
        return Err("layout-timeout".to_string());
    }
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

/// Whether a split role swap may run: split is on and
/// the gate passes, both panes exist and differ, and
/// no lock, modal, preview, or link popup owns the
/// screen. Pure, so the unit test covers every refusal.
fn split_swap_allowed(
    split_mode: bool,
    gate_ok: bool,
    active: &Option<String>,
    companion: &Option<String>,
    gate: VisibilityGate,
) -> bool {
    split_mode
        && gate_ok
        && active.is_some()
        && companion.is_some()
        && active != companion
        && !gate.blocked
        && !gate.park_blocked
        && !gate.popup_blocked
}

/// Swap the two split panes: the companion becomes the main
/// service (Rust's active) and the main becomes the companion.
/// Both webviews already exist, so this is a pure relayout:
/// no reload, sessions and scroll stay where they were.
/// Only the explicit "Tukar peran" choice reaches this
/// command; clicking the companion icon warns first in
/// the UI. Validation here is the backstop for every
/// other door (shortcut, palette, notification): a swap
/// under lock, modal, preview, popup, a collapsed gate,
/// or with a missing pane is refused whole, never half
/// applied. The two slots flip while holding both locks
/// in layout-snapshot order, so no layout pass can read
/// a half-swapped pair.
#[tauri::command]
fn split_swap(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // Validation and flip inside the focus gate: a lock,
    // modal, preview, or popup transition cannot land
    // between the check and the swap.
    let swapped = transition_focus_gate(&state, || {
        let gate = visibility_gate(&state);
        let split_mode = *lock_recover(&state.split_mode);
        let gate_ok = *lock_recover(&state.gate_ok);
        let mut active = lock_recover(&state.active);
        let mut companion = lock_recover(&state.companion);
        if !split_swap_allowed(split_mode, gate_ok, &active, &companion, gate) {
            return false;
        }
        let a = active.take().unwrap();
        let c = companion.take().unwrap();
        if app.get_webview(&a).is_none() || app.get_webview(&c).is_none() {
            *active = Some(a);
            *companion = Some(c);
            return false;
        }
        *active = Some(c);
        *companion = Some(a);
        true
    });
    if !swapped {
        return Err("split-swap-blocked".into());
    }
    *lock_recover(&state.companion_picking) = false;
    if let Some(window) = lock_recover(&state.main_window).clone() {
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
    startup_log("invoke_split_gate_enter");
    let ok = match state.main_window.lock().unwrap().clone() {
        Some(w) => compute_split_gate(&w),
        None => false,
    };
    startup_log("invoke_split_gate_done");
    ok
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
            let content_w = size.width - sidebar_w(&state) - RIGHT_RAIL_W - drawer_w;
            if content_w <= DIVIDER_W + 2.0 {
                continue;
            }
            // cursor_position is relative to the window's client
            // area, in physical pixels: to logical content
            // coordinates, then to a (clamped) ratio.
            let x = pos.x / scale - sidebar_w(&state);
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
                let layout_gen = layout_services(&app, &state, &window);
                wait_layout_applied(&state, layout_gen);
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
    startup_log("invoke_adblock_script_enter");
    // S6 (v0.17.2): the script is code injected into YouTube
    // webviews — refuse anything above 128 KB, so a compromised
    // or corrupted download cannot smuggle a large payload in.
    // The JS side already checks the SHA-256 of the download
    // against the hash pinned in main.js; this is the second gate.
    if script.len() > 128 * 1024 {
        return Err("adblock script too large".into());
    }
    *state.adblock_script.lock().unwrap() = script;
    startup_log("invoke_adblock_script_done");
    Ok(())
}

/// Switch the extra YouTube adblock script on or off
/// (applies at webview creation, like the script itself).
#[tauri::command]
fn set_adblock_enabled(state: State<'_, AppState>, enabled: bool) {
    startup_log("invoke_adblock_enabled_enter");
    *state.adblock_enabled.lock().unwrap() = enabled;
    startup_log("invoke_adblock_enabled_done");
}

#[tauri::command]
fn autostart_status(app: tauri::AppHandle) -> Result<autostart::Status, String> {
    autostart::status(&app.config().identifier)
}

#[tauri::command]
fn set_autostart(app: tauri::AppHandle, enabled: bool, tray: bool) -> Result<autostart::Status, String> {
    autostart::set(&app.config().identifier, enabled, tray)
}

#[tauri::command]
fn restart_app(app: tauri::AppHandle, state: State<'_, AppState>) {
    // Claim the restart slot, then run the same graceful
    // shutdown as tray quit. The shutdown thread consumes the
    // slot after closing service webviews and flushing, and
    // only then restarts into a new process. Calling
    // app.restart() here would exit at once: Tauri ignores
    // prevent_exit for restart requests, so the ExitRequested
    // handler could not hold it for the flush.
    if claim_restart_pending(&state.restart_pending, &state.shutting_down) {
        begin_graceful_shutdown(&app);
    }
}

fn healthy_services_value(value: Option<&serde_json::Value>) -> Option<String> {
    let raw = value?.as_str()?;
    let list: Vec<serde_json::Value> = serde_json::from_str(raw).ok()?;
    if list.is_empty() {
        return None;
    }
    let healthy = list.iter().all(|item| {
        item.as_object().map(|obj| {
            obj.get("id").and_then(|v| v.as_str()).map(|id| {
                !id.is_empty() && id.len() <= 64
                    && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            }).unwrap_or(false)
                && obj.get("name").and_then(|v| v.as_str()).map(|v| !v.is_empty()).unwrap_or(false)
                && obj.get("url").and_then(|v| v.as_str()).map(|v| !v.is_empty()).unwrap_or(false)
        }).unwrap_or(false)
    });
    healthy.then(|| raw.to_string())
}

/// Daftar layanan sehat di disk tidak ditimpa snapshot
/// yang kehilangan kunci itu, rusak, atau [].
fn preserve_healthy_services(existing_text: Option<&str>, data: String) -> String {
    let Some(existing_text) = existing_text else { return data };
    let Ok(existing) = serde_json::from_str::<serde_json::Value>(existing_text) else {
        return data;
    };
    let Some(healthy) = healthy_services_value(
        existing.get("data").and_then(|d| d.get("sodium.services")),
    ) else {
        return data;
    };
    let Ok(mut incoming) = serde_json::from_str::<serde_json::Value>(&data) else {
        return data;
    };
    let Some(obj) = incoming.as_object_mut() else { return data };
    let data_obj = obj
        .entry("data".to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(data_obj) = data_obj.as_object_mut() else { return data };
    if healthy_services_value(data_obj.get("sodium.services")).is_none() {
        data_obj.insert(
            "sodium.services".to_string(),
            serde_json::Value::String(healthy),
        );
        if let Ok(out) = serde_json::to_string(&incoming) {
            startup_log("config_services_preserved");
            return out;
        }
    }
    data
}

static CONFIG_BACKED_UP: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Salin config.json sekali per proses sebelum save
/// pertama menimpanya. Isi config tidak masuk log.
const CONFIG_BACKUP_MAX_BYTES: u64 = CONFIG_MAX_BYTES;

fn backup_config_capped(dir: &Path, max_bytes: u64) -> Result<bool, String> {
    let src = dir.join("config.json");
    if std::fs::symlink_metadata(&src).is_err() {
        return Ok(false);
    }
    // Baca no-follow dengan cap keras dari handle terbuka
    // (config raksasa/rusak tidak dimuat tanpa batas ke
    // memori, symlink config tidak diikuti), tulis lewat
    // jalur atomik no-follow yang sama: tujuan .bak
    // symlink tidak pernah ditembus, isi ter-fsync
    // sebelum rename. Pemanggil memegang config_lock,
    // jadi backup tidak balapan save config lain.
    let text = read_text_capped_no_follow(&src, max_bytes)?;
    // Config rusak/bukan objek tidak menimpa .bak lama
    // yang mungkin masih sehat.
    parse_config_object(&text)?;
    write_data_file_atomic(dir, "config.json.bak", &text).map_err(|e| e.to_string())?;
    Ok(true)
}

fn backup_config_once(dir: &Path) -> Result<(), String> {
    // Klaim hanya sesudah backup benar-benar terjadi:
    // config belum ada, terlalu besar, atau gagal tulis
    // tidak menghabiskan kesempatan proses ini, save
    // berikut mencoba lagi. Pemanggil memegang
    // config_lock, jadi tidak ada dua backup bersamaan.
    if CONFIG_BACKED_UP.load(std::sync::atomic::Ordering::SeqCst) {
        return Ok(());
    }
    match backup_config_capped(dir, CONFIG_BACKUP_MAX_BYTES) {
        Ok(true) => {
            CONFIG_BACKED_UP.store(true, std::sync::atomic::Ordering::SeqCst);
            startup_log("config_backup_done");
            Ok(())
        }
        Ok(false) => Ok(()),
        Err(err) => {
            // Backup gagal (terlalu besar, symlink, rusak,
            // tulis gagal): save yang memanggil wajib
            // berhenti, bukan menimpa config tanpa backup.
            startup_log(if err == "file-too-large" {
                "config_backup_skipped_too_large"
            } else {
                "config_backup_failed"
            });
            Err("config-backup-failed".to_string())
        }
    }
}

/// Read the durable settings file (config.json), if it exists.
/// The UI keeps its working copy in localStorage, which dies with
/// the webview profile data; this file survives that.
#[tauri::command]
async fn load_config(app: tauri::AppHandle) -> Result<Option<String>, String> {
    // Async + spawn_blocking + cap no-follow: baca
    // config sinkron tanpa batas di thread utama dapat
    // menahan handler event (kelas hang startup yang
    // sama) dan mengikuti symlink ke berkas lain.
    startup_log_once("config_load_enter");
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|_| "config-unreadable".to_string())?;
    let state = tauri::async_runtime::spawn_blocking(move || read_config_state(&dir))
        .await
        .map_err(|_| "config-unreadable".to_string())?;
    match state {
        ConfigRead::Missing => {
            startup_log_once("config_load_missing");
            Ok(None)
        }
        ConfigRead::Text(text) => {
            startup_log_once("config_load_done");
            Ok(Some(text))
        }
        ConfigRead::Unreadable => {
            // Ada tetapi tidak terbaca bukan config kosong:
            // UI tidak boleh men-seed snapshot lokal di
            // atasnya dan PIN tidak boleh fail-open.
            startup_log_once("config_load_unreadable");
            Err("config-unreadable".to_string())
        }
    }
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
#[tauri::command]
async fn save_config(app: tauri::AppHandle, data: String) -> Result<(), String> {
    // Async + spawn_blocking: backup, baca config lama,
    // tulis atomik, dan fsync tidak boleh menahan thread
    // utama. Config_lock tetap menyerialisasi dengan
    // write_lock_store di dalam worker ini.
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        let _config_guard = lock_recover(&state.config_lock);
        let dir = handle.path().app_data_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        // Snapshot masuk dibatasi cap yang sama dengan
        // baca: snapshot raksasa tidak diparse/ditulis
        // menjadi config yang berikutnya tidak terbaca.
        if data.len() as u64 > CONFIG_MAX_BYTES {
            return Err("config-too-large".to_string());
        }
        // Config ada tetapi tidak terbaca: berhenti
        // sebelum backup/save menimpa apa pun. Snapshot
        // masuk juga wajib objek JSON yang sah.
        parse_config_object(&data)?;
        let existing = match read_config_state(&dir) {
            ConfigRead::Missing => None,
            ConfigRead::Text(text) => Some(text),
            ConfigRead::Unreadable => {
                startup_log_once("config_save_refused_unreadable");
                return Err("config-unreadable".to_string());
            }
        };
        backup_config_once(&dir)?;
        let data = preserve_healthy_services(existing.as_deref(), data);
        let data = preserve_quick_shortcut(existing.as_deref(), data);
        let data = preserve_lock_key(existing.as_deref(), data);
        // Key asing/lock disk yang dipertahankan tidak
        // boleh mendorong hasil melewati cap baca.
        if data.len() as u64 > CONFIG_MAX_BYTES {
            return Err("config-too-large".to_string());
        }
        startup_log_once("config_save_enter");
        match write_data_file_atomic(&dir, "config.json", &data) {
            Ok(()) => {
                startup_log_once("config_save_done");
                Ok(())
            }
            Err(err) => {
                startup_log_once("config_save_failed");
                Err(err.to_string())
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Combo config sehat tidak hilang jadi Alt+Space
/// bawaan hanya karena snapshot masuk kehilangan kunci
/// atau membawa nilai tidak sah/reserved.
fn preserve_quick_shortcut(existing: Option<&str>, data: String) -> String {
    let Some(text) = existing else { return data };
    let Ok(existing) = serde_json::from_str::<serde_json::Value>(text) else { return data };
    let Some(saved_raw) = existing.get("data").and_then(|d| d.get("sodium.quickShortcut")).and_then(|v| v.as_str()) else { return data };
    let Some(saved) = canonical_quick_shortcut(saved_raw) else { return data };
    let Ok(mut incoming) = serde_json::from_str::<serde_json::Value>(&data) else { return data };
    let Some(obj) = incoming.as_object_mut() else { return data };
    let data_obj = obj.entry("data".to_string()).or_insert_with(|| serde_json::json!({}));
    let Some(data_obj) = data_obj.as_object_mut() else { return data };
    let incoming_canonical = data_obj
        .get("sodium.quickShortcut")
        .and_then(|v| v.as_str())
        .and_then(canonical_quick_shortcut);
    match incoming_canonical {
        Some(canonical) => {
            // Nonkanonik sah ditulis ulang kanonik, bukan
            // dipertahankan sebagai string berbeda.
            data_obj.insert(
                "sodium.quickShortcut".to_string(),
                serde_json::Value::String(canonical),
            );
        }
        None => {
            data_obj.insert(
                "sodium.quickShortcut".to_string(),
                serde_json::Value::String(saved),
            );
        }
    }
    serde_json::to_string(&incoming).unwrap_or(data)
}

/// Carry the top-level "sodium.lock" entry of the on-disk
/// config over into an incoming UI snapshot. Foreign lock
/// in the snapshot (top-level or inside data, mis. hasil
/// impor) never trusted: always stripped and the stripped
/// snapshot serialized, also when disk has no lock or is
/// unreadable text. Only the disk lock is carried.
/// Foreign keys on disk (top-level selain sampul/lock dan
/// data non-sodium.*) dipertahankan: save mirror UI tidak
/// menghapus data asing yang tidak dikelolanya. Kunci CFG
/// sodium.* yang absen tetap absen (penghapusan sah tidak
/// dibangkitkan lagi).
fn preserve_lock_key(existing: Option<&str>, data: String) -> String {
    let Ok(mut incoming) = serde_json::from_str::<serde_json::Value>(&data) else {
        return data;
    };
    let Some(obj) = incoming.as_object_mut() else {
        return data;
    };
    obj.remove("sodium.lock");
    // Key asing snapshot masuk tidak dipercaya/ditanam:
    // hanya sampul + data sodium.* dari UI, key asing
    // yang dipertahankan hanya yang sudah ada di disk.
    obj.retain(|k, _| matches!(k.as_str(), "schemaVersion" | "rev" | "data"));
    if let Some(data_obj) = obj.get_mut("data").and_then(|d| d.as_object_mut()) {
        data_obj.remove("sodium.lock");
        data_obj.retain(|k, _| k.starts_with("sodium."));
    }
    if let Some(text) = existing {
        if let Ok(existing) = serde_json::from_str::<serde_json::Value>(text) {
            if let Some(existing_obj) = existing.as_object() {
                for (k, v) in existing_obj {
                    if !matches!(k.as_str(), "schemaVersion" | "rev" | "data" | "sodium.lock")
                        && !obj.contains_key(k)
                    {
                        obj.insert(k.clone(), v.clone());
                    }
                }
                if let (Some(existing_data), Some(data_obj)) = (
                    existing_obj.get("data").and_then(|d| d.as_object()),
                    obj.get_mut("data").and_then(|d| d.as_object_mut()),
                ) {
                    for (k, v) in existing_data {
                        if !k.starts_with("sodium.") && !data_obj.contains_key(k) {
                            data_obj.insert(k.clone(), v.clone());
                        }
                    }
                }
                if let Some(lock) = existing_obj.get("sodium.lock") {
                    obj.insert("sodium.lock".to_string(), lock.clone());
                }
            }
        }
    }
    serde_json::to_string(&incoming).unwrap_or(data)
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
// save_config carries it over verbatim (see preserve_lock_key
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

fn read_config_value(
    app: &tauri::AppHandle,
) -> Result<Option<serde_json::Value>, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|_| "config-unreadable".to_string())?;
    match read_config_state(&dir) {
        ConfigRead::Missing => Ok(None),
        ConfigRead::Text(text) => parse_config_object(&text).map(Some),
        ConfigRead::Unreadable => Err("config-unreadable".to_string()),
    }
}

fn write_config_value(app: &tauri::AppHandle, value: &serde_json::Value) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if !value.is_object() {
        return Err("config-unreadable".to_string());
    }
    // Existing tidak terbaca tidak ditimpa; backup gagal
    // juga menghentikan tulis.
    match read_config_state(&dir) {
        ConfigRead::Missing | ConfigRead::Text(_) => {}
        ConfigRead::Unreadable => return Err("config-unreadable".to_string()),
    }
    backup_config_once(&dir)?;
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    if text.len() as u64 > CONFIG_MAX_BYTES {
        return Err("config-too-large".to_string());
    }
    write_data_file_atomic(&dir, "config.json", &text).map_err(|e| e.to_string())
}

fn read_lock_store(app: &tauri::AppHandle) -> Result<Option<LockStore>, String> {
    let Some(cfg) = read_config_value(app)? else {
        return Ok(None);
    };
    let Some(lock) = cfg.get("sodium.lock") else {
        return Ok(None);
    };
    // Kunci PIN ada tetapi rusak bukan berarti PIN
    // tidak ada: fail-closed, gerbang boot coba lagi.
    let store: LockStore =
        serde_json::from_value(lock.clone()).map_err(|_| "config-lock-unreadable".to_string())?;
    if store.v == 0 || b64_decode(&store.pin).is_none() {
        return Err("config-lock-unreadable".to_string());
    }
    Ok(Some(store))
}

fn write_lock_store(app: &tauri::AppHandle, store: Option<&LockStore>) -> Result<(), String> {
    // S27: serialize with save_config — both write config.json
    // through the same .tmp file. Callers must not hold
    // config_lock already (write_config_value does not take it).
    // (E0716 fix: bind the state first so the guard's borrow
    // outlives the temporary `app.state::<AppState>()`.)
    let state = app.state::<AppState>();
    let _config_guard = state.config_lock.lock().unwrap();
    // Config hilang mulai objek kosong; config ada
    // tetapi tidak terbaca/bukan objek tidak diganti
    // {} yang menghapus isi lain diam-diam.
    let mut cfg = read_config_value(app)?.unwrap_or_else(|| serde_json::json!({}));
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

#[derive(serde::Serialize)]
struct LockStatus {
    configured: bool,
    hello_on: bool,
}

/// Whether a PIN credential exists, and whether the Windows
/// Hello opener is armed. The UI asks at boot (the startup
/// gate) and whenever Settings → Umum is painted.
#[tauri::command]
async fn lock_status(app: tauri::AppHandle, state: State<'_, AppState>, boot_gen: Option<u64>) -> Result<LockStatus, String> {
    startup_log_once("boot_lock_status_enter");
    // Klaim generasi percobaan ini: invoke set_app_locked
    // percobaan lama yang masih terbang sesudah retry
    // membaca status menjadi basi dan ditolak Rust,
    // walau keputusan retry belum dikirim.
    if !claim_boot_gen(&state, boot_gen) {
        startup_log("boot_invoke_stale_rejected");
        return Err("boot-invoke-stale".to_string());
    }
    // Config/PIN tidak terbaca = Err, shell boot tetap
    // inert dengan coba lagi, bukan configured=false.
    let status = match read_lock_store(&app)? {
        Some(s) => LockStatus {
            configured: true,
            hello_on: s.hello_on && s.hello.is_some(),
        },
        None => LockStatus {
            configured: false,
            hello_on: false,
        },
    };
    startup_log_once("boot_lock_status_done");
    Ok(status)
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
        return Err(pick(lang_is_en(&state), "PIN harus 4–6 digit angka.", "PIN must be 4–6 digits.").to_string());
    }
    // R42: setup must not silently replace an existing PIN —
    // changing the PIN goes through lock_change (old PIN first).
    if read_lock_store(&app)?.is_some() {
        return Err(pick(lang_is_en(&state), "PIN sudah diatur — pakai Ganti PIN.", "PIN is already set. Use Change PIN.").to_string());
    }
    let en = lang_is_en(&state);
    let token = random_token().map_err(|e| localize_rust_error(en, e))?;
    let blob = dpapi_protect(&token, Some(pin.as_bytes()))
        .map_err(|e| localize_rust_error(en, e))?;
    let store = LockStore {
        v: 1,
        pin: b64_encode(&blob),
        hello: None,
        hello_on: false,
    };
    write_lock_store(&app, Some(&store))?;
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
async fn lock_verify(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    pin: String,
) -> Result<LockVerifyResult, String> {
    let Some(store) = read_lock_store(&app)? else {
        return Ok(LockVerifyResult {
            ok: false,
            wait_secs: 0,
        });
    };
    let mut attempts = state.lock_attempts.lock().unwrap();
    Ok(lock_verify_decision(&mut attempts, Instant::now(), true, || {
        valid_pin(&pin) && unlock_token(&store, &pin).is_some()
    }))
}

/// Change the PIN (the old one is always required first):
/// decrypt the token with the old PIN, re-encrypt the SAME
/// token with the new one. A Hello blob, if any, stays valid —
/// it wraps the same token.
#[tauri::command]
fn lock_change(app: tauri::AppHandle, state: State<'_, AppState>, old_pin: String, new_pin: String) -> Result<bool, String> {
    if !valid_pin(&new_pin) {
        return Err(pick(lang_is_en(&state), "PIN baru harus 4–6 digit angka.", "New PIN must be 4–6 digits.").to_string());
    }
    let Some(mut store) = read_lock_store(&app)? else {
        return Ok(false);
    };
    let Some(token) = unlock_token(&store, &old_pin) else {
        return Ok(false);
    };
    store.pin = b64_encode(&dpapi_protect(&token, Some(new_pin.as_bytes())).map_err(|e| localize_rust_error(lang_is_en(&state), e))?);
    write_lock_store(&app, Some(&store))?;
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
    let Some(store) = read_lock_store(&app)? else {
        return Ok(false);
    };
    if unlock_token(&store, &pin).is_none() {
        return Ok(false);
    }
    write_lock_store(&app, None)?;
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
fn hello_verify_blocking(hwnd: windows::Win32::Foundation::HWND, en: bool) -> bool {
    use windows::Security::Credentials::UI::{UserConsentVerificationResult, UserConsentVerifier};
    use windows::Win32::System::WinRT::IUserConsentVerifierInterop;
    use windows_future::IAsyncOperation;
    (|| -> windows::core::Result<bool> {
        let interop: IUserConsentVerifierInterop =
            windows::core::factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let message = windows::core::HSTRING::from(pick(en, "Buka kunci Sodium", "Unlock Sodium"));
        let op: IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(hwnd, &message) }?;
        Ok(op.join()? == UserConsentVerificationResult::Verified)
    })()
    .unwrap_or(false)
}

#[cfg(not(windows))]
fn hello_verify_blocking(_hwnd: (), _en: bool) -> bool {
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
    let Some(mut store) = read_lock_store(&app)? else {
        return Ok(false);
    };
    let Some(token) = unlock_token(&store, &pin) else {
        return Ok(false);
    };
    store.hello = Some(b64_encode(&dpapi_protect(&token, None).map_err(|e| localize_rust_error(lang_is_en(&state), e))?));
    store.hello_on = true;
    write_lock_store(&app, Some(&store))?;
    *state.lock_reset_permit.lock().unwrap() = None;
    Ok(true)
}

/// Disarm Hello: the second blob is destroyed, not merely
/// flagged off, so nothing recoverable without the PIN stays
/// behind.
#[tauri::command]
fn lock_hello_disable(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(mut store) = read_lock_store(&app)? {
        store.hello = None;
        store.hello_on = false;
        write_lock_store(&app, Some(&store))?;
    }
    Ok(())
}

/// Open via Windows Hello: the system verification must
/// succeed AND the no-entropy blob must decrypt to the token —
/// either one alone is not enough.
fn lock_hello_verify_inner(app: &tauri::AppHandle, state: &AppState) -> bool {
    // Tidak terbaca = Hello gagal tertutup.
    let Ok(Some(store)) = read_lock_store(app) else {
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
        let en = lang_is_en(state);
        let verified = run_on_com_thread(move || {
            hello_verify_blocking(
                windows::Win32::Foundation::HWND(hwnd_raw as *mut std::ffi::c_void),
                en,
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

/// Ordinary Hello unlock. It never grants the P1 permit.
#[tauri::command]
fn lock_hello_verify(app: tauri::AppHandle, state: State<'_, AppState>) -> bool {
    let ok = lock_hello_verify_inner(&app, &state);
    if ok {
        *state.lock_reset_permit.lock().unwrap() = None;
    }
    ok
}

/// How long a forgot-PIN permit stays spendable. Long
/// enough to type a new PIN calmly, short enough that a
/// forgotten grant does not linger.
const LOCK_RESET_PERMIT_TTL: Duration = Duration::from_secs(10 * 60);

/// P1 entry point: only from the locked screen, only through
/// the deliberate Forgot PIN action. Success grants one
/// in-memory permit to set a new PIN without the old PIN.
#[tauri::command]
fn lock_forgot_hello_verify(app: tauri::AppHandle, state: State<'_, AppState>) -> bool {
    if !*state.app_locked.lock().unwrap() {
        return false;
    }
    let ok = lock_hello_verify_inner(&app, &state);
    *state.lock_reset_permit.lock().unwrap() = if ok { Some(Instant::now()) } else { None };
    ok
}

/// Spend the P1 permit. A malformed new PIN is rejected
/// before the permit is touched, like a confirmation typo in
/// the UI. Any failure to protect or write the new PIN burns
/// the permit; success burns it too. The Hello blob wraps the
/// same token, so Hello stays armed after the reset.
#[tauri::command]
fn lock_reset_pin(app: tauri::AppHandle, state: State<'_, AppState>, new_pin: String) -> Result<bool, String> {
    if !valid_pin(&new_pin) {
        return Err(pick(lang_is_en(&state), "PIN baru harus 4–6 digit angka.", "New PIN must be 4–6 digits.").to_string());
    }
    // Atomic take: exactly one caller can spend the permit,
    // and an expired grant spends nothing. From here every
    // failure burns it, because it is already taken.
    let granted = state.lock_reset_permit.lock().unwrap().take();
    match granted {
        Some(at) if at.elapsed() <= LOCK_RESET_PERMIT_TTL => {}
        _ => return Ok(false),
    }
    let burn = |_state: &AppState| {};
    let Some(mut store) = read_lock_store(&app)? else {
        burn(&state);
        return Ok(false);
    };
    let Some(blob_b64) = store.hello.clone() else {
        burn(&state);
        return Ok(false);
    };
    let Some(blob) = b64_decode(&blob_b64) else {
        burn(&state);
        return Ok(false);
    };
    let token = match dpapi_unprotect(&blob, None) {
        Ok(token) if token.len() == 32 => token,
        _ => {
            burn(&state);
            return Ok(false);
        }
    };
    let protected = match dpapi_protect(&token, Some(new_pin.as_bytes())) {
        Ok(protected) => protected,
        Err(e) => {
            burn(&state);
            return Err(localize_rust_error(lang_is_en(&state), e));
        }
    };
    store.pin = b64_encode(&protected);
    if let Err(e) = write_lock_store(&app, Some(&store)) {
        burn(&state);
        return Err(e);
    }
    burn(&state);
    *state.lock_configured.lock().unwrap() = true;
    refresh_tray_menu(&app, &state);
    Ok(true)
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
async fn set_app_locked(app: tauri::AppHandle, state: State<'_, AppState>, locked: bool, boot_gen: Option<u64>) -> Result<(), String> {
    startup_log_once(if locked {
        "boot_set_locked_true_enter"
    } else {
        "boot_set_locked_false_enter"
    });
    let result = set_app_locked_inner(&app, &state, locked, boot_gen);
    startup_log_once(match (locked, result.is_ok()) {
        (true, true) => "boot_set_locked_true_done",
        (true, false) => "boot_set_locked_true_failed",
        (false, true) => "boot_set_locked_false_done",
        (false, false) => "boot_set_locked_false_failed",
    });
    result
}

fn set_app_locked_inner(app: &tauri::AppHandle, state: &AppState, locked: bool, boot_gen: Option<u64>) -> Result<(), String> {
    if locked {
        *state.lock_reset_permit.lock().unwrap() = None;
    }
    // Flip kunci dan flag sembunyi atomik terhadap grant
    // fokus dan keputusan show pass layout: sejak titik
    // ini tidak ada show yang dapat mendarat di atas layar
    // kunci, walau hide layout sesudahnya timeout.
    let gen_ok = transition_focus_gate(state, || {
        // Klaim generasi atomik dengan flip: invoke basi
        // tidak membalik app_locked/boot_gate_done sama
        // sekali, keputusan retry yang menang.
        if !claim_boot_gen(state, boot_gen) {
            return false;
        }
        *lock_recover(&state.app_locked) = locked;
        if locked {
            *lock_recover(&state.services_hidden) = true;
            *lock_recover(&state.services_parked) = false;
            *lock_recover(&state.preview_parked) = false;
            *lock_recover(&state.preview_intent) = false;
        }
        // Laporan pertama dari gerbang boot UI (terkunci atau
        // tidak) membuka gerbang Rust; sebelum itu switch dan
        // popup ditolak fail-closed.
        *lock_recover(&state.boot_gate_done) = true;
        true
    });
    if !gen_ok {
        startup_log("boot_invoke_stale_rejected");
        return Err("boot-invoke-stale".to_string());
    }
    if locked {
        // Bukti, bukan Ok kosong: hide langsung tiap pane,
        // fokus OS ke UI, dan layout trailing mendarat.
        // Timeout/gagal = Err, gerbang tetap tertutup,
        // UI menonaktifkan PIN dan menawarkan coba lagi.
        let focus_ok = focus_ui_webview(app);
        let mut hide_ok = true;
        for wv in app.webviews().values() {
            if wv.label().starts_with("service-") || wv.label() == POPUP_LABEL {
                hide_ok &= wv.hide().is_ok();
            }
        }
        if !hide_ok {
            return Err("hide-failed".to_string());
        }
        if !focus_ok {
            return Err("focus-failed".to_string());
        }
        let Some(window) = lock_recover(&state.main_window).clone() else {
            return Err("layout-unavailable".to_string());
        };
        let layout_gen = layout_services(app, state, &window);
        if !wait_layout_applied(state, layout_gen) {
            return Err("layout-timeout".to_string());
        }
        // Fokus OS ke UI dibuktikan sesudah layout
        // trailing, bukan hanya sebelum hide. Ok berarti
        // hide + layout + fokus terakhir terbukti.
        if !focus_ui_webview(app) {
            return Err("focus-failed".to_string());
        }
    }
    Ok(())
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
fn export_config(state: State<'_, AppState>, data: String) -> Result<bool, String> {
    let en = lang_is_en(&state);
    let Some(path) = rfd::FileDialog::new()
        .set_title(pick(en, "Ekspor konfigurasi", "Export configuration"))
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
fn import_config(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let en = lang_is_en(&state);
    let Some(path) = rfd::FileDialog::new()
        .set_title(pick(en, "Impor konfigurasi", "Import configuration"))
        .add_filter("JSON", &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    match read_text_capped(&path, 16 * 1024 * 1024) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err == "file-too-large" => Err(pick(
            en,
            "Berkas terlalu besar (maks 16 MB).",
            "File is too large (maximum 16 MB).",
        )
        .to_string()),
        Err(err) => Err(err),
    }
}


/// Import one custom theme file (v0.22.0). The UI validates
/// the JSON token schema; Rust only caps the size at 128 KB
/// and reads text, mirroring import_config.
#[tauri::command]
fn import_theme_file(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let en = lang_is_en(&state);
    let Some(path) = rfd::FileDialog::new()
        .set_title(pick(en, "Impor tema", "Import theme"))
        .add_filter(pick(en, "Tema Sodium", "Sodium theme"), &["json"])
        .pick_file()
    else {
        return Ok(None);
    };
    match read_text_capped(&path, 128 * 1024) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err == "file-too-large" => Err(pick(
            en,
            "File tema terlalu besar, maksimal 128 KB.",
            "Theme file is too large, maximum 128 KB.",
        )
        .to_string()),
        Err(err) => Err(err),
    }
}

/// Export the active custom theme. The suggested file name is
/// sanitised to a plain basename before the save dialog.
#[tauri::command]
fn export_theme_file(state: State<'_, AppState>, data: String, file_name: String) -> Result<bool, String> {
    let en = lang_is_en(&state);
    if data.len() > 128 * 1024 {
        return Err(pick(en, "Tema terlalu besar untuk diekspor.", "Theme is too large to export.").to_string());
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
        .set_title(pick(en, "Ekspor tema aktif", "Export active theme"))
        .set_file_name(&safe)
        .add_filter(pick(en, "Tema Sodium", "Sodium theme"), &["json"])
        .save_file()
    else {
        return Ok(false);
    };
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(target_os = "windows")]
fn wait_process_gone(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, 30_000);
            let _ = CloseHandle(handle);
        }
    }
}
#[cfg(not(target_os = "windows"))]
fn wait_process_gone(_pid: u32) {
    std::thread::sleep(std::time::Duration::from_millis(1500));
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    startup_log("process_start");
    spawn_main_heartbeat_watchdog();
    // Restart waiter: hold until the old process exits, then
    // continue as a normal (window) start.
    for arg in std::env::args() {
        if let Some(pid) = arg
            .strip_prefix("--restart-after=")
            .and_then(|v| v.parse::<u32>().ok())
        {
            wait_process_gone(pid);
        }
    }
    let start_tray = autostart::start_in_tray(&std::env::args().collect::<Vec<_>>());
    tauri::Builder::default()
        // Single instance: a second launch must not fight the first one
        // over the same WebView2 profile folders (they are locked per
        // process). Focus the existing window instead. This plugin has
        // to be registered first.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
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
                        let quick_match = app
                            .try_state::<AppState>()
                            .map(|st| {
                                parse_quick_shortcut(
                                    &st.quick_shortcut.lock().unwrap(),
                                )
                                .map(|q| q.key == shortcut.key && q.mods == shortcut.mods)
                                .unwrap_or(false)
                            })
                            .unwrap_or(false);
                        if quick_match {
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
            quick_shortcut: Mutex::new("Alt+Space".to_string()),
            split_ratio: Mutex::new(0.5),
            drawer_w: Mutex::new(DRAWER_W_MAX),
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
        .setup(move |app| {
            let setup_started = std::time::Instant::now();
            // Shared data guard (v0.19.5): refuse to start
            // while the other Sodium build runs on the same
            // data folder. Runs after single-instance, so a
            // second launch of this same build never lands
            // here. Log berkas dibuka sesudah guard diklaim:
            // build yang ditolak tidak merotasi atau menulis
            // startup.log milik proses yang sedang jalan.
            let stage_started = std::time::Instant::now();
            if !claim_data_guard() {
                startup_log("data_guard_refused");
                data_guard_refused_message(saved_language_en(app.handle()));
                std::process::exit(0);
            }
            let guard_ms = stage_started.elapsed();
            if let Ok(dir) = app.path().app_data_dir() {
                let _ = std::fs::create_dir_all(&dir);
                startup_log_init_async(dir);
            }
            startup_log("setup_enter");
            startup_log_write(format!(
                "{} ms={}",
                startup_log_line("data_guard_claimed"),
                guard_ms.as_millis()
            ));
            let stage_started = std::time::Instant::now();
            // The main window is built here as a plain `tauri::Window`
            // (tauri.conf.json declares no windows) because only `Window`
            // supports `add_child`; a config-created window is a
            // WebviewWindow, which cannot host service webviews.
            {
                // Registry/file autostart tidak menahan shell.
                let identifier = app.config().identifier.clone();
                std::thread::spawn(move || autostart::refresh_path(&identifier));
            }
            // Title bar varian A (Windows): frameless, the Sodium
            // toolbar is the title bar with 46px caption buttons.
            // Other platforms keep their native decorations.
            // Saved geometry is clamped into a real work area
            // before it is applied, so a stale huge or off-screen
            // rectangle can no longer reopen half outside.
            let saved_state = load_window_state(app.handle());
            let (areas, primary) = monitor_work_areas(app.handle());
            // Mode buka: pilihan Pengaturan, Umum, Jendela.
            // Pengguna lama ingat terakhir, instalasi baru
            // tengah 50%, full maximized normal. Geometri
            // tetap disimpan pada semua mode.
            let (open_mode, open_default) =
                saved_window_open_mode(app.handle(), saved_state.is_some());
            *app.state::<AppState>().open_mode_default.lock().unwrap() =
                open_default.as_str().to_string();
            let (gx, gy, gw, gh, open_maximized) =
                open_geometry(open_mode, saved_state.as_ref(), &areas, primary);
            let mut win_builder = tauri::window::WindowBuilder::new(app, "main")
                .title("Sodium Dev")
                .visible(!start_tray)
                .decorations(!cfg!(target_os = "windows"))
                .shadow(true)
                .inner_size(gw, gh)
                .position(gx, gy)
                .min_inner_size(900.0_f64.min(gw), 600.0_f64.min(gh));
            if open_maximized {
                win_builder = win_builder.maximized(true);
            }
            startup_stage("geometry_done", stage_started);
            startup_log("window_create_start");
            let stage_started = std::time::Instant::now();
            let window = win_builder.build()?;
            startup_stage("window_created", stage_started);
            *lock_recover(&app.state::<AppState>().quick_shortcut) =
                saved_quick_shortcut(app.handle());
            startup_log("shortcuts_start");
            let stage_started = std::time::Instant::now();
            {
                // Start di tray: jendela tersembunyi dan
                // aplikasi lain yang fokus, jadi shortcut
                // fokus tidak boleh terdaftar dan mencuri
                // Ctrl+1..9/Alt+Space dari aplikasi itu.
                // Desired false + applied Some(false):
                // Focused(true) pertama saat jendela dibuka
                // dari tray mendaftarkan set lewat worker.
                // Jendela terlihat: daftar satu per satu
                // (register_multiple berhenti di kegagalan
                // pertama dan meninggalkan sebagian tanpa
                // tanda), Focused(true) pertama dilewati
                // bila terbukti penuh. Register setup
                // gagal sebagian: applied None, Focused
                // pertama mencoba lagi lewat worker retry.
                if start_tray {
                    *lock_recover(&app.state::<AppState>().focus_shortcut_desired) = false;
                    *lock_recover(&app.state::<AppState>().focus_shortcut_applied) =
                        Some(false);
                    startup_log("focus_shortcut_setup_tray_unregistered");
                } else {
                    let quick = parse_quick_shortcut(
                        &app.state::<AppState>().quick_shortcut.lock().unwrap(),
                    );
                    let registered = register_shortcut_set(
                        app.handle(),
                        &focus_shortcuts(quick),
                    );
                    *lock_recover(&app.state::<AppState>().focus_shortcut_desired) = true;
                    *lock_recover(&app.state::<AppState>().focus_shortcut_applied) =
                        if registered { Some(true) } else { None };
                }
            }
            startup_stage("shortcuts_done", stage_started);
            startup_log("notifications_load_start");
            let stage_started = std::time::Instant::now();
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
            startup_stage("notifications_load_done", stage_started);
            let stage_started = std::time::Instant::now();
            // The UI webview gets the download handler too (source
            // "sodium-update") so update installers download inside
            // Sodium instead of opening the system browser.
            let ui_builder = with_browser_args(WebviewBuilder::new(
                UI_LABEL,
                WebviewUrl::App("index.html".into()),
            ))
                .on_page_load(|_wv, payload| {
                    startup_log_once(match payload.event() {
                        PageLoadEvent::Started => "ui_navigation_start",
                        PageLoadEvent::Finished => "ui_navigation_done",
                    });
                })
                .on_download(make_download_handler(
                    app.handle().clone(),
                    state.download_dir.clone(),
                    "sodium-update".to_string(),
                ));
            startup_log("ui_webview_create_start");
            let ui_wv = window.add_child(ui_builder, LogicalPosition::new(0.0, 0.0), size)?;
            startup_stage("ui_webview_created", stage_started);
            let stage_started = std::time::Instant::now();
            // Download observer (v0.14.0) for the UI webview
            // too — but its downloads are the app's own
            // update installers (source "sodium-update"),
            // which keep their separate updater flow: the UI
            // never shows them in the downloads drawer.
            {
                // Observer unduhan UI ditunda: registrasi COM
                // tidak bersaing dengan paint shell pertama.
                let observer_app = app.handle().clone();
                let observer_wv = ui_wv.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1200));
                    let started = std::time::Instant::now();
                    attach_download_observer(&observer_app, &observer_wv, "sodium-update", None);
                    startup_stage("download_observer_attached", started);
                });
            }
            *state.main_window.lock().unwrap() = Some(window);
            if let Ok(dir) = app.path().download_dir() {
                *state.download_dir.lock().unwrap() = dir;
            }
            startup_log("tray_start");
            if build_tray(app.handle()).is_ok() {
                startup_stage("tray_done", stage_started);
                state
                    .tray_ok
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            } else if start_tray {
                startup_log("tray_failed");
                // No tray to hide in: never strand a hidden window.
                show_main_window(app.handle());
            }
            // App lock (v0.15.0): seed the in-memory configured
            // flag from the credential store (the tray menu's
            // Kunci Sodium item and the idle watcher read it),
            // then start the auto-lock watcher. The tray menu
            // was built before this seeding, so rebuild it once
            // with the real lock state.
            {
                // Seed lock dan refresh menu tray ditunda;
                // gerbang PIN UI tetap membaca store sendiri
                // lewat initLockGate sebelum restore layanan.
                let lock_app = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(800));
                    let started = std::time::Instant::now();
                    if !matches!(read_lock_store(&lock_app), Ok(None)) {
                        let state = lock_app.state::<AppState>();
                        *state.lock_configured.lock().unwrap() = true;
                        let refresh_app = lock_app.clone();
                        let _ = lock_app.run_on_main_thread(move || {
                            let state = refresh_app.state::<AppState>();
                            refresh_tray_menu(&refresh_app, &state);
                        });
                    }
                    startup_stage("lock_seed_done", started);
                });
            }
            spawn_idle_watcher(app.handle().clone());
            startup_stage("setup_done", setup_started);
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
            set_preview_parked,
            set_preview_intent,
            set_drawer_open,
            set_drawer_width,
            drawer_drag_start,
            drawer_drag_stop,
            set_sidebar_width,
            set_quick_shortcut,
            quick_shortcut_state,
            close_service,
            close_webview,
            free_ram,
            set_pinned,
            set_max_alive,
            set_service_zoom,
            set_service_notif,
            set_service_media,
            set_global_mute,
            set_app_language,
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
            startup_log_command,
            export_config,
            import_config,
            export_theme_file,
            import_theme_file,
            set_adblock_script,
            set_adblock_enabled,
            restart_app,
            autostart_status,
            set_autostart,
            notifications_list,
            notifications_clear,
            notifications_delete,
            notifications_delete_service,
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
            window_control,
            window_is_maximized,
            window_open_mode,
            window_drag_start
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
                        startup_log_once("window_event_focused_true_enter");
                        // Register shortcut oleh worker, bukan
                        // handler: panggilan plugin memblokir
                        // menunggu thread utama. Fokus yang
                        // belum berubah dilewati di dalam
                        // schedule_focus_shortcuts.
                        schedule_focus_shortcuts(&window.app_handle(), true);
                        // v0.18.0: re-run the layout pass on focus
                        // regain (alt-tab back, tray restore,
                        // restore from minimize). A restore first
                        // reports a tiny size and only later the
                        // real one; the degenerate pass is skipped
                        // inside apply_window_layout, and this
                        // pass restores the full bounds once the
                        // size is healthy again. Layout is
                        // idempotent, so the extra call is cheap.
                        // Ditunda ke worker: jalur show/restore
                        // tidak menunggu layout webview.
                        schedule_focus_layout(&window.app_handle());
                        startup_log_once("window_event_focused_true_done");
                    }
                    WindowEvent::Focused(false) => {
                        startup_log_once("window_event_focused_false_enter");
                        schedule_focus_shortcuts(&window.app_handle(), false);
                        startup_log_once("window_event_focused_false_done");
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
                handle_window_resized(&window.app_handle(), window);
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
            if matches!(event, tauri::RunEvent::MainEventsCleared) {
                startup_log_once("main_events_cleared_first");
                MAIN_HEARTBEAT_MS.store(epoch_ms(), std::sync::atomic::Ordering::SeqCst);
            }
            // Intercept exit requests (Windows shutdown/logoff and
            // any app.exit land here): hold the exit until the
            // service webviews have been closed gracefully, so
            // their profiles are flushed — see
            // begin_graceful_shutdown. Once a graceful shutdown is
            // under way, let its scheduled exit proceed untouched.
            // The restart request at the end of a Restart now
            // shutdown also lands here with shutting_down already
            // true, so it proceeds into the new process.
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                let state = app.state::<AppState>();
                // A system exit during the
                // Restart now flush cancels the relaunch; only
                // Tauri's own restart request keeps it.
                cancel_restart_for_system_exit(&state.restart_pending, code);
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
        check_service_url, clamp_drawer_width, clamp_split_ratio, companion_rect, crash_action, drawer_drag_next_width, installer_gate,
        is_loopback_host, layout_order, load_tick, load_transition, lock_verify_decision,
        main_pane_size, modal_park_active, pane_rect_for, parse_unread, resize_final_due, resize_preview_due, show_decision, visibility_gate, popup_showable, service_focus_allowed, grant_service_focus, boot_gate_open, transition_focus_gate, with_gate_lock, hidden_pane_rect, split_swap_allowed, preview_park_effective, preview_gen_fresh, ShowDecision, VisibilityGate,
        ResizeAction, ResizeState, LayoutOwnerState, LayoutRequest, wait_layout_applied, wait_layout_applied_timeout, preserve_healthy_services, AppState,
        cancel_restart_for_system_exit, claim_restart_pending, consume_restart_pending, data_guard_allows, download_guard_decision, download_guard_should_arm, download_settle_allows, download_unknown_total_decision, media_permission_response, record_notification, record_session_download, NotifRecord,
        clamp_window_geometry, center50_geometry, default_open_mode, open_geometry,
        repair_show_geometry, session_download_allowed, PageNotification, split_pane_widths,
        WindowOpenMode, WindowStateFile, WorkArea,
        unresponsive_should_mark, valid_id, valid_url, validate_installer_registration,
        CrashAction, InstallerGate, LoadEvent, LoadPhase, LoadState, LockAttempts,
        LogicalPosition, LogicalSize, PaneRect, INSTALLER_MAX_BYTES, INSTALLER_MIN_BYTES,
        PARK_POS, open_startup_log_file, read_text_capped, rotate_startup_log_file,
        startup_log_path_safe, write_data_file_atomic, STARTUP_LOG_MAX_BYTES,
        claim_boot_gen, focus_shortcut_skip, create_new_no_follow,
        open_append_no_follow, open_truncate_no_follow,
        quick_shortcut_plan, QuickShortcutPlan, backup_config_capped,
        claim_quick_shortcut_seq, preserve_lock_key, saved_quick_shortcut_from, preserve_quick_shortcut, read_config_text, read_config_state, ConfigRead, parse_config_object, canonical_quick_shortcut, parse_quick_shortcut, startup_log_retry_due, startup_log_strip_ready,
        lock_recover, STARTUP_LOG_PENDING,
    };
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    #[test]
    fn resize_coalesce_frame_and_final() {
        assert!(resize_preview_due(0, 14));
        assert!(!resize_preview_due(100, 113));
        assert!(resize_preview_due(100, 114));
        assert!(!resize_final_due(95));
        assert!(resize_final_due(96));
    }

    #[test]
    fn resize_race_last_event_during_final_is_followed() {
        let mut st = ResizeState::default();
        // Burst pertama: spawn worker, class menyala.
        let (gen1, emit_true, spawn) = st.on_event(1_000);
        assert_eq!((gen1, emit_true, spawn), (1, true, true));
        // Preview per frame: slot 14 ms.
        assert!(st.claim_preview(1_000));
        assert!(!st.claim_preview(1_010));
        assert!(st.claim_preview(1_014));
        st.mark_preview(gen1);
        // Diam 96 ms: worker mengambil final generasi 1.
        assert!(matches!(st.worker_action(1_096), ResizeAction::Final(1)));
        // Event terakhir masuk selama layout final berjalan:
        // tidak spawn baru, class sudah menyala, worker ini
        // wajib menyusul dan tidak boleh keluar.
        let (gen2, emit_true2, spawn2) = st.on_event(1_100);
        assert_eq!((gen2, emit_true2, spawn2), (2, false, false));
        assert!(!st.finish_final(gen1));
        assert!(st.active && st.worker);
        // Trailing event disusul preview lalu final diam.
        assert!(matches!(st.worker_action(1_114), ResizeAction::Preview(2)));
        st.mark_preview(gen2);
        assert!(matches!(st.worker_action(1_196), ResizeAction::Final(2)));
        assert!(st.finish_final(gen2));
        assert!(!st.active && !st.worker);
    }

    #[test]
    fn resize_race_event_after_worker_exit_spawns_new() {
        let mut st = ResizeState::default();
        let (gen1, _, _) = st.on_event(0);
        assert!(matches!(st.worker_action(96), ResizeAction::Final(1)));
        assert!(st.finish_final(gen1));
        // Event sesudah worker mati atomik: spawn dan class
        // true generasi baru, false lama kalah generasi.
        let (gen2, emit_true, spawn) = st.on_event(120);
        assert_eq!((gen2, emit_true, spawn), (2, true, true));
    }

    #[test]
    fn resize_maximize_final_debt_and_idle() {
        // Tanpa worker: maximize menandai final pending dan
        // spawn worker; handler tidak menjalankan layout.
        // Worker mengambil final segera, tanpa diam 96 ms.
        let mut idle = ResizeState::default();
        let (gen, emit_false, spawn) = idle.on_maximize(500);
        assert_eq!((gen, emit_false, spawn), (1, false, true));
        assert!(idle.final_pending && idle.final_applied_gen < gen);
        assert!(matches!(idle.worker_action(500), ResizeAction::Final(1)));
        assert!(idle.finish_final(gen));
        assert!(!idle.worker && !idle.final_pending);
        // Dengan worker: final tetap utang worker yang sama,
        // supaya layout basi worker tidak menang atas
        // maximize, dan tidak ada spawn kedua.
        let mut st = ResizeState::default();
        let _ = st.on_event(0);
        let (gen2, emit_false2, spawn2) = st.on_maximize(50);
        assert!(emit_false2 && !spawn2 && !st.active);
        assert!(st.final_applied_gen < gen2);
        assert!(matches!(st.worker_action(50), ResizeAction::Final(2)));
        // Resize biasa sesudah maximize membatalkan final
        // pending: kembali preview per frame, final diam.
        let (gen3, _, _) = st.on_event(60);
        assert!(!st.final_pending);
        assert!(matches!(st.worker_action(74), ResizeAction::Preview(3)));
        st.mark_preview(gen3);
        assert!(matches!(st.worker_action(156), ResizeAction::Final(3)));
        assert!(st.finish_final(gen3));
        assert!(!st.worker);
    }

    #[test]
    fn layout_owner_serializes_and_trailing_full_wins() {
        let owner_thread = std::thread::current().id();
        let other_thread = std::thread::spawn(|| std::thread::current().id())
            .join()
            .unwrap();
        let mut st = LayoutOwnerState::default();
        // Resize preview menjadi pemilik pertama.
        assert_eq!(
            st.request(LayoutRequest::WindowPreview, owner_thread),
            (1, true)
        );
        // Modal, drawer, dan final masuk selama pass berjalan:
        // tidak ada pemilik kedua, semua digabung trailing dan
        // final jendela menang atas preview layanan.
        assert_eq!(
            st.request(LayoutRequest::ServicesFull, other_thread),
            (2, false)
        );
        assert_eq!(
            st.request(LayoutRequest::ServicesPreview, other_thread),
            (3, false)
        );
        assert_eq!(
            st.request(LayoutRequest::WindowFull, other_thread),
            (4, false)
        );
        // Pemilik wajib menjalankan trailing generasi terakhir.
        assert_eq!(st.finish(1, true), Some((4, LayoutRequest::WindowFull)));
        assert!(st.running);
        assert_eq!(st.applied_gen, 1);
        assert_eq!(st.finish(4, true), None);
        assert!(!st.running);
        assert_eq!(st.applied_gen, 4);
        // Permintaan sesudah klaim lepas menjadi pemilik baru.
        assert_eq!(
            st.request(LayoutRequest::ServicesFull, other_thread),
            (5, true)
        );
    }

    #[test]
    fn layout_owner_merge_matrix_and_reentrant_request() {
        use LayoutRequest::*;
        assert_eq!(ServicesPreview.merged(WindowPreview), WindowPreview);
        assert_eq!(WindowPreview.merged(ServicesFull), WindowFull);
        assert_eq!(ServicesFull.merged(ServicesPreview), ServicesFull);
        assert_eq!(ServicesPreview.merged(ServicesPreview), ServicesPreview);
        assert_eq!(WindowFull.merged(ServicesPreview), WindowFull);

        let thread = std::thread::current().id();
        let mut st = LayoutOwnerState::default();
        assert_eq!(st.request(ServicesFull, thread), (1, true));
        // Callback WebView2 reentrant di thread pemilik tidak
        // mengambil klaim kedua dan tidak deadlock: kunci
        // masuk trailing dan dibaca pass berikutnya.
        assert_eq!(st.request(ServicesFull, thread), (2, false));
        assert_eq!(st.finish(1, true), Some((2, ServicesFull)));
        assert_eq!(st.finish(2, true), None);
    }

    #[test]
    fn layout_waiter_wakes_on_applied_generation() {
        let state = std::sync::Arc::new(AppState::default());
        let waiter_state = state.clone();
        let waiter = std::thread::spawn(move || {
            wait_layout_applied(&waiter_state, 7);
        });
        std::thread::sleep(Duration::from_millis(10));
        {
            let mut owner = state.layout_owner.lock().unwrap();
            owner.settled_gen = 7;
        }
        state.layout_done.notify_all();
        waiter.join().unwrap();
    }

    #[test]
    fn layout_waiter_times_out_instead_of_hanging_forever() {
        let state = AppState::default();
        assert!(!wait_layout_applied_timeout(&state, 99, Duration::from_millis(10)));
    }

    #[test]
    fn healthy_services_survive_partial_or_empty_snapshot() {
        let healthy = r#"[{"id":"whatsapp","name":"WhatsApp","url":"https://web.whatsapp.com/"}]"#;
        let existing = format!(
            r#"{{"schemaVersion":1,"rev":2,"data":{{"sodium.services":{}}}}}"#,
            serde_json::to_string(healthy).unwrap()
        );
        for incoming in [
            r#"{"schemaVersion":1,"rev":3,"data":{}}"#,
            r#"{"schemaVersion":1,"rev":3,"data":{"sodium.services":"[]"}}"#,
            r#"{"schemaVersion":1,"rev":3,"data":{"sodium.services":"rusak"}}"#,
        ] {
            let out = preserve_healthy_services(Some(&existing), incoming.to_string());
            let value: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert_eq!(value["data"]["sodium.services"].as_str(), Some(healthy));
        }
        let replacement = r#"[{"id":"telegram","name":"Telegram","url":"https://web.telegram.org/k/"}]"#;
        let incoming = format!(
            r#"{{"schemaVersion":1,"rev":3,"data":{{"sodium.services":{}}}}}"#,
            serde_json::to_string(replacement).unwrap()
        );
        let out = preserve_healthy_services(Some(&existing), incoming);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["data"]["sodium.services"].as_str(), Some(replacement));
    }

    #[test]
    fn visibility_gate_never_shows_pane_under_lock_popup_modal() {
        let open = VisibilityGate { blocked: false, park_blocked: false, popup_blocked: false, link_open: false };
        assert_eq!(show_decision(open, true), ShowDecision::OnScreen);
        assert_eq!(show_decision(open, false), ShowDecision::ParkedShown);
        // Modal: pane parkir tampil di luar layar, layanan
        // parkir tetap tampil di luar layar.
        let modal = VisibilityGate { blocked: false, park_blocked: true, popup_blocked: true, link_open: false };
        assert_eq!(show_decision(modal, true), ShowDecision::ParkedShown);
        assert_eq!(show_decision(modal, false), ShowDecision::ParkedShown);
        // Kunci atau popup: tidak ada yang tampil, pane
        // maupun parkir, modal atau bukan.
        let blocked = VisibilityGate { blocked: true, park_blocked: false, popup_blocked: true, link_open: true };
        assert_eq!(show_decision(blocked, true), ShowDecision::Hidden);
        assert_eq!(show_decision(blocked, false), ShowDecision::Hidden);
        // Gerbang dari flag nyata: kunci menang atas modal.
        let state = AppState::default();
        // Boot belum dilaporkan: pane hidden fail-closed
        // walau belum ada flag lain yang naik.
        assert_eq!(show_decision(visibility_gate(&state), true), ShowDecision::Hidden);
        assert!(!service_focus_allowed(visibility_gate(&state)));
        *state.boot_gate_done.lock().unwrap() = true;
        // Terkunci saja menutup gerbang walau
        // services_hidden terbalik false (unlock timeout).
        *state.app_locked.lock().unwrap() = true;
        assert_eq!(show_decision(visibility_gate(&state), true), ShowDecision::Hidden);
        assert!(!popup_showable(visibility_gate(&state)));
        *state.app_locked.lock().unwrap() = false;
        *state.services_parked.lock().unwrap() = true;
        assert_eq!(
            visibility_gate(&state),
            VisibilityGate { blocked: false, park_blocked: true, popup_blocked: true, link_open: false }
        );
        *state.services_hidden.lock().unwrap() = true;
        assert_eq!(
            visibility_gate(&state),
            VisibilityGate { blocked: true, park_blocked: false, popup_blocked: true, link_open: false }
        );
        *state.services_hidden.lock().unwrap() = false;
        *state.link_open.lock().unwrap() = true;
        assert_eq!(
            visibility_gate(&state),
            VisibilityGate { blocked: true, park_blocked: false, popup_blocked: true, link_open: true }
        );
        // Popup terbuka tanpa kunci atau modal boleh tampil,
        // tetapi fokus layanan tetap dilarang selama popup.
        *state.services_parked.lock().unwrap() = false;
        let gate = visibility_gate(&state);
        assert!(popup_showable(gate));
        assert!(!service_focus_allowed(gate));
        // Modal saja menutup popup dan fokus layanan.
        *state.services_parked.lock().unwrap() = true;
        let gate = visibility_gate(&state);
        assert!(!popup_showable(gate));
        assert!(!service_focus_allowed(gate));
        // Kunci di bawah popup mengubah gerbang walau
        // blocked tetap true, jadi trailing wajib jalan.
        *state.services_parked.lock().unwrap() = false;
        let before = visibility_gate(&state);
        *state.services_hidden.lock().unwrap() = true;
        assert_ne!(before, visibility_gate(&state));
        // Pane hidden selalu di luar layar pada ukuran akhir.
        let rect = PaneRect { x: 100.0, y: 50.0, w: 800.0, h: 600.0 };
        assert_eq!(
            hidden_pane_rect(rect),
            PaneRect { x: PARK_POS, y: PARK_POS, w: 800.0, h: 600.0 }
        );
        // Tanpa gerbang apa pun fokus layanan boleh.
        let open = VisibilityGate { blocked: false, park_blocked: false, popup_blocked: false, link_open: false };
        assert!(service_focus_allowed(open));
        assert!(!popup_showable(open));
    }

    #[test]
    fn preview_park_and_split_swap_gate() {
        // Preview park dan tukar peran berbagi gerbang yang sama.
        // Preview parkir seperti modal untuk pane, popup,
        // dan fokus, tetapi flag-nya sendiri: modal mati
        // tidak membuka preview, preview mati tidak
        // membuka modal.
        let state = AppState::default();
        *state.boot_gate_done.lock().unwrap() = true;
        *state.preview_parked.lock().unwrap() = true;
        let gate = visibility_gate(&state);
        assert_eq!(show_decision(gate, true), ShowDecision::ParkedShown);
        assert!(!service_focus_allowed(gate));
        assert!(!popup_showable(gate));
        *state.services_parked.lock().unwrap() = true;
        *state.preview_parked.lock().unwrap() = false;
        assert!(visibility_gate(&state).park_blocked);
        *state.services_parked.lock().unwrap() = false;
        assert!(!visibility_gate(&state).park_blocked);

        // Intent preview saja sudah memblokir popup dan
        // memarkir pane di gerbang, walau parkir efektif
        // belum mendarat: invoke popup tidak dapat
        // menyalip antre parkir UI, pass layout tidak
        // mengembalikan pane ke layar, dan fokus layanan
        // batal selama jeda intent-ke-parkir.
        *state.preview_intent.lock().unwrap() = true;
        let gate = visibility_gate(&state);
        assert!(gate.popup_blocked);
        assert!(gate.park_blocked);
        assert_eq!(show_decision(gate, true), ShowDecision::ParkedShown);
        assert!(!service_focus_allowed(gate));
        *state.preview_intent.lock().unwrap() = false;
        assert!(!visibility_gate(&state).popup_blocked);
        assert!(!visibility_gate(&state).park_blocked);

        // Parkir efektif ditolak kunci dan popup tautan;
        // UI menerima false dan tidak menampilkan preview.
        assert!(preview_park_effective(true, false, false));
        assert!(!preview_park_effective(true, true, false));
        assert!(!preview_park_effective(true, false, true));
        assert!(!preview_park_effective(false, false, false));

        // Token generasi: intent/parkir arm lama yang
        // mendarat sesudah unpark disarm ditolak, arm
        // baru sesudahnya diterima. Urutan antre UI
        // serial, token ini menutup sisa balapan invoke.
        assert!(preview_gen_fresh(7, 7));
        assert!(preview_gen_fresh(8, 7));
        assert!(!preview_gen_fresh(6, 7));

        // Tukar peran hanya saat split hidup, gerbang
        // lolos, dua pane ada dan beda, layar bebas.
        let open = VisibilityGate { blocked: false, park_blocked: false, popup_blocked: false, link_open: false };
        let a = Some("service-a".to_string());
        let c = Some("service-c".to_string());
        assert!(split_swap_allowed(true, true, &a, &c, open));
        assert!(!split_swap_allowed(false, true, &a, &c, open));
        assert!(!split_swap_allowed(true, false, &a, &c, open));
        assert!(!split_swap_allowed(true, true, &a, &a, open));
        assert!(!split_swap_allowed(true, true, &a, &None, open));
        assert!(!split_swap_allowed(true, true, &None, &c, open));
        for gate in [
            VisibilityGate { blocked: true, park_blocked: false, popup_blocked: true, link_open: true },
            VisibilityGate { blocked: false, park_blocked: true, popup_blocked: true, link_open: false },
            VisibilityGate { blocked: false, park_blocked: false, popup_blocked: true, link_open: false },
        ] {
            assert!(!split_swap_allowed(true, true, &a, &c, gate));
        }
    }

    #[test]
    fn focus_grant_is_atomic_against_lock_transition() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let state = std::sync::Arc::new(AppState::default());
        *state.boot_gate_done.lock().unwrap() = true;
        // Gerbang terbuka: grant jalan.
        let granted = std::sync::Arc::new(AtomicBool::new(false));
        let g = granted.clone();
        assert!(grant_service_focus(
            &state,
            || {
                g.store(true, Ordering::SeqCst);
            },
            || {}
        ));
        assert!(granted.load(Ordering::SeqCst));

        // Grant yang sedang set_focus menahan transisi
        // kunci: flip tidak dapat menyela di tengah, dan
        // sesudah grant selesai flip + fokus UI menang.
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let order = std::sync::Arc::new(std::sync::Mutex::new(Vec::<&'static str>::new()));
        let grant_state = state.clone();
        let grant_order = order.clone();
        let grant_thread = std::thread::spawn(move || {
            let refocus_order = grant_order.clone();
            grant_service_focus(
                &grant_state,
                || {
                    grant_order.lock().unwrap().push("service-focus");
                    started_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                },
                || {
                    refocus_order.lock().unwrap().push("ui-focus");
                },
            )
        });
        started_rx.recv().unwrap();
        let lock_state = state.clone();
        let lock_order = order.clone();
        let lock_thread = std::thread::spawn(move || {
            transition_focus_gate(&lock_state, || {
                *lock_state.services_hidden.lock().unwrap() = true;
                lock_order.lock().unwrap().push("ui-focus");
            });
        });
        // set_focus berjalan di luar focus_gate: flip kunci
        // tidak menunggu grant (anti deadlock thread utama).
        lock_thread.join().unwrap();
        assert!(*state.services_hidden.lock().unwrap());
        release_tx.send(()).unwrap();
        // Cek ulang sesudah set_focus melihat kunci naik:
        // grant batal dan fokus UI menang terakhir.
        assert!(!grant_thread.join().unwrap());
        assert_eq!(
            *order.lock().unwrap(),
            vec!["service-focus", "ui-focus", "ui-focus"]
        );

        // Sesudah kunci naik grant lama batal total:
        // set_focus tidak dipanggil sama sekali.
        let called = std::sync::Arc::new(AtomicBool::new(false));
        let c = called.clone();
        assert!(!grant_service_focus(
            &state,
            || {
                c.store(true, Ordering::SeqCst);
            },
            || {}
        ));
        assert!(!called.load(Ordering::SeqCst));

        // Modal dan popup juga membatalkan grant.
        *state.services_hidden.lock().unwrap() = false;
        *state.services_parked.lock().unwrap() = true;
        assert!(!grant_service_focus(&state, || {}, || {}));
        *state.services_parked.lock().unwrap() = false;
        *state.link_open.lock().unwrap() = true;
        assert!(!grant_service_focus(&state, || {}, || {}));
        *state.link_open.lock().unwrap() = false;
        assert!(grant_service_focus(&state, || {}, || {}));

        // Gerbang boot fail-closed: sebelum UI melaporkan
        // status PIN selesai, switch/popup ditolak Rust;
        // sesudah laporan, kunci tetap menolak.
        let boot = AppState::default();
        assert!(!boot_gate_open(&boot));
        *boot.boot_gate_done.lock().unwrap() = true;
        assert!(boot_gate_open(&boot));
        *boot.app_locked.lock().unwrap() = true;
        assert!(!boot_gate_open(&boot));

        // Keputusan show di dalam with_gate_lock membaca
        // gerbang yang sama dengan saat show mendarat:
        // flip kunci tidak menyela di tengah keputusan.
        let (started_tx, started_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let show_state = state.clone();
        let show_thread = std::thread::spawn(move || {
            with_gate_lock(&show_state, || {
                let gate = visibility_gate(&show_state);
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                // Show hanya dari keputusan gerbang ini.
                show_decision(gate, true)
            })
        });
        started_rx.recv().unwrap();
        let lock_state = state.clone();
        let lock_thread = std::thread::spawn(move || {
            transition_focus_gate(&lock_state, || {
                *lock_state.services_hidden.lock().unwrap() = true;
            });
        });
        std::thread::sleep(Duration::from_millis(30));
        assert!(!*state.services_hidden.lock().unwrap());
        release_tx.send(()).unwrap();
        assert_eq!(show_thread.join().unwrap(), ShowDecision::OnScreen);
        lock_thread.join().unwrap();
        // Keputusan berikutnya sesudah flip: hidden.
        assert_eq!(
            with_gate_lock(&state, || show_decision(visibility_gate(&state), true)),
            ShowDecision::Hidden
        );
    }


    #[test]
    fn boot_gen_stale_invoke_never_reverses_retry_decision() {
        // Timeout false percobaan 1 mendarat sesudah retry
        // true percobaan 2: basi ditolak, gerbang tetap
        // tertutup di bawah layar kunci.
        let state = AppState::default();
        assert!(claim_boot_gen(&state, Some(2)));
        assert!(!claim_boot_gen(&state, Some(1)));
        // Bukti hide percobaan yang sama: generasi sama ok.
        assert!(claim_boot_gen(&state, Some(2)));
        // Arah sebaliknya: timeout true lama sesudah retry
        // bebas baru juga basi, shell bebas tidak dikunci
        // Rust diam-diam.
        let state = AppState::default();
        assert!(claim_boot_gen(&state, Some(1)));
        assert!(claim_boot_gen(&state, Some(3)));
        assert!(!claim_boot_gen(&state, Some(2)));
        assert!(!claim_boot_gen(&state, Some(1)));
        // Invoke non-boot (lock/unlock/intent sesudah
        // gerbang) selalu diterima dan tidak menaikkan
        // generasi boot.
        assert!(claim_boot_gen(&state, None));
        assert_eq!(*state.boot_invoke_gen.lock().unwrap(), 3);
    }

    #[test]
    fn focus_shortcut_failed_register_retries_on_next_focus() {
        // Alt-tab: blur terdaftar, fokus kembali terdaftar,
        // keadaan sama yang sudah diterapkan dilewati.
        assert!(focus_shortcut_skip(true, Some(true), true));
        assert!(focus_shortcut_skip(false, Some(false), false));
        // Register gagal sesudah retry (applied None):
        // Focused(true) berikutnya mencoba lagi walau
        // desired tidak berubah.
        assert!(!focus_shortcut_skip(true, None, true));
        assert!(!focus_shortcut_skip(false, None, false));
        // Keadaan berubah selalu jalan.
        assert!(!focus_shortcut_skip(true, Some(true), false));
        assert!(!focus_shortcut_skip(false, Some(false), true));
    }

    #[test]
    fn startup_gate_matrix_maximized_pin_timeout_intent() {
        // Matriks gerbang startup: selama boot belum
        // dilaporkan (maximized, resize, modal, popup, atau
        // intent kunci apa pun), pane hidden, popup tidak
        // tampil, fokus layanan dilarang. Ketikan tidak
        // dapat masuk layanan sebelum PIN terbukti.
        let state = AppState::default();
        for (locked, hidden, parked, link) in [
            (false, false, false, false),
            (true, false, false, false),
            (false, true, false, false),
            (false, false, true, false),
            (false, false, false, true),
            (true, true, true, true),
        ] {
            *state.app_locked.lock().unwrap() = locked;
            *state.services_hidden.lock().unwrap() = hidden;
            *state.services_parked.lock().unwrap() = parked;
            *state.link_open.lock().unwrap() = link;
            let gate = visibility_gate(&state);
            assert_eq!(show_decision(gate, true), ShowDecision::Hidden);
            assert!(!popup_showable(gate));
            assert!(!service_focus_allowed(gate));
            assert!(!boot_gate_open(&state));
        }
        // Laporan bebas retry membuka gerbang; intent kunci
        // sesudahnya menutup lagi walau services_hidden
        // belum terbalik (timeout unlock/intent).
        *state.app_locked.lock().unwrap() = false;
        *state.services_hidden.lock().unwrap() = false;
        *state.services_parked.lock().unwrap() = false;
        *state.link_open.lock().unwrap() = false;
        *state.boot_gate_done.lock().unwrap() = true;
        assert!(boot_gate_open(&state));
        assert_eq!(show_decision(visibility_gate(&state), true), ShowDecision::OnScreen);
        *state.app_locked.lock().unwrap() = true;
        assert!(!boot_gate_open(&state));
        assert_eq!(show_decision(visibility_gate(&state), true), ShowDecision::Hidden);
    }

    #[test]
    fn layout_degenerate_or_panicked_pass_settles_without_applied() {
        let thread = std::thread::current().id();
        let mut st = LayoutOwnerState::default();
        assert_eq!(st.request(LayoutRequest::ServicesFull, thread), (1, true));
        // Pass degenerate dilewati: waiter bebas, tetapi
        // applied tidak naik dan klaim lepas.
        assert_eq!(st.finish(1, false), None);
        assert_eq!(st.applied_gen, 0);
        assert_eq!(st.settled_gen, 1);
        assert!(!st.running);
        // Pass berikutnya menjadi pemilik baru seperti biasa.
        assert_eq!(st.request(LayoutRequest::ServicesFull, thread), (2, true));
        assert_eq!(st.finish(2, true), None);
        assert_eq!(st.applied_gen, 2);
        assert_eq!(st.settled_gen, 2);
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
    fn drawer_drag_width_coalesces_to_latest_rounded_change() {
        // Window 1600, rel kanan 52: kursor 1248 -> lebar 300.
        assert_eq!(drawer_drag_next_width(360.0, 1600.0, 1248.0, 0.0), Some(300.0));
        // Sama atau subpiksel: tidak ada layout baru.
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1248.0, 0.0), None);
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1248.4, 0.0), None);
        // Grab offset ikut, hasil dibulatkan, clamp tetap.
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1240.0, 4.0), Some(312.0));
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 100.0, 0.0), Some(360.0));
        assert_eq!(drawer_drag_next_width(300.0, 1600.0, 1500.0, 0.0), Some(280.0));
        // Rect sama tidak perlu bounds/show ulang.
        let a = PaneRect { x: 76.0, y: 44.0, w: 900.0, h: 700.0 };
        assert!(a.close_to(&PaneRect { w: 900.4, ..a }));
        assert!(!a.close_to(&PaneRect { w: 901.0, ..a }));
    }

    #[test]
    fn drawer_width_clamps_to_panel_range() {
        assert_eq!(clamp_drawer_width(360.0), 360.0);
        assert_eq!(clamp_drawer_width(999.0), 360.0);
        assert_eq!(clamp_drawer_width(280.0), 280.0);
        assert_eq!(clamp_drawer_width(100.0), 280.0);
        assert_eq!(clamp_drawer_width(f64::NAN), 360.0);
        assert_eq!(clamp_drawer_width(f64::INFINITY), 360.0);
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
        // Pre-settle State re-read (race guard): only
        // IN_PROGRESS or COMPLETED may settle. A pause,
        // cancel or interrupt landing mid-check reads as
        // neither and aborts, never completing a partial.
        assert!(download_settle_allows(true, false));
        assert!(download_settle_allows(false, true));
        assert!(!download_settle_allows(false, false));
        // Arming needs full bytes, a known total, and a
        // free watcher slot.
        assert!(download_guard_should_arm(true, 100, 100, false));
        assert!(!download_guard_should_arm(true, 99, 100, false));
        assert!(download_guard_should_arm(true, 100, -1, false));
        assert!(!download_guard_should_arm(true, 0, -1, false));
        assert!(!download_guard_should_arm(false, 100, 100, false));
        assert!(!download_guard_should_arm(true, 100, 100, true));
        // Unknown total: two exclusive, stable, whole-file
        // readings settle; silence alone never does.
        let ok = |exclusive, prev_exclusive| {
            download_unknown_total_decision(
                true,
                -1,
                100,
                100,
                Some(100),
                Some(100),
                Some(42),
                Some(42),
                exclusive,
                prev_exclusive,
                false,
                false,
            )
        };
        assert!(ok(true, true));
        assert!(!ok(false, true));
        assert!(!ok(true, false));
        // Paused/cancelled/interrupted: never settle.
        assert!(!download_unknown_total_decision(
            false, -1, 100, 100, Some(100), Some(100), Some(42), Some(42), true, true, false,
            false
        ));
        // Bytes moved, file short, mtime moved, temporary
        // sibling present, zero bytes, already settled.
        assert!(!download_unknown_total_decision(
            true, -1, 101, 100, Some(101), Some(100), Some(42), Some(42), true, true, false,
            false
        ));
        assert!(!download_unknown_total_decision(
            true, -1, 100, 100, Some(99), Some(99), Some(42), Some(42), true, true, false,
            false
        ));
        assert!(!download_unknown_total_decision(
            true, -1, 100, 100, Some(100), Some(100), Some(43), Some(42), true, true, false,
            false
        ));
        assert!(!download_unknown_total_decision(
            true, -1, 100, 100, Some(100), Some(100), Some(42), Some(42), true, true, true,
            false
        ));
        assert!(!download_unknown_total_decision(
            true, -1, 0, 0, Some(0), Some(0), Some(42), Some(42), true, true, false, false
        ));
        assert!(!download_unknown_total_decision(
            true, -1, 100, 100, Some(100), Some(100), Some(42), Some(42), true, true, false,
            true
        ));
    }

    #[test]
    fn restart_pending_claimed_and_consumed_once() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let pending = AtomicBool::new(false);
        let shutting = AtomicBool::new(false);
        // First Restart now claims the slot, a double click
        // does not claim it again.
        assert!(claim_restart_pending(&pending, &shutting));
        assert!(!claim_restart_pending(&pending, &shutting));
        // The shutdown thread consumes it once: restart.
        assert!(consume_restart_pending(&pending));
        // Consumed means an ordinary quit afterwards exits,
        // never relaunches.
        assert!(!consume_restart_pending(&pending));
        // Tray quit clears a waiting restart before the
        // shutdown thread reads it.
        assert!(claim_restart_pending(&pending, &shutting));
        pending.store(false, Ordering::SeqCst);
        assert!(!consume_restart_pending(&pending));
        // No restart claim once a shutdown is under way.
        shutting.store(true, Ordering::SeqCst);
        assert!(!claim_restart_pending(&pending, &shutting));
        assert!(!consume_restart_pending(&pending));
    }

    #[test]
    fn system_exit_cancels_pending_restart() {
        use std::sync::atomic::AtomicBool;
        let pending = AtomicBool::new(true);
        // Tauri's own restart request keeps the slot.
        assert!(!cancel_restart_for_system_exit(
            &pending,
            Some(tauri::RESTART_EXIT_CODE)
        ));
        assert!(pending.load(std::sync::atomic::Ordering::SeqCst));
        // A system exit cancels it: exit, never relaunch.
        assert!(cancel_restart_for_system_exit(&pending, None));
        assert!(!pending.load(std::sync::atomic::Ordering::SeqCst));
        // Nothing pending, nothing to cancel.
        assert!(!cancel_restart_for_system_exit(&pending, Some(0)));
    }

    #[test]
    fn old_store_entries_read_as_hook_source() {
        let raw = r#"{"service_id":"wa","title":"t","body":"b","at_ms":1}"#;
        let note: PageNotification = serde_json::from_str(raw).unwrap();
        assert_eq!(note.source, "hook");
        assert_eq!(note.tag, "");
    }
    fn wa(x: f64, y: f64, w: f64, h: f64) -> WorkArea {
        WorkArea { x, y, width: w, height: h }
    }
    fn saved(w: f64, h: f64, x: f64, y: f64) -> WindowStateFile {
        WindowStateFile { width: w, height: h, x: Some(x), y: Some(y), maximized: false }
    }

    #[test]
    fn window_geometry_bigger_than_screen_clamps_inside() {
        let areas = [wa(0.0, 0.0, 1920.0, 1040.0)];
        let (x, y, w, h) = clamp_window_geometry(Some(&saved(3000.0, 2000.0, -400.0, -200.0)), &areas, 0);
        assert_eq!((x, y, w, h), (8.0, 8.0, 1904.0, 1024.0));
    }

    #[test]
    fn window_geometry_negative_and_bottom_right_clamp() {
        let areas = [wa(0.0, 0.0, 1920.0, 1040.0)];
        let (x, y, _, _) = clamp_window_geometry(Some(&saved(1280.0, 800.0, -900.0, -500.0)), &areas, 0);
        assert_eq!((x, y), (8.0, 8.0));
        let (x, y, w, h) = clamp_window_geometry(Some(&saved(1280.0, 800.0, 1700.0, 900.0)), &areas, 0);
        assert_eq!((x, y, w, h), (632.0, 232.0, 1280.0, 800.0));
    }

    #[test]
    fn window_geometry_second_monitor_and_dpi_area() {
        // Primary 1920x1040 logical; second monitor at x=1920 with a
        // 150% scale already divided out: 2560x1440 physical becomes
        // about 1707x960 logical, taskbar excluded.
        let areas = [wa(0.0, 0.0, 1920.0, 1040.0), wa(1920.0, 0.0, 1707.0, 920.0)];
        let (x, y, w, h) = clamp_window_geometry(Some(&saved(1400.0, 900.0, 2100.0, 100.0)), &areas, 0);
        assert_eq!((x, y, w, h), (2100.0, 12.0, 1400.0, 900.0));
    }

    #[test]
    fn window_geometry_stale_or_damaged_falls_back_centred() {
        let areas = [wa(0.0, 0.0, 1920.0, 1040.0)];
        // Monitor unplugged: no overlap anywhere.
        let (x, y, w, h) = clamp_window_geometry(Some(&saved(1280.0, 800.0, 5000.0, 3000.0)), &areas, 0);
        assert_eq!((x, y, w, h), (480.0, 220.0, 960.0, 600.0));
        // Damaged numbers.
        let bad = WindowStateFile { width: f64::NAN, height: 800.0, x: Some(0.0), y: Some(0.0), maximized: false };
        assert_eq!(clamp_window_geometry(Some(&bad), &areas, 0), (480.0, 220.0, 960.0, 600.0));
        // No saved state at all.
        assert_eq!(clamp_window_geometry(None, &areas, 0), (480.0, 220.0, 960.0, 600.0));
    }

    #[test]
    fn window_geometry_small_screen_never_forced_out() {
        let areas = [wa(0.0, 0.0, 1024.0, 560.0)];
        let (x, y, w, h) = clamp_window_geometry(Some(&saved(1280.0, 800.0, 0.0, 0.0)), &areas, 0);
        assert_eq!((x, y, w, h), (8.0, 8.0, 1008.0, 544.0));
    }

    #[test]
    fn window_open_mode_defaults_and_parse() {
        assert_eq!(default_open_mode(true), WindowOpenMode::Remember);
        assert_eq!(default_open_mode(false), WindowOpenMode::Center50);
        assert_eq!(WindowOpenMode::parse(Some("remember")), Some(WindowOpenMode::Remember));
        assert_eq!(WindowOpenMode::parse(Some("center")), Some(WindowOpenMode::Center50));
        assert_eq!(WindowOpenMode::parse(Some("full")), Some(WindowOpenMode::Full));
        assert_eq!(WindowOpenMode::parse(Some("junk")), None);
        assert_eq!(WindowOpenMode::parse(None), None);
    }

    #[test]
    fn window_center50_min_safe_and_small_screen() {
        // 1920x1040: separuh lebar 960, tinggi separuh 520
        // kalah minimum aman 600, posisi tengah.
        assert_eq!(
            center50_geometry(wa(0.0, 0.0, 1920.0, 1040.0)),
            (480.0, 220.0, 960.0, 600.0)
        );
        // Layar kecil: minimum aman dijepit area, tidak keluar.
        assert_eq!(
            center50_geometry(wa(0.0, 0.0, 1024.0, 560.0)),
            (62.0, 8.0, 900.0, 544.0)
        );
        // Monitor utama bergeser: tengah mengikuti area itu.
        assert_eq!(
            center50_geometry(wa(1920.0, 0.0, 1920.0, 1040.0)),
            (2400.0, 220.0, 960.0, 600.0)
        );
    }

    #[test]
    fn window_open_geometry_modes() {
        let areas = [wa(0.0, 0.0, 1920.0, 1040.0)];
        let mut state = saved(1280.0, 800.0, 100.0, 60.0);
        // Ingat terakhir: geometri dan flag maximized tersimpan.
        assert_eq!(
            open_geometry(WindowOpenMode::Remember, Some(&state), &areas, 0),
            (100.0, 60.0, 1280.0, 800.0, false)
        );
        state.maximized = true;
        assert_eq!(
            open_geometry(WindowOpenMode::Remember, Some(&state), &areas, 0).4,
            true
        );
        // Tengah 50% mengabaikan geometri tersimpan.
        assert_eq!(
            open_geometry(WindowOpenMode::Center50, Some(&state), &areas, 0),
            (480.0, 220.0, 960.0, 600.0, false)
        );
        // Full: maximized normal, bounds normal tersimpan.
        assert_eq!(
            open_geometry(WindowOpenMode::Full, Some(&state), &areas, 0),
            (100.0, 60.0, 1280.0, 800.0, true)
        );
        // Full tanpa simpanan: restore mendarat tengah 50%.
        assert_eq!(
            open_geometry(WindowOpenMode::Full, None, &areas, 0),
            (480.0, 220.0, 960.0, 600.0, true)
        );
    }

    #[test]
    fn window_repair_show_geometry() {
        let areas = [wa(0.0, 0.0, 1920.0, 1040.0)];
        // Sehat di dalam area: tidak disentuh.
        assert_eq!(
            repair_show_geometry((100.0, 60.0, 1280.0, 800.0), &areas, 0),
            None
        );
        // Sebagian keluar kanan bawah, irisan besar: dijepit.
        assert_eq!(
            repair_show_geometry((1700.0, 900.0, 1280.0, 800.0), &areas, 0),
            Some((632.0, 232.0, 1280.0, 800.0))
        );
        // Irisan terlihat kecil: tengah 50%.
        assert_eq!(
            repair_show_geometry((1900.0, 100.0, 1280.0, 800.0), &areas, 0),
            Some((480.0, 220.0, 960.0, 600.0))
        );
        // Di luar layar penuh: tengah 50%.
        assert_eq!(
            repair_show_geometry((5000.0, 3000.0, 1280.0, 800.0), &areas, 0),
            Some((480.0, 220.0, 960.0, 600.0))
        );
        // Ukuran rusak atau mengecil: tengah 50%.
        assert_eq!(
            repair_show_geometry((100.0, 100.0, 120.0, 90.0), &areas, 0),
            Some((480.0, 220.0, 960.0, 600.0))
        );
    }

    #[test]
    fn window_state_old_file_without_maximized_still_reads() {
        let old: WindowStateFile =
            serde_json::from_str(r#"{"width":1280.0,"height":800.0,"x":10.0,"y":10.0}"#).unwrap();
        assert!(!old.maximized);
        let new: WindowStateFile = serde_json::from_str(
            r#"{"width":1280.0,"height":800.0,"x":10.0,"y":10.0,"maximized":true}"#,
        )
        .unwrap();
        assert!(new.maximized);
    }

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sodium-p2-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn startup_log_rotation_replaces_existing_old() {
        let dir = temp_test_dir("rotate");
        std::fs::write(dir.join("startup.log"), "baru").unwrap();
        std::fs::write(dir.join("startup.log.old"), "lama").unwrap();
        rotate_startup_log_file(&dir).unwrap();
        assert!(!dir.join("startup.log").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join("startup.log.old")).unwrap(),
            "baru"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_log_open_rotates_oversized_and_caps() {
        let dir = temp_test_dir("oversized");
        std::fs::write(
            dir.join("startup.log"),
            vec![b'x'; (STARTUP_LOG_MAX_BYTES + 1) as usize],
        )
        .unwrap();
        std::fs::write(dir.join("startup.log.old"), "lama").unwrap();
        let log = open_startup_log_file(&dir).unwrap();
        assert_eq!(log.bytes, 0);
        assert_eq!(
            std::fs::metadata(dir.join("startup.log.old")).unwrap().len(),
            STARTUP_LOG_MAX_BYTES + 1
        );
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn startup_log_symlink_refused_and_old_link_cleaned() {
        let dir = temp_test_dir("symlink");
        let target = dir.join("target.txt");
        std::fs::write(&target, "jangan").unwrap();
        std::os::unix::fs::symlink(&target, dir.join("startup.log")).unwrap();
        assert!(!startup_log_path_safe(&dir.join("startup.log")));
        assert!(open_startup_log_file(&dir).is_none());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "jangan");
        // .old symlink dibersihkan tautannya, target utuh.
        std::fs::remove_file(dir.join("startup.log")).unwrap();
        std::fs::write(dir.join("startup.log"), "isi").unwrap();
        std::os::unix::fs::symlink(&target, dir.join("startup.log.old")).unwrap();
        rotate_startup_log_file(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "jangan");
        assert_eq!(
            std::fs::read_to_string(dir.join("startup.log.old")).unwrap(),
            "isi"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn data_atomic_tmp_symlink_not_followed() {
        let dir = temp_test_dir("atomic");
        let target = dir.join("target.txt");
        std::fs::write(&target, "jangan").unwrap();
        std::os::unix::fs::symlink(&target, dir.join("config.json.tmp")).unwrap();
        write_data_file_atomic(&dir, "config.json", "{}").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "jangan");
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            "{}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn no_follow_open_refuses_symlink_planted_after_check() {
        // TOCTOU: cek path lolos saat berkas belum ada,
        // lalu symlink ditanam sebelum open. Open no-follow
        // dan create-new wajib menolak, target utuh.
        let dir = temp_test_dir("toctou");
        let target = dir.join("target.txt");
        std::fs::write(&target, "jangan").unwrap();
        let log = dir.join("startup.log");
        assert!(startup_log_path_safe(&log));
        std::os::unix::fs::symlink(&target, &log).unwrap();
        assert!(open_append_no_follow(&log).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "jangan");
        let tmp = dir.join("config.json.tmp");
        std::os::unix::fs::symlink(&target, &tmp).unwrap();
        assert!(create_new_no_follow(&tmp).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "jangan");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_read_distinguishes_missing_unreadable_and_object() {
        let dir = temp_test_dir("config-state");
        assert!(matches!(read_config_state(&dir), ConfigRead::Missing));
        std::fs::write(dir.join("config.json"), "bukan json").unwrap();
        assert!(matches!(read_config_state(&dir), ConfigRead::Unreadable));
        std::fs::write(dir.join("config.json"), "[1,2]").unwrap();
        assert!(matches!(read_config_state(&dir), ConfigRead::Unreadable));
        std::fs::write(dir.join("config.json"), "{\"data\":{}}").unwrap();
        assert!(matches!(read_config_state(&dir), ConfigRead::Text(_)));
        assert!(parse_config_object("null").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_refuses_corrupt_config_without_touching_bak() {
        let dir = temp_test_dir("backup-corrupt");
        std::fs::write(dir.join("config.json"), "rusak").unwrap();
        std::fs::write(dir.join("config.json.bak"), "{\"sehat\":true}").unwrap();
        assert!(backup_config_capped(&dir, 1024).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json.bak")).unwrap(),
            "{\"sehat\":true}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quick_shortcut_plan_matrix() {
        use QuickShortcutPlan::*;
        // Combo sama sudah diterapkan: boot push UI no-op,
        // tidak unregister/register ulang di jalur startup.
        assert_eq!(quick_shortcut_plan(true, true, Some(true)), Noop);
        assert_eq!(quick_shortcut_plan(true, false, Some(false)), Noop);
        // Combo sama belum terbukti: worker yang menyusul.
        assert_eq!(quick_shortcut_plan(true, true, None), RetryWorker);
        assert_eq!(quick_shortcut_plan(true, false, Some(true)), RetryWorker);
        // Combo baru fokus: swap terdaftar + error kepemilikan.
        assert_eq!(quick_shortcut_plan(false, true, Some(true)), SwapRegistered);
        assert_eq!(quick_shortcut_plan(false, true, None), SwapRegistered);
        // Combo baru blur: simpan saja, jangan hidupkan di
        // aplikasi lain; Focused berikutnya mendaftarkan.
        assert_eq!(quick_shortcut_plan(false, false, Some(false)), StoreOnly);
        assert_eq!(quick_shortcut_plan(false, false, None), StoreOnly);
    }

    #[cfg(unix)]
    #[test]
    fn truncate_no_follow_refuses_symlink_target_untouched() {
        // Truncate wajib verifikasi handle dulu: symlink
        // yang ditanam tidak boleh memotong targetnya.
        let dir = temp_test_dir("truncate");
        let target = dir.join("target.txt");
        std::fs::write(&target, "jangan").unwrap();
        let log = dir.join("startup.log");
        std::os::unix::fs::symlink(&target, &log).unwrap();
        assert!(open_truncate_no_follow(&log).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "jangan");
        // Berkas biasa tetap dikosongkan.
        std::fs::remove_file(&log).unwrap();
        std::fs::write(&log, "old-content").unwrap();
        drop(open_truncate_no_follow(&log).unwrap());
        assert_eq!(std::fs::metadata(&log).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backup_config_capped_refuses_oversized() {
        let dir = temp_test_dir("backup-cap");
        std::fs::write(dir.join("config.json"), "{\"a\":1}").unwrap();
        // Di atas cap: tidak ada .bak, tidak dibaca penuh.
        assert_eq!(backup_config_capped(&dir, 6).unwrap_err(), "file-too-large");
        assert!(!dir.join("config.json.bak").exists());
        // Di dalam cap: backup atomik seperti biasa.
        assert!(backup_config_capped(&dir, 7).unwrap());
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json.bak")).unwrap(),
            "{\"a\":1}"
        );
        // Config belum ada: bukan galat.
        let dir2 = temp_test_dir("backup-missing");
        assert!(!backup_config_capped(&dir2, 6).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[cfg(unix)]
    #[test]
    fn backup_config_symlink_not_followed() {
        let dir = temp_test_dir("backup-symlink");
        let target = dir.join("target.txt");
        std::fs::write(&target, "rahasia").unwrap();
        std::os::unix::fs::symlink(&target, dir.join("config.json")).unwrap();
        assert!(backup_config_capped(&dir, 1024).is_err());
        assert!(!dir.join("config.json.bak").exists());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "rahasia");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserve_combo_and_foreign_lock() {
        let existing = r#"{"data":{"sodium.quickShortcut":"Ctrl+Shift+K"},"sodium.lock":{"v":1}}"#;
        let out = preserve_quick_shortcut(Some(existing), r#"{"data":{}}"#.to_string());
        assert!(out.contains("Ctrl+Shift+K"));
        let out = preserve_quick_shortcut(Some(existing), r#"{"data":{"sodium.quickShortcut":"Alt+Shift+L"}}"#.to_string());
        assert!(out.contains("Ctrl+Shift+K"));
        let out = preserve_lock_key(Some(existing), r#"{"data":{},"sodium.lock":{"v":99}}"#.to_string());
        assert!(out.contains(r#""v":1"#) && !out.contains("99"));
        let out = preserve_lock_key(None, r#"{"data":{},"sodium.lock":{"v":99}}"#.to_string());
        assert!(!out.contains("sodium.lock"));
        // Disk tanpa lock / teks rusak: lock asing tetap dibuang.
        let out = preserve_lock_key(Some(r#"{"data":{}}"#), r#"{"data":{},"sodium.lock":{"v":99}}"#.to_string());
        assert!(!out.contains("sodium.lock"));
        let out = preserve_lock_key(Some("rusak"), r#"{"data":{"sodium.lock":{"v":99}}}"#.to_string());
        assert!(!out.contains("sodium.lock"));
        // Key asing disk dipertahankan, CFG absen tidak bangkit.
        let existing2 = r#"{"data":{"asing":1,"sodium.theme":"glass"},"asingTop":true,"sodium.lock":{"v":1}}"#;
        let out = preserve_lock_key(Some(existing2), r#"{"data":{}}"#.to_string());
        assert!(out.contains(r#""asing":1"#) && out.contains(r#""asingTop":true"#));
        assert!(!out.contains("sodium.theme"));
        assert!(out.contains(r#""v":1"#));
    }

    #[test]
    fn saved_quick_shortcut_reserved_unreadable_display() {
        let reserved = saved_quick_shortcut_from(&ConfigRead::Text(
            r#"{"data":{"sodium.quickShortcut":"Alt+Shift+L"}}"#.to_string()));
        assert_eq!(reserved.effective, "off");
        assert_eq!(reserved.display, "Alt+Shift+L");
        assert!(reserved.invalid);
        let unreadable = saved_quick_shortcut_from(&ConfigRead::Unreadable);
        assert_eq!(unreadable.effective, "off");
        assert!(unreadable.invalid);
        let missing = saved_quick_shortcut_from(&ConfigRead::Missing);
        assert_eq!(missing.effective, "Alt+Space");
        assert!(!missing.invalid);
        let non_string = saved_quick_shortcut_from(&ConfigRead::Text(
            r#"{"data":{"sodium.quickShortcut":7}}"#.to_string()));
        assert_eq!(non_string.effective, "off");
        assert!(non_string.invalid);
    }

    #[test]
    fn quick_shortcut_canonical_duplicate_noncanonical() {
        assert_eq!(canonical_quick_shortcut("Shift+Alt+K").as_deref(), Some("Alt+Shift+K"));
        assert_eq!(canonical_quick_shortcut("Shift+Ctrl+Alt+K").as_deref(), Some("Ctrl+Alt+Shift+K"));
        assert_eq!(canonical_quick_shortcut("off").as_deref(), Some("off"));
        // Duplikat ditolak Rust dan UI sama-sama.
        assert!(canonical_quick_shortcut("Alt+Alt+Space").is_none());
        assert!(parse_quick_shortcut("Alt+Alt+Space").is_none());
        // Reserved nonkanonik tetap reserved.
        assert!(canonical_quick_shortcut("Shift+Alt+L").is_none());
        assert!(canonical_quick_shortcut("Alt+Space ").is_none());
        let saved = saved_quick_shortcut_from(&ConfigRead::Text(
            r#"{"data":{"sodium.quickShortcut":"Shift+Alt+K"}}"#.to_string()));
        assert_eq!(saved.effective, "Alt+Shift+K");
        assert_eq!(saved.display, "Alt+Shift+K");
        assert!(!saved.invalid);
        let dup = saved_quick_shortcut_from(&ConfigRead::Text(
            r#"{"data":{"sodium.quickShortcut":"Alt+Alt+Space"}}"#.to_string()));
        assert_eq!(dup.effective, "off");
        assert_eq!(dup.display, "Alt+Alt+Space");
        assert!(dup.invalid);
    }

    #[test]
    fn startup_log_retry_throttle_monotonic() {
        // Belum ada percobaan: lolos. Percobaan baru saja
        // gagal (termasuk baris ready): tahan 5 detik,
        // tidak rekursi/retry seketika di thread sama.
        assert!(startup_log_retry_due(u64::MAX, 0));
        assert!(!startup_log_retry_due(100, 100));
        assert!(!startup_log_retry_due(100, 5099));
        assert!(startup_log_retry_due(100, 5100));
        // Jam monotonik mundur tidak ada; saturating aman.
        assert!(!startup_log_retry_due(5100, 100));
    }

    #[test]
    fn startup_log_requeue_strips_ready_line() {
        // Fungsi murni: tes tidak menyentuh pending global
        // yang dipakai tes/thread lain paralel (flaky).
        let lines = startup_log_strip_ready(vec![
            "sodium startup t_ms=1 mono_ms=1 stage=setup_done".to_string(),
            "sodium startup t_ms=1 mono_ms=1 stage=startup_log_file_ready"
                .to_string(),
            "sodium startup t_ms=2 mono_ms=2 stage=ui_init_enter".to_string(),
        ]);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("stage=setup_done"));
        assert!(lines[1].ends_with("stage=ui_init_enter"));
    }

    #[test]
    fn preserve_strips_incoming_foreign_keys() {
        let existing = r#"{"data":{"asingDisk":1},"asingTopDisk":true,"sodium.lock":{"v":1}}"#;
        let out = preserve_lock_key(
            Some(existing),
            r#"{"schemaVersion":1,"rev":2,"data":{"sodium.theme":"glass","asingMasuk":2},"asingTopMasuk":true}"#.to_string(),
        );
        assert!(out.contains("asingDisk") && out.contains("asingTopDisk"));
        assert!(!out.contains("asingMasuk") && !out.contains("asingTopMasuk"));
        assert!(out.contains("glass"));
    }

    #[test]
    fn quick_shortcut_seq_rejects_stale_late_invoke() {
        // Invoke timeout UI yang mendarat terlambat tidak
        // boleh menimpa combo permintaan yang lebih baru.
        let mut claimed = 0u64;
        assert!(claim_quick_shortcut_seq(&mut claimed, 2));
        assert!(!claim_quick_shortcut_seq(&mut claimed, 1));
        assert_eq!(claimed, 2);
        // Seq sama adalah retry percobaan yang sama.
        assert!(claim_quick_shortcut_seq(&mut claimed, 2));
        assert!(claim_quick_shortcut_seq(&mut claimed, 3));
    }

    #[cfg(windows)]
    #[test]
    fn windows_junction_reparse_refused_truncate_append_backup() {
        // Junction tidak butuh hak admin dan adalah
        // reparse point: truncate/append/backup wajib
        // menolak tanpa menyentuh isi folder target.
        let dir = temp_test_dir("junction");
        let target_dir = dir.join("target-dir");
        std::fs::create_dir_all(&target_dir).unwrap();
        std::fs::write(target_dir.join("content.txt"), "jangan").unwrap();
        let link = dir.join("startup.log");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target_dir)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(!startup_log_path_safe(&link));
        assert!(open_append_no_follow(&link).is_err());
        assert!(open_truncate_no_follow(&link).is_err());
        assert_eq!(
            std::fs::read_to_string(target_dir.join("content.txt")).unwrap(),
            "jangan"
        );
        // config.json junction: baca config dan backup
        // menolak, .bak tidak dibuat dari isi target.
        let cfg_link = dir.join("config.json");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&cfg_link)
            .arg(&target_dir)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(read_config_text(&dir).is_none());
        assert!(backup_config_capped(&dir, 1024).is_err());
        assert!(!dir.join("config.json.bak").exists());
        // startup.log junction: open log menolak, isi
        // folder target tidak disentuh.
        assert!(open_startup_log_file(&dir).is_none());
        // .tmp junction: tulis atomik membersihkan
        // tautannya saja lalu menulis berkas biasa.
        let tmp_link = dir.join("window-state.json.tmp");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&tmp_link)
            .arg(&target_dir)
            .status()
            .unwrap();
        assert!(status.success());
        write_data_file_atomic(&dir, "window-state.json", "{}").unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("window-state.json")).unwrap(),
            "{}"
        );
        assert_eq!(
            std::fs::read_to_string(target_dir.join("content.txt")).unwrap(),
            "jangan"
        );
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir(&cfg_link);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_text_capped_enforces_limit() {
        let dir = temp_test_dir("capped");
        let path = dir.join("import.json");
        std::fs::write(&path, "12345").unwrap();
        assert_eq!(read_text_capped(&path, 5).unwrap(), "12345");
        assert_eq!(read_text_capped(&path, 4).unwrap_err(), "file-too-large");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
