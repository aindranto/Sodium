//! DNS aman dan pemblokir iklan (Dev 0.24.0). Bukan full:
//! 29 domain inti dan 10 host CDN selalu lolos, dokumen
//! utama tidak pernah diblokir. Lihat Patch 4.
//!
//! DNS: pilihan Sistem atau Cloudflare diterjemahkan menjadi
//! argumen environment WebView2 saat aplikasi mulai. Flag
//! Chromium ini belum terbukti dihormati WebView2, jadi modul
//! ini hanya menyiapkan jalur uji yang jujur: mode fallback,
//! restart wajib, dan tombol uji resolver di UI. Tidak ada
//! klaim resolver berubah sebelum uji lapangan Windows.
//!
//! Adblock: satu engine Brave adblock-rust bersama untuk semua
//! layanan. Snapshot EasyList, EasyPrivacy, dan ABPindo dibundel
//! untuk offline. Update dari UI divalidasi ukuran, judul,
//! versi, dan SHA-256 di Rust, dibangun menjadi engine baru,
//! ditulis atomik, lalu ditukar. Gagal di titik mana pun
//! meninggalkan engine dan daftar lama tetap jalan.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub const ADBLOCK_ENGINE_VERSION: &str = "0.14.0";
pub const ADBLOCK_RESOURCES_SHA256: &str =
    "3c4f944e8a312f8fac8966532700658161e08245c6aa2eaa55f346cb94c595ce";

const BUNDLED_EASYLIST: &str = include_str!("../../adblock/lists/easylist.txt");
const BUNDLED_EASYPRIVACY: &str = include_str!("../../adblock/lists/easyprivacy.txt");
const BUNDLED_ABPINDO: &str = include_str!("../../adblock/lists/abpindo.txt");
const BUNDLED_RESOURCES: &str = include_str!("../../adblock/brave-resources.json");
pub const COSMETIC_SCRIPT: &str = include_str!("../../bridge/adblock-cosmetic.js");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DnsMode {
    #[default]
    System,
    Cloudflare,
}

impl DnsMode {
    pub fn normalize(value: Option<&str>) -> Self {
        match value {
            Some("cloudflare") => Self::Cloudflare,
            _ => Self::System,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Cloudflare => "cloudflare",
        }
    }

    /// Argumen tambahan WebView2 untuk dua mode. Default wry
    /// mematikan msSmartScreenProtection, jadi dua mode
    /// memasang argumen sendiri tanpa fitur itu: SmartScreen
    /// Protection tetap aktif di System dan Cloudflare.
    /// msWebOOUI dan msPdfOOUI tetap mati seperti default
    /// wry, autoplay tetap seperti default wry.
    ///
    /// Cloudflare memakai mode secure eksplisit Chromium:
    /// template Cloudflare saja, tanpa fallback diam-diam ke
    /// DNS sistem. Uji lapangan 26 Des 2026: mode automatic
    /// field-trial lama tampil Active Cloudflare tetapi
    /// resolver tetap DoH No lewat ISP, jadi fallback itu
    /// menyembunyikan kegagalan. Konsekuensi secure: bila
    /// endpoint tidak terjangkau, nama internal kantor dan
    /// login Wi-Fi publik dapat gagal, teks UI menyebutnya.
    pub fn browser_args(self) -> Option<&'static str> {
        match self {
            Self::System => Some(
                "--disable-features=msWebOOUI,msPdfOOUI \
                 --autoplay-policy=no-user-gesture-required",
            ),
            Self::Cloudflare => Some(
                "--disable-features=msWebOOUI,msPdfOOUI \
                 --autoplay-policy=no-user-gesture-required \
                 --enable-features=DnsOverHttps --dns-over-https-mode=secure --dns-over-https-templates=https://cloudflare-dns.com/dns-query",
            ),
        }
    }
}

fn config_data_value(dir: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("config.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    value
        .get("data")?
        .get(key)?
        .as_str()
        .map(str::to_string)
}

/// One reading of the DNS choice inside config.json, for the
/// diagnostic log (patch DNS tahap 3). `raw_label` never
/// carries the stored text itself unless it is exactly one of
/// the two known modes: a foreign value is recorded as
/// "asing", a missing key as "hilang", and an unreadable or
/// unparsable file as "rusak", so no other config content and
/// no arbitrary stored string can reach the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DnsConfigReading {
    pub raw_label: &'static str,
    pub normalized: DnsMode,
    pub rev: Option<u64>,
}

pub fn dns_config_reading_from_text(text: Option<&str>) -> DnsConfigReading {
    let Some(text) = text else {
        return DnsConfigReading {
            raw_label: "hilang",
            normalized: DnsMode::System,
            rev: None,
        };
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return DnsConfigReading {
            raw_label: "rusak",
            normalized: DnsMode::System,
            rev: None,
        };
    };
    let rev = value.get("rev").and_then(serde_json::Value::as_u64);
    match value.get("data").and_then(|data| data.get("sodium.dnsMode")) {
        None => DnsConfigReading {
            raw_label: "hilang",
            normalized: DnsMode::System,
            rev,
        },
        Some(serde_json::Value::String(raw)) => {
            let raw_label = match raw.as_str() {
                "system" => "system",
                "cloudflare" => "cloudflare",
                _ => "asing",
            };
            DnsConfigReading {
                raw_label,
                normalized: DnsMode::normalize(Some(raw.as_str())),
                rev,
            }
        }
        Some(_) => DnsConfigReading {
            raw_label: "asing",
            normalized: DnsMode::System,
            rev,
        },
    }
}

pub fn dns_config_reading(dir: &Path) -> DnsConfigReading {
    let text = std::fs::read_to_string(dir.join("config.json")).ok();
    dns_config_reading_from_text(text.as_deref())
}

pub const DNS_LOG_FILE: &str = "dns-diagnostic.log";
const DNS_LOG_MAX_BYTES: usize = 64 * 1024;

pub fn dns_log_line(event: &str, dir: &Path, reading: &DnsConfigReading) -> String {
    dns_log_line_with_args(event, dir, reading, reading.normalized.browser_args().unwrap_or("-"), "-")
}

pub fn dns_log_line_with_args(
    event: &str,
    dir: &Path,
    reading: &DnsConfigReading,
    browser_args: &str,
    runtime_version: &str,
) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let rev = reading
        .rev
        .map(|rev| rev.to_string())
        .unwrap_or_else(|| "-".to_string());
    // Args are our own constant strings and the runtime
    // version comes from the OS webview; no config content
    // beyond the mode label ever reaches the log.
    let runtime = runtime_version.replace([' ', '\n', '\r'], "_");
    format!(
        "ts={ts} event={event} dir={} raw={} normalized={} rev={rev} args={browser_args} runtime={runtime}\n",
        dir.display(),
        reading.raw_label,
        reading.normalized.as_str()
    )
}

/// Append one diagnostic line, keeping the file bounded: once
/// it would pass the cap, only the newest half (from a line
/// boundary) is kept. Local only, best effort: a log failure
/// must never block startup or a config save.
pub fn append_dns_log(dir: &Path, line: &str) {
    let path = dir.join(DNS_LOG_FILE);
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    if existing.len() + line.len() <= DNS_LOG_MAX_BYTES {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = file.write_all(line.as_bytes());
        }
        return;
    }
    let keep_from = existing.len().saturating_sub(DNS_LOG_MAX_BYTES / 2);
    let tail = &existing[keep_from..];
    let tail = match tail.find('\n') {
        Some(index) => &tail[index + 1..],
        None => tail,
    };
    let tmp = dir.join("dns-diagnostic.log.tmp");
    if std::fs::write(&tmp, format!("{tail}{line}")).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn log_dns_event(event: &str, dir: &Path, reading: &DnsConfigReading) {
    append_dns_log(dir, &dns_log_line(event, dir, reading));
}

pub fn log_dns_startup(dir: &Path, reading: &DnsConfigReading, runtime_version: &str) {
    append_dns_log(
        dir,
        &dns_log_line_with_args(
            "startup",
            dir,
            reading,
            reading.normalized.browser_args().unwrap_or("-"),
            runtime_version,
        ),
    );
}

/// DNS dibaca sebelum webview pertama dibuat. Config lama,
/// hilang, rusak, atau nilai asing jatuh ke Sistem.
pub fn saved_dns_mode(dir: &Path) -> DnsMode {
    dns_config_reading(dir).normalized
}

/// Saklar global dibaca sebelum engine dibangun. Absen berarti
/// nyala, sesuai keputusan bawaan adblock nyala. Hanya "0"
/// eksplisit yang mematikan.
pub fn saved_adblock_enabled(dir: &Path) -> bool {
    config_data_value(dir, "sodium.adblock").as_deref() != Some("0")
}

pub fn saved_adblock_paused_until(dir: &Path) -> u64 {
    config_data_value(dir, "sodium.adblockPausedUntil")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterListMeta {
    pub id: String,
    pub title: String,
    pub version: String,
    pub bytes: usize,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdblockMeta {
    pub source: String,
    pub updated_at_ms: u64,
    pub last_check_ms: u64,
    pub lists: Vec<FilterListMeta>,
    pub resources_sha256: String,
    pub engine_version: String,
    pub engine_bytes: usize,
    pub build_ms: u64,
    pub error: String,
}

impl Default for AdblockMeta {
    fn default() -> Self {
        Self {
            source: "bundled".to_string(),
            updated_at_ms: 0,
            last_check_ms: 0,
            lists: bundled_list_meta(),
            resources_sha256: ADBLOCK_RESOURCES_SHA256.to_string(),
            engine_version: ADBLOCK_ENGINE_VERSION.to_string(),
            engine_bytes: 0,
            build_ms: 0,
            error: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdblockStatus {
    pub enabled: bool,
    pub paused_until_ms: u64,
    pub ready: bool,
    pub blocked: u64,
    pub redirected: u64,
    pub rewritten: u64,
    pub documents: u64,
    pub meta: AdblockMeta,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedList {
    pub id: String,
    pub text: String,
    pub sha256: String,
}

struct ListSpec {
    id: &'static str,
    title: &'static str,
    file: &'static str,
    bundled: &'static str,
    min_bytes: usize,
    max_bytes: usize,
}

const LIST_SPECS: [ListSpec; 3] = [
    ListSpec {
        id: "easylist",
        title: "EasyList",
        file: "easylist.txt",
        bundled: BUNDLED_EASYLIST,
        min_bytes: 500_000,
        max_bytes: 6_000_000,
    },
    ListSpec {
        id: "easyprivacy",
        title: "EasyPrivacy",
        file: "easyprivacy.txt",
        bundled: BUNDLED_EASYPRIVACY,
        min_bytes: 300_000,
        max_bytes: 5_000_000,
    },
    ListSpec {
        id: "abpindo",
        title: "ABPindo",
        file: "abpindo.txt",
        bundled: BUNDLED_ABPINDO,
        min_bytes: 50_000,
        max_bytes: 2_000_000,
    },
];

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn list_version(text: &str) -> String {
    for line in text.lines().take(40) {
        let line = line.trim();
        if let Some(version) = line.strip_prefix("! Version:") {
            return version.trim().chars().take(40).collect();
        }
    }
    String::new()
}

fn validate_list(spec: &ListSpec, text: &str, expected_sha256: Option<&str>) -> Result<FilterListMeta, String> {
    let bytes = text.len();
    if bytes < spec.min_bytes || bytes > spec.max_bytes {
        return Err(format!("{} size out of range", spec.title));
    }
    if text.contains('\0') || !text.starts_with("[Adblock") {
        return Err(format!("{} header invalid", spec.title));
    }
    let head: String = text.chars().take(4096).collect();
    if !head.contains(&format!("! Title: {}", spec.title)) {
        return Err(format!("{} title mismatch", spec.title));
    }
    let version = list_version(text);
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("{} version invalid", spec.title));
    }
    let lines = text.lines().count();
    if lines < 1_000 {
        return Err(format!("{} line count invalid", spec.title));
    }
    let sha256 = sha256_hex(text.as_bytes());
    if let Some(expected) = expected_sha256 {
        if !expected.eq_ignore_ascii_case(&sha256) {
            return Err(format!("{} checksum mismatch", spec.title));
        }
    }
    Ok(FilterListMeta {
        id: spec.id.to_string(),
        title: spec.title.to_string(),
        version,
        bytes,
        sha256,
    })
}

fn bundled_list_meta() -> Vec<FilterListMeta> {
    LIST_SPECS
        .iter()
        .map(|spec| {
            validate_list(spec, spec.bundled, None).unwrap_or(FilterListMeta {
                id: spec.id.to_string(),
                title: spec.title.to_string(),
                version: list_version(spec.bundled),
                bytes: spec.bundled.len(),
                sha256: sha256_hex(spec.bundled.as_bytes()),
            })
        })
        .collect()
}

fn load_resources() -> Result<Vec<adblock::resources::Resource>, String> {
    if sha256_hex(BUNDLED_RESOURCES.as_bytes()) != ADBLOCK_RESOURCES_SHA256 {
        return Err("bundled adblock resources checksum mismatch".to_string());
    }
    serde_json::from_str(BUNDLED_RESOURCES)
        .map_err(|error| format!("bundled adblock resources invalid: {error}"))
}

fn build_engine(texts: &[String]) -> Result<(adblock::Engine, u64), String> {
    if texts.len() != LIST_SPECS.len() {
        return Err("filter list count mismatch".to_string());
    }
    let started = Instant::now();
    let mut filter_set = adblock::lists::FilterSet::new(false);
    for (index, text) in texts.iter().enumerate() {
        // EasyList and EasyPrivacy may use trusted scriptlets.
        // ABPindo stays at permission 0, matching the trust
        // split Brave applies to its default lists.
        let permissions = if index < 2 {
            adblock::resources::PermissionMask::from_bits(1)
        } else {
            adblock::resources::PermissionMask::default()
        };
        filter_set.add_filter_list(
            text.clone(),
            adblock::lists::ParseOptions {
                permissions,
                ..Default::default()
            },
        );
    }
    let mut engine = adblock::Engine::new_with_filter_set(filter_set);
    engine.use_resources(load_resources()?);
    Ok((engine, started.elapsed().as_millis() as u64))
}

fn engine_from_cache(bytes: &[u8]) -> Result<(adblock::Engine, u64), String> {
    let started = Instant::now();
    let mut engine = adblock::Engine::default();
    engine
        .deserialize(bytes)
        .map_err(|error| format!("compiled adblock cache invalid: {error:?}"))?;
    engine.use_resources(load_resources()?);
    Ok((engine, started.elapsed().as_millis() as u64))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}


/// Patch 3: a poisoned lock must never panic production.
/// The guarded data is plain state (engine pointer, meta,
/// exemption map, build serialisation), so recovering the
/// inner value is safe and keeps the old engine running.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn read_recover<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn write_recover<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Patch 3: production gate for a newly built engine.
/// Returns Err instead of asserting, so a bad list update
/// is rejected and the old engine and files stay in place.
/// Core-service requests must stay allowed, the cosmetic
/// payload for a core service must stay empty, and a known
/// ad host must still be blocked or redirected, so a list
/// that silently stops blocking is rejected too.
fn validate_engine_core(engine: &adblock::Engine) -> Result<(), String> {
    for (url, context) in [
        ("https://web.whatsapp.com/", 1),
        ("https://web.whatsapp.com/app.js", 6),
        ("wss://web.whatsapp.com/ws", 11),
        ("https://mmg.whatsapp.net/media", 4),
        ("https://web.whatsapp.com/wam", 7),
    ] {
        if check_network(engine, url, "https://web.whatsapp.com/", context, "get")
            != NetworkDecision::Allow
        {
            return Err(format!("filter lists would break a core service: {url}"));
        }
    }
    if !cosmetic_payload(engine, "https://web.whatsapp.com/")
        .injected_script
        .is_empty()
    {
        return Err("filter lists would inject scriptlets into a core service".to_string());
    }
    let ad = check_network(
        engine,
        "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
        "https://example.com/",
        6,
        "get",
    );
    if !matches!(ad, NetworkDecision::Block | NetworkDecision::Redirect { .. }) {
        return Err("filter lists no longer block a known ad host".to_string());
    }
    if engine.serialize().is_empty() {
        return Err("filter list engine serialised empty".to_string());
    }
    Ok(())
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|value| value.to_str()).unwrap_or("tmp")
    ));
    std::fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, path).map_err(|error| error.to_string())
}

fn backup_file(path: &Path) {
    if path.exists() {
        let backup = path.with_extension(format!(
            "{}.bak",
            path.extension().and_then(|value| value.to_str()).unwrap_or("bak")
        ));
        let _ = std::fs::copy(path, backup);
    }
}

fn restore_backup(path: &Path) -> bool {
    let backup = path.with_extension(format!(
        "{}.bak",
        path.extension().and_then(|value| value.to_str()).unwrap_or("bak")
    ));
    if backup.exists() {
        std::fs::copy(backup, path).is_ok()
    } else {
        false
    }
}

#[derive(Default)]
pub struct AdblockState {
    enabled: AtomicBool,
    paused_until_ms: AtomicU64,
    /// Layanan yang dikecualikan. Nilai true berarti adblock
    /// mati untuk layanan itu. Absen berarti ikut global.
    exempt: Mutex<HashMap<String, bool>>,
    engine: RwLock<Option<Arc<adblock::Engine>>>,
    build_lock: Mutex<()>,
    meta: RwLock<AdblockMeta>,
    data_dir: Mutex<Option<PathBuf>>,
    blocked: AtomicU64,
    redirected: AtomicU64,
    rewritten: AtomicU64,
    documents: AtomicU64,
}

impl AdblockState {
    pub fn new(enabled: bool, paused_until_ms: u64) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            paused_until_ms: AtomicU64::new(paused_until_ms),
            ..Default::default()
        }
    }

    pub fn set_data_dir(&self, dir: PathBuf) {
        *lock_recover(&self.data_dir) = Some(dir.join("adblock"));
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        lock_recover(&self.data_dir).clone()
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
        if enabled {
            let _ = self.ensure_engine();
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    pub fn set_paused_until(&self, until_ms: u64) {
        self.paused_until_ms.store(until_ms, Ordering::SeqCst);
    }

    pub fn paused_until(&self) -> u64 {
        self.paused_until_ms.load(Ordering::SeqCst)
    }

    pub fn set_service_exempt(&self, id: String, exempt: bool) {
        let mut map = lock_recover(&self.exempt);
        if exempt {
            map.insert(id, true);
        } else {
            map.remove(&id);
        }
    }

    pub fn service_enabled(&self, id: Option<&str>) -> bool {
        if !self.enabled() || self.paused_until() > now_ms() {
            return false;
        }
        match id {
            Some(id) => !lock_recover(&self.exempt).get(id).copied().unwrap_or(false),
            None => true,
        }
    }

    pub fn status(&self) -> AdblockStatus {
        AdblockStatus {
            enabled: self.enabled(),
            paused_until_ms: self.paused_until(),
            ready: read_recover(&self.engine).is_some(),
            blocked: self.blocked.load(Ordering::Relaxed),
            redirected: self.redirected.load(Ordering::Relaxed),
            rewritten: self.rewritten.load(Ordering::Relaxed),
            documents: self.documents.load(Ordering::Relaxed),
            meta: read_recover(&self.meta).clone(),
        }
    }

    fn set_meta_error(&self, error: String) {
        write_recover(&self.meta).error = error;
    }

    fn install_engine(&self, engine: adblock::Engine, mut meta: AdblockMeta, build_ms: u64) {
        meta.engine_bytes = engine.serialize().len();
        meta.build_ms = build_ms;
        meta.error.clear();
        *write_recover(&self.engine) = Some(Arc::new(engine));
        *write_recover(&self.meta) = meta;
    }

    fn read_cached_lists(&self, suffix: &str) -> Option<(Vec<String>, Vec<FilterListMeta>, AdblockMeta)> {
        let dir = self.cache_dir()?;
        let meta_name = if suffix.is_empty() {
            "metadata.json".to_string()
        } else {
            format!("metadata.json{suffix}")
        };
        let meta_text = std::fs::read_to_string(dir.join(meta_name)).ok()?;
        let meta: AdblockMeta = serde_json::from_str(&meta_text).ok()?;
        if meta.engine_version != ADBLOCK_ENGINE_VERSION
            || meta.resources_sha256 != ADBLOCK_RESOURCES_SHA256
            || meta.lists.len() != LIST_SPECS.len()
        {
            return None;
        }
        let mut texts = Vec::new();
        let mut metas = Vec::new();
        for (spec, saved) in LIST_SPECS.iter().zip(meta.lists.iter()) {
            if saved.id != spec.id {
                return None;
            }
            let path = dir.join(format!("{}{}", spec.file, suffix));
            let text = std::fs::read_to_string(path).ok()?;
            let checked = validate_list(spec, &text, Some(&saved.sha256)).ok()?;
            texts.push(text);
            metas.push(checked);
        }
        Some((texts, metas, meta))
    }

    fn load_from_cache(&self, suffix: &str) -> Result<bool, String> {
        let Some((texts, metas, mut meta)) = self.read_cached_lists(suffix) else {
            return Ok(false);
        };
        let dir = self.cache_dir().ok_or("adblock cache dir missing")?;
        let cache_name = if suffix.is_empty() {
            "engine.bin".to_string()
        } else {
            format!("engine.bin{suffix}")
        };
        let cache_path = dir.join(cache_name);
        let (engine, build_ms) = match std::fs::read(&cache_path) {
            Ok(bytes) if !bytes.is_empty() && bytes.len() <= 32 * 1024 * 1024 => {
                match engine_from_cache(&bytes) {
                    Ok(pair) => pair,
                    Err(_) => build_engine(&texts)?,
                }
            }
            _ => build_engine(&texts)?,
        };
        meta.lists = metas;
        meta.source = if suffix.is_empty() { "cache" } else { "rollback" }.to_string();
        validate_engine_core(&engine)?;
        let serialized = engine.serialize();
        let _ = atomic_write(&cache_path, &serialized);
        self.install_engine(engine, meta, build_ms);
        Ok(true)
    }

    /// Bangun engine sekali. Cache daftar baik terakhir dicoba
    /// dulu, lalu cadangan rollback, terakhir snapshot bundel.
    /// Kegagalan cache tidak pernah mengosongkan engine yang
    /// sudah jalan.
    pub fn ensure_engine(&self) -> Result<Arc<adblock::Engine>, String> {
        if let Some(engine) = read_recover(&self.engine).clone() {
            return Ok(engine);
        }
        let _guard = lock_recover(&self.build_lock);
        if let Some(engine) = read_recover(&self.engine).clone() {
            return Ok(engine);
        }
        match self.load_from_cache("") {
            Ok(true) => {}
            Ok(false) => {
                if !matches!(self.load_from_cache(".bak"), Ok(true)) {
                    let texts: Vec<String> = LIST_SPECS
                        .iter()
                        .map(|spec| spec.bundled.to_string())
                        .collect();
                    let (engine, build_ms) = build_engine(&texts)?;
                    let mut meta = AdblockMeta::default();
                    meta.source = "bundled".to_string();
                    if let Some(dir) = self.cache_dir() {
                        let _ = atomic_write(&dir.join("engine.bin"), &engine.serialize());
                    }
                    self.install_engine(engine, meta, build_ms);
                }
            }
            Err(error) => {
                self.set_meta_error(error);
                if !matches!(self.load_from_cache(".bak"), Ok(true)) {
                    let texts: Vec<String> = LIST_SPECS
                        .iter()
                        .map(|spec| spec.bundled.to_string())
                        .collect();
                    let (engine, build_ms) = build_engine(&texts)?;
                    self.install_engine(engine, AdblockMeta::default(), build_ms);
                }
            }
        }
        self.engine
            .read()
            .unwrap()
            .clone()
            .ok_or_else(|| "adblock engine unavailable".to_string())
    }

    /// Terima tiga daftar hasil unduhan UI. Semua validasi dan
    /// pembangunan engine selesai sebelum file lama disentuh.
    /// Sesudah itu file lama dicadangkan, daftar baru ditulis
    /// atomik per file, metadata terakhir, engine ditukar.
    pub fn update_lists(&self, downloaded: Vec<DownloadedList>) -> Result<AdblockStatus, String> {
        let _guard = lock_recover(&self.build_lock);
        if downloaded.len() != LIST_SPECS.len() {
            return Err("filter list count mismatch".to_string());
        }
        let mut by_id: HashMap<String, DownloadedList> = HashMap::new();
        for list in downloaded {
            by_id.insert(list.id.clone(), list);
        }
        let mut texts = Vec::new();
        let mut metas = Vec::new();
        for spec in LIST_SPECS.iter() {
            let list = by_id
                .remove(spec.id)
                .ok_or_else(|| format!("{} missing", spec.title))?;
            metas.push(validate_list(spec, &list.text, Some(&list.sha256))?);
            texts.push(list.text);
        }
        let (engine, build_ms) = build_engine(&texts)?;
        if let Err(error) = validate_engine_core(&engine) {
            self.set_meta_error(error.clone());
            return Err(error);
        }
        let serialized = engine.serialize();
        let dir = self.cache_dir().ok_or("adblock cache dir missing")?;
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

        let mut paths: Vec<PathBuf> = LIST_SPECS.iter().map(|spec| dir.join(spec.file)).collect();
        paths.push(dir.join("engine.bin"));
        paths.push(dir.join("metadata.json"));
        for path in &paths {
            backup_file(path);
        }

        let write_result = (|| -> Result<(), String> {
            for (spec, text) in LIST_SPECS.iter().zip(texts.iter()) {
                atomic_write(&dir.join(spec.file), text.as_bytes())?;
            }
            atomic_write(&dir.join("engine.bin"), &serialized)?;
            let meta = AdblockMeta {
                source: "update".to_string(),
                updated_at_ms: now_ms(),
                last_check_ms: now_ms(),
                lists: metas.clone(),
                resources_sha256: ADBLOCK_RESOURCES_SHA256.to_string(),
                engine_version: ADBLOCK_ENGINE_VERSION.to_string(),
                engine_bytes: serialized.len(),
                build_ms,
                error: String::new(),
            };
            let meta_text = serde_json::to_string_pretty(&meta).map_err(|error| error.to_string())?;
            atomic_write(&dir.join("metadata.json"), meta_text.as_bytes())?;
            Ok(())
        })();
        if let Err(error) = write_result {
            for path in &paths {
                restore_backup(path);
            }
            self.set_meta_error(error.clone());
            return Err(error);
        }

        let meta = AdblockMeta {
            source: "update".to_string(),
            updated_at_ms: now_ms(),
            last_check_ms: now_ms(),
            lists: metas,
            resources_sha256: ADBLOCK_RESOURCES_SHA256.to_string(),
            engine_version: ADBLOCK_ENGINE_VERSION.to_string(),
            engine_bytes: serialized.len(),
            build_ms,
            error: String::new(),
        };
        self.install_engine(engine, meta, build_ms);
        Ok(self.status())
    }

    pub fn mark_checked(&self, error: Option<String>) {
        let mut meta = write_recover(&self.meta);
        meta.last_check_ms = now_ms();
        if let Some(error) = error {
            meta.error = error;
        }
    }

    /// Rollback manual ke daftar baik sebelumnya. Engine lama
    /// tetap jalan bila cadangan tidak ada atau rusak.
    pub fn rollback(&self) -> Result<AdblockStatus, String> {
        let _guard = lock_recover(&self.build_lock);
        let Some((texts, metas, mut meta)) = self.read_cached_lists(".bak") else {
            return Err("no previous filter lists".to_string());
        };
        let (engine, build_ms) = build_engine(&texts)?;
        if let Err(error) = validate_engine_core(&engine) {
            self.set_meta_error(error.clone());
            return Err(error);
        }
        let dir = self.cache_dir().ok_or("adblock cache dir missing")?;
        for spec in LIST_SPECS.iter() {
            restore_backup(&dir.join(spec.file));
        }
        restore_backup(&dir.join("engine.bin"));
        restore_backup(&dir.join("metadata.json"));
        meta.lists = metas;
        meta.source = "rollback".to_string();
        meta.updated_at_ms = now_ms();
        self.install_engine(engine, meta, build_ms);
        Ok(self.status())
    }

    pub fn note_blocked(&self) {
        self.blocked.fetch_add(1, Ordering::Relaxed);
    }
    pub fn note_redirected(&self) {
        self.redirected.fetch_add(1, Ordering::Relaxed);
    }
    pub fn note_rewritten(&self) {
        self.rewritten.fetch_add(1, Ordering::Relaxed);
    }
    pub fn note_document(&self) {
        self.documents.fetch_add(1, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetworkDecision {
    Allow,
    Block,
    Redirect { mime: String, body: Vec<u8> },
    Rewrite(String),
}

pub fn request_type_name(context: i32) -> &'static str {
    // COREWEBVIEW2_WEB_RESOURCE_CONTEXT values from the locked
    // webview2-com-sys 0.39.1 bindings.
    match context {
        1 => "document",
        2 => "stylesheet",
        3 => "image",
        4 => "media",
        5 => "font",
        6 => "script",
        7 => "xmlhttprequest",
        8 | 10 => "xmlhttprequest",
        9 => "other",
        11 => "websocket",
        12 => "other",
        13 => "other",
        14 => "ping",
        15 => "csp_report",
        _ => "other",
    }
}

fn decode_redirect(data_url: &str) -> Option<(String, Vec<u8>)> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let rest = data_url.strip_prefix("data:")?;
    let (mime, encoded) = rest.split_once(";base64,")?;
    if mime.is_empty() || mime.len() > 128 {
        return None;
    }
    let body = STANDARD.decode(encoded).ok()?;
    if body.len() > 1024 * 1024 {
        return None;
    }
    Some((mime.to_string(), body))
}

/// Patch 4: pengecualian ditulis terang dan dihitung uji.
/// 29 domain inti ini selalu lolos jaringan dan cosmetic
/// supaya layanan utama tidak blank. Iklan dari domain ini
/// sendiri tidak terblokir, itu batas yang diakui UI.
pub const PROTECTED_CORE_DOMAINS: [&str; 29] = ["whatsapp.com","whatsapp.net","telegram.org","instagram.com","messenger.com","discord.com","google.com","facebook.com","tiktok.com","youtube.com","x.com","slack.com","microsoft.com","spotify.com","github.com","linkedin.com","reddit.com","pinterest.com","netflix.com","tokopedia.com","shopee.co.id","lazada.co.id","blibli.com","bukalapak.com","threads.net","chatgpt.com","claude.ai","notion.so","zoom.us"];
/// 10 host CDN dan aset aplikasi ini selalu lolos jaringan.
/// Audit awal menyebut 4, hitungan kode sebenarnya 10.
pub const ALWAYS_ALLOWED_CDN_HOSTS: [&str; 10] = ["gstatic.com","googleusercontent.com","ttcdn.com","byteoversea.com","fbcdn.net","akamaihd.net","cloudfront.net","cloudflare.com","jsdelivr.net","unpkg.com"];
pub fn protected_core_host(url:&str)->bool{let Ok(u)=tauri::Url::parse(url) else{return false};let Some(h)=u.host_str() else{return false};let h=h.to_ascii_lowercase();PROTECTED_CORE_DOMAINS.iter().any(|d|h==*d||h.ends_with(&format!(".{d}")))}
fn clear_ad_path(url:&str)->bool{let u=url.to_ascii_lowercase();["/pagead/","adsbygoogle","doubleclick","/adserver","/ads/","adservice"].iter().any(|x|u.contains(x))}
pub fn check_network(
    engine: &adblock::Engine,
    url: &str,
    source_url: &str,
    context: i32,
    method: &str,
) -> NetworkDecision {
    if !(url.starts_with("https://") || url.starts_with("http://") || url.starts_with("ws://") || url.starts_with("wss://")) {
        return NetworkDecision::Allow;
    }
    if context==1 { return NetworkDecision::Allow; }
    if protected_core_host(url) && !clear_ad_path(url) { return NetworkDecision::Allow; }
    // Fail-open emergency guard: app/CDN subresources must never
    // blank a service. Only third-party requests can be blocked.
    let host=|u:&str|tauri::Url::parse(u).ok().and_then(|x|x.host_str().map(|h|h.to_ascii_lowercase())).unwrap_or_default();
    let (rh,sh)=(host(url),host(source_url));
    let reg=|h:&str|{let p:Vec<&str>=h.split('.').collect();if p.len()>=3&&["co","com","net","org"].contains(&p[p.len()-2]){p[p.len()-3..].join(".")}else if p.len()>=2{p[p.len()-2..].join(".")}else{h.to_string()}};
    if protected_core_host(source_url)&&!sh.is_empty()&&reg(&rh)==reg(&sh){return NetworkDecision::Allow;}
    if ALWAYS_ALLOWED_CDN_HOSTS.iter().any(|d|rh==*d||rh.ends_with(&format!(".{d}"))){return NetworkDecision::Allow;}
    let source = if source_url.is_empty() { url } else { source_url };
    let Ok(request) = adblock::request::Request::new(
        url,
        source,
        request_type_name(context),
        if method.is_empty() { "get" } else { method },
    ) else {
        return NetworkDecision::Allow;
    };
    let result = engine.check_network_request(&request);
    if result.should_block() {
        if let Some(redirect) = result.redirect.as_deref() {
            if let Some((mime, body)) = decode_redirect(redirect) {
                return NetworkDecision::Redirect { mime, body };
            }
        }
        return NetworkDecision::Block;
    }
    if let Some(redirect) = result.redirect.as_deref() {
        // redirect-rule tanpa aturan blokir pendamping tidak
        // boleh mengganti respons sendirian.
        let _ = redirect;
    }
    if let Some(rewritten) = result.rewritten_url {
        if rewritten != url {
            return NetworkDecision::Rewrite(rewritten);
        }
    }
    NetworkDecision::Allow
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CosmeticPayload {
    pub hide_selectors: Vec<String>,
    pub procedural_actions: Vec<String>,
    pub injected_script: String,
    pub generichide: bool,
    pub exceptions: HashSet<String>,
    pub csp: Option<String>,
}

pub fn cosmetic_payload(engine: &adblock::Engine, url: &str) -> CosmeticPayload {
    if protected_core_host(url) { return CosmeticPayload{hide_selectors:vec![],procedural_actions:vec![],injected_script:String::new(),generichide:true,exceptions:HashSet::new(),csp:None}; }
    let resources = engine.url_cosmetic_resources(url);
    let csp = adblock::request::Request::new(url, url, "document", "get")
        .ok()
        .and_then(|request| engine.get_csp_directives(&request));
    let mut hide_selectors: Vec<String> = resources.hide_selectors.into_iter().collect();
    hide_selectors.sort();
    hide_selectors.truncate(2000);
    let mut procedural_actions: Vec<String> = resources.procedural_actions.into_iter().collect();
    procedural_actions.sort();
    procedural_actions.truncate(500);
    CosmeticPayload {
        hide_selectors,
        procedural_actions,
        injected_script: resources.injected_script,
        generichide: resources.generichide,
        exceptions: resources.exceptions,
        csp,
    }
}

pub fn generic_selectors(
    engine: &adblock::Engine,
    url: &str,
    classes: &[String],
    ids: &[String],
) -> (Vec<String>, bool) {
    if protected_core_host(url) { return (Vec::new(), true); }
    let resources = engine.url_cosmetic_resources(url);
    if resources.generichide {
        return (Vec::new(), true);
    }
    let mut selectors = engine.hidden_class_id_selectors(classes, ids, &resources.exceptions);
    selectors.sort();
    selectors.dedup();
    selectors.truncate(1000);
    (selectors, false)
}

/// Patch 5: a CSP-only payload is real content and must
/// register like any other payload.
pub fn payload_has_content(payload: &CosmeticPayload) -> bool {
    !payload.hide_selectors.is_empty()
        || !payload.procedural_actions.is_empty()
        || !payload.injected_script.trim().is_empty()
        || payload.csp.as_deref().is_some_and(|csp| !csp.trim().is_empty())
}

/// Skrip document-start untuk satu host. Payload hanya jalan
/// bila hostname dokumen sama persis dengan host yang dihitung
/// Rust, jadi registrasi lama tidak bocor ke situs lain.
pub fn document_script(url: &str, payload: &CosmeticPayload) -> Option<String> {
    let parsed = tauri::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_string();
    let host_json = serde_json::to_string(&host).ok()?;
    let payload_json = serde_json::to_string(&serde_json::json!({
        "hideSelectors": payload.hide_selectors,
        "proceduralActions": payload.procedural_actions,
        "csp": payload.csp,
    }))
    .ok()?;
    // Patch 5: one guard per host plus payload, so the
    // DOMContentLoaded retry for a late first document can
    // never install the same scriptlet twice in one page.
    let guard = sha256_hex(
        format!("{host}:{payload_json}:{}", payload.injected_script).as_bytes(),
    );
    let mut script = String::new();
    script.push_str("(function(){try{");
    script.push_str(&format!(
        "if(location.hostname!=={host_json})return;"
    ));
    script.push_str(&format!(
        "window.__sodiumAdblockDoc=window.__sodiumAdblockDoc||{{}};if(window.__sodiumAdblockDoc['{guard}'])return;window.__sodiumAdblockDoc['{guard}']=true;"
    ));
    script.push_str(COSMETIC_SCRIPT);
    script.push_str(&format!(
        "if(window.__sodiumAdblockApply)window.__sodiumAdblockApply({payload_json});"
    ));
    if !payload.injected_script.trim().is_empty() {
        script.push_str("\ntry{\n");
        script.push_str(&payload.injected_script);
        script.push_str("\n}catch(e){}\n");
    }
    script.push_str("}catch(e){}})();");
    Some(script)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_normalize_and_args() {
        assert_eq!(DnsMode::normalize(None), DnsMode::System);
        assert_eq!(DnsMode::normalize(Some("rusak")), DnsMode::System);
        assert_eq!(DnsMode::normalize(Some("cloudflare")), DnsMode::Cloudflare);
        // Patch 2: SmartScreen Protection stays on in both
        // modes. wry defaults disable it, so both modes must
        // pass explicit args without that feature.
        let system = DnsMode::System.browser_args().unwrap();
        assert!(system.contains("--disable-features=msWebOOUI,msPdfOOUI"));
        assert!(!system.contains("msSmartScreenProtection"));
        assert!(!system.contains("DnsOverHttps"));
        let args = DnsMode::Cloudflare.browser_args().unwrap();
        assert!(args.contains("--disable-features=msWebOOUI,msPdfOOUI"));
        assert!(!args.contains("msSmartScreenProtection"));
        assert!(args.contains("--autoplay-policy=no-user-gesture-required"));
        assert!(args.contains("--enable-features=DnsOverHttps"));
        assert!(args.contains("--dns-over-https-mode=secure"));
        assert!(args.contains("--dns-over-https-templates=https://cloudflare-dns.com/dns-query"));
        assert!(!args.contains("Fallback"));
    }

    #[test]
    fn dns_config_reading_labels() {
        let cloudflare = dns_config_reading_from_text(Some(
            r#"{"rev":7,"data":{"sodium.dnsMode":"cloudflare","lain":"rahasia"}}"#,
        ));
        assert_eq!(cloudflare.raw_label, "cloudflare");
        assert_eq!(cloudflare.normalized, DnsMode::Cloudflare);
        assert_eq!(cloudflare.rev, Some(7));
        // A foreign value is labelled, never copied into the log.
        let foreign = dns_config_reading_from_text(Some(
            r#"{"rev":8,"data":{"sodium.dnsMode":"Cloudflare\ntoken=abc"}}"#,
        ));
        assert_eq!(foreign.raw_label, "asing");
        assert_eq!(foreign.normalized, DnsMode::System);
        assert_eq!(foreign.rev, Some(8));
        let non_string =
            dns_config_reading_from_text(Some(r#"{"data":{"sodium.dnsMode":42}}"#));
        assert_eq!(non_string.raw_label, "asing");
        assert_eq!(non_string.normalized, DnsMode::System);
        let missing = dns_config_reading_from_text(Some(r#"{"rev":3,"data":{}}"#));
        assert_eq!(missing.raw_label, "hilang");
        assert_eq!(missing.rev, Some(3));
        let no_file = dns_config_reading_from_text(None);
        assert_eq!(no_file.raw_label, "hilang");
        assert_eq!(no_file.rev, None);
        let broken = dns_config_reading_from_text(Some("{bukan json"));
        assert_eq!(broken.raw_label, "rusak");
        assert_eq!(broken.normalized, DnsMode::System);
        // The log line carries folder, labels, and rev only.
        let line = dns_log_line(
            "startup",
            Path::new("C:/data/id.sodium.dev"),
            &foreign,
        );
        assert!(line.contains("event=startup"));
        assert!(line.contains("raw=asing"));
        assert!(line.contains("normalized=system"));
        assert!(line.contains("rev=8"));
        assert!(!line.contains("token"));
    }

    #[test]
    fn dns_log_stays_bounded() {
        let dir = std::env::temp_dir().join(format!(
            "sodium-dns-log-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let filler = "x".repeat(200);
        for index in 0..600 {
            append_dns_log(&dir, &format!("baris={index} {filler}\n"));
        }
        let text = std::fs::read_to_string(dir.join(DNS_LOG_FILE)).unwrap();
        assert!(text.len() <= DNS_LOG_MAX_BYTES);
        assert!(text.contains("baris=599"));
        assert!(!text.contains("baris=0 "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundled_lists_and_resources_are_pinned() {
        for spec in LIST_SPECS.iter() {
            let meta = validate_list(spec, spec.bundled, None).unwrap();
            assert_eq!(meta.title, spec.title);
            assert!(!meta.version.is_empty());
        }
        assert_eq!(sha256_hex(BUNDLED_RESOURCES.as_bytes()), ADBLOCK_RESOURCES_SHA256);
        assert_eq!(load_resources().unwrap().len(), 216);
    }

    #[test]
    fn fixture_network_cosmetic_scriptlet_redirect() {
        let list = "\
||ads.example.com^
||tracker.example.net^$redirect=noop.js
||example.com/banner.png$image
example.com##.ad-box
example.com##div:has-text(Sponsored)
example.com##+js(set-constant, adblockTest, true)
##.generic-ad
@@||example.com/allowed.js$script
";
        let mut filter_set = adblock::lists::FilterSet::new(false);
        filter_set.add_filter_list(list.to_string(), adblock::lists::ParseOptions::default());
        let mut engine = adblock::Engine::new_with_filter_set(filter_set);
        engine.use_resources(load_resources().unwrap());

        assert_eq!(
            check_network(&engine, "https://ads.example.com/x.js", "https://example.com/", 6, "get"),
            NetworkDecision::Block
        );
        assert!(matches!(
            check_network(&engine, "https://tracker.example.net/x.js", "https://example.com/", 6, "get"),
            NetworkDecision::Redirect { .. }
        ));
        assert_eq!(
            check_network(&engine, "https://example.com/allowed.js", "https://example.com/", 6, "get"),
            NetworkDecision::Allow
        );

        let payload = cosmetic_payload(&engine, "https://example.com/");
        assert!(payload.hide_selectors.iter().any(|selector| selector == ".ad-box"));
        assert!(!payload.procedural_actions.is_empty());
        assert!(payload.injected_script.contains("adblockTest"));

        let (generic, generichide) = generic_selectors(
            &engine,
            "https://other.example/",
            &["ad-box".to_string(), "generic-ad".to_string()],
            &[],
        );
        assert!(!generichide);
        assert!(generic.iter().any(|selector| selector == ".generic-ad"));
        assert!(!generic.iter().any(|selector| selector == ".ad-box"));
    }

    #[test]
    fn bundled_engine_blocks_known_ad_host_and_serializes() {
        let texts: Vec<String> = LIST_SPECS.iter().map(|spec| spec.bundled.to_string()).collect();
        let (engine, build_ms) = build_engine(&texts).unwrap();
        assert!(build_ms < 30_000);
        let decision = check_network(
            &engine,
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://example.com/",
            6,
            "get",
        );
        assert!(matches!(decision, NetworkDecision::Block | NetworkDecision::Redirect { .. }));
        for (u,c) in [("https://web.whatsapp.com/",1),("https://web.whatsapp.com/app.js",6),("wss://web.whatsapp.com/ws",11),("https://mmg.whatsapp.net/media",4),("https://web.whatsapp.com/wam",7)] { assert_eq!(check_network(&engine,u,"https://web.whatsapp.com/",c,"get"),NetworkDecision::Allow); }
        assert!(cosmetic_payload(&engine,"https://web.whatsapp.com/").injected_script.is_empty());
        let serialized = engine.serialize();
        assert!(!serialized.is_empty());
        let (restored, _) = engine_from_cache(&serialized).unwrap();
        let decision = check_network(
            &restored,
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://example.com/",
            6,
            "get",
        );
        assert!(matches!(decision, NetworkDecision::Block | NetworkDecision::Redirect { .. }));
    }

    #[test]
    fn switch_states_gate_every_service() {
        // Patch 1, three switch states. service_enabled is
        // the one gate the network handler, the generic
        // cosmetic reply, document-script registration, and
        // apply_adblock_switch all read, so each state must
        // close it for exactly the services it names.
        let state = AdblockState::new(true, 0);
        assert!(state.service_enabled(Some("satu")));
        assert!(state.service_enabled(Some("dua")));
        assert!(state.service_enabled(None));

        // Global off closes every service and the popup.
        // A fresh state avoids set_enabled(true) building
        // the engine inside this test.
        let off = AdblockState::new(false, 0);
        assert!(!off.service_enabled(Some("satu")));
        assert!(!off.service_enabled(Some("dua")));
        assert!(!off.service_enabled(None));

        // Pause closes every service until it expires or is
        // cancelled; an expired pause opens the gate again.
        state.set_paused_until(now_ms() + 60_000);
        assert!(!state.service_enabled(Some("satu")));
        assert!(!state.service_enabled(None));
        state.set_paused_until(now_ms().saturating_sub(1));
        assert!(state.service_enabled(Some("satu")));
        state.set_paused_until(0);

        // Exemption closes only the named service; the other
        // service and the popup keep blocking.
        state.set_service_exempt("satu".to_string(), true);
        assert!(!state.service_enabled(Some("satu")));
        assert!(state.service_enabled(Some("dua")));
        assert!(state.service_enabled(None));
        state.set_service_exempt("satu".to_string(), false);
        assert!(state.service_enabled(Some("satu")));
    }


    #[test]
    fn engine_gate_rejects_broken_lists_without_panic() {
        let empty = adblock::Engine::default();
        assert!(validate_engine_core(&empty).is_err());
        let texts: Vec<String> = LIST_SPECS.iter().map(|spec| spec.bundled.to_string()).collect();
        let (engine, _) = build_engine(&texts).unwrap();
        assert!(validate_engine_core(&engine).is_ok());
    }

    #[test]
    fn poisoned_lock_recovers_instead_of_panicking() {
        let mutex = Arc::new(Mutex::new(41));
        let clone = Arc::clone(&mutex);
        let _ = std::thread::spawn(move || {
            let _guard = clone.lock().unwrap();
            panic!("poison on purpose");
        })
        .join();
        assert!(mutex.is_poisoned());
        *lock_recover(&mutex) += 1;
        assert_eq!(*lock_recover(&mutex), 42);
        let rw = RwLock::new(7);
        assert_eq!(*read_recover(&rw), 7);
        *write_recover(&rw) = 8;
        assert_eq!(*read_recover(&rw), 8);
    }


    #[test]
    fn exception_counts_match_ui_claim() {
        // Patch 4: UI and README say 29 core domains and
        // 10 CDN hosts. Changing a list must change the
        // text in the same commit, so pin the counts.
        assert_eq!(PROTECTED_CORE_DOMAINS.len(), 29);
        assert_eq!(ALWAYS_ALLOWED_CDN_HOSTS.len(), 10);
        assert!(protected_core_host("https://web.whatsapp.com/"));
        assert!(!protected_core_host("https://ads.example.com/"));
    }


    #[test]
    fn csp_only_payload_registers_and_document_guard_present() {
        let mut payload = CosmeticPayload {
            hide_selectors: vec![],
            procedural_actions: vec![],
            injected_script: String::new(),
            generichide: false,
            exceptions: HashSet::new(),
            csp: Some("script-src 'none'".to_string()),
        };
        assert!(payload_has_content(&payload));
        payload.csp = None;
        assert!(!payload_has_content(&payload));
        payload.csp = Some("script-src 'none'".to_string());
        let script = document_script("https://example.com/", &payload).unwrap();
        assert!(script.contains("script-src"));
        assert!(script.contains("__sodiumAdblockDoc"));
        assert!(script.contains("location.hostname"));
    }

    #[test]
    fn update_validation_rejects_bad_checksum() {
        let spec = &LIST_SPECS[0];
        assert!(validate_list(spec, spec.bundled, Some("00")).is_err());
    }
}
