// Sodium UI - no framework, no bundler. Sidebar + service picker.
// The heavy lifting (creating / destroying webviews) happens in Rust:
// see src-tauri/src/lib.rs -> switch_service()

// Catalog of popular services with their official web apps, shown in the
// picker (first run, and whenever "+" is clicked). "slug" points into
// ICON_PATHS (icons.js, Simple Icons paths): the service renders as the
// real brand logo, drawn in the service's iconColor on its colour tile.
// Entries without a slug are not in Simple Icons (Tokopedia, Lazada,
// OpenAI/ChatGPT) and render a generic glyph instead ("glyph" key into
// GLYPHS, icons.js). No emoji anywhere since v0.8.0.
const CATALOG = [
  { id: "whatsapp",  name: "WhatsApp",        url: "https://web.whatsapp.com/",        color: "#1faa55", slug: "whatsapp" },
  { id: "telegram",  name: "Telegram",        url: "https://web.telegram.org/k/",      color: "#229ed9", slug: "telegram" },
  { id: "instagram", name: "Instagram",       url: "https://www.instagram.com/",       color: "#c13584", slug: "instagram" },
  { id: "messenger", name: "Messenger",       url: "https://www.messenger.com/",       color: "#0084ff", slug: "messenger" },
  { id: "discord",   name: "Discord",         url: "https://discord.com/channels/@me", color: "#5865f2", slug: "discord" },
  { id: "gmail",     name: "Gmail",           url: "https://mail.google.com/",         color: "#d93025", slug: "gmail" },
  { id: "facebook",  name: "Facebook",        url: "https://www.facebook.com/",        color: "#1877f2", slug: "facebook" },
  { id: "tiktok",    name: "TikTok",          url: "https://www.tiktok.com/",          color: "#161823", slug: "tiktok" },
  { id: "youtube",   name: "YouTube",         url: "https://www.youtube.com/",         color: "#ff0000", slug: "youtube" },
  { id: "twitter",   name: "X (Twitter)",     url: "https://x.com/",                   color: "#14171a", slug: "x" },
  { id: "slack",     name: "Slack",           url: "https://app.slack.com/client",     color: "#611f69", slug: "slack" },
  { id: "teams",     name: "Microsoft Teams", url: "https://teams.microsoft.com/",     color: "#4b53bc", slug: "microsoftteams" },
  { id: "gcal",      name: "Google Calendar", url: "https://calendar.google.com/",     color: "#4285f4", slug: "googlecalendar" },
  { id: "spotify",   name: "Spotify",         url: "https://open.spotify.com/",        color: "#1db954", slug: "spotify" },
  { id: "github",    name: "GitHub",          url: "https://github.com/",              color: "#24292e", slug: "github" },
  { id: "linkedin",  name: "LinkedIn",        url: "https://www.linkedin.com/",        color: "#0a66c2", slug: "linkedin" },
  { id: "reddit",    name: "Reddit",          url: "https://www.reddit.com/",          color: "#ff4500", slug: "reddit" },
  { id: "pinterest", name: "Pinterest",       url: "https://www.pinterest.com/",       color: "#e60023", slug: "pinterest" },
  { id: "netflix",   name: "Netflix",         url: "https://www.netflix.com/",         color: "#b20710", slug: "netflix" },
  { id: "tokopedia", name: "Tokopedia",       url: "https://www.tokopedia.com/",       color: "#42b549", glyph: "bag" },
  { id: "shopee",    name: "Shopee",          url: "https://shopee.co.id/",            color: "#ee4d2d", slug: "shopee" },
  { id: "lazada",    name: "Lazada",          url: "https://www.lazada.co.id/",        color: "#0f146d", glyph: "bag" },
  { id: "blibli",    name: "Blibli",          url: "https://www.blibli.com/",          color: "#0072ff", slug: "blibli" },
  { id: "bukalapak", name: "Bukalapak",       url: "https://www.bukalapak.com/",       color: "#e31e52", slug: "bukalapak" },
  { id: "threads",   name: "Threads",         url: "https://www.threads.net/",         color: "#14171a", slug: "threads" },
  { id: "chatgpt",   name: "ChatGPT",         url: "https://chatgpt.com/",             color: "#10a37f", glyph: "chat" },
  { id: "gemini",    name: "Google Gemini",   url: "https://gemini.google.com/",       color: "#8e75b2", slug: "googlegemini" },
  { id: "claude",    name: "Claude",          url: "https://claude.ai/",               color: "#d97757", slug: "claude" },
  { id: "notion",    name: "Notion",          url: "https://www.notion.so/",           color: "#14161a", slug: "notion" },
  { id: "zoom",      name: "Zoom",            url: "https://zoom.us/",                 color: "#2d8cff", slug: "zoom" },
  { id: "gdrive",    name: "Google Drive",    url: "https://drive.google.com/",        color: "#0066da", slug: "googledrive" },
];


const DEFAULT_SERVICES = [
  // WhatsApp is pre-added; everything else comes from the picker.
  { id: "whatsapp", name: "WhatsApp", url: "https://web.whatsapp.com/", icon: "Wa", color: "#1faa55", brand: "whatsapp", iconColor: "#ffffff" },
];

function healthyServicesRaw(raw) {
  if (typeof raw !== "string") return null;
  try {
    const list = JSON.parse(raw);
    if (!Array.isArray(list)) return null;
    if (!list.every(x => x && typeof x === "object" && !Array.isArray(x)
      && typeof x.id === "string" && /^[a-z0-9-]{1,64}$/.test(x.id)
      && typeof x.name === "string" && x.name.length > 0
      && typeof x.url === "string" && x.url.length > 0)) return null;
    return list;
  } catch { return null; }
}
function startupLog(stage, ms) {
  try { console.info("[sodium startup]", Date.now(), stage, ms == null ? "" : Math.round(ms)); } catch {}
  try { invoke("startup_log_command", { stage, ms: ms == null ? null : Math.round(ms) }).catch(() => {}); } catch {}
}
function invokeWithTimeout(promise, ms, fallback, onLate) {
  let timedOut = false;
  const guarded = Promise.resolve(promise).then(
    value => { if (timedOut && onLate) onLate(value); return value; },
    () => fallback
  );
  return Promise.race([
    guarded,
    new Promise(resolve => setTimeout(() => { timedOut = true; resolve(fallback); }, ms)),
  ]);
}
const store = {
  load() {
    const raw = localStorage.getItem("sodium.services");
    const list = healthyServicesRaw(raw);
    return list ? structuredClone(list) : structuredClone(DEFAULT_SERVICES);
  },
  save(list) { storageSet("sodium.services", JSON.stringify(list)); scheduleConfigSave(); },
  pinned() {
    try { return new Set(JSON.parse(localStorage.getItem("sodium.pinned") || "[]")); }
    catch { return new Set(); }
  },
  savePinned(set) { storageSet("sodium.pinned", JSON.stringify([...set])); scheduleConfigSave(); },
  disabled() {
    try { return new Set(JSON.parse(localStorage.getItem("sodium.disabled") || "[]")); }
    catch { return new Set(); }
  },
  saveDisabled(set) { storageSet("sodium.disabled", JSON.stringify([...set])); scheduleConfigSave(); },
};

// Storage writes that must not fail silently (S4, v0.17.2):
// localStorage.setItem throws QuotaExceededError when the
// profile storage is full, and every caller below used to
// let it propagate (or swallow it). One helper for all of
// them: false on failure, plus a throttled toast so a full
// disk says so instead of losing changes quietly.
let storageFullWarnedAt = 0;
function storageSet(key, value) {
  try { localStorage.setItem(key, value); return true; }
  catch {
    const now = Date.now();
    if (now - storageFullWarnedAt > 10000) {
      storageFullWarnedAt = now;
      showToast("Penyimpanan penuh — perubahan tidak tersimpan.");
    }
    return false;
  }
}

// Service ids (v0.16.6). An id names the webview (service-<id>),
// the profile folder (profiles/<id>) and every per-service policy
// key, so two services sharing one id corrupt each other: rename
// and delete hit the wrong twin, and both fight over one profile.
// Ids used to be derived from the display name or a timestamp,
// which could collide (rename "WhatsApp 2" away, add WhatsApp
// again, and the new service reused "whatsapp-2"). New ids are
// minted here instead: a readable stem plus a random suffix,
// checked against every id already in use.
const ID_ALPHABET = "0123456789abcdefghijklmnopqrstuvwxyz";
function randSuffix6() {
  const bytes = new Uint8Array(6);
  crypto.getRandomValues(bytes);
  let out = "";
  for (const b of bytes) out += ID_ALPHABET[b % 36];
  return out;
}
// A safe id stem from arbitrary text: lowercase [a-z0-9-], no
// leading/trailing dash, at most 48 chars, never empty.
function slugPrefix(raw) {
  let s = String(raw == null ? "" : raw).toLowerCase()
    .replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  if (s.length > 48) s = s.slice(0, 48).replace(/-+$/g, "");
  return s || "layanan";
}
// stem already carries its trailing separator ("whatsapp-",
// "whatsapp-d"); taken is the Set of ids that must not be reused.
// The result always satisfies Rust's valid_id ([a-z0-9-], <= 64).
function mintServiceId(stem, taken) {
  let candidate = stem + randSuffix6();
  for (let i = 0; i < 100 && (taken.has(candidate) || candidate.length > 64); i++) {
    candidate = stem + randSuffix6();
  }
  return candidate;
}
// Heal a list that already contains duplicate ids (an old config,
// an imported file): the FIRST occurrence keeps its id — and with
// it the profile folder and every keyed setting — while each later
// twin is minted a fresh id and therefore starts with an empty
// profile folder. Mutates the list; returns how many were healed.
// Silent by design: a duplicate was already broken, and no healthy
// data is lost.
function healDuplicateIds(list) {
  const taken = new Set(list.map(s => s.id));
  const seen = new Set();
  let healed = 0;
  for (const s of list) {
    if (!seen.has(s.id)) { seen.add(s.id); continue; }
    const nid = mintServiceId(slugPrefix(s.id) + "-", taken);
    s.id = nid;
    taken.add(nid);
    seen.add(nid);
    healed++;
  }
  return healed;
}

// Durable mirror of the local settings in config.json on the Rust
// side: localStorage is the working copy, but it dies with the
// webview profile data; config.json survives that. Saves are
// debounced and revisioned; at startup a newer config.json wins.
// M1 (5 Des 2026, audit 3 Des 2026): "sodium.ytAdblockScript" is
// deliberately NOT a CFG_KEYS entry. The script is code injected
// into YouTube webviews, so it must never ride config import,
// export, or the config.json mirror — a crafted config file could
// otherwise overwrite it silently. The script lives only in
// localStorage and is updated solely from the repo by
// checkYtAdblock(); the on/off switch (sodium.ytAdblock) and its
// version metadata (sodium.ytAdblockInfo, no script content) stay
// in CFG_KEYS as ordinary settings.
const t = window.SodiumI18n.t;
// Waiter layout Rust gagal = Err "layout-timeout", bukan
// sukses diam-diam. Semua jalur yang membuka layanan,
// panel, popup, preview, atau fokus wajib berhenti di
// sini (fail-closed) dan memberi jalan coba lagi yang
// aman, bukan melanjutkan seolah layout sudah mendarat.
function isLayoutTimeout(err) {
  return String(err && err.message ? err.message : err || "").includes("layout-timeout");
}
function layoutTimeoutToast() { showToast(t("layout.timeout")); }
const CFG_KEYS = ["sodium.services", "sodium.pinned", "sodium.disabled", "sodium.groups", "sodium.lastActive", "sodium.onboarded", "sodium.zoom", "sodium.zoomByService", "sodium.maxAlive", "sodium.downloads", "sodium.dlSeenAt", "sodium.lastUpdateCheck", "sodium.iconSize", "sodium.ytAdblock", "sodium.ytAdblockInfo", "sodium.splitRatio", "sodium.splitCompanion", "sodium.splitOn", "sodium.notifSeenAt", "sodium.inboxPinned", "sodium.drawerWidth", "sodium.mute", "sodium.lockAuto", "sodium.lockTrigger", "sodium.theme", "sodium.customTheme", "sodium.newYearStickers", "sodium.quickShortcut", "sodium.language", "sodium.windowOpenMode"];
let cfgRev = parseInt(localStorage.getItem("sodium.cfgRev") || "0", 10) || 0;
let cfgTimer = null;
// Pilihan Cloudflare dicabut 26 Des 2026 sesudah uji DoH
// tidak terbukti di WebView2. Kunci lama dibersihkan supaya
// config cloudflare lama jatuh ke DNS sistem aman dan tidak
// ikut tersimpan lagi.
try { localStorage.removeItem("sodium.dnsMode"); } catch {}
let applyingConfig = false;
// Gagal simpan (Pengaturan 2a): snapshot terakhir yang
// berhasil ditulis ke config.json. Bila tulis gagal, nilai
// CFG kembali ke snapshot ini, pesan menetap di kaki
// Pengaturan, dan Coba lagi menerapkan ulang snapshot yang
// gagal. Status tidak terbaca tidak pernah digambar mati/nol.
function cfgDataNow() {
  const data = {};
  for (const k of CFG_KEYS) { const v = localStorage.getItem(k); if (v !== null) data[k] = v; }
  return data;
}
let cfgLastGood = cfgDataNow();
let cfgFailedData = null;
function paintSaveFailure() {
  const err = document.getElementById("settingsSaveErr");
  const retry = document.getElementById("settingsSaveRetry");
  if (!err || !retry) return;
  err.hidden = !cfgFailedData;
  retry.hidden = !cfgFailedData;
  if (cfgFailedData) err.textContent = t("common.saveFailedReverted");
}
function restoreCfgData(data) {
  applyingConfig = true;
  try {
    for (const k of CFG_KEYS) {
      if (k in data) localStorage.setItem(k, data[k]); else localStorage.removeItem(k);
    }
  } catch {}
  applyingConfig = false;
}
// Semua tulis config.json lewat satu antrean: data dibangun
// saat giliran tulis tiba, jadi antrean yang menunggu selalu
// menulis keadaan localStorage terbaru.
let cfgSaveChain = Promise.resolve();
function enqueueConfigSave(write) {
  const run = cfgSaveChain.then(write, write);
  cfgSaveChain = run.catch(() => {});
  return run;
}
function buildConfigSnapshot() {
  cfgRev += 1;
  storageSet("sodium.cfgRev", String(cfgRev));
  const data = {};
  for (const k of CFG_KEYS) {
    const v = localStorage.getItem(k);
    if (v !== null) data[k] = v;
  }
  return JSON.stringify({ schemaVersion: 1, rev: cfgRev, data });
}
function scheduleConfigSave() {
  if (applyingConfig) return;
  clearTimeout(cfgTimer);
  cfgTimer = setTimeout(() => {
    const attempted = cfgDataNow();
    enqueueConfigSave(() =>
      invoke("save_config", { data: buildConfigSnapshot() })
    ).then(() => {
      cfgLastGood = attempted;
      cfgFailedData = null;
      paintSaveFailure();
      const note = document.getElementById("settingsSavedNote");
      if (note) {
        note.textContent = t("common.saved");
        note.classList.add("savedNow");
        clearTimeout(note._savedTimer);
        note._savedTimer = setTimeout(() => {
          note.textContent = t("common.allChangesSaved");
          note.classList.remove("savedNow");
        }, 1600);
      }
    }).catch(() => {
      cfgFailedData = attempted;
      restoreCfgData(cfgLastGood);
      paintSaveFailure();
      if (typeof paintSettings === "function" && !settingsPanel.hidden) paintSettings();
      if (typeof render === "function") render();
      showToast(t("common.saveFailedReverted"));
    });
  }, 250);
}


async function saveConfigNow() {
  clearTimeout(cfgTimer);
  // Lewat antrean yang sama dengan simpan terjadwal.
  await enqueueConfigSave(() =>
    invoke("save_config", { data: buildConfigSnapshot() })
  );
  cfgLastGood = cfgDataNow();
  cfgFailedData = null;
  paintSaveFailure();
}
document.addEventListener("click", async (e) => {
  if (!e.target || e.target.id !== "settingsSaveRetry" || !cfgFailedData) return;
  const data = cfgFailedData;
  restoreCfgData(data);
  try {
    await saveConfigNow();
    if (typeof reloadImportedState === "function") {
      await reloadImportedState(new Map(services.map(x => [x.id, x.url])), new Set(pinned));
    }
    if (typeof paintSettings === "function" && !settingsPanel.hidden) paintSettings();
  } catch {
    cfgFailedData = data;
    restoreCfgData(cfgLastGood);
    paintSaveFailure();
  }
});

// Pintasan ganti cepat custom (v0.19.10 gabungan): kombinasi
// tersimpan sebagai teks "Alt+Space" / "Ctrl+Shift+K" / "off".
// Bawaan Alt+Space. Rust yang mendaftarkan hotkey global dan
// melaporkan kegagalan bila aplikasi lain sudah memakainya;
// UI hanya menyimpan sesudah Rust menerima.
const QUICK_SHORTCUT_DEFAULT = "Alt+Space";
const QUICK_SHORTCUT_KEYS = new Set(["Space","Comma","Period","Slash","Semicolon","Quote","BracketLeft","BracketRight","Minus","Equal","Backslash","Backquote","Tab","Enter",
  ...Array.from({length:26},(_,i)=>"Key"+String.fromCharCode(65+i)),
  ...Array.from({length:10},(_,i)=>"Digit"+i),
  ...Array.from({length:12},(_,i)=>"F"+(i+1))]);
function quickShortcutKeyName(code) {
  if (code.startsWith("Key")) return code.slice(3);
  if (code.startsWith("Digit")) return code.slice(5);
  return code;
}
function normalizeQuickShortcut(raw) {
  if (raw === "off") return "off";
  if (typeof raw !== "string") return null;
  const parts = raw.split("+").map(x => x.trim()).filter(Boolean);
  if (parts.length < 2) return null;
  const key = parts[parts.length - 1];
  const mods = parts.slice(0, -1);
  const order = ["Ctrl", "Alt", "Shift"];
  if (!mods.length || mods.some(m => !order.includes(m)) || new Set(mods).size !== mods.length) return null;
  const code = key.length === 1 && /[A-Z]/.test(key) ? "Key" + key
    : key.length === 1 && /[0-9]/.test(key) ? "Digit" + key : key;
  if (!QUICK_SHORTCUT_KEYS.has(code)) return null;
  const combo = order.filter(m => mods.includes(m)).join("+") + "+" + quickShortcutKeyName(code);
  return quickShortcutReserved(combo) ? null : combo;
}
function quickShortcutReserved(combo) {
  // Reserved dikenali juga dalam urutan nonkanonik
  // (Shift+Alt+L) dan duplikat, sama seperti parser Rust.
  if (typeof combo !== "string") return "";
  const parts = combo.split("+").map(x => x.trim()).filter(Boolean);
  if (parts.length < 2) return "";
  const key = parts[parts.length - 1];
  const mods = new Set(parts.slice(0, -1));
  const only = (...want) => mods.size === want.length && want.every(m => mods.has(m));
  if (only("Ctrl") && /^[1-9]$/.test(key)) return "hotkey.reservedCtrlNumber";
  if ((only("Ctrl") || only("Ctrl", "Shift")) && key === "Tab") return "pattern.hotkeyReservedSwitch";
  if (only("Ctrl") && key === "Comma") return "hotkey.reservedCtrlComma";
  if (only("Alt", "Shift") && key === "L") return "hotkey.reservedLock";
  return "";
}
let quickShortcutConfigInvalid = false;
function storedQuickShortcut() {
  const raw = localStorage.getItem("sodium.quickShortcut");
  if (raw === null) { quickShortcutConfigInvalid = false; return QUICK_SHORTCUT_DEFAULT; }
  const clean = normalizeQuickShortcut(raw);
  if (clean) { quickShortcutConfigInvalid = false; return clean; }
  // Combo tersimpan reserved/tidak sah bukan alasan
  // mendaftarkan Alt+Space bawaan dan mencurinya dari
  // aplikasi lain: tampilkan apa adanya (reserved) atau
  // nonaktif (rusak), status gagal, tanpa invoke startup.
  quickShortcutConfigInvalid = true;
  // Label apa adanya untuk reserved/duplikat/nonkanonik
  // rusak yang masih berbentuk combo; teks bebas lain
  // jatuh off supaya label tidak memuat sampah config.
  const trimmed = String(raw).trim();
  return /^[A-Za-z0-9+]{3,40}$/.test(trimmed) ? trimmed : "off";
}
let quickShortcut = storedQuickShortcut();
let quickShortcutCapturing = false;
// Status bukti dari Rust, bukan klaim UI: registered =
// plugin membuktikan terdaftar, stored = disimpan saat
// jendela tidak fokus dan didaftarkan pada fokus
// berikutnya, pending = worker retry menentukan hasil
// akhir lewat event quick-shortcut-worker, failed =
// pendaftaran terakhir gagal. null = belum terbukti.
let quickShortcutStatus = null;
// Seq berbasis waktu: reload UI tidak mengulang seq
// kecil yang sudah diklaim Rust dalam proses yang sama
// (invoke sah sesudah reload ditolak stale selamanya).
let quickShortcutSeq = Date.now();
let quickShortcutPending = false;
let quickShortcutPendingSeq = 0;
// Combo yang sedang pending/in-flight: label dan status
// pending menyebut combo tujuan, bukan combo lama.
// In-flight bertahan sesudah timeout UI melepas tombol:
// invoke lama bisa mendarat di Rust, jadi apply berikut
// memakai combo itu sebagai prevCombo untuk restored.
let quickShortcutPendingCombo = null;
let quickShortcutInFlightCombo = null;
let quickShortcutInFlightSeq = 0;
function quickShortcutBusy() {
  return quickShortcutPending || !!quickShortcutInFlightCombo;
}
function storeQuickShortcutLocal(combo) {
  // localStorage penuh tidak boleh melempar di tengah
  // finish/drain dan meninggalkan pending/antre macet.
  try {
    if (combo === null) localStorage.removeItem("sodium.quickShortcut");
    else storageSet("sodium.quickShortcut", combo);
  } catch { /* variabel/label tetap sumber tampil */ }
}
let quickShortcutWorkerBuffer = null;
let quickShortcutQueuedApply = null;
let quickShortcutFocusReturn = false;
let quickShortcutUserTouched = 0;
let quickShortcutErrorState = null;
let quickShortcutFailureToastKey = "";
function quickShortcutLabel(combo) {
  return combo === "off" ? t("hotkey.off") : combo.replace("Comma", ",").replace("Period", ".");
}
function quickShortcutStatusText() {
  if (quickShortcutPending) {
    const target = quickShortcutPendingCombo || quickShortcut;
    return target === "off"
      ? t("hotkey.statusPendingOff")
      : t("hotkey.statusPending", { combo: quickShortcutLabel(target) });
  }
  if (quickShortcutConfigInvalid) return t("hotkey.statusFailed", { combo: quickShortcutLabel(quickShortcut) });
  if (!quickShortcutStatus) return "";
  if (quickShortcut === "off" && quickShortcutStatus !== "failed") return t("hotkey.statusOff");
  const key = {
    registered: "hotkey.statusActive",
    stored: "hotkey.statusStored",
    pending: "hotkey.statusPending",
    failed: "hotkey.statusFailed",
  }[quickShortcutStatus];
  return key ? t(key, { combo: quickShortcutLabel(quickShortcut) }) : "";
}
function paintQuickShortcut() {
  const now = el("quickShortcutNow");
  const shownCombo = quickShortcutPendingCombo || quickShortcut;
  if (now) now.textContent = quickShortcutCapturing ? t("hotkey.pressNew") : quickShortcutLabel(shownCombo);
  const hint = el("welcomeShortcut");
  if (hint) hint.textContent = quickShortcut === "off" ? t("hotkey.noShortcut") : t("pattern.hotkeyCombo", { combo: quickShortcutLabel(quickShortcut) });
  const toggle = el("quickShortcutToggle");
  if (toggle) {
    toggle.textContent = shownCombo === "off" ? t("hotkey.turnOn") : t("hotkey.turnOff");
    toggle.disabled = quickShortcutPending || quickShortcutCapturing;
  }
  const change = el("quickShortcutChange");
  if (change) {
    change.textContent = quickShortcutCapturing ? t("hotkey.cancelCapture") : t("common.change");
    change.disabled = quickShortcutPending;
    change.setAttribute("aria-expanded", quickShortcutCapturing ? "true" : "false");
    change.setAttribute("aria-pressed", quickShortcutCapturing ? "true" : "false");
    change.setAttribute("aria-label",
      t("common.change") + ": " + t("hotkey.current") + " " + quickShortcutLabel(shownCombo)
      + (quickShortcutStatusText() ? ". " + quickShortcutStatusText() : ""));
    // Fokus pulih sesudah pending/timeout selesai:
    // tombol yang dinonaktifkan di tengah capture tidak
    // meninggalkan fokus di body selamanya.
    if (quickShortcutFocusReturn && !quickShortcutPending && !quickShortcutCapturing) {
      quickShortcutFocusReturn = false;
      const panel = el("settingsPanel");
      // Fokus hanya pulih bila memang hilang ke body atau
      // tertahan tombol nonaktif: pengguna yang sudah
      // pindah ke kontrol lain tidak dicuri fokusnya, dan
      // panel tertutup tidak menyimpan niat fokus basi.
      const active = document.activeElement;
      if (panel && !panel.hidden
          && (!active || active === document.body || active.disabled)) {
        change.focus();
      }
    }
  }
  const reset = el("quickShortcutReset");
  if (reset) reset.disabled = quickShortcutPending || quickShortcutCapturing;
  const status = el("quickShortcutStatus");
  if (status) {
    const text = quickShortcutStatusText();
    // Live region selalu ada di DOM (tidak hidden):
    // membuka hidden dan mengisi teks pada frame sama
    // sering tidak diumumkan pembaca layar. Teks hanya
    // berubah bila benar-benar beda, termasuk bahasa.
    if (status.textContent !== text) status.textContent = text;
  }
  const err = el("quickShortcutErr");
  if (err) {
    const text = quickShortcutErrorState
      ? t(quickShortcutErrorState.key, quickShortcutErrorState.params)
      : "";
    if (err.textContent !== text) err.textContent = text;
  }
}
function quickShortcutError(key, params) {
  quickShortcutErrorState = key ? { key, params: params || {} } : null;
  paintQuickShortcut();
}
function quickShortcutToastOnce(key, params) {
  const toastKey = key + "|" + ((params && params.combo) || "");
  if (quickShortcutFailureToastKey === toastKey) return;
  quickShortcutFailureToastKey = toastKey;
  showToast(t(key, params));
}
function queueQuickShortcutApply(combo, fromConfig, invalid, errorKey) {
  if (!fromConfig || !quickShortcutQueuedApply || quickShortcutQueuedApply.fromConfig) {
    quickShortcutQueuedApply = { combo, fromConfig, invalid: !!invalid, errorKey: errorKey || "" };
  }
}
function drainQueuedQuickShortcutConfig() {
  if (quickShortcutPending || !quickShortcutQueuedApply) return;
  // Invalid antre tidak tampil selagi flight timeout
  // belum selesai: hasil terlambat flight itu akan
  // menimpa label/status invalid. Valid antre boleh
  // jalan dan menggantikan flight lama dengan seq baru.
  if (quickShortcutQueuedApply.invalid && quickShortcutInFlightCombo) return;
  const queued = quickShortcutQueuedApply;
  quickShortcutQueuedApply = null;
  if (queued.invalid) {
    // Combo impor/config reserved/rusak yang datang di
    // tengah pending baru tampil sesudah pending lepas.
    // Helper melepas combo lama di Rust (invoke off seq
    // baru): label invalid tidak boleh tampil sementara
    // combo lama masih hidup mencuri tombol di aplikasi
    // lain.
    applyInvalidQuickShortcut(queued.combo, queued.fromConfig,
      queued.errorKey || "hotkey.fromConfigFailed");
    return;
  }
  // Sama persis dan sudah terbukti aktif/tersimpan:
  // lewati. Sama tetapi failed/pending/error adalah
  // retry yang wajib jalan, bukan dibuang diam-diam.
  const proven = !quickShortcutConfigInvalid && !quickShortcutErrorState
    && ["registered", "stored"].includes(quickShortcutStatus);
  if (queued.combo !== quickShortcut || quickShortcutConfigInvalid || !proven) {
    applyQuickShortcut(queued.combo, { fromConfig: queued.fromConfig });
  } else {
    // Dilewati karena terbukti: lokal disinkronkan ke
    // combo terbukti, combo impor yang kalah antre
    // pengguna tidak bangkit pada save berikutnya.
    storeQuickShortcutLocal(quickShortcut);
    paintQuickShortcut();
  }
}

// Combo invalid/reserved yang menjadi tampilan: variabel,
// label, lokal invalid, dan Rust wajib off. Invoke off
// dengan seq baru mengklaim urutan (flight lama yang
// mendarat belakangan ditolak stale Rust) dan melepas
// combo lama yang masih terdaftar. Gagal lepas dilaporkan
// pending/old-still-registered, bukan failed diam-diam
// sementara combo lama hidup.
async function applyInvalidQuickShortcut(shown, fromConfig, errorKey) {
  if (quickShortcutBusy()) {
    queueQuickShortcutApply(shown, fromConfig, true, errorKey);
    return false;
  }
  if (!fromConfig) quickShortcutUserTouched++;
  quickShortcutQueuedApply = null;
  const prevCombo = quickShortcut;
  quickShortcut = shown;
  quickShortcutConfigInvalid = true;
  storeQuickShortcutLocal(shown === "off" ? null : shown);
  const seq = ++quickShortcutSeq;
  quickShortcutPending = true;
  quickShortcutPendingSeq = seq;
  quickShortcutPendingCombo = shown;
  quickShortcutInFlightCombo = "off";
  quickShortcutInFlightSeq = seq;
  quickShortcutStatus = "pending";
  quickShortcutErrorState = { key: errorKey, params: { combo: quickShortcutLabel(shown) } };
  paintQuickShortcut();
  const invokePromise = Promise.resolve()
    .then(() => invoke("set_quick_shortcut", { combo: "off", seq }));
  const outcome = await Promise.race([
    invokePromise.then(value => ({ kind: "ok", value }), err => ({ kind: "err", err })),
    new Promise(resolve => setTimeout(() => resolve({ kind: "timeout" }), 6000)),
  ]);
  let settled = false;
  const finishInvalid = (result) => {
    if (settled || seq !== quickShortcutSeq) return false;
    if (result.kind === "timeout") {
      quickShortcutStatus = "pending";
      startupLog("quick_shortcut_apply_timeout");
      if (quickShortcutPendingSeq === seq) {
        quickShortcutPending = false;
        quickShortcutPendingSeq = 0;
        quickShortcutPendingCombo = null;
      }
      quickShortcutFocusReturn = true;
      invokePromise.then(
        value => finishInvalid({ kind: "ok", value }),
        err => finishInvalid({ kind: "err", err })
      ).catch(() => {
        if (quickShortcutInFlightSeq === seq) {
          quickShortcutInFlightCombo = null;
          quickShortcutInFlightSeq = 0;
        }
        try { drainQueuedQuickShortcutConfig(); } catch {}
        try { paintQuickShortcut(); } catch {}
      });
      try { drainQueuedQuickShortcutConfig(); } catch {}
      paintQuickShortcut();
      return false;
    }
    settled = true;
    if (quickShortcutPendingSeq === seq) {
      quickShortcutPending = false;
      quickShortcutPendingSeq = 0;
      quickShortcutPendingCombo = null;
    }
    if (quickShortcutInFlightSeq === seq) {
      quickShortcutInFlightCombo = null;
      quickShortcutInFlightSeq = 0;
    }
    const code = String(result.err && result.err.message ? result.err.message : result.err || "");
    if (result.kind === "ok" && !(result.value && result.value.status === "stale")) {
      // Rust off terbukti/pending worker: label invalid
      // tetap failed, combo lama tidak hidup lagi.
      quickShortcutStatus = "failed";
      quickShortcutErrorState = { key: errorKey, params: { combo: quickShortcutLabel(shown) } };
    } else if (code.includes("quick-shortcut-old-still-registered")) {
      quickShortcutStatus = "pending";
      quickShortcutErrorState = {
        key: "hotkey.oldStillRegistered",
        params: { combo: quickShortcutLabel(prevCombo) },
      };
      quickShortcutToastOnce("hotkey.oldStillRegistered", { combo: quickShortcutLabel(prevCombo) });
    } else if (result.kind === "ok") {
      quickShortcutStatus = "pending";
    } else {
      quickShortcutStatus = "pending";
      quickShortcutErrorState = { key: errorKey, params: { combo: quickShortcutLabel(shown) } };
    }
    quickShortcutFocusReturn = true;
    try { applyBufferedQuickShortcutWorker(); } catch {}
    try { paintQuickShortcut(); } catch {}
    try { drainQueuedQuickShortcutConfig(); } catch {}
    return false;
  };
  try {
    return finishInvalid(outcome);
  } catch {
    if (quickShortcutPendingSeq === seq) {
      quickShortcutPending = false;
      quickShortcutPendingSeq = 0;
      quickShortcutPendingCombo = null;
    }
    if (quickShortcutInFlightSeq === seq) {
      quickShortcutInFlightCombo = null;
      quickShortcutInFlightSeq = 0;
    }
    quickShortcutStatus = "pending";
    quickShortcutFocusReturn = true;
    try { drainQueuedQuickShortcutConfig(); } catch {}
    try { paintQuickShortcut(); } catch {}
    return false;
  }
}
async function applyQuickShortcut(combo, opts) {
  const clean = opts && opts.invalid ? null : normalizeQuickShortcut(combo);
  const fromConfig = !!(opts && opts.fromConfig);
  if (!clean) {
    // Invalid/reserved di tengah pending diantre seperti
    // jalur impor/config, tidak menimpa status/error
    // combo pending dan tidak hilang. Tanpa pending,
    // variabel/label/lokal/status failed selaras.
    const shown = /^[A-Za-z0-9+]{3,40}$/.test(String(combo || "").trim())
      ? String(combo).trim() : "off";
    const key = quickShortcutReserved(combo)
      || (fromConfig ? "hotkey.fromConfigFailed" : "hotkey.invalid");
    if (!fromConfig) quickShortcutUserTouched++;
    // Helper mengantre bila busy, melepas combo lama di
    // Rust bila tidak, dan menjaga label/status/lokal
    // selaras. Antre lama kalah dari pilihan terbaru ini.
    if (quickShortcutBusy()) {
      queueQuickShortcutApply(shown, fromConfig, true, key);
      return false;
    }
    return applyInvalidQuickShortcut(shown, fromConfig, key);
  }
  if (!fromConfig) quickShortcutUserTouched++;
  if (quickShortcutPending) {
    // Apply di tengah pending tidak balapan seq dan
    // tidak hilang: antre yang terakhir. Pengguna
    // menang atas antre config; config tidak menimpa
    // antre pengguna. Variabel/label tetap combo yang
    // sedang pending sampai antre benar-benar jalan.
    queueQuickShortcutApply(clean, fromConfig, false);
    return false;
  }
  // Sesudah timeout invoke lama masih in-flight di Rust
  // dan bisa mendarat: combo itu prevCombo apply ini,
  // restored Rust mengembalikan combo tersebut, bukan
  // variabel lama yang sudah tidak dipegang Rust.
  // Apply segera terbaru menang atas antre lama: antre
  // invalid/config yang menunggu flight tidak bangkit
  // menimpa pilihan valid ini sesudah finish. Config
  // tidak melompati antre pengguna yang lebih dulu ada.
  if (fromConfig && quickShortcutQueuedApply && !quickShortcutQueuedApply.fromConfig) {
    return false;
  }
  quickShortcutQueuedApply = null;
  const prevCombo = quickShortcutInFlightCombo || quickShortcut;
  const prevInvalid = quickShortcutInFlightCombo ? false : quickShortcutConfigInvalid;
  const seq = ++quickShortcutSeq;
  quickShortcutPending = true;
  quickShortcutPendingSeq = seq;
  quickShortcutPendingCombo = clean;
  quickShortcutInFlightCombo = clean;
  quickShortcutInFlightSeq = seq;
  paintQuickShortcut();
  const invokePromise = Promise.resolve()
    .then(() => invoke("set_quick_shortcut", { combo: clean, seq }));
  const outcome = await Promise.race([
    invokePromise.then(value => ({ kind: "ok", value }), err => ({ kind: "err", err })),
    new Promise(resolve => setTimeout(() => resolve({ kind: "timeout" }), 6000)),
  ]);
  let settled = false;
  const finish = async (result) => {
    if (settled || seq !== quickShortcutSeq) return false;
    if (result.kind === "timeout") {
      // Plugin hang di ops guard tidak bisa dibatalkan,
      // tetapi tombol/panel tidak terkunci selamanya:
      // pending UI lepas, status tetap pending jujur,
      // antre drain jalan dengan seq lebih baru (klaim
      // Rust menolak hasil lama yang mendarat belakangan
      // di UI, swap Rust tetap serial di ops). Tanpa
      // apply baru, hasil terlambat seq ini menentukan.
      quickShortcutStatus = "pending";
      startupLog("quick_shortcut_apply_timeout");
      quickShortcutErrorState = {
        key: "hotkey.timeoutPending",
        params: { combo: quickShortcutLabel(clean) },
      };
      if (quickShortcutPendingSeq === seq) {
        quickShortcutPending = false;
        quickShortcutPendingSeq = 0;
        quickShortcutPendingCombo = null;
      }
      quickShortcutFocusReturn = true;
      invokePromise.then(
        value => finish({ kind: "ok", value }),
        err => finish({ kind: "err", err })
      ).catch(() => {
        if (quickShortcutInFlightSeq === seq) {
          quickShortcutInFlightCombo = null;
          quickShortcutInFlightSeq = 0;
        }
        drainQueuedQuickShortcutConfig();
        paintQuickShortcut();
      });
      drainQueuedQuickShortcutConfig();
      paintQuickShortcut();
      return false;
    }
    settled = true;
    const releasePending = () => {
      if (quickShortcutPendingSeq === seq) {
        quickShortcutPending = false;
        quickShortcutPendingSeq = 0;
        quickShortcutPendingCombo = null;
      }
      if (quickShortcutInFlightSeq === seq) {
        quickShortcutInFlightCombo = null;
        quickShortcutInFlightSeq = 0;
      }
    };
    if (result.kind === "ok") {
      const status = result.value && result.value.status;
      if (status === "stale") {
        releasePending();
        applyBufferedQuickShortcutWorker();
        paintQuickShortcut();
        drainQueuedQuickShortcutConfig();
        return false;
      }
      quickShortcut = clean;
      quickShortcutConfigInvalid = false;
      storeQuickShortcutLocal(clean);
      quickShortcutStatus = status === "registered" || status === "stored" || status === "pending"
        ? status : "pending";
      paintQuickShortcut();
      if (clean !== prevCombo || prevInvalid) {
        // Pending tetap selama save: tombol nonaktif dan
        // apply berikut antre, tidak balapan seq/save
        // dengan finish ini yang masih berjalan.
        quickShortcutPending = true;
        quickShortcutPendingSeq = seq;
        quickShortcutPendingCombo = clean;
        paintQuickShortcut();
        try {
          await saveConfigNow();
        } catch {
          // Save gagal: kembalikan lokal/variabel dulu,
          // baru buktikan revert di Rust dengan timeout;
          // status revert dari hasil Rust, bukan asumsi
          // pending/registered.
          quickShortcut = prevCombo;
          quickShortcutConfigInvalid = prevInvalid;
          storeQuickShortcutLocal(prevInvalid ? null : prevCombo);
          const revertSeq = ++quickShortcutSeq;
          quickShortcutPending = true;
          quickShortcutPendingSeq = revertSeq;
          const revertCombo = normalizeQuickShortcut(prevCombo) || "off";
          quickShortcutPendingCombo = revertCombo;
          quickShortcutInFlightCombo = revertCombo;
          quickShortcutInFlightSeq = revertSeq;
          quickShortcutStatus = "pending";
          paintQuickShortcut();
          const revertPromise = Promise.resolve()
            .then(() => invoke("set_quick_shortcut", { combo: revertCombo, seq: revertSeq }));
          const revertOutcome = await Promise.race([
            revertPromise.then(value => ({ kind: "ok", value }), err => ({ kind: "err", err })),
            new Promise(resolve => setTimeout(() => resolve({ kind: "timeout" }), 6000)),
          ]);
          if (revertOutcome.kind === "ok") {
            const rs = revertOutcome.value && revertOutcome.value.status;
            quickShortcutStatus = rs === "registered" || rs === "stored" || rs === "pending" ? rs : "pending";
          } else if (revertOutcome.kind === "timeout") {
            // Sama seperti timeout apply: tombol lepas,
            // antre drain seq baru, hasil revert terlambat
            // hanya menentukan bila belum ada apply baru.
            quickShortcutStatus = "pending";
            revertPromise.then(value => {
              if (revertSeq !== quickShortcutSeq) return;
              try {
              const rs = value && value.status;
              quickShortcutStatus = rs === "registered" || rs === "stored" ? rs : "pending";
              if (quickShortcutInFlightSeq === revertSeq) {
                quickShortcutInFlightCombo = null;
                quickShortcutInFlightSeq = 0;
              }
              applyBufferedQuickShortcutWorker();
              paintQuickShortcut();
              } catch {}
              try { drainQueuedQuickShortcutConfig(); } catch {}
            }, () => {
              if (revertSeq !== quickShortcutSeq) return;
              try {
              quickShortcutStatus = "failed";
              if (quickShortcutInFlightSeq === revertSeq) {
                quickShortcutInFlightCombo = null;
                quickShortcutInFlightSeq = 0;
              }
              applyBufferedQuickShortcutWorker();
              paintQuickShortcut();
              } catch {}
              try { drainQueuedQuickShortcutConfig(); } catch {}
            });
            if (quickShortcutPendingSeq === revertSeq) {
              quickShortcutPending = false;
              quickShortcutPendingSeq = 0;
              quickShortcutPendingCombo = null;
            }
            quickShortcutFocusReturn = true;
            quickShortcutErrorState = {
              key: "hotkey.saveFailed",
              params: { combo: quickShortcutLabel(clean) },
            };
            quickShortcutToastOnce("hotkey.saveFailed", { combo: quickShortcutLabel(clean) });
            drainQueuedQuickShortcutConfig();
            paintQuickShortcut();
            return false;
          } else {
            quickShortcutStatus = "failed";
          }
          if (quickShortcutPendingSeq === revertSeq) {
            quickShortcutPending = false;
            quickShortcutPendingSeq = 0;
            quickShortcutPendingCombo = null;
          }
          if (quickShortcutInFlightSeq === revertSeq) {
            quickShortcutInFlightCombo = null;
            quickShortcutInFlightSeq = 0;
          }
          quickShortcutError("hotkey.saveFailed", { combo: quickShortcutLabel(clean) });
          quickShortcutToastOnce("hotkey.saveFailed", { combo: quickShortcutLabel(clean) });
          applyBufferedQuickShortcutWorker();
          paintQuickShortcut();
          drainQueuedQuickShortcutConfig();
          return false;
        }
      }
      releasePending();
      quickShortcutFailureToastKey = "";
      quickShortcutError("");
      applyBufferedQuickShortcutWorker();
      paintQuickShortcut();
      drainQueuedQuickShortcutConfig();
      return quickShortcutStatus !== "pending";
    }
    const code = String(result.err && result.err.message ? result.err.message : result.err || "");
    releasePending();
    // Combo lama yang dipulihkan/masih terdaftar adalah
    // yang berlaku: variabel, lokal, dan label kembali
    // ke prevCombo (impor B di tengah pending tidak
    // tampil aktif padahal Rust memegang A).
    if (code.includes("quick-shortcut-swap-failed-restored")
        || code.includes("quick-shortcut-old-still-registered")) {
      quickShortcut = prevCombo;
      quickShortcutConfigInvalid = prevInvalid;
    }
    // Lokal selalu selaras variabel yang tampil sesudah
    // error: combo impor B yang gagal drain tidak
    // bangkit dari lokal pada save/startup berikutnya
    // padahal label menunjukkan combo lama.
    storeQuickShortcutLocal(
      quickShortcutConfigInvalid && quickShortcut === "off" ? null : quickShortcut);
    if (code.includes("quick-shortcut-swap-failed-unrestored")) {
      quickShortcutStatus = "pending";
      quickShortcutError("hotkey.swapFailedUnrestored", { combo: quickShortcutLabel(clean) });
      quickShortcutToastOnce("hotkey.swapFailedUnrestored", { combo: quickShortcutLabel(clean) });
    } else if (code.includes("quick-shortcut-old-still-registered")) {
      quickShortcutStatus = "pending";
      quickShortcutError("hotkey.oldStillRegistered", { combo: quickShortcutLabel(quickShortcut) });
      quickShortcutToastOnce("hotkey.oldStillRegistered", { combo: quickShortcutLabel(quickShortcut) });
    } else if (code.includes("quick-shortcut-swap-failed-restored-pending")) {
      quickShortcutStatus = "pending";
      quickShortcutError("pattern.hotkeyRegisterFailed", { combo: quickShortcutLabel(clean) });
      if (!opts || !opts.quiet) quickShortcutToastOnce("pattern.hotkeyRegisterFailed", { combo: quickShortcutLabel(clean) });
    } else if (code.includes("quick-shortcut-swap-failed-restored")) {
      quickShortcutStatus = "registered";
      quickShortcutError("pattern.hotkeyRegisterFailed", { combo: quickShortcutLabel(clean) });
      if (!opts || !opts.quiet) quickShortcutToastOnce("pattern.hotkeyRegisterFailed", { combo: quickShortcutLabel(clean) });
    } else if (code.includes("quick-shortcut-invalid")) {
      quickShortcutStatus = "failed";
      quickShortcutError("hotkey.invalid");
    } else {
      quickShortcutStatus = "failed";
      const key = opts && opts.fromConfig ? "hotkey.fromConfigFailed" : "pattern.hotkeyRegisterFailed";
      quickShortcutError(key, { combo: quickShortcutLabel(clean) });
      if (!opts || !opts.quiet) quickShortcutToastOnce(key, { combo: quickShortcutLabel(clean) });
    }
    applyBufferedQuickShortcutWorker();
    paintQuickShortcut();
    drainQueuedQuickShortcutConfig();
    return false;
  };
  try {
    return await finish(outcome);
  } catch {
    // Exception tak terduga di finish (DOM/storage/toast)
    // tidak meninggalkan pending/in-flight/antre macet.
    if (quickShortcutPendingSeq === seq) {
      quickShortcutPending = false;
      quickShortcutPendingSeq = 0;
      quickShortcutPendingCombo = null;
    }
    if (quickShortcutInFlightSeq === seq) {
      quickShortcutInFlightCombo = null;
      quickShortcutInFlightSeq = 0;
    }
    quickShortcutStatus = "pending";
    quickShortcutFocusReturn = true;
    try { drainQueuedQuickShortcutConfig(); } catch {}
    try { paintQuickShortcut(); } catch {}
    return false;
  }
}
function applyBufferedQuickShortcutWorker() {
  const payload = quickShortcutWorkerBuffer;
  if (!payload) return;
  // Buffer basi dibuang, bukan ditahan selamanya lalu
  // menimpa status saat combo kebetulan kembali sama.
  quickShortcutWorkerBuffer = null;
  if (quickShortcutConfigInvalid) return;
  if (payload.combo !== quickShortcut || payload.seq < quickShortcutSeq) return;
  if (payload.ok) {
    quickShortcutStatus = payload.focused ? "registered" : "stored";
    quickShortcutFailureToastKey = "";
    if (quickShortcutErrorState && ["hotkey.workerFailed","hotkey.workerUnregisterFailed","hotkey.timeoutPending","hotkey.oldStillRegistered","hotkey.swapFailedUnrestored"].includes(quickShortcutErrorState.key)) quickShortcutErrorState = null;
  } else {
    quickShortcutStatus = "failed";
    const key = payload.focused ? "hotkey.workerFailed" : "hotkey.workerUnregisterFailed";
    quickShortcutErrorState = { key, params: { combo: quickShortcutLabel(quickShortcut) } };
    quickShortcutToastOnce(key, { combo: quickShortcutLabel(quickShortcut) });
  }
}
function comboFromKeyEvent(e) {
  if (!QUICK_SHORTCUT_KEYS.has(e.code)) return "";
  const mods = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (!mods.length) return "";
  return mods.join("+") + "+" + quickShortcutKeyName(e.code);
}
window.addEventListener("keydown", async (e) => {
  if (!quickShortcutCapturing) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === "Escape") {
    quickShortcutCapturing = false;
    quickShortcutError("");
    const change = el("quickShortcutChange");
    if (change) change.focus();
    return;
  }
  if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return;
  const combo = comboFromKeyEvent(e);
  if (!combo) {
    quickShortcutError("hotkey.invalidKey");
    return;
  }
  const reserved = quickShortcutReserved(combo);
  if (reserved) { quickShortcutError(reserved, { combo: quickShortcutLabel(combo) }); return; }
  quickShortcutCapturing = false;
  paintQuickShortcut();
  await applyQuickShortcut(combo);
  const change = el("quickShortcutChange");
  const active = document.activeElement;
  if (change && !change.disabled
      && (!active || active === document.body || active === change)) change.focus();
  else if (change && change.disabled) quickShortcutFocusReturn = true;
}, true);

let services = store.load();
if (healDuplicateIds(services) > 0) store.save(services);
// Unread counts per service id, reported by Rust from page titles
// ("(3) WhatsApp"). Only alive webviews report; Rust sends 0 when a
// webview is closed or evicted, so a badge never shows a stale count.
const unread = new Map();
let pinned = store.pinned();
let disabled = store.disabled();
let activeId = null;
// Navigation state per service id (v0.18.3): { back, fwd, url }
// as last reported by Rust's HistoryChanged/SourceChanged
// watchers (event "nav-state"). The topbar buttons paint only
// from the active service's entry, so a late event from a
// background service can never repaint another service's
// buttons. Entries die with their webview (service-evicted).
const navState = new Map();
// Services whose webview process failed and whose one automatic
// recovery is spent (v0.18.3): id -> "crashed" | "unresponsive".
// Rust parks the native webview; the UI shows the rail marker
// and, for the active service or split companion, the recovery
// panel. Cleared by "service-recovered" or a manual reload.
const crashedServices = new Map();
// Alive service ids from the last alive_services answer (v0.19.10):
// the sidebar sleep/alive markers paint only from this, never from
// a click guess. aliveKnown stays false until the first answer, so
// tiles never flash dimmed before Rust has spoken.
let aliveIds = new Set();
let aliveKnown = false;
let aliveReadFailed = false;
function paintAliveMarkers() {
  if (!aliveKnown) return;
  for (const b of nav.querySelectorAll(".svc[data-svc]")) {
    const id = b.dataset.svc;
    const alive = aliveIds.has(id);
    const isActive = id === activeId;
    b.classList.toggle("sleeping", !alive && !isActive);
    let dot = b.querySelector(".aliveDot");
    if (alive && !isActive) {
      if (!dot) { dot = document.createElement("span"); dot.className = "aliveDot"; b.appendChild(dot); }
    } else if (dot) dot.remove();
    const base = b.dataset.labelBase || b.title.replace(/ \((sedang hidup|tidur)\)$/, "");
    b.title = base + (isActive || alive ? " (sedang hidup)" : " (tidur)");
    b.setAttribute("aria-label", b.title);
  }
}
async function refreshAliveMarkers() {
  try {
    const labels = await invoke("alive_services");
    aliveIds = new Set(labels.map(l => l.startsWith("service-") ? l.slice("service-".length) : l));
    aliveKnown = true;
    aliveReadFailed = false;
    paintAliveMarkers();
    if (typeof paintPerfStatus === "function") paintPerfStatus();
  } catch {
    aliveReadFailed = true;
    if (typeof paintPerfStatus === "function") paintPerfStatus();
  }
}
// Loading-bar state per service id (and "link-popup"), as
// last reported by Rust's WebView2 navigation watchers
// (event "load-state", v0.19.1). Rust is the source of
// truth: the UI never starts a bar from a click, so SPA
// route changes (WhatsApp chat switches) never light it.
// phase: starting | content | dom | done | failed | idle.
// startedMs is Rust's clock (same machine, so Date.now()
// compares directly) and drives the anti-flicker delay,
// the minimum hold, and the long-wait pulse. Visual
// bookkeeping (when the bar actually became visible, its
// timers) lives in loadVisual, keyed the same way.
const loadState = new Map();
const loadVisual = new Map();
const LOAD_SHOW_DELAY_MS = 140;
const LOAD_MIN_HOLD_MS = 260;
const LOAD_PULSE_AFTER_MS = 10000;
const LOAD_STAGE = {
  starting: [0.18, 0.42],
  content: [0.58, 0.72],
  dom: [0.82, 0.90],
};
function loadStageTarget(phase) {
  const st = LOAD_STAGE[phase];
  return st ? st[0] : 0;
}
function loadStageCeiling(phase) {
  const st = LOAD_STAGE[phase];
  return st ? st[1] : 0;
}
// Sidebar ikon saja (v0.20.1): mode Lengkap dibuang atas
// keputusan Agung sesudah uji Dev 0.20.0, nama kepotong di
// samping ikon. Pengguna Lengkap atau Tampilkan nama lama
// dipindah sekali, kunci lama dihapus, catatan sekali tampil
// di Pengaturan Tampilan. Nama layanan ada di tooltip dan
// label aksesibel.
function migrateSidebarKeys() {
  const wasFull = localStorage.getItem("sodium.sidebarMode") === "lengkap"
    || localStorage.getItem("sodium.showNames") === "1";
  if (wasFull) localStorage.setItem("sodium.sidebarMigrateNote", "1");
  localStorage.removeItem("sodium.sidebarMode");
  localStorage.removeItem("sodium.showNames");
}
migrateSidebarKeys();
function paintSidebarMigrateNote() {
  const note = document.getElementById("sidebarMigrateNote");
  if (note) note.hidden = localStorage.getItem("sodium.sidebarMigrateNote") !== "1";
}
let splitOn = false;
let iconSize = parseInt(localStorage.getItem("sodium.iconSize") || "48", 10) || 48;
if (![32, 40, 48, 56].includes(iconSize)) iconSize = 48;
function compactRailWidth() { return iconSize === 32 ? 60 : 76; }
function railWidthFor() { return compactRailWidth(); }
function applyIconSize() {
  document.documentElement.style.setProperty("--svc", iconSize + "px");
  document.documentElement.style.setProperty("--svc-sm", Math.round(iconSize * 28 / 48) + "px");
  applySidebarMode(false);
}
function applySidebarMode(rerender) {
  const width = compactRailWidth();
  document.body.classList.remove("sidebarFull", "showNames");
  document.body.classList.add("sidebarCompact");
  document.documentElement.style.setProperty("--rail", width + "px");
  document.documentElement.style.setProperty("--rail-w", width + "px");
  if (window.__TAURI__ && window.__TAURI__.core) {
    window.__TAURI__.core.invoke("set_sidebar_width", { width }).catch(() => {});
  }
  if (rerender && typeof render === "function") render();
}
function svcGlyphPx() { return Math.round(iconSize * 26 / 48); }
applyIconSize();

// Tema tiga tingkat (v0.20.0): Basic Obsidian Gelap/Terang,
// Medium Graphite, High Glass Berlapis. Legacy glass migrates to
// the layered Glass; legacy obsidian stays Obsidian Gelap.
const BASE_THEMES = ["obsidian", "obsidian-light", "graphite", "glass"];
const THEMES = [...BASE_THEMES];
// Stiker add-on tema: hanya dari paket custom yang aktif
// atau sedang pratinjau. Saklar tersimpan, mati = bersih.
let themeStickers = localStorage.getItem("sodium.newYearStickers") !== "0";
function activeThemePackage() {
  return previewCustomTheme || (theme === "custom" ? customTheme : null);
}
function themeStickersOn() {
  const pkg = activeThemePackage();
  return !!(pkg && pkg.stickers && themeStickers);
}
function paintThemeStickers() {
  const on = themeStickersOn();
  if (document.body) document.body.dataset.nyStickers = on ? "1" : "0";
  const tgl = document.getElementById("newYearStickersToggle");
  if (tgl) { tgl.checked = themeStickers; tgl.disabled = !on && !themeStickers ? true : !(activeThemePackage() && activeThemePackage().stickers); }
  const pkg = activeThemePackage();
  for (const [id, slot] of [["stickerSidebar","sidebar"],["stickerSettings","settings"]]) {
    const host = document.getElementById(id);
    if (host) host.innerHTML = on && pkg.stickers[slot] ? pkg.stickers[slot] : "";
  }
}
function themeEmptySticker(slot) {
  if (!themeStickersOn()) return null;
  const svg = activeThemePackage().stickers[slot];
  if (!svg) return null;
  const d = document.createElement("div");
  d.className = "nySticker nyEmpty";
  d.setAttribute("aria-hidden", "true");
  d.innerHTML = svg;
  return d;
}
let theme = localStorage.getItem("sodium.theme") || "obsidian";
if (!THEMES.includes(theme) && theme !== "custom") theme = "obsidian";
// Custom theme (v0.22.0): satu tema aktif, file JSON token
// saja dari galeri website. Tema adalah data bukan program:
// daftar kunci diizinkan, nilai warna divalidasi, token
// diterapkan setProperty satu per satu. Geometri rail,
// topbar, float-gap, panel, ikon tidak dibuka.
const CUSTOM_THEME_MAX_BYTES = 128 * 1024;
const CUSTOM_THEME_COLOR_TOKENS = {
  bg: "--bg", chrome: "--chrome", panel: "--panel", raised: "--raised",
  hover: "--hover", pressed: "--pressed", border: "--border",
  borderStrong: "--border-strong", borderDash: "--border-dash",
  text: "--text", text2: "--text-2", muted: "--muted", faint: "--faint",
  accent: "--accent", accentDim: "--accent-dim", accentText: "--accent-text",
  focusRing: "--focus-ring", dangerBg: "--danger-bg",
  dangerBgHover: "--danger-bg-hover", dangerText: "--danger-text",
  accentHover: "--accent-hover", accentPress: "--accent-press",
  onAccent: "--on-accent", badge: "--badge",
};
const CUSTOM_THEME_REQUIRED = ["bg","chrome","panel","raised","hover","pressed","border","borderStrong","borderDash","text","text2","muted","faint","accent","accentDim","accentText","focusRing","dangerBg","dangerBgHover","dangerText","radiusS","radiusM","radiusL","radiusXl","blur"];
const CUSTOM_THEME_RADIUS = { radiusS: "--radius-s", radiusM: "--radius-m", radiusL: "--radius-l", radiusXl: "--radius-xl" };
function parseThemeColor(value) {
  if (typeof value !== "string") return null;
  const v = value.trim().toLowerCase();
  if (/url|expression|;|{|}|<|>|\\|var\(|calc\(/.test(v)) return null;
  let m = v.match(/^#([0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/);
  if (m) {
    let h = m[1];
    if (h.length <= 4) h = [...h].map(c => c + c).join("");
    return { r: parseInt(h.slice(0,2),16), g: parseInt(h.slice(2,4),16), b: parseInt(h.slice(4,6),16),
      a: h.length === 8 ? parseInt(h.slice(6,8),16) / 255 : 1 };
  }
  m = v.match(/^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*(0|1|0?\.\d+))?\s*\)$/);
  if (m) {
    const r = +m[1], g = +m[2], b = +m[3], a = m[4] === undefined ? 1 : +m[4];
    if (r > 255 || g > 255 || b > 255 || a > 1) return null;
    if (v.startsWith("rgba") !== (m[4] !== undefined)) return null;
    return { r, g, b, a };
  }
  m = v.match(/^hsla?\(\s*(\d{1,3}(?:\.\d+)?)\s*,\s*(\d{1,3}(?:\.\d+)?)%\s*,\s*(\d{1,3}(?:\.\d+)?)%(?:\s*,\s*(0|1|0?\.\d+))?\s*\)$/);
  if (m) {
    const h = +m[1] % 360, s = +m[2] / 100, l = +m[3] / 100, a = m[4] === undefined ? 1 : +m[4];
    if (+m[1] > 360 || s > 1 || l > 1 || a > 1) return null;
    if (v.startsWith("hsla") !== (m[4] !== undefined)) return null;
    const c = (1 - Math.abs(2*l - 1)) * s, x = c * (1 - Math.abs((h/60) % 2 - 1)), mm = l - c/2;
    let rgb = h < 60 ? [c,x,0] : h < 120 ? [x,c,0] : h < 180 ? [0,c,x] : h < 240 ? [0,x,c] : h < 300 ? [x,0,c] : [c,0,x];
    return { r: Math.round((rgb[0]+mm)*255), g: Math.round((rgb[1]+mm)*255), b: Math.round((rgb[2]+mm)*255), a };
  }
  return null;
}
function themeColorCss(c) { return "rgba(" + c.r + "," + c.g + "," + c.b + "," + c.a + ")"; }
function compositeOver(fg, bg) {
  return { r: fg.r*fg.a + bg.r*(1-fg.a), g: fg.g*fg.a + bg.g*(1-fg.a), b: fg.b*fg.a + bg.b*(1-fg.a), a: 1 };
}
function luminance(c) {
  const f = (v) => { v /= 255; return v <= 0.03928 ? v/12.92 : Math.pow((v+0.055)/1.055, 2.4); };
  return 0.2126*f(c.r) + 0.7152*f(c.g) + 0.0722*f(c.b);
}
function contrastRatio(a, b) {
  const x = luminance(a), y = luminance(b);
  return (Math.max(x,y) + 0.05) / (Math.min(x,y) + 0.05);
}

const THEME_STICKER_SLOTS = ["sidebar","settings","notifications","downloads"];
const THEME_SVG_TAGS = new Set(["svg","g","defs","linearGradient","radialGradient","stop","path","circle","ellipse","rect","line","polyline","polygon"]);
// Atribut id sengaja TIDAK diizinkan: stiker dirender lewat
// innerHTML di chrome aplikasi, jadi id paket (mis. lockScreen)
// bisa menimpa elemen aplikasi dan menyembunyikan layar kunci
// atau panel. class/style/href/event/tabindex juga tidak ada
// di daftar ini. aria-hidden/focusable dipaksa di root saja.
const THEME_SVG_ATTRS = new Set(["viewBox","width","height","d","cx","cy","r","rx","ry","x","y","x1","y1","x2","y2","points","fill","stroke","stroke-width","stroke-linecap","stroke-linejoin","stroke-dasharray","opacity","fill-opacity","stroke-opacity","transform","offset","stop-color","stop-opacity","gradientUnits","gradientTransform","spreadMethod"]);
function sanitizeThemeSvg(svg, slot) {
  const fail = (m) => { throw new Error(t("theme.packageInvalid", { slot })); };
  if (typeof svg !== "string" || !svg.trim()) fail("invalid-svg");
  if (new Blob([svg]).size > 16 * 1024) fail("invalid-svg");
  if (/<!|<\?|&[a-z#][^;]*;|url\s*\(|@import|javascript:|data:|https?:/i.test(svg)) fail("invalid-svg");
  let nodes = 0; const stack = []; let out = ""; let pos = 0; let rootSeen = false;
  const esc = (v) => v.replace(/&/g,"&amp;").replace(/"/g,"&quot;").replace(/</g,"&lt;").replace(/>/g,"&gt;");
  while (pos < svg.length) {
    const lt = svg.indexOf("<", pos);
    if (lt < 0) { if (svg.slice(pos).trim()) fail("invalid-svg"); break; }
    if (svg.slice(pos, lt).trim()) fail("invalid-svg");
    const gt = svg.indexOf(">", lt);
    if (gt < 0) fail("invalid-svg");
    let inside = svg.slice(lt + 1, gt).trim();
    pos = gt + 1;
    if (inside.startsWith("/")) {
      const tag = inside.slice(1).trim();
      if (!THEME_SVG_TAGS.has(tag) || stack.pop() !== tag) fail("invalid-svg");
      out += "</" + tag + ">"; continue;
    }
    const selfClose = inside.endsWith("/");
    if (selfClose) inside = inside.slice(0, -1).trim();
    const m = inside.match(/^([A-Za-z][A-Za-z0-9]*)([\s\S]*)$/);
    if (!m || !THEME_SVG_TAGS.has(m[1])) fail("invalid-svg");
    const tag = m[1]; nodes++;
    if (nodes > 80) fail("invalid-svg");
    if (!rootSeen) { if (tag !== "svg") fail("invalid-svg"); rootSeen = true; }
    else if (tag === "svg") fail("invalid-svg");
    if (stack.length > 8) fail("invalid-svg");
    let rest = m[2]; const attrs = []; const seenAttrs = new Set();
    while (rest.trim()) {
      const am = rest.match(/^\s+([A-Za-z][A-Za-z0-9-]*)\s*=\s*"([^"]*)"/);
      if (!am) fail("invalid-svg");
      const name = am[1], value = am[2]; rest = rest.slice(am[0].length);
      if (!THEME_SVG_ATTRS.has(name) || /^on/i.test(name) || /^(id|class|style|href|tabindex|role)$/i.test(name) || /href/i.test(name)) fail("atribut " + name + " ditolak.");
      if (seenAttrs.has(name)) fail("invalid-svg");
      seenAttrs.add(name);
      if (/[<>"'`\\]/.test(value)) fail("invalid-svg");
      if (["fill","stroke","stop-color"].includes(name) && !/^(none|currentColor|#[0-9a-fA-F]{3,8}|rgba?\([\d\s.,%]+\))$/.test(value)) fail("invalid-svg");
      if (["width","height","r","rx","ry","stroke-width"].includes(name) && !/^\d+(?:\.\d+)?%?$/.test(value)) fail("invalid-svg");
      if (["cx","cy","x","y","x1","y1","x2","y2"].includes(name) && !/^-?\d+(?:\.\d+)?%?$/.test(value)) fail("invalid-svg");
      if (["opacity","fill-opacity","stroke-opacity","stop-opacity","offset"].includes(name) && !/^(?:0|1|0?\.\d+|\d{1,3}%)$/.test(value)) fail("invalid-svg");
      if (name === "stroke-linecap" && !/^(butt|round|square)$/.test(value)) fail("invalid-svg");
      if (name === "stroke-linejoin" && !/^(miter|round|bevel)$/.test(value)) fail("invalid-svg");
      if (name === "stroke-dasharray" && !/^(none|[0-9\s.,%+-]+)$/.test(value)) fail("invalid-svg");
      if (name === "gradientUnits" && !/^(userSpaceOnUse|objectBoundingBox)$/.test(value)) fail("invalid-svg");
      if (name === "spreadMethod" && !/^(pad|reflect|repeat)$/.test(value)) fail("invalid-svg");
      if (name === "d" && (value.length > 4000 || !/^[MmLlHhVvCcSsQqTtAaZz0-9\s.,+-]+$/.test(value))) fail("invalid-svg");
      if (name === "points" && (value.length > 2000 || !/^[0-9\s.,+-]+$/.test(value))) fail("invalid-svg");
      if ((name === "transform" || name === "gradientTransform") && !/^(translate|scale|rotate|matrix)\([0-9\s.,+-]+\)$/.test(value)) fail("invalid-svg");
      if (name === "viewBox" && !/^-?\d+(?:\.\d+)?(?:\s+-?\d+(?:\.\d+)?){3}$/.test(value)) fail("invalid-svg");
      attrs.push(name + '="' + esc(value) + '"');
    }
    if (tag === "svg") {
      if (!attrs.some(a => a.startsWith('viewBox='))) fail("invalid-svg");
      attrs.push('aria-hidden="true"','focusable="false"');
    }
    out += "<" + tag + (attrs.length ? " " + attrs.join(" ") : "") + (selfClose ? "/>" : ">");
    if (!selfClose) stack.push(tag);
  }
  if (!rootSeen || stack.length) fail("invalid-svg");
  return out;
}
function validateThemeStickers(obj) {
  if (obj === undefined) return undefined;
  if (!obj || typeof obj !== "object" || Array.isArray(obj)) throw new Error(t("theme.packageInvalid", { slot: "stickers" }));
  const out = {};
  for (const k of Object.keys(obj)) {
    if (!THEME_STICKER_SLOTS.includes(k)) throw new Error(t("theme.packageInvalid", { slot: k }));
    out[k] = sanitizeThemeSvg(obj[k], k);
  }
  if (!Object.keys(out).length) throw new Error(t("theme.packageInvalid", { slot: "stickers" }));
  return out;
}
function validateCustomTheme(obj) {
  const fail = (msg) => { throw new Error(msg); };
  if (!obj || typeof obj !== "object" || Array.isArray(obj)) fail("File tema bukan objek JSON.");
  for (const k of Object.keys(obj)) {
    if (["__proto__","constructor","prototype"].includes(k)) fail("Kunci berbahaya ditolak: " + k);
    if (!["schemaVersion","name","author","version","license","baseTheme","tokens","stickers"].includes(k)) fail("Kunci tidak dikenal: " + k);
  }
  if (![1,2].includes(obj.schemaVersion)) fail(obj.schemaVersion > 2
    ? "File tema ini dari versi skema yang lebih baru. Perbarui Sodium dulu."
    : "schemaVersion tema harus 1 atau 2.");
  if (!BASE_THEMES.includes(obj.baseTheme)) fail("baseTheme harus obsidian, obsidian-light, graphite, atau glass.");
  const name = typeof obj.name === "string" ? obj.name.trim() : "";
  if (!name || name.length > 60) fail("Nama tema wajib diisi, maksimal 60 karakter.");
  const author = obj.author === undefined ? "" : (typeof obj.author === "string" ? obj.author.trim() : null);
  if (author === null || author.length > 60) fail("Penulis tema maksimal 60 karakter teks.");
  const version = obj.version === undefined ? "" : (typeof obj.version === "string" ? obj.version.trim() : null);
  if (version === null || version.length > 20 || (version && !/^[0-9A-Za-z.+-]+$/.test(version))) fail(t("theme.packageVersion"));
  const license = obj.license === undefined ? "" : (typeof obj.license === "string" ? obj.license.trim() : null);
  if (license === null || license.length > 40) fail("Lisensi tema maksimal 40 karakter teks.");
  if (obj.schemaVersion === 1 && obj.stickers !== undefined) fail(t("theme.packageSchema"));
  const stickers = validateThemeStickers(obj.stickers);
  const t = obj.tokens;
  if (!t || typeof t !== "object" || Array.isArray(t)) fail("Token tema hilang.");
  const allowed = new Set([...Object.keys(CUSTOM_THEME_COLOR_TOKENS), ...Object.keys(CUSTOM_THEME_RADIUS), "blur", "shadow"]);
  for (const k of Object.keys(t)) {
    if (["__proto__","constructor","prototype"].includes(k)) fail("Kunci token berbahaya ditolak: " + k);
    if (!allowed.has(k)) fail("Token tidak dikenal: " + k);
  }
  for (const k of CUSTOM_THEME_REQUIRED) if (!(k in t)) fail("Token wajib hilang: " + k);
  const colors = {};
  for (const k of Object.keys(CUSTOM_THEME_COLOR_TOKENS)) {
    if (k in t) {
      colors[k] = parseThemeColor(t[k]);
      if (!colors[k]) fail("Warna token " + k + " tidak sah.");
    }
  }
  for (const k of Object.keys(CUSTOM_THEME_RADIUS)) {
    if (typeof t[k] !== "number" || !Number.isFinite(t[k]) || t[k] < 0 || t[k] > 28) fail("Radius " + k + " harus angka 0 sampai 28.");
  }
  if (typeof t.blur !== "number" || !Number.isFinite(t.blur) || t.blur < 0 || t.blur > 24) fail("Blur harus angka 0 sampai 24.");
  if (t.blur > 0) for (const k of ["chrome","panel","raised"]) {
    if (colors[k].a < 0.55) fail("Permukaan " + k + " terlalu tembus untuk blur, alpha minimal 0,55.");
  }
  let shadow = null;
  if (t.shadow !== undefined) {
    const sh = t.shadow;
    if (!sh || typeof sh !== "object" || Array.isArray(sh)) fail("Bayangan harus objek terstruktur.");
    for (const k of Object.keys(sh)) if (!["x","y","blur","color"].includes(k)) fail("Kunci bayangan tidak dikenal: " + k);
    if (![sh.x, sh.y, sh.blur].every(v => typeof v === "number" && Number.isFinite(v))) fail("Bayangan x, y, blur harus angka.");
    if (Math.abs(sh.x) > 32 || Math.abs(sh.y) > 32 || sh.blur < 0 || sh.blur > 64) fail("Bayangan di luar rentang aman.");
    const sc = parseThemeColor(sh.color);
    if (!sc) fail("Warna bayangan tidak sah.");
    shadow = { x: sh.x, y: sh.y, blur: sh.blur, color: themeColorCss(sc) };
  }
  // Kontras: peringatan di bawah target, blokir hanya bila
  // aplikasi tidak bisa dipakai.
  const bg = compositeOver(colors.bg, { r:0,g:0,b:0,a:1 });
  const surf = {};
  for (const k of ["chrome","panel","raised","hover","pressed"]) surf[k] = compositeOver(colors[k], bg);
  const warnings = [];
  const pair = (fgKey, bgColor, bgName, target, label) => {
    const fg = compositeOver(colors[fgKey], bgColor);
    const ratio = contrastRatio(fg, bgColor);
    if (ratio < target) warnings.push(label + " di atas " + bgName + " kontrasnya " + ratio.toFixed(2).replace(".", ",") + " banding 1, target " + String(target).replace(".", ",") + ".");
    return ratio;
  };
  let textMin = 99;
  for (const [c, n] of [[bg,"latar"],[surf.chrome,"chrome"],[surf.panel,"panel"],[surf.raised,"kartu"]]) {
    textMin = Math.min(textMin, pair("text", c, n, 4.5, "Teks utama"));
    pair("text2", c, n, 4.5, "Teks kedua");
    pair("muted", c, n, 4.5, "Teks redup");
    pair("faint", c, n, 4.5, "Teks paling redup");
  }
  pair("accentText", surf.panel, "panel", 4.5, "Teks aksen");
  pair("dangerText", compositeOver(colors.dangerBg, surf.panel), "panel bahaya", 4.5, "Teks bahaya");
  const badgeColor = colors.badge ? compositeOver(colors.badge, bg) : { r:214,g:58,b:64,a:1 };
  const badgeRatio = contrastRatio({ r:255,g:255,b:255,a:1 }, badgeColor);
  if (badgeRatio < 4.5) warnings.push("Angka badge putih kontrasnya " + badgeRatio.toFixed(2).replace(".", ",") + " banding 1, target 4,5.");
  let focusMax = 0;
  for (const [c, n] of [[bg,"latar"],[surf.chrome,"chrome"],[surf.panel,"panel"]]) {
    focusMax = Math.max(focusMax, pair("focusRing", c, n, 3, "Cincin fokus"));
  }
  if (textMin <= 1.2) fail("Tema ditolak: teks utama hampir sama dengan latar, aplikasi tidak bisa dibaca.");
  if (focusMax <= 1.5) fail("Tema ditolak: cincin fokus keyboard tidak terlihat.");
  const dText = compositeOver(colors.dangerText, surf.panel);
  const pText = compositeOver(colors.text, surf.panel);
  const dist = Math.hypot(dText.r-pText.r, dText.g-pText.g, dText.b-pText.b);
  if (dist < 30) fail("Tema ditolak: teks bahaya tidak beda dari teks biasa.");
  const tokens = {};
  for (const k of Object.keys(t)) tokens[k] = k === "shadow" ? shadow : t[k];
  return { schemaVersion: obj.schemaVersion, name, author, ...(version ? { version } : {}), ...(license ? { license } : {}), baseTheme: obj.baseTheme, tokens, ...(stickers ? { stickers } : {}), warnings };
}
function loadStoredCustomTheme() {
  try {
    const raw = localStorage.getItem("sodium.customTheme");
    if (!raw) return null;
    const parsed = validateCustomTheme(JSON.parse(raw));
    delete parsed.warnings;
    return parsed;
  } catch { return null; }
}
let customTheme = loadStoredCustomTheme();
let previewCustomTheme = null;
const CUSTOM_THEME_VARS = [...Object.values(CUSTOM_THEME_COLOR_TOKENS), ...Object.values(CUSTOM_THEME_RADIUS), "--custom-blur", "--shadow"];
function clearCustomThemeVars() {
  const root = document.documentElement;
  for (const v of CUSTOM_THEME_VARS) root.style.removeProperty(v);
  if (document.body) delete document.body.dataset.customTheme;
}
function shadeColor(c, f) {
  return { r: Math.max(0,Math.min(255,Math.round(c.r*f))), g: Math.max(0,Math.min(255,Math.round(c.g*f))), b: Math.max(0,Math.min(255,Math.round(c.b*f))), a: c.a };
}
function applyCustomThemeVars(ct) {
  clearCustomThemeVars();
  const root = document.documentElement;
  for (const [k, cssVar] of Object.entries(CUSTOM_THEME_COLOR_TOKENS)) {
    if (k in ct.tokens) root.style.setProperty(cssVar, themeColorCss(parseThemeColor(ct.tokens[k])));
  }
  const accent = parseThemeColor(ct.tokens.accent);
  if (!("accentHover" in ct.tokens)) root.style.setProperty("--accent-hover", themeColorCss(shadeColor(accent, 1.12)));
  if (!("accentPress" in ct.tokens)) root.style.setProperty("--accent-press", themeColorCss(shadeColor(accent, 0.88)));
  if (!("onAccent" in ct.tokens)) {
    const black = { r:20,g:22,b:26,a:1 }, white = { r:255,g:255,b:255,a:1 };
    root.style.setProperty("--on-accent", contrastRatio(black, accent) >= contrastRatio(white, accent) ? "#14161a" : "#ffffff");
  }
  for (const [k, cssVar] of Object.entries(CUSTOM_THEME_RADIUS)) root.style.setProperty(cssVar, ct.tokens[k] + "px");
  root.style.setProperty("--custom-blur", ct.tokens.blur + "px");
  if (ct.tokens.shadow) {
    const sh = ct.tokens.shadow;
    root.style.setProperty("--shadow", sh.x + "px " + sh.y + "px " + sh.blur + "px " + sh.color);
  }
  if (document.body) document.body.dataset.customTheme = "1";
}
function paintCustomThemeUi() {
  const nameEl = document.getElementById("customThemeName");
  if (!nameEl) return;
  const active = theme === "custom" && customTheme;
  nameEl.textContent = active ? customTheme.name + (customTheme.version ? " v" + customTheme.version : "") + (customTheme.author ? " oleh " + customTheme.author : "") : (customTheme ? customTheme.name + " (tidak aktif)" : "Belum ada");
  document.getElementById("themeExportBtn").disabled = !customTheme;
  document.getElementById("themeDeleteBtn").disabled = !customTheme;
  const sel = document.getElementById("themeSel");
  let opt = sel.querySelector('option[value="custom"]');
  if (customTheme && !opt) {
    opt = document.createElement("option");
    opt.value = "custom";
    sel.appendChild(opt);
  }
  if (opt) {
    if (customTheme) opt.textContent = "Custom: " + customTheme.name;
    else opt.remove();
  }
  sel.value = theme;
  const cards = document.getElementById("themeCards");
  if (cards) {
    for (const card of cards.querySelectorAll(".themeCard")) {
      const on = previewCustomTheme ? card.dataset.theme === "custom" : card.dataset.theme === theme;
      card.classList.toggle("sel", on);
      card.setAttribute("aria-checked", on ? "true" : "false");
      card.tabIndex = on ? 0 : -1;
      if (card.dataset.theme === "custom") card.disabled = !customTheme && !previewCustomTheme;
    }
    const cn = document.getElementById("themeCustomCardName");
    if (cn) cn.textContent = customTheme ? customTheme.name : t("theme.customNone");
  }
}
function paintThemeCards() { paintCustomThemeUi(); }
if (theme === "custom" && !customTheme) theme = "obsidian";
function applyTheme() {
  const ct = previewCustomTheme || (theme === "custom" ? customTheme : null);
  if (ct) {
    document.documentElement.setAttribute("data-theme", ct.baseTheme);
    applyCustomThemeVars(ct);
  } else {
    if (theme === "custom") theme = "obsidian";
    document.documentElement.setAttribute("data-theme", theme);
    clearCustomThemeVars();
  }
  const note = document.getElementById("glassMigrateNote");
  if (note) note.hidden = document.documentElement.getAttribute("data-theme") !== "glass" || !!ct;
  paintCustomThemeUi();
  paintThemeStickers();
}
applyTheme();

// Focus preservation across rerenders (v0.20.0): remember the
// focused element identity inside a container, restore the
// equivalent element after rebuild. Background renders never
// steal focus: restore only when focus was inside and was lost.
function captureFocus(container) {
  const a = document.activeElement;
  if (!a || !container || !container.contains(a)) return null;
  return {
    svc: a.dataset ? a.dataset.svc : null,
    group: a.dataset ? a.dataset.group : null,
    id: a.id || null,
    label: a.getAttribute ? a.getAttribute("aria-label") : null,
    cls: a.className || "",
  };
}
function restoreFocus(container, saved) {
  if (!saved || !container) return;
  if (document.activeElement && document.activeElement !== document.body) return;
  let target = null;
  if (saved.svc) target = container.querySelector('[data-svc="' + CSS.escape(saved.svc) + '"]');
  if (!target && saved.group) target = container.querySelector('[data-group="' + CSS.escape(saved.group) + '"]');
  if (!target && saved.id) target = document.getElementById(saved.id);
  if (!target && saved.label) {
    target = [...container.querySelectorAll("button,input,select,[tabindex]")]
      .find(n => n.getAttribute("aria-label") === saved.label);
  }
  if (target) target.focus({ preventScroll: true });
}

const nav = document.getElementById("services");
const svcFadeTop = document.getElementById("svcFadeTop");
const svcFadeBottom = document.getElementById("svcFadeBottom");
const { invoke } = window.__TAURI__.core;
const el = (id) => document.getElementById(id);

function hostOf(u) {
  try { return new URL(u).hostname.replace(/^www\./, ""); } catch { return ""; }
}

// Validate a service URL the user typed (add custom / edit
// save, T6): a scheme must be present or implied, the URL must
// parse, the scheme must be http(s), and the host must not be
// empty. The old code only checked for a non-empty string and
// blindly prepended "https://" — "htp://contoh.com" became
// "https://htp://contoh.com" and was stored. Returns { ok, url,
// key }: url is the stored form (scheme fixed, otherwise as
// typed), key is the normalised form used for duplicate checks
// (new URL already lowercases the host).
function validateServiceUrl(raw) {
  const v = String(raw || "").trim();
  if (!v) return { ok: false, error: "URL layanan wajib diisi." };
  let url = v;
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(url)) url = "https://" + url;
  let parsed;
  try { parsed = new URL(url); } catch { return { ok: false, error: "URL tidak valid." }; }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return { ok: false, error: "URL harus diawali http:// atau https://." };
  if (!parsed.hostname) return { ok: false, error: "URL tidak punya host." };
  // R43: a userinfo URL (https://user:pass@host/) is never a
  // legitimate service address — reject it here so every path
  // (add, edit, import) refuses it the same way.
  if (parsed.username || parsed.password) return { ok: false, error: "URL tidak boleh memakai userinfo." };
  return { ok: true, url, key: parsed.href };
}
// Peringatan HTTP (v0.18.2, diperketat v0.19.3): URL http://
// non-loopback tetap diizinkan (dasbor lokal jalan di HTTP
// polos), tapi lalu lintasnya tidak terenkripsi. Pengguna
// mengakuinya sekali lewat dialog Koneksi tidak aman dan
// pengakuan itu disimpan di data layanan sebagai httpAck.
// Rust menegakkannya di perintah buka layanan: tanpa flag
// httpAck, layanan http non-loopback ditolak dengan sebab
// HTTP_ACK_REQUIRED. Loopback bebas konfirmasi di mana pun.
// URL tanpa skema dihitung sebagai https://, persis seperti
// validateServiceUrl.
function isLoopbackHost(hostname) {
  let h = String(hostname || "").toLowerCase();
  if (h.startsWith("[") && h.endsWith("]")) h = h.slice(1, -1);
  if (h.endsWith(".")) h = h.slice(0, -1);
  if (h === "localhost" || h.endsWith(".localhost") || h === "::1") return true;
  const m = /^127\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(h);
  return !!m && m.slice(1).every(part => Number(part) <= 255);
}
function needsHttpAck(raw) {
  let v = String(raw || "").trim();
  if (!v) return false;
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(v)) v = "https://" + v;
  try {
    const parsed = new URL(v);
    return parsed.protocol === "http:" && !isLoopbackHost(parsed.hostname);
  } catch { return false; }
}
function isInsecureUrl(raw) { return needsHttpAck(raw); }
// Flag hanya menyala untuk layanan http non-loopback yang
// pengakuannya memang tersimpan di data layanan.
function httpAckFor(s) {
  return !!(s && s.httpAck === true && needsHttpAck(s.url));
}
function isHttpAckRequired(err) {
  return String(err && err.message ? err.message : err || "").startsWith("HTTP_ACK_REQUIRED");
}
// Satu pintu untuk tiga perintah buka layanan (switch_service,
// start_service_hidden, split_set_companion). Mengembalikan
// true bila layanan dibuka, false bila pengguna menolak
// konfirmasi http (layanan tetap tersimpan, tidak dibuka).
// Penolakan lain dilempar ke pemanggil seperti sebelumnya.
async function invokeServiceOpen(command, s) {
  try {
    await invoke(command, { id: s.id, url: s.url, httpAck: httpAckFor(s) });
    return true;
  } catch (err) {
    if (!isHttpAckRequired(err)) throw err;
    // Layar terkunci tidak bisa menampilkan dialog. Layanan
    // tidak dimulai sekarang; konfirmasi muncul saat layanan
    // dibuka manual sesudah kunci terbuka.
    if (appLocked) return false;
    return await new Promise((resolve, reject) => {
      openConfirm({
        title: "Koneksi tidak aman",
        body: "Layanan \"" + s.name + "\" memakai http://, bukan https://, jadi data yang dikirim bisa disadap di jaringan. Sodium sekarang meminta persetujuan ini sekali untuk tiap layanan http karena pembaruan keamanan. Bila kamu menolak, layanan tetap tersimpan tapi tidak dibuka. Lanjutkan hanya bila kamu percaya jaringan ini.",
        okLabel: "Tetap buka",
        onOk: async () => {
          s.httpAck = true;
          store.save(services);
          try {
            await invoke(command, { id: s.id, url: s.url, httpAck: true });
            resolve(true);
          } catch (retryErr) { reject(retryErr); }
        },
        onCancel: () => resolve(false),
      });
    });
  }
}
// A service already using this URL (normalised key), if any —
// except the service being edited. A duplicate is a warning,
// not a hard error: a second account on the same service
// legitimately shares its URL (see duplicateService).
function serviceUrlInUse(key, exceptId) {
  for (const s of services) {
    if (exceptId && s.id === exceptId) continue;
    try { if (new URL(s.url).href === key) return s; } catch { /* stored URL predates validation */ }
  }
  return null;
}

// A service's group name (free text set in the Kelola panel);
// "" means ungrouped. Groups only affect sidebar separators,
// the quick switcher captions and "Mulai kelompok".
function groupOf(s) {
  return (s && s.group ? String(s.group) : "").trim();
}

// A service's notification permission mode: "allow" (also when
// the field is absent), "default" (leave the request to WebView2)
// or "deny". The answer itself is given by Rust's permission
// handler on the service webview, so the mode is mirrored there
// with set_service_notif — at startup for every service, and
// whenever the edit dialog saves.
function notifModeOf(s) {
  return s && (s.notif === "default" || s.notif === "deny") ? s.notif : "allow";
}
function pushNotifPolicy(s) {
  invoke("set_service_notif", { id: s.id, mode: notifModeOf(s) }).catch(() => {});
}

// A service's microphone/camera permission mode (v0.8.8): one
// shared mode for both kinds, stored and mirrored exactly like
// the notification mode — Rust's permission handler on the
// service webview answers both kinds from it via set_service_media.
function mediaModeOf(s) {
  return s && (s.media === "default" || s.media === "deny") ? s.media : "allow";
}
function pushMediaPolicy(s) {
  invoke("set_service_media", { id: s.id, mode: mediaModeOf(s) }).catch(() => {});
}

// ------------------------------------------------------------------
// Mode Senyap (v0.13.0): one global quiet switch over every
// service. The model lives here in the UI — a manual silence
// (a duration, Slack-style: 30 mnt / 1 jam / 2 jam / sampai
// besok pagi 07.00 / sampai dimatikan) OR the Jadwal Tenang,
// one recurring window (start–end, may cross midnight, with
// a day selection); effective = manual OR schedule. Only the
// effective bool travels to Rust (set_global_mute), whose
// permission handler answers Deny to every notification
// request while it is on — ahead of, and without touching,
// the per-service policies. The bridge recorder is NOT
// involved: the notification panel keeps recording during
// silence, so nothing is lost; only the toasts are held and
// the badges hidden (see the gates in renderInboxBadge,
// updateBadge and render). State persists as one JSON value
// (a CFG_KEYS entry, so it rides config.json and exports);
// a timed manual silence is stored as its end timestamp, so
// it survives a restart and is simply re-evaluated on boot.
const MUTE_DEFAULTS = { manualUntil: 0, manualOn: false, schedOn: false, schedStart: "22:00", schedEnd: "07:00", schedDays: "everyday", schedCustom: [1, 2, 3, 4, 5] };
let muteCfg = loadMuteCfg();
let muteEff = computeMute(new Date());
let mutePushed = null; // last effective bool sent to Rust; null = never
// App lock (v0.15.0): while the app is locked, this hold forces
// the effective mute on (toasts silenced) WITHOUT touching the
// manual/schedule model — clearing it on unlock restores the
// exact previous state through the normal evaluation below.
let lockMuteHold = false;

function loadMuteCfg() {
  let c = {};
  try { c = JSON.parse(localStorage.getItem("sodium.mute") || "{}"); } catch { c = {}; }
  const out = { ...MUTE_DEFAULTS };
  if (c && typeof c === "object") {
    if (typeof c.manualUntil === "number" && c.manualUntil > 0) out.manualUntil = c.manualUntil;
    if (typeof c.manualOn === "boolean") out.manualOn = c.manualOn;
    if (typeof c.schedOn === "boolean") out.schedOn = c.schedOn;
    if (/^\d{2}:\d{2}$/.test(c.schedStart || "")) out.schedStart = c.schedStart;
    if (/^\d{2}:\d{2}$/.test(c.schedEnd || "")) out.schedEnd = c.schedEnd;
    if (["everyday", "weekdays", "weekend", "custom"].includes(c.schedDays)) out.schedDays = c.schedDays;
    if (Array.isArray(c.schedCustom)) out.schedCustom = c.schedCustom.filter(d => Number.isInteger(d) && d >= 0 && d <= 6);
  }
  return out;
}
function saveMuteCfg() {
  localStorage.setItem("sodium.mute", JSON.stringify(muteCfg));
  scheduleConfigSave();
}

function muteDayMatches(day) {
  if (muteCfg.schedDays === "everyday") return true;
  if (muteCfg.schedDays === "weekdays") return day >= 1 && day <= 5;
  if (muteCfg.schedDays === "weekend") return day === 0 || day === 6;
  return muteCfg.schedCustom.includes(day);
}
// The schedule window that STARTS on a given local date:
// end <= start means it runs past midnight into the next
// day; start == end is read as a full 24 hours.
function muteSchedWindowAt(now) {
  const [sh, sm] = muteCfg.schedStart.split(":").map(Number);
  const [eh, em] = muteCfg.schedEnd.split(":").map(Number);
  let durMin = ((eh * 60 + em) - (sh * 60 + sm)) % 1440;
  if (durMin <= 0) durMin += 1440;
  for (const back of [0, 1]) {
    const start = new Date(now.getFullYear(), now.getMonth(), now.getDate() - back, sh, sm, 0, 0);
    if (!muteDayMatches(start.getDay())) continue;
    const endAt = start.getTime() + durMin * 60000;
    if (now.getTime() >= start.getTime() && now.getTime() < endAt) return { active: true, endAt };
  }
  return { active: false, endAt: 0 };
}
function computeMute(now) {
  const manual = muteCfg.manualOn || muteCfg.manualUntil > now.getTime();
  const sched = muteCfg.schedOn ? muteSchedWindowAt(now) : { active: false, endAt: 0 };
  return {
    on: manual || sched.active,
    manual,
    manualEnd: muteCfg.manualOn ? 0 : muteCfg.manualUntil, // 0 = sampai dimatikan
    sched: sched.active,
    schedEndAt: sched.endAt,
  };
}
function muteOnNow() { return !!(muteEff && muteEff.on); }

function fmtClock(ms) {
  return window.SodiumI18n.formatClock(ms);
}
function muteDaysLabel() {
  if (muteCfg.schedDays === "everyday") return t("quiet.everyDay");
  if (muteCfg.schedDays === "weekdays") return t("quiet.weekdays");
  if (muteCfg.schedDays === "weekend") return t("quiet.weekend");
  return t("quiet.chosenDays");
}
function muteStatusText() {
  if (muteEff.manual) return muteEff.manualEnd ? t("quiet.untilStatus", { time: fmtClock(muteEff.manualEnd) }) : t("quiet.untilOffStatus");
  if (muteEff.sched) return t("quiet.scheduleActiveStatus", { start: window.SodiumI18n.formatTimeString(muteCfg.schedStart), end: window.SodiumI18n.formatTimeString(muteCfg.schedEnd) });
  if (muteCfg.schedOn) return t("quiet.scheduleOffStatus", { start: window.SodiumI18n.formatTimeString(muteCfg.schedStart), end: window.SodiumI18n.formatTimeString(muteCfg.schedEnd), days: muteDaysLabel() });
  return t("common.off");
}

// Recompute the effective state, push the bool to Rust when
// it flips, and repaint the chrome that shows it (moon
// button, status line, badges). Called at startup (via
// resyncMute), on every settings change, and on the 30 s
// tick, so a schedule boundary or an expiring duration is
// picked up while the app runs.
function evaluateMute() {
  const was = muteEff ? muteEff.on : false;
  muteEff = computeMute(new Date());
  if (lockMuteHold) muteEff = { ...muteEff, on: true };
  if (mutePushed !== muteEff.on) {
    mutePushed = muteEff.on;
    invoke("set_global_mute", { muted: muteEff.on }).catch(() => {});
  }
  paintMuteChrome(muteEff.on !== was);
}
function paintMuteChrome(stateFlipped) {
  const btn = el("muteBtn");
  btn.classList.toggle("on", muteEff.on);
  btn.setAttribute("aria-pressed", muteEff.on ? "true" : "false");
  btn.title = muteEff.on ? t("quiet.title") + " — " + muteStatusText() : t("quiet.title");
  btn.setAttribute("aria-label", btn.title);
  el("muteStatus").textContent = muteStatusText();
  // S9 (v0.17.2): the pill gets its own active variant, so the
  // state is visible at a glance instead of only in the text.
  el("muteStatus").classList.toggle("on", muteEff.on);
  if (stateFlipped) {
    // Badges appear/disappear with the state: the inbox
    // badge repaints itself, the sidebar tiles need a render.
    renderInboxBadge(false);
    render();
    // Isi notifikasi ikut tersembunyi selama Senyap.
    if (muteEff.on) closeInboxPeek(false);
    if (!inboxPanel.hidden) renderInbox();
  }
}
// After config.json or an import replaced the stored
// settings wholesale: reload the model and force a fresh
// push, exactly like the other Rust-side settings.
function resyncMute() {
  muteCfg = loadMuteCfg();
  mutePushed = null;
  evaluateMute();
  paintMuteSettings();
}

function muteNextMorning() {
  const n = new Date();
  const t = new Date(n.getFullYear(), n.getMonth(), n.getDate(), 7, 0, 0, 0);
  if (t.getTime() <= n.getTime()) t.setDate(t.getDate() + 1);
  return t.getTime();
}
// Start (or replace) the manual silence from a duration key:
// "30" | "60" | "120" | "morning" | "on".
function startManualMute(key) {
  if (key === "on") { muteCfg.manualOn = true; muteCfg.manualUntil = 0; }
  else if (key === "morning") { muteCfg.manualOn = false; muteCfg.manualUntil = muteNextMorning(); }
  else {
    const mins = parseInt(key, 10);
    if (!mins) return;
    muteCfg.manualOn = false;
    muteCfg.manualUntil = Date.now() + mins * 60000;
  }
  saveMuteCfg();
  evaluateMute();
  paintMuteSettings();
}
function endManualMute() {
  muteCfg.manualOn = false;
  muteCfg.manualUntil = 0;
  saveMuteCfg();
  evaluateMute();
  paintMuteSettings();
}

// Persistent, ordered list of group names (v0.8.8). Before this,
// a group existed only while a service used it: empty groups were
// invisible everywhere and vanished when their last service moved
// out. The list keeps empty groups alive so Kelola can show them
// (with a drop slot); the sidebar still derives its separators
// from the services themselves, so empty groups render nothing
// there. Names compare case-insensitively everywhere here: the
// list never holds two names that differ only by case.
let groups = [];
function sameGroupName(a, b) {
  return String(a || "").trim().toLowerCase() === String(b || "").trim().toLowerCase();
}
function canonicalGroup(name) {
  const hit = groups.find(g => sameGroupName(g, name));
  return hit || String(name || "").trim();
}
// Group names are always stored ALL CAPS (keputusan Agung,
// 6 Des 2026, dikoreksi 6 Des 14:17): whatever the user types,
// "muse" becomes "MUSE" and "kerja keras" becomes "KERJA KERAS".
// Koreksi atas Title Case 6 Des 08:45 (salah tafsir "kapital").
// One helper for every entry point, so no path can store a
// differently-cased name.
function normalizeGroupName(name) {
  return String(name || "").trim().replace(/\s+/g, " ").toUpperCase();
}
// Live uppercasing for a group-name input (v0.17.1): the letter
// becomes capital as it is typed, caret position preserved.
function upperGroupInput(input) {
  const start = input.selectionStart, end = input.selectionEnd;
  input.value = input.value.toUpperCase();
  input.setSelectionRange(start, end);
}
// The groups in display order: non-empty groups in
// first-appearance order in the services array (canonical
// spelling), then empty groups in `groups` order. Drives the
// move up/down menu states and the neighbours a move uses.
function orderedGroupNames() {
  const out = [];
  const push = (name) => { if (name && !out.some(x => sameGroupName(x, name))) out.push(canonicalGroup(name)); };
  for (const s of services) push(groupOf(s));
  for (const g of groups) if (groupIsEmpty(g)) push(g);
  return out;
}
function groupIsEmpty(name) {
  return !services.some(s => sameGroupName(groupOf(s), name));
}
function saveGroups() {
  storageSet("sodium.groups", JSON.stringify(groups));
  scheduleConfigSave();
}
function loadGroups() {
  let stored = [];
  try { stored = JSON.parse(localStorage.getItem("sodium.groups") || "[]"); } catch { stored = []; }
  if (!Array.isArray(stored)) stored = [];
  groups = [];
  for (const g of stored) {
    const name = normalizeGroupName(g);
    if (name && !groups.some(x => sameGroupName(x, name))) groups.push(name);
  }
  // Migration / union: every group a service uses joins the list,
  // in first-appearance order, so the list always covers the
  // derived groups too. Old lowercase names (stored before the
  // title-case rule) are normalised here and on the services
  // themselves, so a reload capitalises them everywhere.
  let changed = JSON.stringify(groups) !== JSON.stringify(stored);
  let servicesChanged = false;
  for (const s of services) {
    const g = groupOf(s);
    if (!g) continue;
    const norm = normalizeGroupName(g);
    if (norm !== g) { s.group = norm; servicesChanged = true; }
    if (!groups.some(x => sameGroupName(x, norm))) { groups.push(norm); changed = true; }
  }
  if (changed) saveGroups();
  if (servicesChanged) store.save(services);
}
loadGroups();

// ------------------------------------------------------------------
// Split view (v0.9.0): two services side by side — the main
// (left) pane, which the sidebar / reload / bell keep
// controlling exactly as before, and a companion (right) pane.
// v0.9.1 adds the companion header strip (name + Ganti /
// Tutup) over the right pane and replace-picking: Ganti
// re-opens the picker there while Rust parks the companion.
// Rust owns the native layout (bounds, the double gate, the
// cursor-polled divider drag); this side owns the choices: the
// ratio and the companion id are persisted here (localStorage +
// config.json mirror), and the mode itself is restored at
// startup only when the gate passes at that moment.
//
// The geometry constants mirror the Rust layout (DIVIDER_W /
// MIN_PANE_W in lib.rs) so the divider strip and the companion
// picker land exactly on the boundary Rust computes.
const SPLIT_DIVIDER_W = 6;
const SPLIT_MIN_PANE = 400;
let splitGateOk = false;
let splitRatio = 0.5;
let companionId = null;
// Replace-picking (v0.9.1): true while the picker is open in
// the right pane to CHANGE an existing companion. The current
// companion stays chosen (and persisted) the whole time; Rust
// parks its webview behind the picker (split_set_picking), so
// Batal / Esc brings the exact same view back, and picking
// another service simply replaces it.
let splitPicking = false;
// What the companion header strip last painted (companion id
// + name), so layoutSplitChrome only rebuilds its icon when
// the companion actually changed; render() clears it so
// renames and icon edits repaint too.
let barRenderedKey = null;
// Drawer state machine (v0.19.0). The notification and
// downloads drawers used to be ordinary exclusive panels;
// pinning the notification panel breaks that assumption, so
// the drawer now has its own small state machine, separate
// from the modal panels (see the panel machinery below):
//   closed            no drawer
//   inbox             temporary notification drawer
//   inboxPinned       pinned notification panel
//   downloads         temporary downloads drawer
//   downloadsOverPin  downloads swapped over the pinned panel
// inboxPinnedPref is the persisted preference
// (sodium.inboxPinned, in CFG_KEYS so it survives export /
// import); drawerState is what is on screen right now. The
// two differ while the pin is suspended: below a 1100px
// window (an HTML panel cannot float over a native service
// webview, and pushing the service that narrow helps nobody),
// under a modal panel, or while the app is locked. Declared
// here, before the split geometry that reads the strip.
const INBOX_PIN_MIN_W = 1100;
let inboxPinnedPref = localStorage.getItem("sodium.inboxPinned") === "1";
let drawerState = "closed";
let drawerReturn = null; // "inbox" | "inboxPinned": confirm return
let drawerHiddenByModal = false;
let drawerClosing = false; // exit beat running, strip still taken
let drawerLocked = false; // mirrors appLocked for the strip test
let drawerBootReady = false;
// Whether the drawer strip is physically taken right now.
// This is the GEOMETRY question the split chrome, the crash
// panel, the load bars and the Rust drawer flag all ask, so
// a modal suspending the pinned panel does NOT free the
// strip (v0.19.2): the panes park at their final size with
// the strip still taken, and closing the modal moves them
// back without a resize. Whether the HTML panel itself is
// on screen is drawerVisible() below. The lock screen and
// the narrow-window pin suspension still free the strip.
function drawerStripOccupied() {
  return (drawerState !== "closed" || drawerClosing) &&
    !drawerLocked &&
    !(inboxPinnedPref && window.innerWidth < INBOX_PIN_MIN_W);
}
const RIGHT_RAIL_W = 52;
// Panel geser: satu lebar strip bersama untuk notifikasi dan
// unduhan, terakhir diubah diikuti keduanya. Maksimal 360
// (ukuran sebelum fitur ini, panel melayang 340), minimal 280
// supaya tombol dan teks panel tetap utuh.
const DRAWER_W_MIN = 280;
const DRAWER_W_MAX = 360;
function normalizeDrawerWidth(raw) {
  const w = parseFloat(raw);
  if (!Number.isFinite(w)) return DRAWER_W_MAX;
  return Math.min(DRAWER_W_MAX, Math.max(DRAWER_W_MIN, Math.round(w)));
}
let drawerWidthPref = normalizeDrawerWidth(localStorage.getItem("sodium.drawerWidth"));
function drawerWidthPx() {
  return drawerStripOccupied()
    ? Math.min(drawerWidthPref, Math.max(0, window.innerWidth - railWidthFor() - RIGHT_RAIL_W - 32))
    : 0;
}
function paintDrawerWidth() {
  document.documentElement.style.setProperty("--drawer-w", drawerWidthPref + "px");
  for (const h of document.querySelectorAll(".drawerResize")) {
    h.setAttribute("aria-valuenow", String(drawerWidthPref));
  }
}
function applyDrawerWidth(w, opts) {
  const o = opts || {};
  drawerWidthPref = normalizeDrawerWidth(w);
  paintDrawerWidth();
  if (o.push !== false) invoke("set_drawer_width", { width: drawerWidthPref }).catch(() => {});
  if (o.persist) {
    localStorage.setItem("sodium.drawerWidth", String(drawerWidthPref));
    scheduleConfigSave();
  }
  layoutSplitChrome();
  paintCrashPanel();
  paintLoadBars();
}
// Sesudah config.json, impor, atau rollback mengganti
// localStorage: baca ulang lebar tersimpan dan dorong ke Rust.
function applyDrawerWidthPref() {
  applyDrawerWidth(localStorage.getItem("sodium.drawerWidth"), {});
}
function reloadSplitPrefs() {
  const r = parseFloat(localStorage.getItem("sodium.splitRatio") || "0.5");
  splitRatio = Number.isFinite(r) && r > 0 && r < 1 ? r : 0.5;
  companionId = localStorage.getItem("sodium.splitCompanion") || null;
}
reloadSplitPrefs();
function saveSplitPrefs() {
  localStorage.setItem("sodium.splitRatio", String(splitRatio));
  if (companionId) localStorage.setItem("sodium.splitCompanion", companionId);
  else localStorage.removeItem("sodium.splitCompanion");
  // The mode itself is persisted too (v0.15.1): before this,
  // only the ratio and the companion CHOICE were stored, and
  // boot restore treated a stored choice as "split was on" —
  // so split always came back at startup even when the user
  // had explicitly turned it off before quitting. Only the
  // user-driven paths (enterSplit / exitSplit) write this
  // flag; a gate collapse mirrors splitOn in memory but must
  // not rewrite the stored preference.
  localStorage.setItem("sodium.splitOn", splitOn ? "1" : "0");
  scheduleConfigSave();
}
// The main pane's width in logical px for the current window,
// clamped exactly like the Rust layout clamps it. An occupied
// drawer strip (v0.19.0) comes off the content width first,
// mirroring split_pane_widths in lib.rs, so both panes shrink
// beside a pinned panel instead of the companion parking.
function splitMainW() {
  const avail = Math.max(0, window.innerWidth - railWidthFor() - RIGHT_RAIL_W - drawerWidthPx() - SPLIT_DIVIDER_W);
  if (avail <= 0) return 0;
  const minMain = Math.min(SPLIT_MIN_PANE, avail / 2);
  return Math.min(Math.max(avail * splitRatio, minMain), avail - minMain);
}
function refreshSplitBtn() {
  const btn = el("splitBtn");
  btn.hidden = !splitGateOk;
  btn.classList.toggle("on", splitOn);
  btn.setAttribute("aria-pressed", splitOn ? "true" : "false");
  btn.title = splitOn ? "Matikan tampilan split" : "Tampilan split (dua layanan berdampingan)";
}
// Position the divider strip, the companion picker and the
// companion header strip over the content area. Called on
// every split state change and on window resize; cheap style
// writes only, no layout reads.
function layoutSplitChrome() {
  const div = el("splitDivider");
  const picker = el("splitPicker");
  const bar = el("companionBar");
  if (!splitOn) { div.hidden = true; picker.hidden = true; bar.hidden = true; paintLoadBars(); return; }
  const mainW = splitMainW();
  div.hidden = false;
  div.style.left = (railWidthFor() + mainW) + "px";
  const avail = Math.max(1, window.innerWidth - railWidthFor() - RIGHT_RAIL_W - drawerWidthPx() - SPLIT_DIVIDER_W);
  div.setAttribute("aria-valuenow", String(Math.round(mainW / avail * 100)));
  const rightLeft = railWidthFor() + mainW + SPLIT_DIVIDER_W;
  // The companion strip and picker end where the drawer strip
  // begins (v0.19.0); their CSS right:0 would otherwise slide
  // the Ganti/Tutup buttons under a pinned panel.
  bar.style.right = (RIGHT_RAIL_W + drawerWidthPx()) + "px";
  picker.style.right = (RIGHT_RAIL_W + drawerWidthPx()) + "px";
  if (companionId && !splitPicking) {
    // Companion on display: its header strip owns the top of
    // the right pane (Rust shrinks the webview by the same
    // 32px to make room), the picker hides.
    picker.hidden = true;
    bar.hidden = false;
    bar.style.left = rightLeft + "px";
    const s = services.find(x => x.id === companionId);
    const key = companionId + "|" + (s ? s.name : "");
    if (barRenderedKey !== key) { barRenderedKey = key; renderCompanionBar(); }
  } else {
    // No companion yet, or re-picking one: the picker fills
    // the right pane and the strip hides. The Batal footer
    // and the hint text only make sense in replace mode.
    bar.hidden = true;
    picker.hidden = false;
    picker.style.left = rightLeft + "px";
    el("splitPickerFoot").hidden = !splitPicking;
    el("splitPickerHint").textContent = splitPicking
      ? "Pilih layanan lain untuk mengganti pendamping di panel kanan. Batal (atau tombol Esc) menampilkan lagi pendamping yang sekarang."
      : "Layanan ini tampil di panel kanan, berdampingan dengan layanan utama. Matikan tampilan split dari tombol split di bar atas untuk menutup pemilih ini.";
  }
}
// Paint the companion header strip: the companion service's
// small icon and name (same icon-building pattern as the
// picker tiles). Called by layoutSplitChrome only when the
// companion or its name changed.
function renderCompanionBar() {
  const s = services.find(x => x.id === companionId);
  const ic = el("companionIcon");
  ic.innerHTML = "";
  ic.style.background = "";
  el("companionName").textContent = s ? s.name + " \u00b7 " + t("split.companionLabel") + " 2" : "";
  if (!s) return;
  if (s.img) {
    const im = document.createElement("img");
    im.className = "svcImg"; im.src = s.img; im.alt = "";
    const f = imgFilter(s); if (f) im.style.filter = f;
    im.onerror = () => { im.replaceWith(iconVisual(s, 13)); if (s.color) ic.style.background = s.color; };
    ic.appendChild(im);
  } else {
    if (s.color) ic.style.background = s.color;
    ic.appendChild(iconVisual(s, 13));
  }
}
function renderSplitPicker() {
  const grid = el("splitGrid");
  if (!grid) return;
  grid.innerHTML = "";
  for (const s of services) {
    if (s.id === activeId || disabled.has(s.id)) continue;
    const t = document.createElement("button");
    t.type = "button";
    t.className = "tile";
    t.title = "Jadikan " + s.name + " pendamping di panel kanan";
    const ic = document.createElement("span");
    ic.className = "tileIcon";
    if (s.img) {
      const im = document.createElement("img");
      im.className = "svcImg"; im.src = s.img; im.alt = "";
      const f = imgFilter(s); if (f) im.style.filter = f;
      im.onerror = () => { im.replaceWith(iconVisual(s, 28)); if (s.color) ic.style.background = s.color; };
      ic.appendChild(im);
    } else {
      if (s.color) ic.style.background = s.color;
      ic.appendChild(iconVisual(s, 28));
    }
    const nm = document.createElement("span");
    nm.className = "tileName"; nm.textContent = s.name;
    t.append(ic, nm);
    t.addEventListener("click", () => {
      // In replace mode, picking the service that already is
      // the companion changes nothing: it is the Batal path.
      if (splitPicking && s.id === companionId) { cancelSplitPick(); return; }
      setCompanion(s);
    });
    grid.appendChild(t);
  }
  if (!grid.children.length) {
    const d = document.createElement("div");
    d.className = "pickerEmpty";
    d.textContent = "Tidak ada layanan lain yang bisa jadi pendamping. Tambah layanan dulu lewat tombol + di sidebar.";
    grid.appendChild(d);
  }
}
async function enterSplit(restoreCompanion = true) {
  if (!activeId || !splitGateOk || splitOn) return;
  splitOn = true;
  applySidebarMode(true);
  splitPicking = false;
  saveSplitPrefs();
  refreshSplitBtn();
  try { await invoke("split_enter", { ratio: splitRatio }); } catch { layoutTimeoutToast(); return; }
  if (restoreCompanion && companionId) {
    const comp = services.find(s => s.id === companionId);
    if (comp && comp.id !== activeId && !disabled.has(comp.id)) {
      await setCompanion(comp);
    } else {
      companionId = null;
      saveSplitPrefs();
    }
  }
  layoutSplitChrome();
  if (!companionId) renderSplitPicker();
}
async function exitSplit() {
  if (!splitOn) return;
  splitOn = false;
  applySidebarMode(true);
  splitPicking = false;
  saveSplitPrefs();
  refreshSplitBtn();
  layoutSplitChrome();
  try { await invoke("split_exit"); } catch { layoutTimeoutToast(); }
}
// Pick a companion: its webview is created through the same
// path as a normal switch (own zoom pushed first, profile and
// permission handlers from Rust's create path), so the
// first-open permission ask (v0.8.8) fires for it too.
async function setCompanionNow(s) {
  // A choice ends any replace pick in progress (Rust's
  // split_set_companion resets its picking flag too): the old
  // companion is hidden by the layout, never closed, and the
  // new one takes the right pane under its header strip.
  splitPicking = false;
  companionId = s.id;
  saveSplitPrefs();
  let opened = false;
  try {
    await invoke("set_service_zoom", { id: s.id, scale: zoomFor(s.id) });
    opened = await invokeServiceOpen("split_set_companion", s);
    if (!opened) showToast("Layanan \"" + s.name + "\" tidak dibuka karena koneksi http belum disetujui. Layanan tetap tersimpan.");
  } catch (err) {
    // Layout pendamping belum terbukti: antrean menandai
    // gagal dan tombol coba lagi mengulang companion yang
    // sama. Fokus dan dialog izin tidak dibuka.
    if (isLayoutTimeout(err)) layoutTimeoutToast();
  }
  layoutSplitChrome();
  if (opened && !s.permAsked) openPermDialog(s);
  return opened;
}
function setCompanion(s) {
  if (disabled.has(s.id)) return Promise.resolve(false);
  return enqueueService(s, "companion");
}
async function clearCompanion() {
  splitPicking = false;
  companionId = null;
  saveSplitPrefs();
  try { await invoke("split_set_companion", { id: null, url: null, httpAck: false }); } catch { layoutTimeoutToast(); }
  layoutSplitChrome();
  if (splitOn) renderSplitPicker();
}
// "Ganti" on the companion header strip (v0.9.1): re-open the
// picker in the right pane to choose a different companion.
// The current companion is PARKED by Rust (split_set_picking),
// never closed, so cancelling brings the exact same view
// back; choosing another service replaces it via setCompanion.
async function startReplacePick() {
  if (!splitOn || !companionId || splitPicking) return;
  splitPicking = true;
  renderSplitPicker();
  layoutSplitChrome();
  try { await invoke("split_set_picking", { picking: true }); } catch { /* companion stays shown */ }
}
// Batal / Esc in replace mode: close the picker and show the
// same companion again under its strip.
async function cancelSplitPick() {
  if (!splitPicking) return;
  splitPicking = false;
  layoutSplitChrome();
  try { await invoke("split_set_picking", { picking: false }); } catch { /* already restored */ }
}

// Top-bar bell (v0.8.5): a second door to the same per-service
// notification setting as the edit dialog. The icon mirrors the
// ACTIVE service's effective mode — plain bell for "allow", a
// dimmed bell for "default", a slashed bell for "deny" — and the
// click opens the small anchored menu (notifMenu) with the three
// choices. refreshNotifBtn() runs at the end of every render(),
// which covers service switches, edit-dialog saves, deletion /
// disabling of the active service, config import and startup.
const NOTIF_LABELS = { allow: "Diizinkan", default: "Ikuti bawaan", deny: "Ditolak" };
function bellSvg(mode) {
  const slash = mode === "deny" ? '<path d="M4.5 4.5l15 15"/>' : "";
  return '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6 16v-5a6 6 0 1 1 12 0v5l1.5 3h-15L6 16z"/><path d="M10.3 21a1.9 1.9 0 0 0 3.4 0"/>' + slash + "</svg>";
}
function refreshNotifBtn() {
  const btn = el("notifBtn");
  const s = services.find(x => x.id === activeId);
  if (!s) { btn.hidden = true; return; }
  const mode = notifModeOf(s);
  btn.hidden = false;
  btn.innerHTML = bellSvg(mode);
  btn.classList.toggle("notifDim", mode === "default");
  btn.title = "Notifikasi: " + NOTIF_LABELS[mode] + " — klik untuk mengubah";
}

// One-time migrations for services stored by older versions: adopt
// the catalog colour when missing, adopt the real brand logo (or the
// catalog glyph) when the service's URL matches a catalog entry and
// the user has not customised the icon, and — since v0.8.0 dropped
// emoji icons — turn a stored emoji icon on a brand-less service
// into the name's initials (brand services render their logo anyway
// and are left untouched).
(function migrate() {
  let changed = false;
  for (const s of services) {
    const cat = CATALOG.find(c => hostOf(c.url) === hostOf(s.url));
    if (cat && !s.color) { s.color = cat.color; changed = true; }
    if (cat && cat.slug && !s.brand && !s.img && !s.glyph) { s.brand = cat.slug; changed = true; }
    if (cat && cat.glyph && !s.brand && !s.img && !s.glyph) { s.glyph = cat.glyph; changed = true; }
    if (!s.brand && s.icon && /[^\x00-\x7F]/.test(s.icon)) { s.icon = s.name.slice(0, 2); changed = true; }
  }
  if (changed) store.save(services);
})();

// Panels (service picker / right-click menu / icon changer)
//
// Service webviews are NATIVE controls layered on top of this UI webview,
// so any panel rendered here would sit *behind* e.g. the WhatsApp webview
// and look like the button does nothing. While a panel is open we ask Rust
// to hide the service webviews (hide, not destroy: sessions stay alive).
const pickerPanel = el("pickerPanel");
const ctxPanel = el("ctxPanel");
const editPanel = el("editPanel");
const confirmPanel = el("confirmPanel");
const settingsPanel = el("settingsPanel");
const dlPanel = el("dlPanel");
const inboxPanel = el("inboxPanel");
// The inbox drawer's ⋯ menu is NOT in allPanels on purpose:
// like the Kelola group menu, it opens over its (already open)
// parent panel and is shown / hidden by hand (hideInboxMenu),
// so the panel machinery never tears the drawer down under it.
const inboxMenu = el("inboxMenu");
// Same for the downloads drawer's ⋯ menu (v0.14.0).
const dlMenu = el("dlMenu");
const updatePanel = el("updatePanel");
const quickPanel = el("quickPanel");
const groupPanel = el("groupPanel");
const notifMenu = el("notifMenu");
const muteMenu = el("muteMenu");
const permPanel = el("permPanel");
const groupNamePanel = el("groupNamePanel");
// The Kelola group context menu is NOT in allPanels on purpose:
// it opens over the (already open) Kelola panel and is shown /
// hidden by hand (see openGroupMenu), so the panel machinery
// never tears Kelola down underneath it.
const groupMenu = el("groupMenu");
const parkedPanel = el("parkedPanel");
const splitSwapPanel = el("splitSwapPanel");
// Modal panels only (v0.19.0): the two drawers left this list
// when the notification panel learned to pin — a pinned panel
// coexists with the services and is suspended under modals
// instead of being closed by them. The drawer state machine
// below owns dlPanel / inboxPanel; openPanel / closePanels
// own everything in this list.
const allPanels = [pickerPanel, ctxPanel, editPanel, confirmPanel, settingsPanel, updatePanel, quickPanel, groupPanel, notifMenu, muteMenu, permPanel, groupNamePanel, parkedPanel, splitSwapPanel];
let ctxService = null;

let lastFocus = null;
// Panels leave through a short exit beat (v0.8.6): closePanels()
// marks the open panel .closing for ~110ms before [hidden] lands,
// so exits are faster than entrances instead of an instant vanish.
// panelSeq invalidates a pending close whenever a newer open or
// close takes over mid-beat, so the timeout can never hide a panel
// that was just (re)opened.
let panelSeq = 0;
// True while a modal owns the screen (v0.19.2): the drawer
// strip flag sent to Rust is frozen for the whole modal, so
// geometry cannot change under the parked panes. A strip
// change the modal itself caused (a temporary drawer it
// closed) is synced on close, while the panes are still
// parked, before they move back.
let modalOpen = false;
async function openPanel(panel) {
  // App lock (v0.15.0): while locked, NO panel may open — not
  // Settings, not the drawers, not the update prompt (it is
  // deferred until unlock). closePanels stays usable: locking
  // itself closes whatever is open.
  if (appLocked || bootGatePending) return false;
  // A confirm dialog with a waiting caller (the http ack
  // dialog) that another panel takes over counts as refused,
  // so the caller never waits forever.
  if (panel !== confirmPanel && !confirmPanel.hidden && confirmCancelAction) {
    const pendingCancel = confirmCancelAction;
    confirmCancelAction = null;
    confirmAction = null;
    pendingCancel();
  }
  // The first-open permission dialog saves on ANY way out
  // (v0.8.8): if another panel takes over while it is up, its
  // current choices land first. savePermChoices is defined with
  // the dialog further down; it no-ops when no dialog is pending.
  if (panel !== permPanel) savePermChoices();
  hideGroupMenu();
  hideInboxMenu();
  hideDlMenu();
  panelSeq++;
  lastFocus = document.activeElement;
  for (const p of allPanels) { p.hidden = true; p.classList.remove("closing"); }
  // R32: every panel just hid, so both top-bar menus are closed.
  el("muteBtn").setAttribute("aria-expanded", "false");
  el("notifBtn").setAttribute("aria-expanded", "false");
  // Only the modal popups (picker / Kelola / right-click menu,
  // class "picker") get the dimmed backdrop.
  el("scrim").hidden = !panel.classList.contains("picker");
  // A modal suspends the drawer (v0.19.0): a temporary drawer
  // ends here as it always did, but a pinned notification
  // panel only hides and comes back when the modal closes.
  // Downloads over the pin collapse back to the pin first, so
  // what returns is the notifications, not the downloads.
  // The one exception is a confirm dialog opened FROM the
  // drawer (clear-all notifications): drawerReturn remembers
  // the drawer state to hand back on cancel.
  if (drawerState === "downloadsOverPin") drawerState = "inboxPinned";
  if (drawerState === "inboxPinned" || drawerReturn) {
    drawerHiddenByModal = true;
    paintDrawer();
  } else if (drawerState !== "closed") {
    // A temporary drawer ends under a modal (only the pin is
    // suspended), so its search word ends with it (v0.19.4).
    if (drawerState === "inbox") clearInboxSearch();
    drawerState = "closed";
    paintDrawer();
  }
  modalOpen = true;
  const seq = panelSeq;
  const stripOk = await syncDrawerStrip();
  // Kunci atau panel lain mengambil alih selama await:
  // batal, jangan parkir pane atau tampilkan panel di
  // atas layar kunci dan jangan curi fokus PIN.
  if (appLocked || seq !== panelSeq) return false;
  if (!stripOk) {
    // Strip drawer belum terbukti mendarat: panel tidak
    // tampil, modalOpen tetap true supaya closePanels
    // (Esc/klik luar/switch) atau klik ulang tombol yang
    // sama menjadi jalan coba lagi yang aman. Scrim dan
    // aria-expanded tidak mengklaim panel terbuka, fokus
    // tidak pindah dari tombol pemanggil.
    el("scrim").hidden = true;
    el("muteBtn").setAttribute("aria-expanded", "false");
    el("notifBtn").setAttribute("aria-expanded", "false");
    layoutTimeoutToast();
    return false;
  }
  // Park the panes shown off-screen at their final size
  // (v0.19.2), never hide: the old hide/show cycle painted
  // a black first frame and reflowed the page on close.
  // Waiter layout timeout = parkir belum terbukti:
  // panel tidak tampil dan fokus tidak pindah, karena
  // pane native masih bisa menutupi panel atau menerima
  // ketikan. modalOpen tetap true; klik ulang membuka
  // lagi dari awal, Esc menutup lewat unpark.
  try {
    await invoke("set_services_parked", { parked: true });
  } catch (err) {
    if (seq === panelSeq && !appLocked) {
      el("scrim").hidden = true;
      el("muteBtn").setAttribute("aria-expanded", "false");
      el("notifBtn").setAttribute("aria-expanded", "false");
      layoutTimeoutToast();
    }
    return false;
  }
  if (appLocked || seq !== panelSeq) return false;
  panel.hidden = false;
  paintLoadBars();
  const f = panel.querySelector("input:not([type='file']), button:not([disabled])");
  if (f) f.focus();
  return true;
}

async function closePanels() {
  // A confirm dialog with a waiting caller (the http ack
  // dialog) dismissed by a route other than its own buttons
  // (a service switch, locking the app) counts as refused.
  // The confirm buttons clear the callback before they call
  // closePanels themselves, so this only fires for the
  // implicit routes.
  if (!confirmPanel.hidden && confirmCancelAction) {
    const pendingCancel = confirmCancelAction;
    confirmCancelAction = null;
    confirmAction = null;
    confirmReturnTo = null;
    confirmFromManage = false;
    pendingCancel();
  }
  // Same save-on-any-exit rule as openPanel: Escape, outside
  // clicks and service switches all funnel through here.
  savePermChoices();
  hideGroupMenu();
  hideInboxMenu();
  hideDlMenu();
  // R32: the top-bar menus close through here too (Esc, outside
  // click, toggle-off).
  el("muteBtn").setAttribute("aria-expanded", "false");
  el("notifBtn").setAttribute("aria-expanded", "false");
  const open = allPanels.filter(p => !p.hidden);
  if (open.includes(settingsPanel)) el("manageFilter").value = "";
  const seq = ++panelSeq;
  if (open.length) {
    for (const p of open) p.classList.add("closing");
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    await new Promise(r => setTimeout(r, reduced ? 0 : 115));
    if (seq !== panelSeq) return false; // a newer open/close took over
    for (const p of open) { p.hidden = true; p.classList.remove("closing"); }
  }
  el("scrim").hidden = true;
  // The modal is gone: a suspended pinned panel (or a drawer
  // a confirm dialog promised to return to) comes back
  // (v0.19.0). drawerReturn only ever names a drawer state;
  // the confirm paths clear it when they take another route.
  const wasSuspended = drawerHiddenByModal;
  if (drawerReturn && drawerState === "closed") {
    drawerState = drawerReturn;
    drawerReturn = null;
  }
  drawerHiddenByModal = false;
  modalOpen = false;
  paintDrawer();
  // Sync any strip change the modal caused while the panes
  // are still parked, so a resize lands off-screen, then
  // move the panes back (v0.19.2). Strip atau unpark yang
  // timeout berarti pane belum terbukti kembali: modal
  // tetap dianggap terbuka, fokus tidak dikembalikan ke
  // layanan, dan closePanels berikutnya (Esc/klik luar/
  // switch) mengulang unpark yang sama.
  const stripOk = await syncDrawerStrip();
  if (!stripOk && !appLocked) {
    modalOpen = true;
    layoutTimeoutToast();
    return false;
  }
  if (wasSuspended) inboxBecameVisible();
  // While the app is locked (v0.15.0) the services stay hidden
  // no matter which close path ran — the lock screen owns the
  // window until unlockApp restores them, and locking clears
  // the modal park in Rust, so there is nothing to restore.
  if (!appLocked) {
    try {
      await invoke("set_services_parked", { parked: false });
    } catch (err) {
      modalOpen = true;
      layoutTimeoutToast();
      return false;
    }
  }
  paintLoadBars();
  // Fokus hanya kembali ke elemen yang masih terlihat,
  // tidak inert, dan shell tidak terkunci/boot: elemen di
  // panel yang gagal buka atau sudah hidden tidak dicuri.
  if (!appLocked && !bootGatePending && lastFocus && document.contains(lastFocus)
      && !lastFocus.closest("[hidden]") && !lastFocus.closest("[inert]")) lastFocus.focus();
  return true;
}

// ------------------------------------------------------------------
// Drawer state machine (v0.19.0): the notification panel can
// pin open beside the services; downloads stay temporary and
// swap over the pin. States and suspension rules are declared
// with the split geometry above. Every transition funnels
// through paintDrawer + syncDrawerStrip, so the HTML panel,
// the Rust drawer flag, the split chrome and the crash panel
// can never disagree about whether the strip is taken.
let drawerSeq = 0;
let drawerStripSent = false;
function drawerVisible() {
  // The HTML panel on screen: strip taken and not suspended
  // under a modal (v0.19.2). Watermark and paint logic ask
  // this; geometry asks drawerStripOccupied().
  return drawerStripOccupied() && !drawerHiddenByModal;
}
function paintDrawer() {
  const vis = drawerVisible();
  const showInbox = vis && (drawerState === "inbox" || drawerState === "inboxPinned");
  const showDl = vis && (drawerState === "downloads" || drawerState === "downloadsOverPin");
  if (!showInbox) { hideInboxMenu(); closeInboxPeek(false); }
  if (!showDl) hideDlMenu();
  inboxPanel.hidden = !showInbox;
  dlPanel.hidden = !showDl;
  const pinBtn = el("inboxPinBtn");
  pinBtn.classList.toggle("on", inboxPinnedPref);
  pinBtn.setAttribute("aria-pressed", inboxPinnedPref ? "true" : "false");
  pinBtn.title = inboxPinnedPref ? "Lepas pin panel notifikasi" : "Pin panel notifikasi";
  pinBtn.setAttribute("aria-label", pinBtn.title);
  el("inboxBtn").setAttribute("aria-expanded", showInbox ? "true" : "false");
  el("dlBtn").setAttribute("aria-expanded", showDl ? "true" : "false");
}
async function syncDrawerStrip() {
  const occupied = drawerStripOccupied();
  document.body.classList.toggle("drawerOccupied", occupied);
  // Frozen while a modal owns the screen (v0.19.2): the Rust
  // flag keeps the pre-modal geometry until closePanels
  // syncs the final state with the panes still parked.
  let ok = true;
  if (!modalOpen && occupied !== drawerStripSent) {
    try {
      await invoke("set_drawer_open", { open: occupied });
      drawerStripSent = occupied;
    } catch (err) {
      // Strip belum terbukti: drawerStripSent tidak maju,
      // jadi pemanggil berikutnya mengulang sync yang
      // sama. Pemanggil yang membuka panel/layanan wajib
      // berhenti, bukan lanjut di geometri lama.
      ok = false;
    }
  }
  layoutSplitChrome();
  paintCrashPanel();
  paintLoadBars();
  paintAliveMarkers();
  return ok;
}
// Pegangan geser panel: ada di kedua panel, satu lebar
// bersama. Rust satu-satunya pemilik drag: polling kursor
// native tetap jalan saat kursor menyeberangi webview
// layanan, lalu lebar terbaru dikirim balik sebagai event.
// UI tidak invoke layout native dari pointermove; dua
// penggerak bersamaan membuat antrean set_drawer_width dan
// layout penuh menumpuk sampai Sodium not responding.
// Panah kiri melebar, kanan menyempit, Home tersempit,
// End terlebar, klik dua kali bawaan 360, Esc membatalkan
// drag dan kembali ke lebar awal.
let drawerDrag = null;
let drawerPaintPending = null;
let drawerPaintFrame = 0;
function scheduleDrawerPaint(w) {
  // Event lebar dari Rust digabung ke frame berikutnya:
  // hanya lebar terbaru yang dicat, tidak ada antrean paint.
  drawerPaintPending = w;
  if (drawerPaintFrame) return;
  drawerPaintFrame = requestAnimationFrame(() => {
    drawerPaintFrame = 0;
    const latest = drawerPaintPending;
    drawerPaintPending = null;
    if (latest !== null && Number.isFinite(latest)) {
      applyDrawerWidth(latest, { push: false });
    }
  });
}
function cancelDrawerPaint() {
  drawerPaintPending = null;
  if (drawerPaintFrame) cancelAnimationFrame(drawerPaintFrame);
  drawerPaintFrame = 0;
}
function clearDrawerDragChrome() {
  document.body.classList.remove("drawerResizing");
  for (const h of document.querySelectorAll(".drawerResize")) {
    h.classList.remove("dragging");
  }
}
function armDrawerDragWatchdog() {
  if (!drawerDrag) return;
  clearTimeout(drawerDrag.watchdog);
  // Watchdog hanya untuk sesi yang macet tanpa event akhir.
  // Rust normalnya mengakhiri drag saat tombol dilepas;
  // 15 detik tanpa kabar berarti sesi dianggap selesai dan
  // lebar terakhir disimpan sekali lewat drawer-drag-end
  // atau, bila event itu pun hilang, dari lebar UI kini.
  drawerDrag.watchdog = setTimeout(() => {
    if (!drawerDrag) return;
    const stuck = drawerDrag;
    drawerDrag = null;
    clearDrawerDragChrome();
    cancelDrawerPaint();
    // Reset klik dua yang tiba saat sesi macet tetap
    // dijalankan sesudah Rust berhenti, supaya lebar native
    // ikut 360 dan bukan hanya lebar UI.
    invoke("drawer_drag_stop", { cancel: false }).catch(() => {}).then(() => {
      applyDrawerWidth(stuck.resetOnEnd ? DRAWER_W_MAX : drawerWidthPref, {
        push: !!stuck.resetOnEnd,
        persist: true,
      });
    });
    try { stuck.handle.releasePointerCapture(stuck.pointerId); } catch {}
  }, 15000);
}
function finishDrawerDrag(cancel) {
  if (!drawerDrag) return;
  const drag = drawerDrag;
  // Esc/pointercancel menang atas reset klik dua yang
  // sempat tertandai: batal berarti kembali lebar awal.
  if (cancel) drag.resetOnEnd = false;
  // Kelas dan watchdog dibersihkan saat event akhir Rust
  // tiba. Bila invoke gagal, watchdog tetap jadi jalan
  // keluar supaya UI tidak terkunci di keadaan drag.
  invoke("drawer_drag_stop", { cancel: !!cancel }).catch(() => {
    if (drawerDrag === drag) {
      drawerDrag = null;
      clearTimeout(drag.watchdog);
      clearDrawerDragChrome();
      cancelDrawerPaint();
      applyDrawerWidth(drag.resetOnEnd && !cancel ? DRAWER_W_MAX : cancel ? drag.startW : drawerWidthPref, {
        push: true,
        persist: true,
      });
    }
  });
}
for (const handle of document.querySelectorAll(".drawerResize")) {
  handle.addEventListener("pointerdown", (e) => {
    if (drawerDrag) return;
    if (e.button !== 0 && e.pointerType === "mouse") return;
    e.preventDefault();
    drawerDrag = {
      handle,
      pointerId: e.pointerId,
      startW: drawerWidthPref,
      watchdog: 0,
      resetOnEnd: false,
    };
    handle.classList.add("dragging");
    document.body.classList.add("drawerResizing");
    try { handle.setPointerCapture(e.pointerId); } catch {}
    const grab = drawerWidthPref - (window.innerWidth - RIGHT_RAIL_W - e.clientX);
    armDrawerDragWatchdog();
    invoke("drawer_drag_start", { grabOffset: grab }).catch(() => {
      finishDrawerDrag(true);
    });
  });
  // Sengaja tanpa pointermove: lebar datang dari Rust saja.
  handle.addEventListener("pointerup", () => finishDrawerDrag(false));
  handle.addEventListener("pointercancel", () => finishDrawerDrag(true));
  handle.addEventListener("dblclick", () => {
    // Klik dua bisa tiba sebelum event drawer-drag-end dari
    // klik pertama. Jangan buang resetnya: tandai sesi yang
    // sedang berakhir, handler event akhir menerapkan 360.
    if (drawerDrag) drawerDrag.resetOnEnd = true;
    else applyDrawerWidth(DRAWER_W_MAX, { persist: true });
  });
  handle.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && drawerDrag) {
      e.preventDefault();
      e.stopPropagation();
      finishDrawerDrag(true);
      return;
    }
    const step = e.shiftKey ? 1 : 10;
    let w = null;
    if (e.key === "ArrowLeft") w = drawerWidthPref + step;
    else if (e.key === "ArrowRight") w = drawerWidthPref - step;
    else if (e.key === "Home") w = DRAWER_W_MIN;
    else if (e.key === "End") w = DRAWER_W_MAX;
    if (w === null) return;
    e.preventDefault();
    applyDrawerWidth(w, { persist: true });
  });
}
window.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && drawerDrag) {
    e.preventDefault();
    e.stopPropagation();
    finishDrawerDrag(true);
  }
}, true);
window.__TAURI__.event.listen("drawer-width", (e) => {
  const w = Number(e.payload);
  if (!Number.isFinite(w)) return;
  armDrawerDragWatchdog();
  scheduleDrawerPaint(w);
});
// Rust mengirim denyut selama tombol masih ditahan, walau
// kursor diam dan lebar tidak berubah. Tanpa ini watchdog
// 15 detik membunuh drag sah yang ditahan diam: sesi hilang,
// lebar tersimpan, gerakan berikutnya dan Esc tidak bekerja.
window.__TAURI__.event.listen("drawer-drag-alive", () => {
  armDrawerDragWatchdog();
});
window.__TAURI__.event.listen("drawer-drag-end", (e) => {
  const w = Number(e.payload);
  const reset = !!(drawerDrag && drawerDrag.resetOnEnd);
  if (drawerDrag) clearTimeout(drawerDrag.watchdog);
  drawerDrag = null;
  clearDrawerDragChrome();
  cancelDrawerPaint();
  if (reset) applyDrawerWidth(DRAWER_W_MAX, { persist: true });
  else if (Number.isFinite(w)) applyDrawerWidth(w, { push: false, persist: true });
});
// Show a drawer state. `animate` is false for content swaps
// (notifications <-> downloads over the pin) and for panels
// returning from suspension, so the slide-in never replays
// when only the content changed. Focus moves only when the
// user explicitly opened or pinned (opts.focus).
// The inbox just became visible after being swapped away or
// suspended: entries that arrived meanwhile are unread, so
// snapshot them for their dots, then move the watermark —
// visible means read, exactly as opening the drawer always
// meant. Defined here, used by every return path.
function inboxBecameVisible() {
  if (!drawerVisible()) return;
  if (drawerState !== "inbox" && drawerState !== "inboxPinned") return;
  inboxUnreadSnapshot = new Set(inboxItems.filter(x => x.at_ms > inboxSeenAt));
  renderInbox();
  if (inboxItems.length) inboxSeenAt = Math.max(inboxSeenAt, inboxItems[0].at_ms);
  saveInboxSeenAt();
  renderInboxBadge(false);
}
async function showDrawer(state, opts) {
  // No lock guard here: boot and import set the state while
  // locked and paintDrawer keeps it behind the lock screen;
  // the user-facing openers are unreachable while locked.
  const prevState = drawerState;
  drawerSeq++;
  drawerClosing = false;
  inboxPanel.classList.remove("closing");
  dlPanel.classList.remove("closing");
  const swap = drawerStripOccupied();
  drawerState = state;
  // A modal already up (import landing under Settings, the
  // first-run picker at boot) keeps the drawer suspended
  // until it closes; showDrawer never lifts a modal.
  drawerHiddenByModal = allPanels.some(p => !p.hidden);
  const panel = (state === "downloads" || state === "downloadsOverPin") ? dlPanel : inboxPanel;
  panel.classList.toggle("noDrawerAnim", swap || !!(opts && opts.noAnim));
  paintDrawer();
  const stripOk = await syncDrawerStrip();
  if (!stripOk && !modalOpen) {
    // Strip belum mendarat: drawer UI kembali ke keadaan
    // sebelumnya, fokus tidak masuk panel yang masih
    // bisa tertutup pane native. Klik ulang mencoba lagi.
    drawerState = prevState;
    paintDrawer();
    layoutTimeoutToast();
    return false;
  }
  if (prevState === "downloadsOverPin" && state === "inboxPinned") inboxBecameVisible();
  if (opts && opts.focus) {
    const f = el(panel === dlPanel ? "dlMenuBtn" : "inboxMenuBtn");
    if (f) f.focus();
  }
  return true;
}
// The inbox search word lives in its input, outside the list
// that renderInbox rebuilds, so typing keeps focus and the
// word survives downloads swapping over the pin and a modal
// suspending the pinned panel (v0.19.4). A genuine close
// clears it: reopening always starts from the full list,
// never a list silently narrowed by an old word.
function clearInboxSearch() {
  const input = el("inboxSearch");
  if (input) input.value = "";
  const clear = el("inboxSearchClear");
  if (clear) clear.hidden = true;
  const count = el("inboxSearchCount");
  if (count) count.textContent = "";
}
// Close the drawer for good (temporary drawer dismissed, or
// the pin released through inboxBtn / the X button). The exit
// beat keeps the strip taken until the panel has slid out, so
// the expanding service cannot cover it mid-slide — the same
// order the old panel machinery used.
async function closeDrawer() {
  closeInboxPeek(false);
  hideInboxMenu();
  hideDlMenu();
  if (drawerState === "closed" && !drawerClosing) { paintDrawer(); return syncDrawerStrip(); }
  const panel = !inboxPanel.hidden ? inboxPanel : (!dlPanel.hidden ? dlPanel : null);
  const wasInbox = drawerState === "inbox" || drawerState === "inboxPinned" || drawerState === "downloadsOverPin";
  const seq = ++drawerSeq;
  drawerState = "closed";
  drawerReturn = null;
  if (panel) {
    drawerClosing = true;
    panel.classList.add("closing");
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    await new Promise(r => setTimeout(r, reduced ? 0 : 115));
    if (seq !== drawerSeq) return false; // reopened mid-beat
    panel.hidden = true;
    panel.classList.remove("closing");
    drawerClosing = false;
  }
  if (wasInbox) clearInboxSearch();
  paintDrawer();
  const stripOk = await syncDrawerStrip();
  if (!stripOk) {
    // Strip masih diambil di Rust: fokus tidak kembali
    // seolah layanan sudah melebar. Sync berikutnya
    // (buka/tutup drawer, switch) mengulang strip ini.
    layoutTimeoutToast();
    return false;
  }
  // Sidebar kanan (v0.21.0): fokus keyboard kembali ke tombol
  // pembuka sesudah panel tutup, termasuk lewat Escape.
  const opener = el(wasInbox ? "inboxBtn" : "dlBtn");
  if (opener && document.activeElement && document.activeElement !== document.body
      && !modalOpen) opener.focus();
  return true;
}
// Persist the pin preference (sodium.inboxPinned rides
// CFG_KEYS, so it survives the config mirror, export and
// import; only the exact value "1" means pinned).
function saveInboxPinnedPref() {
  if (inboxPinnedPref) localStorage.setItem("sodium.inboxPinned", "1");
  else localStorage.removeItem("sodium.inboxPinned");
  scheduleConfigSave();
}
// Re-read the preference after the config mirror or an import
// replaced localStorage, and put the drawer where the new
// preference says — without stealing focus. Called once boot
// restore finished, and after an import's modal has closed.
async function applyInboxPinnedPref() {
  inboxPinnedPref = localStorage.getItem("sodium.inboxPinned") === "1";
  if (!drawerBootReady) { paintDrawer(); return; }
  if (inboxPinnedPref) {
    if (drawerState === "closed" || drawerState === "inbox" || drawerState === "downloads") {
      inboxUnreadSnapshot = new Set(inboxItems.filter(x => x.at_ms > inboxSeenAt));
      renderInbox();
      await showDrawer("inboxPinned", { noAnim: true });
      if (drawerVisible() && inboxItems.length) {
        inboxSeenAt = Math.max(inboxSeenAt, inboxItems[0].at_ms);
        saveInboxSeenAt();
        renderInboxBadge(false);
      }
    } else {
      paintDrawer();
      await syncDrawerStrip();
    }
  } else if (drawerState === "inboxPinned" || drawerState === "downloadsOverPin") {
    await closeDrawer();
  } else {
    paintDrawer();
    await syncDrawerStrip();
  }
}
// An outside press (UI click outside the drawer, or a press on
// the service page reported through page-pointer): downloads
// over the pin fall back to the pinned notifications, a
// temporary drawer closes, the pinned panel itself ignores
// it. Sidebar presses are judged by the caller: they are
// switch commands, but they still collapse downloads-over-pin.
function drawerOutsidePress() {
  if (drawerState === "downloadsOverPin") {
    showDrawer("inboxPinned", { noAnim: true });
  } else if (drawerState === "inbox" || drawerState === "downloads") {
    closeDrawer();
  }
}

// Dismissing the quick switcher WITHOUT choosing (Escape /
// outside click) hands keyboard focus back to the active
// service webview (v0.16.7): while the palette is up, the UI
// webview holds the OS focus, and focus() inside this page
// cannot move it across native webview controls — Rust has
// to set_focus the service again, the mirror image of the
// global-shortcut handler focusing the UI on the way in.
// Choosing a row never lands here: activateQuick and the
// quick actions close the palette themselves, and the switch
// they run focuses the target service. If another panel took
// over during the exit beat, focus stays where it is.
async function dismissQuickSwitch() {
  const closed = await closePanels();
  // Fokus layanan hanya sesudah unpark terbukti mendarat.
  if (closed && allPanels.every(p => p.hidden)) {
    invoke("focus_active_service").catch(() => {});
  }
}

// Clicking outside an open panel (welcome area, top bar) closes it.
// Sidebar clicks are excluded: they run their own open/switch logic.
// Two implicit-dismiss guards: a dirty edit draft asks before it is
// thrown away, and clicking outside the discard confirmation itself
// counts as cancelling it (back to the edit dialog).
document.addEventListener("click", (e) => {
  // The Kelola group menu floats over the Kelola panel: a click
  // anywhere else closes the menu first, and a click that stays
  // inside Kelola goes no further.
  const path = e.composedPath ? e.composedPath() : [e.target];
  // The inbox ⋯ menu floats over the drawer: a click anywhere
  // outside the menu (and not on its own button, which toggles
  // it) dismisses the menu only — the drawer itself is judged
  // by the panel logic below.
  if (!inboxMenu.hidden && !path.includes(inboxMenu) && !path.includes(el("inboxMenuBtn"))) hideInboxMenu();
  // The downloads drawer's ⋯ menu gets the same treatment.
  if (!dlMenu.hidden && !path.includes(dlMenu) && !path.includes(el("dlMenuBtn"))) hideDlMenu();
  if (!groupMenu.hidden) {
    if (path.includes(groupMenu)) return;
    hideGroupMenu();
    if (path.includes(settingsPanel)) return;
  }
  // A Kelola drag in flight owns the pointer (captured by the
  // grip, inside the panel): no outside-click dismissal may
  // fire until the drop lands (review point, v0.12.0).
  if (mgDrag) return;
  const open = allPanels.find(p => !p.hidden);
  if (open) {
    // Use composedPath: a handler may detach e.target mid-click.
    if (path.includes(open)) return;
    if (path.some(n => n && n.id === "sidebar")) return;
    if (open === confirmPanel && (confirmReturnTo || confirmCancelAction)) { cancelConfirm(); return; }
    if (open === editPanel && editIsDirty()) { confirmDiscardEdit(); return; }
    // R34: an outside click on a typed group name asks first.
    if (open === groupNamePanel && groupNameIsDirty()) { askDiscardGroupName(); return; }
    if (open === settingsPanel && settingsReturnEditId) { closeSettingsOrReturn(); return; }
    if (open === quickPanel) { dismissQuickSwitch(); return; }
    closePanels();
    return;
  }
  // Modal gagal buka/tutup (panel hidden, pane parkir):
  // klik luar adalah coba lagi unpark. Klik sidebar biar
  // switch yang mengulang closePanels lebih dulu, klik
  // tombol rel/topbar biar handler tombolnya yang jalan.
  if (modalOpen && !path.some(n => n && (n.id === "sidebar" || n.id === "topbar" || n.id === "rightRail"))) {
    closePanels();
    return;
  }
  // No modal: judge the drawer (v0.19.0). Clicks inside the
  // drawer (download actions included) and on its two right-rail
  // toggle buttons are the drawer's own business. A sidebar
  // click is a switch command: it collapses downloads-over-pin
  // back to the pin but never dismisses the pin itself, and a
  // temporary drawer is left to switchTo. Anything else is an
  // outside press.
  if (drawerState === "closed") return;
  if (path.includes(inboxPanel) || path.includes(dlPanel)) return;
  if (path.includes(el("inboxBtn")) || path.includes(el("dlBtn"))) return;
  if (path.some(n => n && n.id === "sidebar")) {
    if (drawerState === "downloadsOverPin") showDrawer("inboxPinned", { noAnim: true });
    return;
  }
  drawerOutsidePress();
});

// Read a user-picked icon image (.jpg/.jpeg/.png/.ico) and return a data
// URL small enough to keep in localStorage. Raster images are downscaled
// to a 96x96 square (cover-crop) as PNG; .ico files are stored as-is
// (they are already tiny icon containers, and canvas cannot reliably
// decode them) with a size cap.
function processIconFile(file) {
  return new Promise((resolve, reject) => {
    const name = (file.name || "").toLowerCase();
    const isIco = name.endsWith(".ico") || file.type.includes("icon");
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = reader.result;
      if (isIco) {
        if (dataUrl.length > 700 * 1024) return reject(new Error("File .ico kegedean (maks ~500 KB)."));
        return resolve(dataUrl);
      }
      const img = new Image();
      img.onload = () => {
        const c = document.createElement("canvas");
        c.width = 96; c.height = 96;
        const ctx = c.getContext("2d");
        const side = Math.min(img.width, img.height);
        ctx.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, 96, 96);
        resolve(c.toDataURL("image/png"));
      };
      img.onerror = () => reject(new Error("Gambar nggak bisa dibaca."));
      img.src = dataUrl;
    };
    reader.onerror = () => reject(new Error("File nggak bisa dibaca."));
    reader.readAsDataURL(file);
  });
}

// Sidebar
// The visual for a service without an uploaded image. Precedence:
// an explicitly chosen glyph wins over the brand logo, which wins
// over the text icon (initials). Explicit choices in the edit dialog
// clear the fields they override, so this order can never resurrect
// a logo the user replaced (the pre-v0.8.0 bug: typed text never
// showed for brand services). Uploaded images always win: render()
// handles them before calling this.
function glyphSvg(key, px, col) {
  return '<svg viewBox="0 0 24 24" width="' + px + '" height="' + px + '" fill="none" stroke="' + col + '" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + GLYPHS[key] + "</svg>";
}

// CSS filter for an uploaded icon image with a hue shift (0 = none).
function imgFilter(s) {
  return s && s.hue ? "hue-rotate(" + s.hue + "deg)" : "";
}

// A colour that is not a plain hex value must never reach an
// innerHTML string: iconVisual splices the colour into an SVG
// fill attribute, so a crafted value (e.g. from an imported
// config) could break out of the attribute and inject markup
// (review finding, v0.12.0). Anything else falls back.
function safeColor(c, fallback) {
  return /^#[0-9a-fA-F]{3,8}$/.test(c || "") ? c : fallback;
}

function iconVisual(s, px) {
  const col = safeColor(s.iconColor, "#ffffff");
  const sp = document.createElement("span");
  if (s.glyph && GLYPHS[s.glyph]) {
    sp.className = "svgIcon";
    sp.innerHTML = glyphSvg(s.glyph, px, col);
  } else if (s.brand && ICON_PATHS[s.brand]) {
    sp.className = "svgIcon";
    sp.innerHTML = '<svg viewBox="0 0 24 24" width="' + px + '" height="' + px + '" fill="' + col + '" aria-hidden="true"><path d="' + ICON_PATHS[s.brand] + '"/></svg>';
  } else {
    sp.className = "txtIcon";
    sp.style.color = col;
    sp.textContent = s.icon || s.name.slice(0, 2);
  }
  return sp;
}

// The right-click menu is a panel like the others: opening it
// hides the service webviews; it shows as a centred modal.
let ctxFromParked = false;
async function openCtx(s, fromParked) {
  ctxService = s;
  ctxFromParked = !!fromParked;
  el("ctxTitle").textContent = s.name;
  el("ctxPin").textContent = pinned.has(s.id) ? "Lepas pin" : "Pin (tetap hidup buat notif)";
  el("ctxDisable").textContent = disabled.has(s.id) ? "Aktifkan lagi" : "Nonaktifkan sementara";
  // "Buka di panel kanan" only makes sense for a service that
  // can actually open and is not already one of the two panes,
  // and only while the split gate passes (the button that
  // reveals the feature is hidden otherwise). With split
  // already on, choosing it for another service REPLACES the
  // current companion (v0.9.1) — the click handler below goes
  // through setCompanion, which swaps the right pane without
  // closing the old companion's webview.
  el("ctxSplit").hidden = !splitGateOk || disabled.has(s.id) || s.id === activeId || (splitOn && s.id === companionId);
  await openPanel(ctxPanel);
  el("ctxPin").focus();
}

// Unread badge pop (v0.8.6): a CSS transition, not a keyframe, so
// a burst of count changes retargets mid-flight instead of
// restarting. The class is added, held briefly, then removed; a
// repeat pop restarts from the current scale via a forced reflow.
function popBadge(bd) {
  bd.classList.remove("pop");
  void bd.offsetWidth;
  bd.classList.add("pop");
  clearTimeout(bd._popTimer);
  bd._popTimer = setTimeout(() => bd.classList.remove("pop"), 180);
}

// The two service lists (v0.19.0): the main rail holds every
// enabled service in stored order; disabled services park in
// the grid behind the button at the rail's foot. The stored
// array order never changes for display, and Ctrl+Tab /
// Ctrl+1..9 follow the rail list.
function railServices() {
  return services.filter(s => !disabled.has(s.id));
}
// The companion rides its own labelled section below the
// main list while split is on, so the main list (and the
// Ctrl+1..9 numbers that follow it) excludes it. Stored
// order never changes; only the display splits.
function isSplitCompanion(s) {
  return !!(splitOn && companionId && activeId && s && s.id === companionId && s.id !== activeId && !disabled.has(s.id));
}
function mainRailServices() {
  return railServices().filter(s => !isSplitCompanion(s));
}
function parkedServices() {
  return services.filter(s => disabled.has(s.id));
}

// Local badge update for one service tile (v0.8.6): an unread
// change touches only that tile's badge instead of re-rendering
// the whole sidebar. A parked disabled service has no tile
// and never shows unread (v0.19.0), so its count is dropped
// here instead of forcing a render.
function updateBadge(id, popped) {
  if (disabled.has(id)) return;
  const btn = nav.querySelector('.svc[data-svc="' + id + '"]');
  if (!btn) { render(); return; }
  let bd = btn.querySelector(".badge");
  // Mode Senyap (v0.13.0): hidden while silence is effective
  // (the count in the unread map is untouched).
  const n = muteOnNow() ? 0 : (unread.get(id) || 0);
  if (!n) {
    if (bd) bd.remove();
    const svc0 = services.find(x => x.id === id);
    if (svc0) {
      const base0 = isSplitCompanion(svc0)
        ? t("split.companionAria", { name: svc0.name })
        : svc0.name + (pinned.has(id) ? " (di-pin, tetap hidup)" : "")
          + (id === activeId ? " (sedang dibuka)" : "");
      btn.dataset.labelBase = base0;
      btn.title = base0;
      btn.setAttribute("aria-label", base0);
    }
    return;
  }
  if (!bd) {
    bd = document.createElement("span");
    bd.className = "badge";
    btn.appendChild(bd);
  }
  bd.textContent = n > 99 ? "99+" : String(n);
  const svc = services.find(x => x.id === id);
  if (svc) {
    const base = (isSplitCompanion(svc)
      ? t("split.companionAria", { name: svc.name })
      : svc.name + (pinned.has(id) ? " (di-pin, tetap hidup)" : "")
        + (id === activeId ? " (sedang dibuka)" : "")) + ", " + n + " belum dibaca";
    btn.dataset.labelBase = base;
    btn.title = base;
    btn.setAttribute("aria-label", base);
  }
  if (popped) popBadge(bd);
  if (id === popId) popId = null;
}

function render() {
  const savedFocus = captureFocus(nav);
  applySidebarMode(false);
  // Keep the rail's scroll position across the rebuild below:
  // innerHTML wipes the scroll offset, and without this a user
  // scrolled to the bottom is yanked back to the top on every
  // switch, rename or group move.
  const savedScrollTop = nav.scrollTop;
  nav.innerHTML = "";
  let prevGroup = null;
  // Only enabled services ride the rail (v0.19.0); disabled
  // ones park behind the foot button. Separators are computed
  // from the visible neighbours, so a group whose members all
  // parked leaves no orphan hairline behind.
  const companionSvc = railServices().find(s => isSplitCompanion(s)) || null;
  const railOrder = companionSvc
    ? [...mainRailServices(), companionSvc]
    : railServices();
  for (const s of railOrder) {
    const isCompanion = isSplitCompanion(s);
    if (isCompanion) {
      const lab = document.createElement("div");
      lab.className = "svcCompanionLabel";
      lab.textContent = t("split.companionLabel");
      lab.setAttribute("aria-hidden", "true");
      nav.appendChild(lab);
      prevGroup = null;
    }
    // Group separator: a hairline between two neighbours whose
    // groups differ (when at least one of them is grouped). The
    // divider that introduces a named group carries the group:
    // right-clicking it offers "Mulai kelompok".
    const g = groupOf(s);
    if (prevGroup !== null && g !== prevGroup && (g || prevGroup)) {
      const sep = document.createElement("div");
      sep.className = "svcSep";
      if (g) {
        sep.dataset.group = g;
        sep.title = "Kelompok " + g;
        sep.setAttribute("aria-label", sep.title);
        sep.addEventListener("contextmenu", (e) => {
          e.preventDefault();
          openGroupPanel(g);
        });
        // Keyboard alternative to the right-click above: the
        // separator is focusable and Enter/Space (or the context
        // menu keys) opens the same group panel.
        sep.tabIndex = 0;
        sep.setAttribute("role", "button");
        sep.addEventListener("keydown", (e) => {
          if (e.key === "Enter" || e.key === " " || e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
            e.preventDefault();
            openGroupPanel(g);
          }
        });
      }
      nav.appendChild(sep);
    }
    prevGroup = g;
    const b = document.createElement("button");
    b.className = "svc" + (s.id === activeId ? " active" : "") + (isCompanion ? " companionTile" : "");
    b.dataset.svc = s.id;
    const unreadN = muteOnNow() ? 0 : (unread.get(s.id) || 0);
    const labelBase = (isCompanion
        ? t("split.companionAria", { name: s.name })
        : s.name + (pinned.has(s.id) ? " (di-pin, tetap hidup)" : "")
          + (s.id === activeId ? " (sedang dibuka)" : ""))
      + (unreadN ? ", " + unreadN + " belum dibaca" : "")
      + (crashedServices.has(s.id) ? " (berhenti, klik untuk memulihkan)" : "");
    b.dataset.labelBase = labelBase;
    b.title = labelBase;
    b.setAttribute("aria-label", labelBase);
    if (s.id === activeId) b.setAttribute("aria-current", "true");
    if (s.img) {
      const im = document.createElement("img");
      im.className = "svcImg"; im.src = s.img; im.alt = "";
      const f = imgFilter(s); if (f) im.style.filter = f;
      // A remote favicon URL can fail to load (offline, site gone):
      // fall back to the text/brand icon instead of a broken image.
      im.onerror = () => {
        im.replaceWith(iconVisual(s, svcGlyphPx()));
        if (s.color) b.style.background = s.color;
      };
      b.appendChild(im);
    } else {
      b.appendChild(iconVisual(s, svcGlyphPx()));
      if (s.color) b.style.background = s.color;
    }
    if (pinned.has(s.id)) {
      const p = document.createElement("span"); p.className = "pin"; b.appendChild(p);
    }
    if (isCompanion) {
      const m = document.createElement("span");
      m.className = "companionMark"; m.textContent = "2";
      m.setAttribute("aria-hidden", "true");
      b.appendChild(m);
    }
    if (crashedServices.has(s.id)) {
      const cm = document.createElement("span"); cm.className = "crashMark"; b.appendChild(cm);
    }
    const n = unread.get(s.id);
    if (n && !muteOnNow()) {
      const bd = document.createElement("span");
      bd.className = "badge";
      bd.textContent = n > 99 ? "99+" : String(n);
      b.appendChild(bd);
      if (s.id === popId) popBadge(bd);
    }
    b.addEventListener("click", () => switchTo(s));
    b.addEventListener("contextmenu", async (e) => {
      e.preventDefault();
      await openCtx(s);
    });
    b.addEventListener("keydown", async (e) => {
      if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
        e.preventDefault();
        await openCtx(s);
      }
    });
    nav.appendChild(b);
  }
  popId = null;
  // Restore the scroll position saved above, before the pill
  // measures the active tile (its rect depends on the scroll).
  nav.scrollTop = savedScrollTop;
  positionPill(false);
  refreshNotifBtn();
  refreshSplitBtn();
  paintNavButtons();
  paintCrashPanel();
  if (splitOn && !companionId) renderSplitPicker();
  // Force the companion strip to repaint below: a rename or
  // icon edit must reach it even though the companion id did
  // not change.
  barRenderedKey = null;
  layoutSplitChrome();
  updateSvcFades();
  paintParkedBtn();
  if (!parkedPanel.hidden) renderParkedGrid();
  paintLoadBars();
  paintAliveMarkers();
  restoreFocus(nav, savedFocus);
}

// Parked disabled services (v0.19.0): one button at the foot
// of the rail, above Tambah, opens a modal grid of every
// disabled service — modal because an HTML panel cannot float
// over a native service webview. The button only exists while
// something is parked; the grid still answers honestly if it
// empties while open (activation, deletion, import).
function paintParkedBtn() {
  const btn = el("parkedBtn");
  const n = parkedServices().length;
  btn.hidden = n === 0;
  el("parkedCount").textContent = n > 99 ? "99+" : String(n);
  btn.title = "Layanan nonaktif (" + n + ")";
  btn.setAttribute("aria-label", "Buka layanan nonaktif, " + n + " layanan");
}
// Parked sections keep the stored service order. A new
// section starts whenever the group changes, so interleaved
// groups stay where the user put them instead of being sorted
// for display. Pure apart from groupOf, so the logic test can
// cover the sectioning.
function parkedSections(parked) {
  const sections = [];
  for (const s of parked) {
    const g = groupOf(s);
    const last = sections[sections.length - 1];
    if (!last || last.group !== g) sections.push({ group: g, services: [s] });
    else last.services.push(s);
  }
  return sections;
}
function renderParkedGrid() {
  const grid = el("parkedGrid");
  grid.innerHTML = "";
  const parked = parkedServices();
  if (!parked.length) {
    const d = document.createElement("div");
    d.className = "parkedEmpty";
    d.textContent = "Tidak ada layanan nonaktif. Semua layanan tampil di sidebar. Nonaktifkan layanan dari klik kanan ikonnya atau dari Pengaturan, nanti ikonnya tampil di panel layanan nonaktif.";
    grid.appendChild(d);
    return;
  }
  const hasNamedGroup = parked.some(s => groupOf(s));
  for (const section of parkedSections(parked)) {
    const wrap = document.createElement("section");
    wrap.className = "parkedSection";
    // "LAINNYA" only labels the ungrouped run of a mixed
    // panel; an all-ungrouped panel needs no heading at all.
    if (section.group || hasNamedGroup) {
      const h = document.createElement("h3");
      h.className = "parkedGroupHead";
      h.textContent = section.group || "Lainnya";
      h.dir = "auto";
      wrap.appendChild(h);
    }
    const list = document.createElement("ul");
    list.className = "parkedGrid";
    for (const s of section.services) {
      const card = document.createElement("li");
      card.className = "parkedCard";
      const t = document.createElement("button");
      t.type = "button";
      t.className = "parkedMain";
      t.title = "Aktifkan dan buka " + s.name;
      t.setAttribute("aria-label", t.title);
      const ic = document.createElement("span");
      ic.className = "parkedIcon";
      ic.setAttribute("aria-hidden", "true");
      if (s.img) {
        const im = document.createElement("img");
        im.className = "parkedIconImg";
        im.src = s.img; im.alt = "";
        const f = imgFilter(s); if (f) im.style.filter = f;
        im.onerror = () => { im.replaceWith(iconVisual(s, 20)); if (s.color) ic.style.background = s.color; };
        ic.appendChild(im);
      } else {
        ic.appendChild(iconVisual(s, 20));
        if (s.color) ic.style.background = s.color;
      }
      const nm = document.createElement("span");
      nm.className = "parkedName";
      nm.textContent = s.name;
      nm.title = s.name;
      nm.dir = "auto";
      const on = document.createElement("span");
      on.className = "parkedActivate";
      on.textContent = "Aktifkan";
      // No unread badge and no pin dot here: a parked service
      // is not running, and its pin only matters again once it
      // is back on the rail.
      t.append(ic, nm, on);
      t.addEventListener("click", async () => {
        await setServiceDisabled(s, false);
        await closePanels();
        switchTo(s);
      });
      const more = document.createElement("button");
      more.type = "button";
      more.className = "parkedMore";
      more.textContent = "⋯";
      more.title = "Pilihan lain untuk " + s.name;
      more.setAttribute("aria-label", more.title);
      more.addEventListener("click", async () => {
        await openCtx(s, true);
      });
      const openMenu = async (e) => {
        e.preventDefault();
        await openCtx(s, true);
      };
      card.addEventListener("contextmenu", openMenu);
      t.addEventListener("keydown", async (e) => {
        if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) await openMenu(e);
      });
      card.append(t, more);
      list.appendChild(card);
    }
    wrap.appendChild(list);
    grid.appendChild(wrap);
  }
}
async function openParked() {
  renderParkedGrid();
  await openPanel(parkedPanel);
  const first = parkedPanel.querySelector(".parkedMain") || el("parkedDone");
  if (first) first.focus();
}
el("parkedBtn").addEventListener("click", openParked);
el("parkedClose").addEventListener("click", closePanels);
el("parkedDone").addEventListener("click", closePanels);

// Discord-style active indicator: a small accent pill at the left
// edge of the rail that slides to the active service icon.
const pillEl = el("activePill");
let pillShown = false;
function positionPill(instant) {
  const active = nav.querySelector(".svc.active");
  if (!active) { pillEl.hidden = true; pillShown = false; return; }
  const sb = el("sidebar").getBoundingClientRect();
  const r = active.getBoundingClientRect();
  const y = r.top - sb.top + (r.height - 24) / 2;
  pillEl.hidden = false;
  if (instant || !pillShown) {
    pillEl.style.transition = "none";
    pillEl.style.transform = "translateY(" + y + "px)";
    pillEl.getBoundingClientRect();
    pillEl.style.transition = "";
  } else {
    pillEl.style.transform = "translateY(" + y + "px)";
  }
  pillShown = true;
}
// Sidebar scroll cue (v0.17.3, Opsi B): a fade at the bottom of the
// rail while more services sit below the fold, and at the top once
// scrolled down. The fades are pointer-events:none, so tiles stay
// clickable through them. The 1px slack absorbs sub-pixel rounding.
let svcThumbTimer = null;
function paintSvcThumb() {
  const thumb = el("svcScrollThumb");
  const canScroll = nav.scrollHeight > nav.clientHeight + 1;
  thumb.hidden = !canScroll;
  if (!canScroll) return;
  const trackH = nav.clientHeight;
  const h = Math.max(36, Math.round(trackH * trackH / nav.scrollHeight));
  const maxTop = trackH - h;
  const top = maxTop * nav.scrollTop / Math.max(1, nav.scrollHeight - trackH);
  thumb.style.height = h + "px";
  thumb.style.transform = "translateY(" + top + "px)";
}
function showSvcThumb() {
  const thumb = el("svcScrollThumb");
  thumb.classList.add("show");
  clearTimeout(svcThumbTimer);
  svcThumbTimer = setTimeout(() => thumb.classList.remove("show"), 900);
}
function updateSvcFades() {
  const canScroll = nav.scrollHeight > nav.clientHeight + 1;
  svcFadeTop.hidden = !canScroll || nav.scrollTop <= 1;
  svcFadeBottom.hidden = !canScroll || nav.scrollTop + nav.clientHeight >= nav.scrollHeight - 1;
  paintSvcThumb();
}
nav.addEventListener("scroll", () => { positionPill(true); updateSvcFades(); showSvcThumb(); });
el("sidebar").addEventListener("focusin", showSvcThumb);
// Tooltip nama lengkap hover dan fokus keyboard. Title bawaan
// tetap ada sebagai cadangan, tooltip ini yang tampil cepat.
function showSvcTip(btn) {
  const tip = el("svcTip");
  const label = btn.getAttribute("aria-label") || btn.title;
  if (!label) { tip.hidden = true; return; }
  tip.textContent = label;
  const r = btn.getBoundingClientRect();
  tip.hidden = false;
  tip.style.left = (r.right + 10) + "px";
  tip.style.top = Math.max(6, r.top + (r.height - tip.offsetHeight) / 2) + "px";
}
function hideSvcTip() { el("svcTip").hidden = true; }
nav.addEventListener("mouseover", (e) => {
  const b = e.target.closest(".svc[data-svc]");
  if (b) showSvcTip(b);
});
nav.addEventListener("mouseleave", hideSvcTip);
nav.addEventListener("focusin", (e) => {
  const b = e.target.closest(".svc[data-svc]");
  if (b) showSvcTip(b);
});
nav.addEventListener("focusout", hideSvcTip);
nav.addEventListener("click", hideSvcTip);
// Seret thumb melayang: gerak kursor dipetakan ke scrollTop
// dengan rasio sisa trek, roda dan sentuh tetap jalur bawaan
// daftar. Pointer capture menjaga seret di luar rel.
el("svcScrollThumb").addEventListener("pointerdown", (e) => {
  e.preventDefault();
  const thumb = el("svcScrollThumb");
  thumb.setPointerCapture(e.pointerId);
  thumb.classList.add("show");
  const startY = e.clientY;
  const startScroll = nav.scrollTop;
  const trackH = nav.clientHeight;
  const h = thumb.offsetHeight;
  const ratio = (nav.scrollHeight - trackH) / Math.max(1, trackH - h);
  const move = (ev) => { nav.scrollTop = startScroll + (ev.clientY - startY) * ratio; };
  const up = () => {
    thumb.removeEventListener("pointermove", move);
    thumb.removeEventListener("pointerup", up);
    thumb.removeEventListener("pointercancel", up);
    showSvcThumb();
  };
  thumb.addEventListener("pointermove", move);
  thumb.addEventListener("pointerup", up);
  thumb.addEventListener("pointercancel", up);
});
let lastRailW = railWidthFor();
// Resize jendela: cat UI digabung per frame, pekerjaan
// terakhir menang. Class windowResizing dari Rust mematikan
// blur dan bayangan berat selama drag; timer jaga melepas
// class bila event akhir hilang.
let resizePaintQueued = false;
const resizePaintJobs = new Set();
function scheduleResizePaint(job) {
  resizePaintJobs.add(job);
  if (resizePaintQueued) return;
  resizePaintQueued = true;
  requestAnimationFrame(() => {
    resizePaintQueued = false;
    const jobs = [...resizePaintJobs];
    resizePaintJobs.clear();
    for (const run of jobs) run();
  });
}
let windowResizingGuard = null;
let windowResizingGen = 0;
function setWindowResizing(on) {
  document.body.classList.toggle("windowResizing", !!on);
  clearTimeout(windowResizingGuard);
  if (on) {
    windowResizingGuard = setTimeout(
      () => document.body.classList.remove("windowResizing"), 3000);
  }
}
window.__TAURI__.event.listen("window-resizing", (e) => {
  // Payload membawa generasi transisi: false burst lama
  // yang tiba terlambat tidak mematikan class burst baru.
  const p = e.payload;
  if (p && typeof p === "object" && typeof p.gen === "number") {
    if (p.gen < windowResizingGen) return;
    windowResizingGen = p.gen;
    setWindowResizing(!!p.on);
  } else {
    setWindowResizing(!!p);
  }
});
window.addEventListener("resize", () => {
  if (document.body.classList.contains("windowResizing")) {
    setWindowResizing(true);
  }
  scheduleResizePaint(() => {
    const w = railWidthFor();
    if (w !== lastRailW) { lastRailW = w; applySidebarMode(true); }
    positionPill(true); updateSvcFades();
  });
});

// Session usage order for the command palette's "Terakhir
// dipakai" (v0.16.0): service ids, most recent first, kept
// in memory only — the persisted sodium.lastActive written
// alongside every call below seeds it across restarts (the
// boot restore switches to that service first).
let recentUse = [];
function noteRecentUse(id) {
  recentUse = [id, ...recentUse.filter(x => x !== id)].slice(0, 12);
}

// Switch attempt counter: every switchTo call takes the next
// number, and a failed attempt only surfaces the welcome
// screen + error when its number is still the newest — a
// slow failure from an earlier tap must not cover the service
// the user has already moved on to (the visible half of the
// lifecycle race the Rust mutex now prevents at the source).
let switchSeq = 0;

// Keep the active tile visible in the rail (v0.17.3): switching
// from the keyboard, the palette or a group to a service below
// the fold scrolls the rail to it. Instant (behavior "auto"),
// so reduced-motion stays safe; "nearest" only scrolls when
// the tile is actually out of view.
function scrollActiveTileIntoView() {
  const active = nav.querySelector(".svc.active");
  if (active) active.scrollIntoView({ block: "nearest", behavior: "auto" });
}


// Antrean aktivasi layanan: satu layanan dibuat pada satu
// waktu, langsung muat tanpa menunggu apa pun. Klik dobel
// layanan yang sama mengembalikan janji yang sama.
const svcQueue = [];
const svcQueueById = new Map();
let svcQueueBusy = false;
let queueHideTimer = null;

function paintQueue(item) {
  const box = el("queueStatus");
  if (!item) { box.hidden = true; return; }
  clearTimeout(queueHideTimer);
  box.hidden = false;
  const key = item.cancelled ? "queue.cancelled" : "queue." + item.state;
  const more = svcQueue.length > 1 ? t("queue.more", { count: svcQueue.length - 1 }) : "";
  el("queueText").textContent = t(key, { name: item.service.name }) + more;
  el("queueCancel").textContent = t("queue.cancel");
  el("queueRetry").textContent = t("queue.retry");
  el("queueCancel").hidden = item.cancelled || item.state !== "waiting";
  el("queueRetry").hidden = item.cancelled || item.state !== "failed";
  box.dataset.queueId = item.service.id;
  box.dataset.queueKind = item.kind;
  box.dataset.queueState = item.cancelled ? "cancelled" : item.state;
  if (item.state === "ready") {
    queueHideTimer = setTimeout(() => { box.hidden = true; }, 1600);
  }
}

async function processSvcQueue() {
  if (svcQueueBusy) return;
  svcQueueBusy = true;
  while (svcQueue.length) {
    const item = svcQueue[0];
    const queuedAt = item.queuedAt;
    try {
      if (item.cancelled) {
        item.state = "cancelled";
        paintQueue(item);
        item.resolve(false);
      } else {
        item.state = "loading"; paintQueue(item);
        const loadStarted = performance.now();
        const ok = item.kind === "hidden"
          ? await invokeServiceOpen("start_service_hidden", item.service).catch(() => false)
          : item.kind === "companion"
            ? await setCompanionNow(item.service)
            : item.kind === "swap"
              ? await swapSplitRolesNow(item.service)
              : await switchToNow(item.service);
        console.log("Sodium service queue", item.service.id,
          "waitMs", Math.round(loadStarted - queuedAt),
          "loadMs", Math.round(performance.now() - loadStarted), "ok", !!ok);
        item.state = ok ? "ready" : "failed";
        paintQueue(item);
        item.resolve(!!ok);
      }
    } catch (err) {
      console.log("Sodium service queue failed", item.service.id, String(err));
      item.state = "failed"; paintQueue(item);
      item.resolve(false);
    }
    // Remove this exact item, never blindly shift: a cancel
    // that spliced the head used to make shift() drop the
    // next waiting service without opening it.
    const doneIdx = svcQueue.indexOf(item);
    if (doneIdx >= 0) svcQueue.splice(doneIdx, 1);
    if (svcQueueById.get(item.service.id) === item) svcQueueById.delete(item.service.id);
    if (svcQueue.length && item.state !== "ready" && item.state !== "failed") paintQueue(svcQueue[0]);
    // Jeda napas antar pembuatan webview supaya shell dan
    // title bar tetap responsif di mesin lambat.
    await new Promise((r) => setTimeout(r, 60));
  }
  svcQueueBusy = false;
}

function enqueueService(service, kind) {
  const existing = svcQueueById.get(service.id);
  if (existing) {
    showToast(t(existing.state === "loading" ? "queue.loading" : "queue.waiting", { name: service.name }));
    if (existing.kind === kind) return existing.promise;
    // Same service, different door (split companion vs switch):
    // run this kind after the in-flight one, still one at a time.
    return existing.promise.then(() => enqueueService(service, kind));
  }
  const item = {
    service, kind, state: "waiting", cancelled: false,
    queuedAt: performance.now(),
    resolve: null, promise: null,
  };
  item.promise = new Promise((resolve) => { item.resolve = resolve; });
  svcQueue.push(item);
  svcQueueById.set(service.id, item);
  paintQueue(svcQueue[0]);
  processSvcQueue();
  return item.promise;
}

// The companion never becomes the main service by a plain
// switch, from any door: sidebar icon, Ctrl+1..9, palette,
// notification, inbox row, group start. Every door funnels
// through switchTo, so the guard lives here: it warns near
// the icon and offers the explicit role swap instead.
// Nothing changes unless "Tukar peran" is chosen.
let splitSwapService = null;
async function openSplitSwapWarning(s) {
  if (appLocked || !isSplitCompanion(s)) return false;
  const main = services.find(x => x.id === activeId);
  if (!main) return false;
  splitSwapService = s;
  el("splitSwapTitle").textContent = t("split.swapTitle", { name: s.name });
  el("splitSwapBody").textContent = t("split.swapBody", { name: s.name, main: main.name });
  const tile = nav.querySelector('.svc[data-svc="' + s.id + '"]');
  if (tile) {
    const r = tile.getBoundingClientRect();
    const top = Math.min(Math.max(r.top + r.height / 2, 170), Math.max(170, window.innerHeight - 170));
    splitSwapPanel.style.top = top + "px";
  } else {
    splitSwapPanel.style.top = "";
  }
  await openPanel(splitSwapPanel);
  if (!splitSwapPanel.hidden) el("splitSwapCancel").focus();
  return true;
}
el("splitSwapCancel").addEventListener("click", async () => {
  splitSwapService = null;
  await closePanels();
});
el("splitSwapGo").addEventListener("click", async () => {
  const s = splitSwapService;
  splitSwapService = null;
  await closePanels();
  if (s && isSplitCompanion(s)) {
    const ok = await enqueueService(s, "swap");
    if (!ok) showToast(t("split.swapFailed"));
  }
});
// The explicit swap, serialized through the service queue
// like every other open, so it cannot race a companion
// still loading or a switch already in flight. Rust
// re-validates split, gate, lock, modal, preview, and
// popup; a refusal leaves both roles exactly as they were.
async function swapSplitRolesNow(s) {
  const settled = (typeof closeInboxPeek === "function" && inboxPeekItem)
    ? await closeInboxPeek(false)
    : (typeof disarmPreview === "function" ? await disarmPreview() : true);
  if (settled === false) { layoutTimeoutToast(); return false; }
  if (appLocked || modalOpen || linkPopupOpen || !isSplitCompanion(s)) return false;
  if (editIsDirty()) { confirmDiscardEdit(() => enqueueService(s, "swap")); return true; }
  if ((modalOpen || allPanels.some(p => !p.hidden)) && !(await closePanels())) return false;
  if (drawerState === "inbox" || drawerState === "downloads") { if (!(await closeDrawer())) return false; }
  else if (drawerState === "downloadsOverPin") { if (!(await showDrawer("inboxPinned", { noAnim: true }))) return false; }
  if (!isSplitCompanion(s)) return false;
  const prevMainId = activeId;
  try { await invoke("split_swap"); } catch { return false; }
  splitPicking = false;
  companionId = prevMainId;
  saveSplitPrefs();
  activeId = s.id;
  localStorage.setItem("sodium.lastActive", s.id); scheduleConfigSave();
  noteRecentUse(s.id);
  el("activeName").textContent = s.name;
  render();
  scrollActiveTileIntoView(); positionPill(true);
  showZoom();
  invoke("service_nav_state", { id: s.id }).catch(() => {});
  refreshAliveMarkers();
  return true;
}
function switchTo(s) {
  // Gerbang boot/PIN belum selesai: layanan tampil di
  // sidebar tetapi tidak bisa dibuka sebelum unlock.
  if (bootGatePending || appLocked) return Promise.resolve(false);
  if (disabled.has(s.id)) return Promise.resolve(false);
  if (isSplitCompanion(s)) {
    openSplitSwapWarning(s);
    return Promise.resolve(false);
  }
  // Shortcut atau klik sidebar saat arm atau preview
  // terbuka: tutup preview atau lepas arm, tunggu
  // unpark mendarat, baru switch. Switch tidak boleh
  // mendarat di pane parkir intent dan fokusnya tidak
  // boleh ditolak gerbang preview.
  const settle = (typeof closeInboxPeek === "function" && inboxPeekItem)
    ? closeInboxPeek(false)
    : (typeof disarmPreview === "function" ? disarmPreview() : Promise.resolve(true));
  return Promise.resolve(settle).then((ok) => {
    // Unpark preview belum terbukti: switch tidak jalan
    // ke pane parkir. Klik layanan lagi mencoba ulang.
    if (ok === false) { layoutTimeoutToast(); return false; }
    return enqueueService(s, "switch");
  });
}
function enqueueHidden(s) {
  if (disabled.has(s.id)) return Promise.resolve(false);
  return enqueueService(s, "hidden");
}

el("queueCancel").addEventListener("click", () => {
  const item = svcQueueById.get(el("queueStatus").dataset.queueId);
  if (!item || item.cancelled) return;
  const idx = svcQueue.indexOf(item);
  if (idx < 0) return;
  if (idx > 0) {
    // Not the head: nobody is awaiting this item yet, so it
    // can leave the queue at once.
    svcQueue.splice(idx, 1);
    if (svcQueueById.get(item.service.id) === item) svcQueueById.delete(item.service.id);
    item.cancelled = true;
    item.resolve(false);
    paintQueue(svcQueue[0] || null);
    return;
  }
  // Head item: processSvcQueue owns removing it. Splicing it
  // here made the loop shift() the next waiting service away.
  // Mark cancelled instead; the loop settles it and removes
  // exactly this item.
  if (item.state === "loading" || item.state === "ready" || item.state === "failed") return;
  item.cancelled = true;
  paintQueue(item);
});
el("queueRetry").addEventListener("click", () => {
  const box = el("queueStatus");
  const item = svcQueueById.get(box.dataset.queueId);
  // A failed service item has already left the queue and the
  // by-id map; retry from the painted dataset instead of a
  // lookup that can never find it.
  if (box.dataset.queueState !== "failed") return;
  const s = services.find((x) => x.id === box.dataset.queueId);
  if (s) enqueueService(s, box.dataset.queueKind || "switch");
});
async function switchToNow(s) {
  const mySwitch = ++switchSeq;
  if (disabled.has(s.id)) return false;
  if (linkPopupOpen && !(await closeLinkPopup())) return false;
  // Switching away would close the panels: a dirty edit draft
  // asks first instead of being discarded silently.
  if (editIsDirty()) { confirmDiscardEdit(() => switchTo(s)); return false; }
  if ((modalOpen || allPanels.some(p => !p.hidden)) && !(await closePanels())) return false;
  // Drawer on a switch (v0.19.0): a temporary drawer closes
  // as it always did; downloads over the pin collapse back to
  // the pinned notifications; the pinned panel itself stays
  // put across switches, Ctrl+Tab included.
  if (drawerState === "inbox" || drawerState === "downloads") { if (!(await closeDrawer())) return false; }
  else if (drawerState === "downloadsOverPin") { if (!(await showDrawer("inboxPinned", { noAnim: true }))) return false; }
  // A switch queued before this service became the
  // companion lands here: it must not swap silently.
  // Warn instead; only "Tukar peran" swaps the roles.
  if (isSplitCompanion(s)) {
    await openSplitSwapWarning(s);
    return false;
  }
  activeId = s.id; render();
  scrollActiveTileIntoView(); positionPill(true);
  localStorage.setItem("sodium.lastActive", s.id); scheduleConfigSave();
  noteRecentUse(s.id);
  el("activeName").textContent = s.name;
  el("welcome").style.display = "none";
  let openedOk = false;
  try {
    // Push this service's own zoom first: Rust stores it and applies it
    // when the webview is created (or right away if it already exists).
    await invoke("set_service_zoom", { id: s.id, scale: zoomFor(s.id) });
    const opened = await invokeServiceOpen("switch_service", s);
    if (!opened) {
      // Http acknowledgement refused: the service stays
      // stored, it is just not opened.
      if (mySwitch === switchSeq) {
        el("welcome").style.display = "";
        el("ramNote").textContent = "Layanan ini tidak dibuka karena koneksi http belum disetujui. Layanan tetap tersimpan.";
        el("ramNote").classList.add("error");
      }
      return false;
    }
    showZoom();
    invoke("service_nav_state", { id: s.id }).catch(() => {});
    const alive = await invoke("alive_services");
    aliveIds = new Set(alive.map(l => l.startsWith("service-") ? l.slice("service-".length) : l));
    aliveKnown = true; paintAliveMarkers();
    el("ramNote").textContent = "";
    el("ramNote").classList.remove("error");
    console.log("Sodium alive webviews:", alive);
    openedOk = true;
  } catch (err) {
    if (mySwitch === switchSeq) {
      el("welcome").style.display = "";
      // Layout timeout: layanan tidak diklaim terbuka,
      // fokus tidak diberikan Rust, antrean menandai
      // gagal dengan tombol coba lagi untuk layanan ini.
      el("ramNote").textContent = isLayoutTimeout(err)
        ? t("layout.timeout")
        : "Gagal membuka " + s.name + ": " + err;
      el("ramNote").classList.add("error");
    }
  }
  // First-open permission ask (v0.8.8): a service that has never
  // been asked gets the one-time dialog now that it is open. This
  // also covers every pre-v0.8.8 service on its first open after
  // the update — none of them carries permAsked yet.
  if (openedOk && !s.permAsked) openPermDialog(s);
  return openedOk;
}

// Service picker (first run + "+" button)
const grid = el("pickerGrid");
const searchInput = el("pickerSearch");

// How many instances of a catalog service already exist (the first
// add, plus numbered copies for other accounts).
function instanceCount(cat) {
  return services.filter(s =>
    (cat.slug && s.brand === cat.slug) || hostOf(s.url) === hostOf(cat.url)
  ).length;
}

// Add one instance of a catalog service. The first keeps the catalog
// id and name; further instances (another account) get the smallest
// free number in the NAME: "WhatsApp 2", "WhatsApp 3", ... The id of
// a further instance is minted random (v0.16.6): numbering it from
// the name let a renamed-away "WhatsApp 2" hand its id to the next
// add, producing a duplicate. Each instance is its own service with
// its own empty profile folder, so logins never mix.
function addCatalogService(cat) {
  let id = cat.id;
  let name = cat.name;
  if (instanceCount(cat) > 0) {
    let n = 2;
    while (services.some(s => s.name === cat.name + " " + n)) n++;
    id = mintServiceId(cat.id + "-", new Set(services.map(s => s.id)));
    name = cat.name + " " + n;
  }
  const svc = { id, name, url: cat.url, icon: cat.name.slice(0, 2), color: cat.color, iconColor: "#ffffff" };
  if (cat.slug) svc.brand = cat.slug;
  if (cat.glyph) svc.glyph = cat.glyph;
  services.push(svc);
  store.save(services);
  render();
  markOnboarded();
  return instanceCount(cat);
}

function catalogAddedName(catName, count) {
  return count > 1 ? catName + " " + count : catName;
}

function renderPicker() {
  const q = searchInput.value.trim().toLowerCase();
  grid.innerHTML = "";
  for (const cat of CATALOG) {
    if (q && !cat.name.toLowerCase().includes(q)) continue;
    const t = document.createElement("button");
    t.type = "button";
    t.className = "tile";
    t.title = "Klik untuk menambah " + cat.name;
    const ic = document.createElement("span");
    ic.className = "tileIcon"; ic.style.background = cat.color;
    ic.appendChild(iconVisual({ brand: cat.slug, glyph: cat.glyph, icon: cat.name.slice(0, 2), name: cat.name, iconColor: "#ffffff" }, 28));
    const nm = document.createElement("span");
    nm.className = "tileName"; nm.textContent = cat.name;
    t.append(ic, nm);
    const badge = document.createElement("span");
    badge.className = "tileBadge";
    const n0 = instanceCount(cat);
    badge.textContent = n0 ? "\u00d7" + n0 : "";
    badge.hidden = !n0;
    t.appendChild(badge);
    // Click = add right away; there is no select-then-confirm step.
    // Only this tile's badge is updated, the grid is not re-rendered,
    // so the panel stays open and the click target stays attached.
    t.addEventListener("click", () => {
      const n = addCatalogService(cat);
      badge.textContent = "\u00d7" + n;
      badge.hidden = false;
      // S16 (v0.17.2): say what was added — the panel stays
      // open for adding more, but the click is no longer silent.
      showToast(catalogAddedName(cat.name, n) + " ditambahkan.");
    });
    grid.appendChild(t);
  }
  if (!grid.children.length) {
    const d = document.createElement("div");
    d.className = "pickerEmpty";
    d.textContent = "Tidak ada layanan yang cocok dengan \"" + searchInput.value.trim() + "\". Coba kata lain, atau tambah lewat form custom URL di bawah.";
    grid.appendChild(d);
  }
}

function markOnboarded() { localStorage.setItem("sodium.onboarded", "1"); scheduleConfigSave(); }

async function openPicker() {
  searchInput.value = "";
  el("pickerSkip").textContent = localStorage.getItem("sodium.onboarded") ? "Tutup" : "Lewati";
  renderPicker();
  if (await openPanel(pickerPanel)) searchInput.focus();
}

// Right-click menu actions: pin, disable, and the door to the
// Kelola panel.
el("ctxPin").addEventListener("click", async () => {
  if (!ctxService) return;
  togglePin(ctxService);
  // From the parked grid (v0.19.0), simple toggles hand the
  // user back to the grid they came from.
  if (ctxFromParked && parkedServices().length) { await openParked(); return; }
  await closePanels();
});
el("ctxSplit").addEventListener("click", async () => {
  if (!ctxService) return;
  const s = ctxService;
  await closePanels();
  // With no main service yet there is nothing to accompany:
  // the service simply becomes the main one.
  if (!activeId) { switchTo(s); return; }
  if (!splitOn) await enterSplit(false);
  // R36: the gate can still fail between menu and click — say
  // so instead of returning to the service without a word.
  if (!splitOn) { showToast("Tampilan split tidak tersedia di ukuran jendela ini."); return; } // the gate failed between menu and click
  if (companionId !== s.id) await setCompanion(s);
});
el("ctxDisable").addEventListener("click", async () => {
  if (!ctxService) return;
  await setServiceDisabled(ctxService, !disabled.has(ctxService.id));
  if (ctxFromParked && parkedServices().length) { await openParked(); return; }
  await closePanels();
});
el("ctxManage").addEventListener("click", async () => {
  await openManage();
});
el("addBtn").addEventListener("click", openPicker);
searchInput.addEventListener("input", renderPicker);
el("pickerSkip").addEventListener("click", async () => { markOnboarded(); await closePanels(); });

// Custom-service icon choice: a glyph from the generic set, or an
// uploaded image; with neither, the service starts with its name's
// initials and (as before) a best-effort favicon fetch after adding.
let customImg = null;
let customGlyph = null;
function clearCustomImg() {
  customImg = null;
  el("cIconPreview").hidden = true;
  el("cIconPreview").removeAttribute("src");
}
function paintCustomGlyphs() {
  const box = el("customGlyphs");
  box.innerHTML = "";
  for (const key of Object.keys(GLYPHS)) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "glyphBtn" + (key === customGlyph ? " sel" : "");
    b.title = GLYPH_LABELS[key] || key;
    b.setAttribute("aria-label", b.title);
    b.innerHTML = glyphSvg(key, 20, "currentColor");
    b.addEventListener("click", () => {
      customGlyph = customGlyph === key ? null : key;
      if (customGlyph) clearCustomImg();
      paintCustomGlyphs();
    });
    box.appendChild(b);
  }
}
paintCustomGlyphs();
el("cUploadBtn").addEventListener("click", () => el("cIconFile").click());
el("cIconPreview").addEventListener("click", clearCustomImg);
// The preview image is a click target (click = discard the image),
// so it needs a keyboard path too: it carries tabindex/role in the
// markup, and Enter/Space do what a click does.
el("cIconPreview").addEventListener("keydown", (e) => {
  if (e.key === "Enter" || e.key === " ") {
    e.preventDefault();
    clearCustomImg();
  }
});
el("cIconFile").addEventListener("change", async (e) => {
  const f = e.target.files[0];
  e.target.value = "";
  if (!f) return;
  try {
    customImg = await processIconFile(f);
    customGlyph = null;
    paintCustomGlyphs();
    el("cIconPreview").src = customImg;
    el("cIconPreview").hidden = false;
  } catch { /* unreadable file: keep the glyph / initials icon */ }
});
el("cName").addEventListener("input", () => { el("customErr").hidden = true; });
el("cUrl").addEventListener("input", () => { el("customErr").hidden = true; el("customHttpWarn").hidden = !isInsecureUrl(el("cUrl").value); });
el("customAdd").addEventListener("click", async () => {
  const name = el("cName").value.trim();
  const rawUrl = el("cUrl").value.trim();
  // Empty name/URL used to stop silently; say what is missing,
  // inline, and focus the first invalid field.
  const cerr = el("customErr");
  if (!name) { cerr.textContent = "Nama layanan wajib diisi."; cerr.hidden = false; el("cName").focus(); return; }
  if (!rawUrl) { cerr.textContent = "URL layanan wajib diisi."; cerr.hidden = false; el("cUrl").focus(); return; }
  const checked = validateServiceUrl(rawUrl);
  if (!checked.ok) { cerr.textContent = checked.error; cerr.hidden = false; el("cUrl").focus(); return; }
  cerr.hidden = true;
  const url = checked.url;
  // Konfirmasi HTTP di bawah sekalian menjadi pengakuan yang
  // disimpan (httpAck), jadi layanan tidak ditanya lagi saat
  // pertama dibuka. Loopback bebas konfirmasi.
  const httpAck = isInsecureUrl(url);
  // Simpan (dipakai jalur langsung dan jalur konfirmasi HTTP):
  // duplikat tetap ditanya sekali, seperti sebelumnya.
  const save = async () => {
    const dup = serviceUrlInUse(checked.key, null);
    if (dup) {
      // Same URL, new service: usually a second account (fine),
      // sometimes a typo (not fine) — ask once, then proceed.
      openConfirm({
        title: "URL sudah dipakai",
        body: "URL ini sudah dipakai layanan \"" + dup.name + "\". Tambah sebagai layanan baru?",
        okLabel: "Tetap tambah",
        returnTo: pickerPanel,
        onOk: async () => { await addCustomService(name, url, httpAck); },
      });
      return;
    }
    await addCustomService(name, url, httpAck);
  };
  // Peringatan HTTP (v0.18.2): URL http:// non-loopback tetap
  // diizinkan, tapi minta konfirmasi sekali lagi sebelum simpan.
  if (httpAck) {
    openConfirm({
      title: "Koneksi tidak aman",
      body: "Layanan ini memakai http://, bukan https://, jadi data yang dikirim bisa disadap di jaringan. Lanjutkan hanya bila kamu percaya jaringan ini.",
      okLabel: "Tetap tambah",
      returnTo: pickerPanel,
      onOk: save,
    });
    return;
  }
  await save();
});
async function addCustomService(name, url, httpAck) {
  const id = mintServiceId(slugPrefix(name) + "-", new Set(services.map(s => s.id)));
  const svc = { id, name, url, icon: name.slice(0, 2) };
  if (httpAck) svc.httpAck = true;
  if (customGlyph) svc.glyph = customGlyph;
  if (customImg) svc.img = customImg;
  services.push(svc);
  if (!customImg) fetchFaviconFor(svc);
  store.save(services); render();
  el("cName").value = ""; el("cUrl").value = "";
  el("customHttpWarn").hidden = true;
  customGlyph = null;
  paintCustomGlyphs();
  clearCustomImg();
  markOnboarded();
  await closePanels();
}

// Favicons for custom services, best effort in order: Google,
// DuckDuckGo, the site's own /favicon.ico. CORS-readable results
// are stored as data URLs (work offline); runs once, kept in svc.img.
function faviconSources(host) {
  return [
    "https://www.google.com/s2/favicons?domain=" + host + "&sz=128",
    "https://icons.duckduckgo.com/ip3/" + host + ".ico",
    "https://" + host + "/favicon.ico",
  ];
}
function faviconAsDataUrl(url) {
  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    const to = setTimeout(() => resolve(null), 6000);
    img.onload = () => {
      clearTimeout(to);
      try {
        const w = Math.min(64, img.naturalWidth || 64);
        const h = Math.min(64, img.naturalHeight || 64);
        const c = document.createElement("canvas");
        c.width = w; c.height = h;
        c.getContext("2d").drawImage(img, 0, 0, w, h);
        resolve(c.toDataURL("image/png"));
      } catch { resolve(null); }
    };
    img.onerror = () => { clearTimeout(to); resolve(null); };
    img.src = url;
  });
}
async function fetchFaviconFor(s) {
  if (s.img || s.brand) return;
  const host = hostOf(s.url);
  if (!host) return;
  for (const u of faviconSources(host)) {
    const d = await faviconAsDataUrl(u);
    if (d) { s.img = d; s.favicon = true; store.save(services); render(); return; }
  }
  s.img = faviconSources(host)[0];
  s.favicon = true;
  store.save(services); render();
}

// Service actions, shared by the right-click menu (quick actions) and
// the Kelola layanan panel (full management, v0.4.0).
function togglePin(s) {
  const nowPinned = !pinned.has(s.id);
  if (nowPinned) pinned.add(s.id); else pinned.delete(s.id);
  store.savePinned(pinned);
  invoke("set_pinned", { id: s.id, pinned: nowPinned });
  render();
}

// Disable = destroy the webview completely (RAM freed, nothing runs),
// but keep the profile folder: cookies/session survive on disk, so
// re-enabling never asks for a new login. That is why this uses
// close_webview, NOT close_service — close_service deletes the profile
// folder (the v0.8.7 bug: disabling WhatsApp wiped its login, so it
// asked for a QR scan again on re-enable).
async function setServiceDisabled(s, off) {
  const id = s.id;
  if (!off) {
    disabled.delete(id);
  } else {
    // Split view edge cases (v0.9.0): disabling the companion
    // empties its slot (the picker returns if split is still
    // on); disabling the main service collapses split entirely
    // (the companion is parked by split_exit, never closed).
    if (splitOn && companionId === id) await clearCompanion();
    else if (splitOn && activeId === id) await exitSplit();
    disabled.add(id);
    crashedServices.delete(id);
    await invoke("close_webview", { id });
    if (activeId === id) {
      activeId = null;
      if (localStorage.getItem("sodium.lastActive") === id) localStorage.removeItem("sodium.lastActive"); scheduleConfigSave();
      el("activeName").textContent = "Sodium Dev";
      el("welcome").style.display = "";
      showZoom();
    }
  }
  store.saveDisabled(disabled);
  render();
}

// Duplicate with a fresh, empty profile: same URL, icon and colours,
// next free number in the name ("WhatsApp 2", "WhatsApp 3", ...). No
// session or cookie is copied, so the copy is a clean sign-in for a
// different account. Pin and disabled state are per-service and are
// not inherited: the new id is in neither set. The copy is inserted
// right under the source, so its group stays one block.
function duplicateService(srcSvc) {
  const base = srcSvc.name.replace(/\s+\d+$/, "");
  let n = 2;
  while (services.some(s => s.name === base + " " + n)) n++;
  const copy = { ...srcSvc, id: mintServiceId(srcSvc.id.slice(0, 55) + "-d", new Set(services.map(s => s.id))), name: base + " " + n };
  // The copy is a fresh service: it has not been asked about
  // permissions yet, so the first-open dialog appears for it too
  // (its inherited notif/media values become the dialog's initial
  // choices).
  delete copy.permAsked;
  // The copy goes right under the source, so the group stays one
  // block (v0.17.1: push to the end used to split the group in two).
  const idx = services.indexOf(srcSvc);
  services.splice(idx === -1 ? services.length : idx + 1, 0, copy);
  store.save(services);
  pushNotifPolicy(copy);
  pushMediaPolicy(copy);
  render();
  return copy;
}

// Delete removes the service from the list; its profile folder stays
// on disk either way, so re-adding it later restores the login.
// (close_webview, not close_service: the latter deletes the profile —
// see the v0.8.7 note in setServiceDisabled.)
async function deleteService(id) {
  // Same split edge cases as disabling: a deleted companion
  // empties the slot; a deleted main service collapses split.
  if (splitOn && companionId === id) await clearCompanion();
  else if (splitOn && activeId === id) await exitSplit();
  services = services.filter(x => x.id !== id);
  store.save(services);
  if (pinned.has(id)) { pinned.delete(id); store.savePinned(pinned); invoke("set_pinned", { id, pinned: false }); }
  if (disabled.has(id)) { disabled.delete(id); store.saveDisabled(disabled); }
  crashedServices.delete(id);
  if (activeId === id) {
    activeId = null;
    el("activeName").textContent = "Sodium Dev";
    el("welcome").style.display = "";
  }
  if (localStorage.getItem("sodium.lastActive") === id) localStorage.removeItem("sodium.lastActive"); scheduleConfigSave();
  await invoke("close_webview", { id });
  // Deleting a service also deletes its stored notification
  // history, in memory and in notifications.json. The login
  // profile stays, as the delete copy promises.
  await invoke("notifications_delete_service", { serviceId: id }).catch(() => {});
  inboxItems = inboxItems.filter(x => x.service_id !== id);
  renderInboxBadge(false);
  if (!inboxPanel.hidden) renderInbox();
  render();
}

// ------------------------------------------------------------------
// Edit dialog (v0.8.0): one centred dialog per service, in the spirit
// of Firefox/Zen container settings — name, URL, group, the icon
// editor, tile/logo colours, pin & disable switches, duplicate.
// The old standalone icon panel is gone: icon editing lives here.
//
// The icon editor works on a draft (mode + glyph + text + image +
// hue + colours) with a live preview; nothing lands until Simpan.
// Modes: "brand" (catalog logo), "glyph" (generic SVG), "text"
// (1-2 initials), "image" (uploaded image / favicon, with a hue
// slider). Saving a non-brand mode clears the fields it overrides,
// so an explicit user choice always wins over the brand logo.
const COLOR_SWATCHES = ["#ffffff", "#e8eaf0", "#9aa3b5", "#14161a", "#f5c518", "#1faa55", "#229ed9", "#1877f2", "#5865f2", "#c13584", "#e60023", "#ee4d2d", "#ff4500", "#42b549", "#611f69", "#b20710"];
let editId = null;
let editDraft = null;
// Snapshot of the whole edit form (fields + icon draft) taken
// when the dialog opens. Implicit dismissals — outside click,
// Escape, switching service — compare against it and ask before
// discarding unsaved changes; the explicit Batal button and a
// successful Simpan never ask.
let editSnapshot = null;
function editFormState() {
  if (!editDraft) return "";
  return JSON.stringify({
    name: el("editName").value,
    url: el("editUrl").value,
    group: el("editGroup").value,
    pin: el("editPin").checked,
    disabled: el("editDisabled").checked,
    notif: el("editNotif").value,
    media: el("editMedia").value,
    zoom: el("editZoom").value,
    draft: editDraft,
  });
}
function editIsDirty() {
  return !!(editId && editDraft && editSnapshot !== null && editFormState() !== editSnapshot);
}

function catalogFor(s) {
  return CATALOG.find(c => hostOf(c.url) === hostOf(s.url)) || null;
}

function refreshGroupDatalist() {
  const dl = el("groupNames");
  dl.innerHTML = "";
  // The persistent group list (which already unions in every
  // service-derived group) plus any straggler, sorted.
  const all = [...groups];
  for (const s of services) {
    const g = groupOf(s);
    if (g && !all.some(x => sameGroupName(x, g))) all.push(g);
  }
  for (const g of all.sort()) {
    const o = document.createElement("option");
    o.value = g;
    dl.appendChild(o);
  }
}

async function openEditDialog(s, opts) {
  // keepDraft (T4): returning from Settings reopens the
  // dialog with the unsaved draft intact —
  // the form fields still hold the user's edits (the panel was
  // only hidden, never rebuilt) and editDraft/editSnapshot are
  // untouched. Rebuilding here would silently throw the draft
  // away; retaking the snapshot would mark the dirty draft
  // clean, so both are skipped in this mode.
  const keep = !!(opts && opts.keepDraft && editId === s.id && editDraft && editSnapshot !== null);
  if (!keep) {
    editId = s.id;
    editDraft = {
      mode: s.img ? "image" : (s.glyph ? "glyph" : (s.brand ? "brand" : "text")),
      glyph: s.glyph || "bag",
      text: (s.icon && !/[^\x00-\x7F]/.test(s.icon)) ? s.icon : s.name.slice(0, 2),
      img: s.img || null,
      favicon: !!s.favicon,
      hue: s.hue || 0,
      color: s.color || "#262a33",
      iconColor: s.iconColor || "#ffffff",
    };
    el("editName").value = s.name;
    el("editUrl").value = s.url;
    el("editGroup").value = s.group || "";
    el("editPin").checked = pinned.has(s.id);
    el("editDisabled").checked = disabled.has(s.id);
    el("editNotif").value = notifModeOf(s);
    el("editMedia").value = mediaModeOf(s);
    el("editZoom").value = zoomByService[s.id] ? String(zoomByService[s.id]) : "";
    el("editIconMsg").textContent = "";
    el("editErr").hidden = true;
  }
  refreshGroupDatalist();
  paintEditWarn();
  paintEditIcon();
  await openPanel(editPanel);
  if (!keep) editSnapshot = editFormState();
}

function paintEditWarn() {
  const s = services.find(x => x.id === editId);
  const warn = el("editWarn");
  if (!s) { warn.hidden = true; return; }
  const oldHost = hostOf(s.url);
  const nh = hostOf(el("editUrl").value.trim());
  warn.hidden = !(nh && oldHost && nh !== oldHost);
  if (!warn.hidden) {
    warn.textContent = "Host berubah (" + oldHost + " → " + nh + "): webview layanan ditutup dan dibuka ulang pakai alamat baru. Sesi login lama tetap tersimpan di profil layanan ini.";
  }
}
el("editUrl").addEventListener("input", paintEditWarn);
el("editName").addEventListener("input", paintEditIcon);
el("editGroup").addEventListener("input", () => upperGroupInput(el("editGroup")));
el("editIconText").addEventListener("input", () => {
  if (!editDraft) return;
  editDraft.text = el("editIconText").value;
  paintEditPreview();
});

function paintSwatches(container, key) {
  container.innerHTML = "";
  for (const c of COLOR_SWATCHES) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "swatch" + (editDraft[key].toLowerCase() === c ? " sel" : "");
    // R30: the selected swatch must be announced, not just tinted.
    b.setAttribute("aria-pressed", editDraft[key].toLowerCase() === c ? "true" : "false");
    b.style.background = c;
    b.title = c;
    b.setAttribute("aria-label", "Warna " + c);
    b.addEventListener("click", () => { editDraft[key] = c; paintEditIcon(); });
    container.appendChild(b);
  }
}

function paintGlyphGrid(container, selected, onPick) {
  container.innerHTML = "";
  for (const key of Object.keys(GLYPHS)) {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "glyphBtn" + (key === selected ? " sel" : "");
    // R30: the selected glyph must be announced, not just tinted.
    b.setAttribute("aria-pressed", key === selected ? "true" : "false");
    b.title = GLYPH_LABELS[key] || key;
    b.setAttribute("aria-label", b.title);
    b.innerHTML = glyphSvg(key, 20, "currentColor");
    b.addEventListener("click", () => onPick(key));
    container.appendChild(b);
  }
}

// The service object the draft would produce, for the live preview.
function draftVisual() {
  const s = services.find(x => x.id === editId);
  const cat = s ? catalogFor(s) : null;
  return {
    brand: editDraft.mode === "brand" ? ((s && s.brand) || (cat && cat.slug) || null) : null,
    glyph: editDraft.mode === "glyph" ? editDraft.glyph : null,
    icon: editDraft.text || ((s && s.name) || "?").slice(0, 2),
    name: (s && s.name) || "",
    iconColor: editDraft.iconColor,
  };
}

function paintEditPreview() {
  if (!editDraft) return;
  const pv = el("editPreview");
  pv.innerHTML = "";
  pv.style.background = editDraft.color;
  if (editDraft.mode === "image" && editDraft.img) {
    const im = document.createElement("img");
    im.className = "svcImg"; im.src = editDraft.img; im.alt = "";
    const f = imgFilter(editDraft); if (f) im.style.filter = f;
    pv.appendChild(im);
  } else {
    pv.appendChild(iconVisual(draftVisual(), 28));
  }
}

function paintEditIcon() {
  const s = services.find(x => x.id === editId);
  if (!s || !editDraft) return;
  const cat = catalogFor(s);
  el("modeBrand").hidden = !(s.brand || (cat && cat.slug));
  el("modeImage").hidden = !editDraft.img;
  for (const b of el("editModes").querySelectorAll("button")) {
    b.classList.toggle("sel", b.dataset.mode === editDraft.mode);
    // R30: the active icon mode must be announced, not just tinted.
    b.setAttribute("aria-pressed", b.dataset.mode === editDraft.mode ? "true" : "false");
  }
  el("glyphGrid").hidden = editDraft.mode !== "glyph";
  if (editDraft.mode === "glyph") {
    paintGlyphGrid(el("glyphGrid"), editDraft.glyph, (k) => { editDraft.glyph = k; paintEditIcon(); });
  }
  el("editIconText").hidden = editDraft.mode !== "text";
  if (document.activeElement !== el("editIconText")) el("editIconText").value = editDraft.text;
  const hasImg = !!editDraft.img;
  const imgActive = hasImg && editDraft.mode === "image";
  el("editImgPreview").hidden = !hasImg;
  if (hasImg) {
    el("editImgPreview").src = editDraft.img;
    el("editImgPreview").style.filter = imgActive ? imgFilter(editDraft) : "";
  }
  el("editRemoveImg").hidden = !hasImg;
  el("hueRow").hidden = !imgActive;
  if (imgActive) {
    el("hueRange").value = String(editDraft.hue);
    el("hueVal").textContent = String(editDraft.hue);
  }
  // An uploaded image covers the whole tile, so a logo colour
  // cannot apply to it: that row is hidden while an image is used.
  el("editLogoColorRow").hidden = imgActive;
  paintSwatches(el("editTilePalette"), "color");
  paintSwatches(el("editLogoPalette"), "iconColor");
  paintEditPreview();
}

for (const b of el("editModes").querySelectorAll("button")) {
  b.addEventListener("click", () => {
    if (!editDraft) return;
    editDraft.mode = b.dataset.mode;
    paintEditIcon();
  });
}
el("editUploadBtn").addEventListener("click", () => el("editIconFile").click());
el("editIconFile").addEventListener("change", async (e) => {
  const f = e.target.files[0];
  e.target.value = "";
  if (!f || !editDraft) return;
  try {
    // Draft only: the image lands when Simpan is clicked.
    editDraft.img = await processIconFile(f);
    editDraft.favicon = false;
    editDraft.mode = "image";
    el("editIconMsg").textContent = "";
    paintEditIcon();
  } catch (err) {
    el("editIconMsg").textContent = String(err && err.message || err);
  }
});
el("editRemoveImg").addEventListener("click", () => {
  if (!editDraft) return;
  editDraft.img = null;
  editDraft.favicon = false;
  editDraft.hue = 0;
  if (editDraft.mode === "image") {
    const s = services.find(x => x.id === editId);
    const cat = s ? catalogFor(s) : null;
    editDraft.mode = (s && s.brand) || (cat && cat.slug) ? "brand" : "glyph";
  }
  paintEditIcon();
});
el("hueRange").addEventListener("input", () => {
  if (!editDraft) return;
  editDraft.hue = Number(el("hueRange").value) || 0;
  el("hueVal").textContent = String(editDraft.hue);
  paintEditPreview();
  if (editDraft.img) el("editImgPreview").style.filter = imgFilter(editDraft);
});
el("hueReset").addEventListener("click", () => {
  if (!editDraft) return;
  editDraft.hue = 0;
  paintEditIcon();
});
el("editDuplicate").addEventListener("click", async () => {
  const s = services.find(x => x.id === editId);
  if (!s) return;
  // S24: duplicating throws the draft away, like Batal — ask
  // first when there is one (confirmDiscardEdit names the
  // service, as it does for Batal).
  if (editIsDirty()) {
    confirmDiscardEdit(async () => { duplicateService(s); await openManage(); });
    return;
  }
  editId = null; editDraft = null; editSnapshot = null;
  duplicateService(s);
  await openManage();
});
el("editCancel").addEventListener("click", async () => {
  // The explicit Batal button used to throw the draft away
  // without asking, while the implicit ways out (Esc, outside
  // click, switching service) all ask first (T3). Ask here too.
  if (editIsDirty()) { confirmDiscardEdit(() => openManage()); return; }
  editId = null; editDraft = null; editSnapshot = null;
  await openManage();
});
el("editName").addEventListener("input", () => { el("editErr").hidden = true; });
el("editUrl").addEventListener("input", () => { el("editErr").hidden = true; });
el("editSave").addEventListener("click", async () => {
  const s = services.find(x => x.id === editId);
  if (!s || !editDraft) return;
  const name = el("editName").value.trim();
  const rawUrl = el("editUrl").value.trim();
  // Empty name/URL used to stop silently; say what is missing,
  // inline, and focus the first invalid field.
  const eerr = el("editErr");
  if (!name) { eerr.textContent = "Nama layanan wajib diisi."; eerr.hidden = false; el("editName").focus(); return; }
  if (!rawUrl) { eerr.textContent = "URL layanan wajib diisi."; eerr.hidden = false; el("editUrl").focus(); return; }
  const checked = validateServiceUrl(rawUrl);
  if (!checked.ok) { eerr.textContent = checked.error; eerr.hidden = false; el("editUrl").focus(); return; }
  eerr.hidden = true;
  const url = checked.url;
  const dup = serviceUrlInUse(checked.key, s.id);
  const proceed = async () => {
    // URL baru http non-loopback butuh pengakuan baru, kecuali
    // layanan ini sudah mengakuinya untuk host yang sama.
    // Mengubah https menjadi http, atau pindah host http,
    // selalu ditanya lagi di sini.
    const hostKey = (u) => { try { return new URL(u).hostname.toLowerCase(); } catch { return ""; } };
    const mustAsk = needsHttpAck(url) && url !== s.url
      && !(s.httpAck === true && needsHttpAck(s.url) && hostKey(s.url) === hostKey(url));
    if (mustAsk) {
      openConfirm({
        title: "Koneksi tidak aman",
        body: "URL baru layanan ini memakai http://, bukan https://, jadi data yang dikirim bisa disadap di jaringan. Lanjutkan hanya bila kamu percaya jaringan ini.",
        okLabel: "Tetap simpan",
        returnTo: editPanel,
        onOk: async () => { await saveEditService(s, name, url, true); },
      });
      return;
    }
    await saveEditService(s, name, url, false);
  };
  if (dup) {
    openConfirm({
      title: "URL sudah dipakai",
      body: "URL ini sudah dipakai layanan \"" + dup.name + "\". Simpan \"" + name + "\" dengan URL yang sama?",
      okLabel: "Tetap simpan",
      returnTo: editPanel,
      onOk: proceed,
    });
    return;
  }
  await proceed();
});
el("editDelete").addEventListener("click", () => {
  const s = services.find(x => x.id === editId);
  if (s) askDeleteService(s);
});
async function saveEditService(s, name, url, httpConfirmed) {
  const urlChanged = url !== s.url;
  const wasDisabled = disabled.has(s.id);
  const wantDisabled = el("editDisabled").checked;
  const wantPin = el("editPin").checked;

  // Pengakuan http: konfirmasi edit menyimpannya, URL yang
  // tidak lagi butuh pengakuan (https atau loopback)
  // mengosongkannya. URL http yang tidak berubah, atau pindah
  // jalur di host yang sama, mempertahankan pengakuan lama.
  if (httpConfirmed) s.httpAck = true;
  else if (!needsHttpAck(url)) delete s.httpAck;

  s.name = name;
  const grp = normalizeGroupName(el("editGroup").value);
  if (grp) s.group = grp; else delete s.group;
  // A group name typed here joins the persistent group list
  // (v0.8.8), so the group survives even its last service leaving.
  if (grp && !groups.some(g => sameGroupName(g, grp))) {
    groups.push(grp);
    saveGroups();
  }
  // Notification mode: only non-default values are stored, like
  // the group above; "allow" is the absence of the field.
  const wantNotif = el("editNotif").value;
  if (wantNotif === "default" || wantNotif === "deny") s.notif = wantNotif; else delete s.notif;
  // Microphone/camera mode: same storage semantics as notif.
  const wantMedia = el("editMedia").value;
  if (wantMedia === "default" || wantMedia === "deny") s.media = wantMedia; else delete s.media;
  // Field pengecualian adblock lama dibersihkan saat edit
  // disimpan; config lama tidak error, hanya diabaikan.
  delete s.adblock;
  const wantZoom = parseFloat(el("editZoom").value);
  if (ZOOM_STEPS.includes(wantZoom)) zoomByService[s.id] = wantZoom; else delete zoomByService[s.id];
  localStorage.setItem("sodium.zoomByService", JSON.stringify(zoomByService)); scheduleConfigSave();
  invoke("set_service_zoom", { id: s.id, scale: zoomFor(s.id) }).catch(() => {});
  showZoom();

  // Icon draft: the chosen mode clears whatever it overrides, so
  // the explicit choice always wins over the brand logo.
  const cat = catalogFor(s);
  if (editDraft.mode === "image" && editDraft.img) {
    s.img = editDraft.img;
    if (editDraft.favicon) s.favicon = true; else delete s.favicon;
    delete s.glyph;
    if (editDraft.hue) s.hue = editDraft.hue; else delete s.hue;
  } else if (editDraft.mode === "glyph") {
    s.glyph = editDraft.glyph;
    delete s.img; delete s.favicon; delete s.brand; delete s.hue;
  } else if (editDraft.mode === "text") {
    s.icon = editDraft.text.trim() || name.slice(0, 2);
    delete s.glyph; delete s.img; delete s.favicon; delete s.brand; delete s.hue;
  } else {
    const slug = s.brand || (cat && cat.slug);
    if (slug) s.brand = slug;
    delete s.glyph; delete s.img; delete s.favicon; delete s.hue;
  }
  s.color = editDraft.color;
  s.iconColor = editDraft.iconColor;
  if (activeId === s.id) el("activeName").textContent = name;
  editId = null; editDraft = null; editSnapshot = null;
  store.save(services);
  if (wantPin !== pinned.has(s.id)) togglePin(s);
  pushNotifPolicy(s);
  pushMediaPolicy(s);
  render();

  if (urlChanged) {
    s.url = url;
    store.save(services);
    // close_webview, not close_service: a URL edit must not throw away
    // the saved login (close_service deletes the profile folder).
    await invoke("close_webview", { id: s.id });
    if (!s.brand && s.favicon) {
      delete s.img;
      delete s.favicon;
      store.save(services);
      fetchFaviconFor(s);
    }
    render();
    if (activeId === s.id && !wantDisabled) await switchTo(s);
    // A companion whose URL changed had its webview closed
    // above (and Rust cleared its companion slot): re-create it
    // at the new URL so the right pane does not stay empty.
    if (splitOn && companionId === s.id && !wantDisabled) await setCompanion(s);
  }
  if (wantDisabled !== wasDisabled) await setServiceDisabled(s, wantDisabled);
  render();
  await openManage();
}

// ------------------------------------------------------------------
// Small confirm dialog (used for service deletion from the Kelola
// list): a real modal, not a two-click arm. `returnTo` names a
// panel that cancelling reopens instead of closing everything —
// the discard-changes confirmation uses it to hand the user back
// to the edit dialog with the draft untouched.
let confirmAction = null;
let confirmCancelAction = null;
let confirmFromManage = false;
let confirmReturnTo = null;
function openConfirm({ title, body, okLabel, onOk, onCancel, fromManage, returnTo }) {
  // A dialog replaced before it was answered counts as
  // refused for the caller still waiting on it.
  if (confirmCancelAction) {
    const pendingCancel = confirmCancelAction;
    confirmCancelAction = null;
    pendingCancel();
  }
  el("confirmTitle").textContent = title;
  el("confirmBody").textContent = body;
  el("confirmOk").textContent = okLabel || "Hapus";
  confirmAction = onOk || null;
  confirmCancelAction = onCancel || null;
  confirmFromManage = !!fromManage;
  confirmReturnTo = returnTo || null;
  // A confirm opened from the notification drawer (v0.19.0)
  // suspends the drawer instead of closing it: remember the
  // exact drawer state so cancelling hands it back, pinned
  // or temporary alike.
  if ((returnTo === inboxPanel &&
        (drawerState === "inbox" || drawerState === "inboxPinned")) ||
      (returnTo === dlPanel &&
        (drawerState === "downloads" || drawerState === "downloadsOverPin"))) {
    drawerReturn = drawerState;
  }
  openPanel(confirmPanel).then((ok) => { if (ok) el("confirmCancel").focus(); });
}
async function cancelConfirm() {
  const onCancel = confirmCancelAction;
  confirmAction = null;
  confirmCancelAction = null;
  try {
    if (confirmReturnTo === inboxPanel || confirmReturnTo === dlPanel) {
      // Back to the drawer: closePanels restores drawerReturn.
      confirmReturnTo = null;
      confirmFromManage = false;
      await closePanels();
      return;
    }
    if (confirmReturnTo) {
      const p = confirmReturnTo;
      confirmReturnTo = null;
      confirmFromManage = false;
      await openPanel(p);
      return;
    }
    if (confirmFromManage) { confirmFromManage = false; await openManage(); }
    else await closePanels();
  } finally {
    if (onCancel) onCancel();
  }
}
el("confirmCancel").addEventListener("click", cancelConfirm);
el("confirmOk").addEventListener("click", async () => {
  if (el("confirmOk").disabled) return;
  el("confirmOk").disabled = true;
  el("confirmCancel").disabled = true;
  const okLabel = el("confirmOk").textContent;
  el("confirmOk").textContent = t("common.working");
  const f = confirmAction;
  const back = confirmFromManage;
  confirmAction = null; confirmCancelAction = null; confirmFromManage = false; confirmReturnTo = null;
  drawerReturn = null; // the action decides where we land
  if (drawerState === "inbox" || drawerState === "downloads") drawerState = "closed";
  await closePanels();
  // A throwing action used to skip the return trip below (T5):
  // guard it so the user always lands back where the dialog
  // promised, and say what failed instead of vanishing.
  if (f) {
    try { await f(); }
    catch (err) { showToast("Tindakan gagal: " + (err && err.message ? err.message : String(err || "gagal"))); }
  }
  if (back) await openManage();
  el("confirmOk").disabled = false;
  el("confirmCancel").disabled = false;
  el("confirmOk").textContent = okLabel;
});

// Ask before an implicit dismissal throws away a dirty edit
// draft. Confirming clears the draft, closes the panels, then
// runs whatever the dismissal was heading to (if anything).
function confirmDiscardEdit(after) {
  openConfirm({
    title: "Buang perubahan?",
    body: "Dialog edit punya perubahan yang belum disimpan. Buang perubahan itu?",
    okLabel: "Buang",
    returnTo: editPanel,
    onOk: async () => {
      editId = null; editDraft = null; editSnapshot = null;
      await closePanels();
      if (after) after();
    },
  });
}

// Kelola layanan panel (v0.8.0, Container-style like Firefox/Zen):
// a plain list — drag grip, icon, name, status pills, edit (pencil)
// and delete (trash, behind a confirm dialog) — plus the global
// sidebar settings. All per-service editing happens in the edit
// dialog (see openEditDialog above).
const manageList = el("manageList");

// ------------------------------------------------------------------
// Settings panel (v0.12.0): one two-column panel that absorbed
// the standalone Kelola panel, the YouTube adblock panel, the
// top-bar "Hidup bareng" picker and Kelola's header/footer
// settings, per the unified-settings plan (research 28–29 Nov).
// Sections: Layanan (the old Kelola list, moved whole — the
// drag logic below is untouched), Umum, Tampilan, Adblock,
// Data & Tentang. Everything still saves instantly through
// the same stores/commands as before; only the homes moved.
//
// Doors: the sidebar gear (this section's last-used section),
// the sidebar Kelola button (straight to Layanan — managing
// services is the frequent task, so it stays one click), the
// Ctrl+, and a Quick Switcher action
// row. The panel is a normal member of allPanels, so the
// shared machinery gives it the scrim, the exit beat, focus
// restore, and the rule that every service-switch path closes
// it before switching (switchTo closes all panels first).
let settingsSectionName = "umum";
const SET_COLLAPSED_KEY = "sodium.setCollapsed";
// Set when the panel was opened with a return edit dialog:
// the X button then hands the user back to that dialog.
let settingsReturnEditId = null;

async function openSettings(section, opts) {
  if (bootGatePending || appLocked) return;
  if (section) settingsSectionName = section;
  // Grup pertama seksi yang dibuka selalu terbuka (v0.19.10
  // gabungan), supaya isi Pengaturan terlihat sekilas.
  const secEl = settingsPanel.querySelector('.setSection[data-section="' + settingsSectionName + '"]');
  const firstGroup = secEl ? secEl.querySelector(".setGroup[data-group]") : null;
  if (firstGroup) {
    const collapsed = readSetCollapsed();
    for (const g of secEl.querySelectorAll(".setGroup[data-group]")) {
      collapsed[g.dataset.group] = g !== firstGroup;
    }
    try { localStorage.setItem(SET_COLLAPSED_KEY, JSON.stringify(collapsed)); } catch {}
  }
  settingsReturnEditId = (opts && opts.returnEditId) || null;
  paintSettings();
  await openPanel(settingsPanel);
  const tab = settingsPanel.querySelector('.setNavItem[data-section="' + settingsSectionName + '"]');
  if (tab) tab.focus();
}

// Kelola's many return paths (edit dialog Batal/Simpan,
// confirm dialogs, the group prompt) all land here: the
// settings panel at the Layanan section.
async function openManage() {
  await openSettings("layanan");
}

let autostartBusy = false;
let autostartState = null; // {enabled,tray} | null = tidak terbaca
let autostartWant = null; // pilihan terakhir yang gagal, untuk Coba lagi
let autostartError = "";
function paintAutostart() {
  const start = el("autostartToggle"), tray = el("autostartTrayToggle");
  const err = el("autostartErr"), retry = el("autostartRetry"), help = el("autostartTrayHelp");
  if (!autostartState) {
    start.disabled = true; tray.disabled = true;
    err.textContent = autostartError || t("common.statusUnavailable");
    err.hidden = false; retry.hidden = false;
    return;
  }
  start.disabled = autostartBusy;
  start.checked = !!autostartState.enabled;
  tray.checked = !!autostartState.enabled && !!autostartState.tray;
  tray.disabled = autostartBusy || !autostartState.enabled;
  help.textContent = autostartState.enabled ? t("autostart.trayHelp") : t("autostart.trayNeedStart");
  err.textContent = autostartError;
  err.hidden = !autostartError;
  retry.hidden = !autostartError;
}
function autostartDetail(e) {
  const raw = String((e && e.message) || e || "");
  // Sebab dari Rust berbentuk tahap + kode Win32, atau mismatch
  // baca ulang. Tampilkan apa adanya, potong supaya ringkas.
  return raw ? " (" + raw.slice(0, 140) + ")" : "";
}
async function refreshAutostart() {
  if (autostartBusy) return;
  try {
    const st = await invoke("autostart_status");
    autostartState = typeof st === "boolean" ? { enabled: st, tray: st } : { enabled: !!st.enabled, tray: !!st.tray };
    if (!autostartWant) autostartError = "";
  } catch (e) {
    autostartState = null;
    autostartError = t("common.statusUnavailable") + autostartDetail(e);
  }
  paintAutostart();
}
async function applyAutostart(want, focusId) {
  if (autostartBusy) return;
  if (!want.enabled) want.tray = false;
  autostartBusy = true; paintAutostart();
  try {
    const st = await invoke("set_autostart", want);
    const got = typeof st === "boolean" ? { enabled: st, tray: want.tray && st } : { enabled: !!st.enabled, tray: !!st.tray };
    if (got.enabled !== want.enabled || (want.enabled && got.tray !== want.tray)) {
      throw new Error("autostart readback mismatch");
    }
    autostartState = got;
    autostartWant = null;
    autostartError = "";
  } catch (e) {
    // Jangan tampilkan keadaan lama seolah pasti: sebagian
    // tulisan registry bisa sudah mendarat. Baca keadaan
    // sebenarnya, saklar mengikuti itu, pilihan gagal disimpan
    // supaya Coba lagi mengulang perubahan yang sama.
    autostartWant = { ...want };
    try {
      const st = await invoke("autostart_status");
      autostartState = typeof st === "boolean" ? { enabled: st, tray: st } : { enabled: !!st.enabled, tray: !!st.tray };
    } catch (_) {
      autostartState = null;
    }
    autostartError = t("autostart.failed") + autostartDetail(e);
  } finally {
    autostartBusy = false; paintAutostart();
    const focusEl = focusId && el(focusId);
    if (focusEl && !focusEl.disabled) focusEl.focus({ preventScroll: true });
  }
}
function changeAutostart(e) {
  if (autostartBusy || !autostartState) return;
  const want = { enabled: el("autostartToggle").checked, tray: el("autostartTrayToggle").checked };
  applyAutostart(want, e && e.target && e.target.id);
}
el("autostartToggle").addEventListener("change", changeAutostart);
el("autostartTrayToggle").addEventListener("change", changeAutostart);
el("autostartRetry").addEventListener("click", () => {
  if (autostartWant && autostartState) applyAutostart({ ...autostartWant }, "autostartToggle");
  else { autostartWant = null; refreshAutostart(); }
});
// Ukuran buka jendela: pilihan eksplisit disimpan di
// sodium.windowOpenMode dan dibaca Rust sebelum window
// dibuat. Tanpa pilihan, bawaan diputuskan Rust saat
// setup, pengguna lama ingat terakhir dan instalasi baru
// tengah 50%, jadi select menanyakan bawaan itu sekali.
// Mengganti pilihan berlaku pada buka berikut.
let windowOpenModeAsked = false;
function paintWindowOpenMode() {
  const sel = el("windowOpenModeSel");
  if (!sel) return;
  const raw = localStorage.getItem("sodium.windowOpenMode");
  if (["remember", "center", "full"].includes(raw)) { sel.value = raw; return; }
  if (windowOpenModeAsked) return;
  windowOpenModeAsked = true;
  invoke("window_open_mode").then((mode) => {
    if (["remember", "center", "full"].includes(mode)
        && !["remember", "center", "full"].includes(localStorage.getItem("sodium.windowOpenMode"))) {
      sel.value = mode;
    }
  }).catch(() => { windowOpenModeAsked = false; });
}
el("windowOpenModeSel").addEventListener("change", () => {
  const v = el("windowOpenModeSel").value;
  const mode = ["remember", "center", "full"].includes(v) ? v : "remember";
  try { localStorage.setItem("sodium.windowOpenMode", mode); } catch { /* abaikan */ }
  // Tulis segera, bukan debounce: tutup lalu buka lagi
  // harus membaca pilihan baru dari config.json.
  saveConfigNow().catch(() => { scheduleConfigSave(); });
});
function paintSettings() {
  refreshAutostart();
  paintWindowOpenMode();
  renderManage();
  paintAdblockPanel();
  paintMuteSettings();
  paintLockSettings();
  // Default zoom: snap the stored value to the nearest step
  // so the select always shows a real choice.
  let dz = getDefaultZoom();
  if (!ZOOM_STEPS.includes(dz)) {
    dz = ZOOM_STEPS.reduce((a, b) => Math.abs(b - dz) < Math.abs(a - dz) ? b : a, 1);
  }
  el("defaultZoomSel").value = String(dz);
  el("settingsVersion").textContent = appVer ? "Sodium Dev v" + appVer : "Sodium Dev";
  paintLanguageSel();
  paintSettingsSection();
  refreshAliveMarkers();
  paintPerfStatus();
  paintThemeCards();
  paintSettingsSearch();
  paintSetGroups();
  paintRestoreBackupBtn();
}

const SETTINGS_SECTIONS = ["layanan", "umum", "notifikasi", "performa", "tampilan", "keamanan", "adblock", "data"];
function sectionLabel(name) {
  const tab = settingsPanel.querySelector('.setNavItem[data-section="' + name + '"] span');
  return tab ? tab.textContent : name;
}
function paintSettingsSection() {
  for (const b of settingsPanel.querySelectorAll(".setNavItem")) {
    const on = b.dataset.section === settingsSectionName;
    b.classList.toggle("sel", on);
    b.setAttribute("aria-selected", on ? "true" : "false");
    b.tabIndex = on ? 0 : -1;
  }
  for (const sec of settingsPanel.querySelectorAll(".setSection")) {
    sec.hidden = sec.dataset.section !== settingsSectionName;
    if (!sec.hidden) { const sc = sec.querySelector(".setScroll"); if (sc) sc.scrollTop = 0; }
  }
  const sel = el("settingsSectionSel");
  if (sel) {
    if (!sel.options.length) {
      for (const name of SETTINGS_SECTIONS) {
        const o = document.createElement("option"); o.value = name; o.textContent = sectionLabel(name); sel.appendChild(o);
      }
    } else {
      for (const o of sel.options) o.textContent = sectionLabel(o.value);
    }
    sel.value = settingsSectionName;
  }
}
el("settingsSectionSel").addEventListener("change", () => {
  settingsSectionName = el("settingsSectionSel").value;
  paintSettingsSection();
});
function paintPerfStatus() {
  const status = el("perfStatus");
  if (!status) return;
  const seg = el("maxAliveSeg");
  const current = el("maxAlive").value || localStorage.getItem("sodium.maxAlive") || "1";
  if (seg) for (const b of seg.querySelectorAll("button[data-v]")) {
    const on = b.dataset.v === String(current);
    b.classList.toggle("sel", on); b.setAttribute("aria-checked", on ? "true" : "false"); b.tabIndex = on ? 0 : -1;
  }
  const retry = el("perfRetry"), err = el("perfErr");
  if (!aliveKnown || aliveReadFailed) {
    status.textContent = t("common.statusUnavailable");
    if (retry) retry.hidden = false;
    if (err) { err.textContent = t("common.statusUnavailable"); err.hidden = false; }
    return;
  }
  if (retry) retry.hidden = true;
  if (err) err.hidden = true;
  const count = aliveIds.size;
  const limit = Number(current);
  status.textContent = limit === 0
    ? t(count === 1 ? "perf.statusUnlimited.one" : "perf.statusUnlimited.other", { count })
    : t(count === 1 ? "perf.status.one" : "perf.status.other", { count, limit });
}
el("perfRetry").addEventListener("click", async () => { await refreshAliveMarkers(); paintPerfStatus(); });
el("maxAliveSeg").addEventListener("click", (e) => {
  const b = e.target.closest("button[data-v]"); if (!b) return;
  const sel = el("maxAlive"); sel.value = b.dataset.v; sel.dispatchEvent(new Event("change", { bubbles: true })); paintPerfStatus();
});
el("maxAliveSeg").addEventListener("keydown", (e) => {
  if (!["ArrowRight","ArrowLeft","ArrowDown","ArrowUp"].includes(e.key)) return;
  const items = [...el("maxAliveSeg").querySelectorAll("button[data-v]")];
  const i = items.indexOf(document.activeElement); if (i < 0) return;
  e.preventDefault();
  const next = items[(i + (e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length];
  next.focus(); next.click();
});
el("notifPerServiceBtn").addEventListener("click", () => { settingsSectionName = "layanan"; paintSettingsSection(); el("manageFilter").focus(); });

for (const b of settingsPanel.querySelectorAll(".setNavItem")) {
  b.addEventListener("click", () => {
    settingsSectionName = b.dataset.section;
    paintSettingsSection();
  });
}
// Pencarian Pengaturan (v0.20.0): indeks sinonim statis lokal.
// Tambah entri di sini tiap pengaturan baru. Hasil melompat ke
// seksi, membuka grup, menyorot baris, dan memindahkan fokus.
const SETTINGS_INDEX = [
  { id:"services", idLabel:"Layanan", enLabel:"Services", section:"layanan", group:null, target:"#manageFilter", keys:"layanan services service tambah add hapus delete remove edit kelompok group pin aktif active nonaktif inactive disable deactivate saring filter", help:"Tambah layanan Add service Saring layanan Filter services" },
  { id:"service-active", idLabel:"Aktif", enLabel:"Active", section:"layanan", group:null, target:"#manageList", keys:"nonaktifkan parkir disable deactivate inactive aktif active saklar switch", help:"Pilih layanan untuk diedit Choose a service to edit", editService:true },
  { id:"language", idLabel:"Bahasa", enLabel:"Language", section:"umum", group:"bahasa", target:"#languageSel", keys:"bahasa language indonesia english inggris locale terjemahan translation", help:"Ikut sistem Follow system" },
  { id:"startup", idLabel:"Jalankan saat Windows mulai", enLabel:"Start with Windows", section:"umum", group:"startup", target:"#autostartToggle", keys:"otomatis buka auto start startup boot mulai windows login jalankan", help:"Mulai diam di tray Start quietly in tray" },
  { id:"window-open", idLabel:"Saat dibuka", enLabel:"When opened", section:"umum", group:"jendela", target:"#windowOpenModeSel", keys:"jendela window ukuran size tengah center full maximized layar screen buka open posisi position", help:"Ingat terakhir Tengah 50% Full area kerja Remember last Centered 50% Full work area" },
  { id:"startup-tray", idLabel:"Mulai diam di tray", enLabel:"Start quietly in tray", section:"umum", group:"startup", target:"#autostartTrayToggle", keys:"tray diam quiet startup boot windows", help:"Jendela tidak dibuka saat startup The window stays closed at startup" },
  { id:"shortcut", idLabel:"Pintasan ganti cepat", enLabel:"Quick switch shortcut", section:"umum", group:"pintasan", target:"#quickShortcutChange", keys:"pintasan hotkey shortcut alt space ganti cepat quick switch keyboard", help:"" },
  { id:"silent", idLabel:"Mode Senyap", enLabel:"Silent mode", section:"notifikasi", group:"senyap", target:"#muteDurSel", keys:"bisu diam jangan ganggu mute do not disturb senyap silent notifikasi notification", help:"Senyapkan notifikasi sekarang Silence notifications now" },
  { id:"quiet-hours", idLabel:"Jadwal Tenang", enLabel:"Quiet hours", section:"notifikasi", group:"senyap", target:"#muteSchedOn", keys:"jam tenang malam quiet hours schedule jadwal tenang", help:"Jam mulai Start time Jam selesai End time Hari Days" },
  { id:"limit", idLabel:"Batas layanan hidup", enLabel:"Running service limit", section:"performa", group:"hidup", target:"#maxAliveSeg", keys:"hidup bareng lemot memori limit memory slow batas keep awake", help:"Hanya menghitung layanan non-pin Counts non-pinned services only" },
  { id:"free-ram", idLabel:"Bebaskan RAM", enLabel:"Free up RAM", section:"performa", group:"ram", target:"#freeRamBtn", keys:"bersihkan memori tutup layanan free memory close services ram", help:"Menutup layanan yang tidak sedang dipakai Closes services you are not using" },
  { id:"theme", idLabel:"Tema", enLabel:"Theme", section:"tampilan", group:null, target:"#themeCards", keys:"warna gelap terang kaca theme dark light glass obsidian graphite custom galeri gallery tengah malam midnight musiman seasonal tahun baru new year", help:"Tema custom Custom theme Impor tema Import theme Stiker tema Theme stickers" },
  { id:"theme-stickers", idLabel:"Stiker tema", enLabel:"Theme stickers", section:"tampilan", group:null, target:"#newYearStickersToggle", keys:"stiker sticker tahun baru new year tengah malam midnight musiman seasonal balon balloon kembang api fireworks", help:"Stiker tampil hanya saat add-on tema aktif Stickers show only while a theme add-on is active" },
  { id:"icon-size", idLabel:"Ukuran ikon sidebar", enLabel:"Sidebar icon size", section:"tampilan", group:null, target:"#iconSizeSel", keys:"ikon kecil ikon besar icon size sidebar", help:"Sangat kecil Kecil Sedang Besar Extra small Small Medium Large" },
  { id:"zoom", idLabel:"Zoom bawaan", enLabel:"Default zoom", section:"tampilan", group:"zoom", target:"#defaultZoomSel", keys:"perbesar ukuran teks scale text size zoom default bawaan", help:"Layanan dengan zoom sendiri tidak berubah Services with their own zoom do not change" },
  { id:"lock", idLabel:"Kunci Aplikasi dengan PIN", enLabel:"App lock with PIN", section:"keamanan", group:"kunci", target:"#lockOnToggle", keys:"kunci lock pin keamanan security hello wajah face sidik jari fingerprint", help:"PIN bukan enkripsi A PIN is not encryption" },
  { id:"forgot-pin", idLabel:"Lupa PIN", enLabel:"Forgot PIN", section:"keamanan", group:"kunci", target:"#lockForgotDetails", keys:"terkunci reset PIN forgot locked out lupa", help:"Windows Hello config.json sodium.lock" },
  { id:"adblock", idLabel:"Skrip ekstra YouTube", enLabel:"YouTube extra script", section:"adblock", group:null, target:"#adblockToggle", keys:"iklan adblock ads ad blocker youtube skrip script", help:"Cek skrip Check script" },
  { id:"update", idLabel:"Cek pembaruan", enLabel:"Check for updates", section:"data", group:"pembaruan", target:"#settingsUpdateBtn", keys:"update versi baru new version pembaruan", help:"Catatan rilis Release notes Unduh installer Download installer" },
  { id:"export-import", idLabel:"Ekspor konfigurasi", enLabel:"Export configuration", section:"data", group:"konfigurasi", target:"#exportBtn", keys:"cadangan pindah laptop backup transfer ekspor export impor import pulihkan restore", help:"PIN dan sesi login tidak ikut PIN and login sessions are not included" },
  { id:"import", idLabel:"Impor konfigurasi", enLabel:"Import configuration", section:"data", group:"konfigurasi", target:"#importBtn", keys:"cadangan pindah laptop backup transfer impor import", help:"Autostart dan pengaturan kunci tidak diimpor" },
  { id:"restore", idLabel:"Pulihkan cadangan sebelum impor", enLabel:"Restore pre-import backup", section:"data", group:"konfigurasi", target:"#restoreBackupBtn", keys:"cadangan backup pulihkan restore impor import", help:"Belum ada cadangan No backup yet" },
];
let settingsSearchQuery = "";
function normalizeSearch(text) {
  return String(text || "").toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
}
function settingsSearchRank(entry, words) {
  const label = normalizeSearch(entry.idLabel + " " + entry.enLabel);
  const keys = normalizeSearch(entry.keys);
  const help = normalizeSearch(entry.help || "");
  if (words.every(w => label.includes(w))) return 0;
  if (words.every(w => (label + " " + keys).includes(w))) return 1;
  if (words.every(w => (label + " " + keys + " " + help).includes(w))) return 2;
  return -1;
}
function paintSettingsSearch() {
  const input = el("settingsSearch");
  const box = el("settingsSearchResults");
  const count = el("settingsSearchCount");
  input.value = settingsSearchQuery;
  const q = normalizeSearch(settingsSearchQuery.trim());
  box.innerHTML = "";
  if (!q) { box.hidden = true; count.textContent = ""; return; }
  const words = q.split(/\s+/).filter(Boolean);
  const hits = SETTINGS_INDEX
    .map((entry, i) => ({ entry, i, rank: settingsSearchRank(entry, words) }))
    .filter(x => x.rank >= 0)
    .sort((a, b) => a.rank - b.rank || a.i - b.i)
    .map(x => x.entry);
  box.hidden = false;
  count.textContent = hits.length ? t("count.result", { count: hits.length }) : t("settings.nothingFound");
  if (!hits.length) {
    const empty = document.createElement("div");
    empty.className = "settingsSearchEmpty";
    const text = document.createElement("span");
    text.textContent = t("settings.nothingFound");
    const clear = document.createElement("button");
    clear.type = "button"; clear.className = "btnGhost"; clear.textContent = t("settings.clearSearch");
    clear.addEventListener("click", () => { settingsSearchQuery = ""; paintSettingsSearch(); input.focus(); });
    empty.append(text, clear); box.appendChild(empty); return;
  }
  const en = window.SodiumI18n.active === "en";
  for (const hit of hits) {
    const btn = document.createElement("button");
    btn.type = "button"; btn.className = "settingsSearchHit";
    btn.innerHTML = "<strong></strong><span></span>";
    btn.querySelector("strong").textContent = en ? hit.enLabel : hit.idLabel;
    btn.querySelector("span").textContent = sectionLabel(hit.section) + (hit.group ? " · " + hit.group : "");
    btn.addEventListener("click", () => openSettingsSearchHit(hit));
    btn.addEventListener("keydown", (e) => {
      const items = [...box.querySelectorAll(".settingsSearchHit")];
      const i = items.indexOf(btn);
      if (e.key === "ArrowDown" && items[i + 1]) { e.preventDefault(); items[i + 1].focus(); }
      else if (e.key === "ArrowUp") { e.preventDefault(); (items[i - 1] || input).focus(); }
      else if (e.key === "Enter") { e.preventDefault(); openSettingsSearchHit(hit); }
    });
    box.appendChild(btn);
  }
}
function openSettingsSearchHit(hit) {
  settingsSectionName = hit.section;
  paintSettingsSection();
  if (hit.group) openSetGroup(hit.group);
  let target = settingsPanel.querySelector(hit.target);
  if (target && target.hidden) target = target.closest(".setGroup, .setCard") || target;
  if (target && target.disabled && target.id === "autostartTrayToggle") target = el("autostartToggle");
  if (target && target.disabled && target.id === "restoreBackupBtn") target = el("restoreBackupNote") || target;
  const row = target ? (target.closest(".setGroup, .setCard, .mgSetItem, .setRow, .themeCards") || target) : null;
  settingsPanel.querySelectorAll(".searchHit").forEach(n => n.classList.remove("searchHit"));
  if (row) {
    row.classList.add("searchHit");
    row.scrollIntoView({ block: "center" });
    setTimeout(() => row.classList.remove("searchHit"), 2000);
  }
  if (hit.editService) showToast(t("settings.chooseServiceEdit"));
  const focusTarget = target && typeof target.focus === "function" && !target.disabled ? target : row;
  if (focusTarget) {
    if (!focusTarget.hasAttribute("tabindex") && focusTarget === row) focusTarget.setAttribute("tabindex", "-1");
    focusTarget.focus({ preventScroll: true });
  }
}
el("settingsSearch").addEventListener("input", () => {
  settingsSearchQuery = el("settingsSearch").value;
  paintSettingsSearch();
});
// Bahasa (v0.23.0): pilihan sodium.language auto/id/en masuk
// CFG_KEYS, jadi ikut config mirror, ekspor, dan impor. Ganti
// langsung tanpa restart: kamus diterapkan ke DOM yang ada,
// permukaan dinamis yang teksnya dihitung dicat ulang, fokus
// dan panel terbuka tidak dibangun ulang. Bahasa aktif dikirim
// ke Rust supaya tray, dialog file, dan pesan sistem mengikuti.
function paintLanguageSel() {
  const sel = el("languageSel");
  if (sel) sel.value = window.SodiumI18n.pref;
}
function pushLanguageToRust() {
  invoke("set_app_language", { language: window.SodiumI18n.active }).catch(() => {});
}
function repaintLanguageChrome() {
  paintLanguageSel();
  paintMuteChrome(false);
  paintMuteSettings();
  paintQuickShortcut();
  paintParkedBtn();
  refreshNotifBtn();
  refreshSplitBtn();
  refreshUpdateDot();
  const lockBtn = el("lockBtn");
  if (lockBtn) {
    const lockLabel = lockConfigured ? t("lock.lockApp") : t("lock.setupApp");
    lockBtn.title = lockLabel;
    lockBtn.setAttribute("aria-label", lockLabel);
  }
  paintAdblockPanel();
  paintRestoreBackupBtn();
  render();
  if (!inboxPanel.hidden) renderInbox();
  if (!dlPanel.hidden) renderDownloads();
  if (!settingsPanel.hidden) paintSettings();
  if (typeof paintQueue === "function" && svcQueue.length) paintQueue(svcQueue[0]);
}
function resyncLanguage(hadData) {
  const raw = localStorage.getItem("sodium.language");
  const pref = window.SodiumI18n.normalizePref(raw, hadData);
  if (raw !== pref) {
    try { localStorage.setItem("sodium.language", pref); } catch { /* abaikan */ }
    scheduleConfigSave();
  }
  window.SodiumI18n.apply(pref);
  paintLanguageSel();
  pushLanguageToRust();
}
el("languageSel").addEventListener("change", () => {
  const v = el("languageSel").value;
  const pref = ["auto", "id", "en"].includes(v) ? v : "id";
  try { localStorage.setItem("sodium.language", pref); } catch { /* abaikan */ }
  scheduleConfigSave();
  window.SodiumI18n.apply(pref);
  pushLanguageToRust();
  repaintLanguageChrome();
  el("languageSel").focus({ preventScroll: true });
});

el("settingsSearch").addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown") {
    const first = el("settingsSearchResults").querySelector(".settingsSearchHit");
    if (first) { e.preventDefault(); first.focus(); }
    return;
  }
  if (e.key === "Escape" && settingsSearchQuery) {
    e.preventDefault();
    e.stopPropagation();
    settingsSearchQuery = "";
    paintSettingsSearch();
    el("settingsSearch").focus();
  }
});

// Collapsible settings groups (v0.16.11; accordion v0.16.12):
// folded state per group, kept in its own localStorage key — NOT
// a CFG_KEYS entry, because UI presentation state must never ride
// config import/export. Default (v0.16.12): every group closed;
// only a stored `false` entry means open. Accordion per section:
// opening one group closes the others in the same section.
function readSetCollapsed() {
  try {
    const v = JSON.parse(localStorage.getItem(SET_COLLAPSED_KEY) || "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}
function paintSetGroups() {
  const collapsed = readSetCollapsed();
  for (const g of settingsPanel.querySelectorAll(".setGroup[data-group]")) {
    const open = collapsed[g.dataset.group] === false;
    g.dataset.open = open ? "true" : "false";
    const head = g.querySelector(".setGroupHead");
    if (head) head.setAttribute("aria-expanded", open ? "true" : "false");
  }
}
// Open one settings group (and close its siblings in the same
// section, like a head click does), persisting the state. Used
// when code opens a form that lives inside a group — the form
// must be visible, not hidden inside a folded group (T2).
function openSetGroup(name) {
  const g = settingsPanel.querySelector('.setGroup[data-group="' + name + '"]');
  if (!g) return;
  const collapsed = readSetCollapsed();
  const section = g.closest(".setSection");
  const siblings = section ? section.querySelectorAll(".setGroup[data-group]") : [];
  for (const other of siblings) {
    if (other === g) continue;
    other.dataset.open = "false";
    const otherHead = other.querySelector(".setGroupHead");
    if (otherHead) otherHead.setAttribute("aria-expanded", "false");
    collapsed[other.dataset.group] = true;
  }
  g.dataset.open = "true";
  const head = g.querySelector(".setGroupHead");
  if (head) head.setAttribute("aria-expanded", "true");
  collapsed[name] = false;
  try { localStorage.setItem(SET_COLLAPSED_KEY, JSON.stringify(collapsed)); } catch {}
}
for (const head of settingsPanel.querySelectorAll(".setGroupHead")) {
  head.addEventListener("click", () => {
    const g = head.closest(".setGroup");
    if (!g || !g.dataset.group) return;
    const collapsed = readSetCollapsed();
    const nowOpen = g.dataset.open !== "true";
    if (nowOpen) {
      const section = g.closest(".setSection");
      const siblings = section ? section.querySelectorAll(".setGroup[data-group]") : [];
      for (const other of siblings) {
        if (other === g) continue;
        other.dataset.open = "false";
        const otherHead = other.querySelector(".setGroupHead");
        if (otherHead) otherHead.setAttribute("aria-expanded", "false");
        collapsed[other.dataset.group] = true;
      }
    }
    g.dataset.open = nowOpen ? "true" : "false";
    head.setAttribute("aria-expanded", nowOpen ? "true" : "false");
    collapsed[g.dataset.group] = !nowOpen;
    try { localStorage.setItem(SET_COLLAPSED_KEY, JSON.stringify(collapsed)); } catch {}
  });
}
// Tablist keyboard support: arrows move between sections and
// activate them (automatic activation), Home/End jump.
settingsPanel.querySelector(".settingsNav").addEventListener("keydown", (e) => {
  const tabs = [...settingsPanel.querySelectorAll(".setNavItem")];
  const i = tabs.indexOf(document.activeElement);
  if (i < 0) return;
  let j = null;
  if (e.key === "ArrowDown" || e.key === "ArrowRight") j = (i + 1) % tabs.length;
  else if (e.key === "ArrowUp" || e.key === "ArrowLeft") j = (i - 1 + tabs.length) % tabs.length;
  else if (e.key === "Home") j = 0;
  else if (e.key === "End") j = tabs.length - 1;
  if (j === null) return;
  e.preventDefault();
  settingsSectionName = tabs[j].dataset.section;
  paintSettingsSection();
  tabs[j].focus();
});
// Focus trap (T1): while a modal panel (class "picker") is the
// top layer, Tab cycles inside it. The old trap lived here and
// only checked the settings panel, so Tab escaped every other
// dialog (edit, confirm, group prompt, ...) to the sidebar and
// topbar behind the scrim — the scrim starts at left:76px,
// top:42px, so those controls sit outside it and stay
// reachable. Drawers (inbox/dl, class "drawer") are not modal —
// the services stay visible beside them — so they are exempt.
// The focus trap (v0.12.1, T1): Tab inside an open panel must
// cycle within it.
// S19 (v0.17.2): a candidate counts only if it is truly
// visible — a collapsed Settings group keeps its controls
// focusable in the layout tree (visibility:hidden still has an
// offsetParent), so check the computed visibility too.
// S21 (v0.17.2): the floating menus (group menu, download and
// inbox dropdowns, notifications, silent mode) are not panels,
// but a Tab keypress while one is open must stay inside it or
// close it — never escape to the app behind.
function trapCandidates(root) {
  return [...root.querySelectorAll("button, input, select, [href], [tabindex]")]
    .filter(n => {
      if (n.disabled || n.tabIndex < 0 || n.offsetParent === null) return false;
      const style = getComputedStyle(n);
      return style.visibility !== "hidden" && style.display !== "none";
    });
}
document.addEventListener("keydown", (e) => {
  if (e.key !== "Tab") return;
  // S21: a floating menu open means the tab cycle belongs to it.
  const menu = [groupMenu, inboxMenu, dlMenu, notifMenu, muteMenu].find(m => !m.hidden);
  if (menu) {
    const items = trapCandidates(menu);
    if (!items.length) return;
    if (menu.contains(document.activeElement)) {
      const first = items[0], last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
      else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
    } else if (menu === inboxMenu) {
      hideInboxMenu();
    } else if (menu === dlMenu) {
      hideDlMenu();
    } else {
      // Focus never entered the menu: Tab moves on and the
      // menu closes, like an outside click.
      closePanels();
    }
    return;
  }
  const open = allPanels.find(p => !p.hidden);
  if (!open || !open.classList.contains("picker")) return;
  const f = trapCandidates(open);
  if (!f.length) return;
  const first = f[0], last = f[f.length - 1];
  if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
  else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
});

el("settingsBtn").addEventListener("click", () => openSettings());
// Sidebar lock button (v0.16.12): always visible. With a PIN
// configured it locks at once; without one it opens Settings at
// Keamanan and opens the PIN setup form.
el("lockBtn").addEventListener("click", async () => {
  if (lockConfigured) { lockApp(); return; }
  await openSettings("keamanan");
  openLockForm("setup");
});
// Leaving Settings back to the edit dialog it came from:
// reopen the dialog with the unsaved draft
// intact (keepDraft) instead of rebuilding it from the saved
// service. The X button, Esc, and outside click all use this
// same path, so no way out of Settings can silently drop the
// draft. If the service was deleted while Settings was open,
// the stashed draft belongs to nothing and is dropped.
async function closeSettingsOrReturn() {
  const back = settingsReturnEditId;
  settingsReturnEditId = null;
  if (back) {
    const s = services.find(x => x.id === back);
    if (s) { await openEditDialog(s, { keepDraft: true }); return; }
    editId = null; editDraft = null; editSnapshot = null;
  }
  await closePanels();
}
el("settingsClose").addEventListener("click", async () => { await closeSettingsOrReturn(); });
el("settingsUpdateBtn").addEventListener("click", () => {
  if (pendingLatest) { openPanel(updatePanel); return; }
  checkUpdate(true).finally(() => { el("settingsUpdateBtn").disabled = false; });
});
el("defaultZoomSel").addEventListener("change", () => {
  const v = parseFloat(el("defaultZoomSel").value);
  if (!ZOOM_STEPS.includes(v)) return;
  localStorage.setItem("sodium.zoom", String(v)); scheduleConfigSave();
  showZoom();
});

el("manageAdd").addEventListener("click", openPicker);
el("manageFilter").addEventListener("input", () => renderManage());
el("manageFilterClear").addEventListener("click", () => { el("manageFilter").value = ""; renderManage(); el("manageFilter").focus(); });
el("manageFilter").addEventListener("keydown", (e) => {
  if (e.key === "Escape" && el("manageFilter").value) {
    e.preventDefault();
    e.stopPropagation();
    el("manageFilter").value = "";
    renderManage();
  }
});
el("sidebarMigrateOk").addEventListener("click", () => {
  localStorage.removeItem("sodium.sidebarMigrateNote");
  paintSidebarMigrateNote();
  el("iconSizeSel").focus({ preventScroll: true });
});
el("iconSizeSel").addEventListener("change", () => {
  iconSize = Number(el("iconSizeSel").value) || 48;
  localStorage.setItem("sodium.iconSize", String(iconSize)); scheduleConfigSave();
  applyIconSize();
  render();
});
el("themeSel").addEventListener("change", () => {
  previewCustomTheme = null;
  document.getElementById("themePreviewBox").hidden = true;
  const v = el("themeSel").value;
  theme = THEMES.includes(v) || (v === "custom" && customTheme) ? v : "obsidian";
  localStorage.setItem("sodium.theme", theme); scheduleConfigSave();
  applyTheme();
  el("themeSel").focus({ preventScroll: true });
});
el("themeCards").addEventListener("click", (e) => {
  const card = e.target.closest(".themeCard"); if (!card || card.disabled) return;
  const sel = el("themeSel"); sel.value = card.dataset.theme;
  sel.dispatchEvent(new Event("change", { bubbles: true }));
  card.focus({ preventScroll: true });
});
el("themeCards").addEventListener("keydown", (e) => {
  if (!["ArrowRight","ArrowLeft","ArrowDown","ArrowUp"].includes(e.key)) return;
  const items = [...el("themeCards").querySelectorAll(".themeCard:not([disabled])")];
  const i = items.indexOf(document.activeElement); if (i < 0) return;
  e.preventDefault();
  const next = items[(i + (e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length];
  next.focus(); next.click();
});
el("newYearStickersToggle").addEventListener("change", () => {
  themeStickers = el("newYearStickersToggle").checked;
  localStorage.setItem("sodium.newYearStickers", themeStickers ? "1" : "0");
  scheduleConfigSave();
  paintThemeStickers();
  renderDownloads();
  renderInbox();
});
el("glassBackBtn").addEventListener("click", () => {
  theme = "obsidian";
  el("themeSel").value = theme;
  localStorage.setItem("sodium.theme", theme); scheduleConfigSave();
  applyTheme();
  el("themeSel").focus({ preventScroll: true });
});
// Custom theme UI (v0.22.0): galeri di website resmi alamat
// tetap, impor file lokal, pratinjau, satu tema aktif.
const THEME_GALLERY_URL = "https://aindranto.github.io/sodium-website/tema/";
el("themeGalleryBtn").addEventListener("click", () => {
  invoke("open_external", { url: THEME_GALLERY_URL }).catch(() => showToast("Galeri tema tidak bisa dibuka. Periksa koneksi internet."));
});
el("themeImportBtn").addEventListener("click", async () => {
  let text;
  try { text = await invoke("import_theme_file"); }
  catch (e) { showToast(String(e || "File tema tidak bisa dibaca.")); return; }
  if (!text) return;
  if (new Blob([text]).size > CUSTOM_THEME_MAX_BYTES) { showToast(t("theme.packageTooLarge")); return; }
  let parsed;
  try { parsed = validateCustomTheme(JSON.parse(text)); }
  catch (e) { showToast(e && e.message ? e.message : "File tema tidak valid."); return; }
  previewCustomTheme = parsed;
  applyTheme();
  el("themePreviewTitle").textContent = "Pratinjau tema " + parsed.name + (parsed.version ? " v" + parsed.version : "") + " (basis " + parsed.baseTheme + (parsed.stickers ? ", dengan stiker" : "") + ")" + (customTheme ? ". Memakai tema ini menggantikan tema custom " + customTheme.name + "." : "");
  el("themePreviewName").value = parsed.name;
  const warn = el("themePreviewWarn");
  warn.innerHTML = "";
  for (const w of parsed.warnings) {
    const li = document.createElement("li");
    li.textContent = w;
    warn.appendChild(li);
  }
  el("themePreviewBox").hidden = false;
  el("themePreviewCancel").focus({ preventScroll: true });
});
el("themePreviewCancel").addEventListener("click", () => {
  previewCustomTheme = null;
  el("themePreviewBox").hidden = true;
  applyTheme();
  el("themeImportBtn").focus({ preventScroll: true });
});
el("themePreviewUse").addEventListener("click", () => {
  if (!previewCustomTheme) return;
  const name = el("themePreviewName").value.trim();
  if (!name || name.length > 60) { showToast("Nama tema wajib diisi, maksimal 60 karakter."); return; }
  const { warnings, ...saved } = previewCustomTheme;
  saved.name = name;
  customTheme = saved;
  previewCustomTheme = null;
  theme = "custom";
  localStorage.setItem("sodium.customTheme", JSON.stringify(saved));
  localStorage.setItem("sodium.theme", theme);
  scheduleConfigSave();
  el("themePreviewBox").hidden = true;
  applyTheme();
  showToast("Tema custom " + name + " dipakai.");
  el("themeSel").focus({ preventScroll: true });
});
el("themeExportBtn").addEventListener("click", async () => {
  if (!customTheme) return;
  const slug = customTheme.name.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "custom";
  try {
    const done = await invoke("export_theme_file", { data: JSON.stringify(customTheme, null, 2), fileName: slug + ".sodium-theme.json" });
    if (done) showToast("Tema custom diekspor.");
  } catch { showToast("Gagal mengekspor tema custom."); }
});
el("themeDeleteBtn").addEventListener("click", () => {
  if (!customTheme) return;
  openConfirm({
    title: t("theme.deleteCustom"),
    body: "Tema custom " + customTheme.name + " dihapus dan tampilan kembali ke tema dasarnya. File tema di website atau folder unduhan tidak berubah.",
    okLabel: "Hapus",
    returnTo: settingsPanel,
    onOk: () => {
      const base = customTheme.baseTheme;
      customTheme = null;
      previewCustomTheme = null;
      localStorage.removeItem("sodium.customTheme");
      if (theme === "custom") theme = BASE_THEMES.includes(base) ? base : "obsidian";
      localStorage.setItem("sodium.theme", theme);
      scheduleConfigSave();
      el("themePreviewBox").hidden = true;
      applyTheme();
      showToast("Tema custom dihapus.");
    },
  });
});
el("themeResetBtn").addEventListener("click", () => {
  previewCustomTheme = null;
  theme = "obsidian";
  localStorage.setItem("sodium.theme", theme);
  scheduleConfigSave();
  el("themePreviewBox").hidden = true;
  applyTheme();
  el("themeSel").focus({ preventScroll: true });
});
paintCustomThemeUi();

const MG_ICONS = {
  edit: '<path d="M17 3a2.8 2.8 0 1 1 4 4L7.5 20.5 2 22l1.5-5.5Z"/>',
  trash: '<path d="M3 6h18"/><path d="M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/>',
  chevUp: '<polyline points="18 15 12 9 6 15"/>',
  chevDown: '<polyline points="6 9 12 15 18 9"/>',
};
function mgIconButton(icon, cls, title, onClick) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "mgAct " + cls;
  b.title = title;
  b.setAttribute("aria-label", title);
  b.innerHTML = '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + MG_ICONS[icon] + "</svg>";
  b.addEventListener("click", onClick);
  return b;
}

// Pointer-based drag reorder for the Kelola list. HTML5 drag &
// drop never actually starts inside Sodium's WebView2 windows, so
// the grip tracks pointer events directly instead: the dragged
// row follows the cursor via a transform while the other rows
// stay put in the layout.
let mgDrag = null; // { from, startY, startScroll, insertBefore, groupDrop, row, geo }

function clearDragMarks() {
  for (const r of manageList.querySelectorAll(".mgRow")) r.classList.remove("dropAbove", "dropBelow");
  for (const sl of manageList.querySelectorAll(".mgDropSlot")) sl.classList.remove("dropTarget");
}

// Where would the dragged row land if dropped at this pointer Y?
// Returns the original services index to insert before
// (services.length = past the end) and the row to mark.
// During a drag the geometry cached at dragstart is used, so a
// pointermove never measures layout: cached row centres live in
// content coordinates (invariant under scrolling), and the
// pointer's content position is derived from the cached list top
// plus the current scroll offset.
function mgInsertPoint(clientY) {
  if (mgDrag && mgDrag.geo) {
    const contentY = (clientY - mgDrag.geo.listTop) + manageList.scrollTop;
    // An empty group's drop slot wins inside its own span: the
    // drop there assigns the group instead of reordering.
    for (const sl of mgDrag.geo.slots || []) {
      if (contentY >= sl.top && contentY <= sl.bottom) {
        return { groupDrop: sl.group, mark: sl.el };
      }
    }
    let lastOther = null;
    for (const it of mgDrag.geo.items) {
      lastOther = it.row;
      if (contentY < it.mid) {
        return { before: it.idx, mark: it.row, below: false };
      }
    }
    return { before: services.length, mark: lastOther, below: true };
  }
  let lastOther = null;
  for (const r of manageList.querySelectorAll(".mgRow")) {
    if (mgDrag && r === mgDrag.row) continue;
    lastOther = r;
    const rect = r.getBoundingClientRect();
    if (clientY < rect.top + rect.height / 2) {
      return { before: Number(r.dataset.idx), mark: r, below: false };
    }
  }
  return { before: services.length, mark: lastOther, below: true };
}

// One group header row inside the Kelola list. Non-empty groups
// get one where their first row appears (mirroring the sidebar's
// separators); empty groups get a dimmed one above their drop
// slot. The header carries three visible icon buttons — rename,
// move up, move down (v0.17.0 follow-up: the actions used to live
// only in the right-click menu, which nothing hinted at). Delete
// stays in the menu: it is rare and destructive, so one step
// deeper is right for it. The menu keeps all four items as a
// second path; the header itself is a plain container, not a
// focusable button — the buttons are the tab stops.
function mgGroupHeader(name, empty, filtering) {
  const h = document.createElement("div");
  h.className = "mgGroupHead" + (empty ? " empty" : "");
  h.dataset.group = name;
  h.setAttribute("role", "group");
  h.setAttribute("aria-label", "Kelompok " + name);
  const nm = document.createElement("span");
  nm.className = "mgGroupName";
  nm.textContent = name;
  h.appendChild(nm);
  if (empty) {
    const tag = document.createElement("span");
    tag.className = "mgGroupTag";
    tag.textContent = "Kosong";
    h.appendChild(tag);
  }
  const acts = document.createElement("span");
  acts.className = "mgGroupActs";
  const { canUp, canDown } = groupMoveState(name);
  const ren = mgIconButton("edit", "", "Ganti nama kelompok " + name, async () => { await openGroupNamePrompt(name); });
  ren.classList.add("mgGroupRename");
  const up = mgIconButton("chevUp", "", "Pindah kelompok " + name + " ke atas", () => { moveGroup(name, -1); if (!focusGroupHeadButton(name, "mgGroupUp")) focusGroupHeadButton(name, "mgGroupRename"); });
  up.classList.add("mgGroupUp");
  up.disabled = !canUp || !!filtering;
  if (filtering) up.title = "Urutan hanya bisa diubah tanpa saringan";
  else if (!canUp) up.title = "Kelompok ini sudah paling atas";
  const down = mgIconButton("chevDown", "", "Pindah kelompok " + name + " ke bawah", () => { moveGroup(name, 1); if (!focusGroupHeadButton(name, "mgGroupDown")) focusGroupHeadButton(name, "mgGroupRename"); });
  down.classList.add("mgGroupDown");
  down.disabled = !canDown || !!filtering;
  if (filtering) down.title = "Urutan hanya bisa diubah tanpa saringan";
  else if (!canDown) down.title = "Kelompok ini sudah paling bawah";
  acts.append(ren, up, down);
  h.appendChild(acts);
  h.title = "Kelompok " + name;
  h.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    openGroupMenu(name, h);
  });
  h.addEventListener("keydown", (e) => {
    if (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) {
      e.preventDefault();
      openGroupMenu(name, h);
    }
  });
  return h;
}

// After a group moves, the list re-renders and the header is a
// new element: move focus to the same button on the new header
// (same pattern as the row grip's keyboard reorder), so repeated
// moves from the keyboard keep working without re-tabbing.
function focusGroupHeadButton(name, cls) {
  for (const hd of manageList.querySelectorAll(".mgGroupHead")) {
    if (sameGroupName(hd.dataset.group, name)) {
      const b = hd.querySelector("." + cls);
      // S23: a button disabled by the move can never hold
      // focus — report it so the caller can fall back to Rename.
      if (b && !b.disabled) { b.focus(); return true; }
      return false;
    }
  }
  return false;
}

// Manage-list filter predicate (v0.18.3): case-insensitive match
// on the service name, its URL, or its group name. A group-name
// match shows the whole group — typing a group name means looking
// for its contents. q arrives trimmed and lowercased; an empty q
// matches everything.
function manageFilterMatch(s, q) {
  if (!q) return true;
  if (s.name.toLowerCase().includes(q)) return true;
  if (s.url.toLowerCase().includes(q)) return true;
  const g = groupOf(s);
  return !!g && g.toLowerCase().includes(q);
}

function renderManage() {
  const box = manageList;
  const saved = captureFocus(box);
  try { renderManageInner(); } finally { restoreFocus(box, saved); }
}
function renderManageInner() {
  hideGroupMenu();
  paintSidebarMigrateNote();
  el("iconSizeSel").value = String(iconSize);
  el("themeSel").value = theme;
  refreshGroupDatalist();
  // Filter state lives in the input itself (outside the list, so
  // re-renders after edit/delete keep both the text and the
  // focus). It is session-only: never stored, cleared when
  // Settings closes (closePanels).
  const filterInput = el("manageFilter");
  const q = filterInput.value.trim().toLowerCase();
  const filtering = q.length > 0;
  let shown = 0;
  manageList.innerHTML = "";
  let prevGroup = null;
  let prevStatus = null;
  const orderedManage = services.map((s, idx) => ({ s, idx }))
    .filter(x => manageFilterMatch(x.s, q))
    .sort((a, b) => Number(disabled.has(a.s.id)) - Number(disabled.has(b.s.id)));
  el("manageFilterClear").hidden = !filtering;
  if (!services.length && !filtering) {
    const empty = document.createElement("div"); empty.className = "mgEmpty"; empty.textContent = t("settings.noServices"); manageList.appendChild(empty);
  }
  orderedManage.forEach(({ s, idx }) => {
    shown += 1;
    const statusName = disabled.has(s.id) ? "inactive" : "active";
    if (statusName !== prevStatus) {
      const h = document.createElement("h4"); h.className = "mgStatusHead";
      h.textContent = t(statusName === "active" ? "settings.activeGroup" : "settings.inactiveGroup");
      manageList.appendChild(h); prevStatus = statusName; prevGroup = null;
    }
    // Group header: the first VISIBLE row of a named group is
    // preceded by its header, like the sidebar's separators, so
    // a filtered-out group never leaves an orphan header. Empty
    // groups render after the rows (below).
    const g = groupOf(s);
    if (g && g !== prevGroup) {
      manageList.appendChild(mgGroupHeader(canonicalGroup(g), false, filtering));
    }
    prevGroup = g;
    const row = document.createElement("div");
    row.className = "mgRow" + (disabled.has(s.id) ? " off" : "");
    row.dataset.idx = String(idx);
    // Pointer drag reorder: only the grip starts a drag, so text
    // selection and button clicks elsewhere on the row stay normal.
    // The grip is also the keyboard path: focusable, and ArrowUp /
    // ArrowDown swap the service with its neighbour (focus follows
    // the row to its new position).
    const grip = document.createElement("span");
    grip.className = "mgGrip" + (filtering ? " off" : "");
    grip.title = filtering ? "Urutan hanya bisa diubah tanpa saringan" : "Seret untuk mengubah urutan";
    grip.setAttribute("aria-label", "Ubah urutan " + s.name + " (seret, atau fokus lalu tekan panah atas/bawah)");
    grip.tabIndex = filtering ? -1 : 0;
    grip.setAttribute("role", "button");
    grip.innerHTML = '<svg viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true"><circle cx="9" cy="6" r="1.7"/><circle cx="15" cy="6" r="1.7"/><circle cx="9" cy="12" r="1.7"/><circle cx="15" cy="12" r="1.7"/><circle cx="9" cy="18" r="1.7"/><circle cx="15" cy="18" r="1.7"/></svg>';
    grip.addEventListener("keydown", (e) => {
      if (filtering) return;
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      e.preventDefault();
      const j = idx + (e.key === "ArrowUp" ? -1 : 1);
      if (j < 0 || j >= services.length) return;
      const [it] = services.splice(idx, 1);
      services.splice(j, 0, it);
      store.save(services);
      render();
      renderManage();
      const g2 = manageList.querySelector('.mgRow[data-idx="' + j + '"] .mgGrip');
      if (g2) g2.focus();
    });
    grip.addEventListener("pointerdown", (e) => {
      if (filtering || e.button !== 0 || mgDrag) return;
      e.preventDefault();
      mgDrag = {
        from: idx,
        startY: e.clientY,
        startScroll: manageList.scrollTop,
        insertBefore: idx,
        row,
      };
      // Measure every row ONCE, here at dragstart: centres in
      // content coordinates plus the list's own edges. The move
      // handler below then only writes (scroll, transform, mark
      // classes) and reads scrollTop — no layout reads interleaved
      // with style writes, so no layout thrash on long lists.
      {
        const listRect = manageList.getBoundingClientRect();
        const items = [];
        for (const r of manageList.querySelectorAll(".mgRow")) {
          if (r === row) continue;
          const rect = r.getBoundingClientRect();
          items.push({
            idx: Number(r.dataset.idx),
            mid: (rect.top - listRect.top) + mgDrag.startScroll + rect.height / 2,
            row: r,
          });
        }
        // Empty-group drop slots are measured in the same pass,
        // in the same content coordinates, so the move handler
        // treats them exactly like row targets (no extra reads).
        const slots = [];
        for (const sl of manageList.querySelectorAll(".mgDropSlot")) {
          const rect = sl.getBoundingClientRect();
          slots.push({
            group: sl.dataset.group,
            top: (rect.top - listRect.top) + mgDrag.startScroll,
            bottom: (rect.bottom - listRect.top) + mgDrag.startScroll,
            el: sl,
          });
        }
        mgDrag.geo = { listTop: listRect.top, listBottom: listRect.bottom, items, slots };
      }
      row.classList.add("dragging");
      manageList.classList.add("dragging");
      try { grip.setPointerCapture(e.pointerId); } catch { /* older WebView2 */ }
      const onMove = (ev) => {
        if (!mgDrag) return;
        // Auto-scroll when the pointer nears the list's edges,
        // then follow the pointer (the scroll delta is part of the
        // offset so the row stays glued to the cursor).
        if (ev.clientY < mgDrag.geo.listTop + 40) manageList.scrollTop -= 10;
        else if (ev.clientY > mgDrag.geo.listBottom - 40) manageList.scrollTop += 10;
        const dy = (ev.clientY - mgDrag.startY) + (manageList.scrollTop - mgDrag.startScroll);
        row.style.transform = "translateY(" + dy + "px)";
        const p = mgInsertPoint(ev.clientY);
        mgDrag.insertBefore = p.before;
        mgDrag.groupDrop = p.groupDrop || null;
        clearDragMarks();
        if (p.groupDrop) p.mark.classList.add("dropTarget");
        else if (p.mark) p.mark.classList.add(p.below ? "dropBelow" : "dropAbove");
      };
      const onUp = () => {
        grip.removeEventListener("pointermove", onMove);
        grip.removeEventListener("pointerup", onUp);
        grip.removeEventListener("pointercancel", onUp);
        if (!mgDrag) return;
        const from = mgDrag.from;
        const groupDrop = mgDrag.groupDrop || null;
        let to = mgDrag.insertBefore;
        mgDrag = null;
        if (groupDrop) {
          // Dropped on an empty group's slot: assign the group,
          // keep the row's position in the list.
          const svc = services[from];
          if (svc && !sameGroupName(groupOf(svc), groupDrop)) {
            svc.group = groupDrop;
            store.save(services);
            render();
          }
          renderManage();
          return;
        }
        if (to > from) to -= 1;
        if (to !== from && to >= 0 && to < services.length) {
          const [it] = services.splice(from, 1);
          services.splice(to, 0, it);
          store.save(services);
          render();
        }
        renderManage();
      };
      grip.addEventListener("pointermove", onMove);
      grip.addEventListener("pointerup", onUp);
      grip.addEventListener("pointercancel", onUp);
    });
    const ic = document.createElement("span");
    ic.className = "tileIcon mgIcon";
    if (s.img) {
      const im = document.createElement("img");
      im.className = "svcImg"; im.src = s.img; im.alt = "";
      const f = imgFilter(s); if (f) im.style.filter = f;
      im.onerror = () => { im.replaceWith(iconVisual(s, 24)); if (s.color) ic.style.background = s.color; };
      ic.appendChild(im);
    } else {
      if (s.color) ic.style.background = s.color;
      ic.appendChild(iconVisual(s, 24));
    }
    const info = document.createElement("div");
    info.className = "mgInfo";
    const nm = document.createElement("div");
    nm.className = "mgName"; nm.textContent = s.name;
    const sub = document.createElement("div");
    sub.className = "mgSub"; sub.textContent = (groupOf(s) ? groupOf(s) + " · " : "") + s.url; sub.title = s.url;
    info.append(nm, sub);
    const slot = document.createElement("div");
    slot.className = "mgStatusSlot";
    if (pinned.has(s.id)) {
      const p = document.createElement("span");
      p.className = "mgPill pin"; p.textContent = "Di-pin";
      slot.appendChild(p);
    }
    if (disabled.has(s.id)) {
      const p = document.createElement("span");
      p.className = "mgPill"; p.textContent = t("common.inactive");
      slot.appendChild(p);
    }
    const acts = document.createElement("div");
    acts.className = "mgActs";
    const activeLabel = document.createElement("label");
    activeLabel.className = "mgSetItem mgActiveSwitch";
    const activeText = document.createElement("span"); activeText.textContent = t("service.active");
    const activeInput = document.createElement("input");
    activeInput.type = "checkbox"; activeInput.checked = !disabled.has(s.id);
    activeInput.setAttribute("aria-label", t("service.active") + " " + s.name);
    const activeVisual = document.createElement("span"); activeVisual.className = "switchVisual"; activeVisual.setAttribute("aria-hidden", "true");
    activeInput.addEventListener("change", async () => {
      activeInput.disabled = true;
      try { await setServiceDisabled(s, !activeInput.checked); }
      catch { activeInput.checked = !disabled.has(s.id); showToast(t("common.failedRetry")); }
      renderManage();
    });
    activeLabel.append(activeText, activeInput, activeVisual);
    acts.append(mgIconButton("edit", "", t("service.edit") + " " + s.name, () => openEditDialog(s)), activeLabel);
    row.append(grip, ic, info, slot, acts);
    manageList.appendChild(row);
  });
  el("manageFilterCount").textContent = filtering
    ? shown + " dari " + services.length + " layanan"
    : "";
  if (filtering && shown === 0) {
    const empty = document.createElement("div");
    empty.className = "mgEmpty";
    empty.textContent = t("settings.noMatchingServices");
    manageList.appendChild(empty);
  }
  if (!filtering && services.length && !services.some(s => disabled.has(s.id))) {
    const h = document.createElement("h4"); h.className = "mgStatusHead"; h.textContent = t("settings.inactiveGroup"); manageList.appendChild(h);
    const empty = document.createElement("div"); empty.className = "mgEmpty"; empty.textContent = t("settings.noInactiveServices"); manageList.appendChild(empty);
  }
  // Empty groups (v0.8.8): dimmed header + dashed drop slot, in
  // the persistent list's order. Dropping a service row on a slot
  // assigns it to that group (see the drag handlers above).
  // Neither they nor the new-group button are filter results, so
  // both hide while a filter is active.
  for (const name of filtering ? [] : groups) {
    if (!groupIsEmpty(name)) continue;
    manageList.appendChild(mgGroupHeader(name, true));
    const slotEl = document.createElement("div");
    slotEl.className = "mgDropSlot";
    slotEl.dataset.group = name;
    slotEl.textContent = "Seret layanan ke sini";
    manageList.appendChild(slotEl);
  }
  if (!filtering) {
    const addGroup = document.createElement("button");
    addGroup.type = "button";
    addGroup.className = "mgAddGroup";
    addGroup.textContent = "+ Kelompok baru";
    addGroup.addEventListener("click", openGroupNamePrompt);
    manageList.appendChild(addGroup);
  }
}

function askDeleteService(s) {
  openConfirm({
    title: t("service.remove"),
    body: t("service.removeBody"),
    okLabel: t("common.delete"),
    fromManage: true,
    onOk: async () => { await deleteService(s.id); renderManage(); },
  });
}

// ------------------------------------------------------------------
// Group menu + new-group prompt (v0.8.8). The menu is an anchored
// popover in the notification menu's style (clamped to the window,
// growing from its invocation point), but it is shown and hidden
// by hand — not through openPanel — because it floats over the
// Kelola panel, which must stay open underneath. Dismissal paths:
// outside click and Escape are intercepted in their global
// handlers; openPanel / closePanels / renderManage also hide it.
let groupMenuCtx = null; // { name, anchor }
// Move availability (v0.17.0): shared by the group menu and the
// header buttons — one computation, two surfaces. A non-empty
// group moves among the non-empty groups (empty ones are skipped
// — they always render after the rows); an empty group moves
// among the empty groups in the `groups` order.
function groupMoveState(name) {
  if (groupIsEmpty(name)) {
    const empties = groups.filter(g => groupIsEmpty(g));
    const i = empties.findIndex(g => sameGroupName(g, name));
    return { canUp: i > 0, canDown: i >= 0 && i < empties.length - 1 };
  }
  const filled = orderedGroupNames().filter(g => !groupIsEmpty(g));
  const i = filled.findIndex(g => sameGroupName(g, name));
  return { canUp: i > 0, canDown: i >= 0 && i < filled.length - 1 };
}
// Pure state for the group menu (S14, v0.17.2): which actions
// are available for this group. openGroupMenu paints from it.
function groupMenuStates(name) {
  const { canUp, canDown } = groupMoveState(name);
  return { canDelete: groupIsEmpty(name), canUp, canDown };
}

function openGroupMenu(name, anchor) {
  hideGroupMenu();
  const states = groupMenuStates(name);
  groupMenuCtx = { name, anchor };
  el("groupMenuTitle").textContent = "Kelompok " + name;
  const del = el("groupMenuDelete");
  // S14: real `disabled`, like the header buttons — a
  // keyboard user can no longer focus and press an item
  // that does nothing.
  del.disabled = !states.canDelete;
  del.title = states.canDelete ? "" : "Hanya kelompok kosong yang bisa dihapus";
  const up = el("groupMenuMoveUp");
  const down = el("groupMenuMoveDown");
  up.disabled = !states.canUp;
  up.title = states.canUp ? "" : "Kelompok ini sudah paling atas";
  down.disabled = !states.canDown;
  down.title = states.canDown ? "" : "Kelompok ini sudah paling bawah";
  groupMenu.hidden = false;
  // Anchor under the header row, clamped inside the window; open
  // upward when the space below is not enough.
  const r = anchor.getBoundingClientRect();
  const left = Math.max(8, Math.min(r.left, window.innerWidth - 224));
  groupMenu.style.left = left + "px";
  const menuH = groupMenu.offsetHeight;
  const upward = r.bottom + 6 + menuH > window.innerHeight && r.top - 6 - menuH >= 8;
  groupMenu.style.top = (upward ? r.top - 6 - menuH : r.bottom + 6) + "px";
  // The popover grows from the header (same rule as the bell menu).
  const originX = Math.max(0, Math.min(r.left + r.width / 2 - left, 208));
  groupMenu.style.transformOrigin = originX + "px " + (upward ? "100%" : "0px");
  // R33: Rename is always the first action, in a full group
  // and in an empty one alike — focus it unconditionally.
  el("groupMenuRename").focus();
}
function hideGroupMenu() {
  if (groupMenu.hidden) { groupMenuCtx = null; return; }
  groupMenu.hidden = true;
  const anchor = groupMenuCtx && groupMenuCtx.anchor;
  groupMenuCtx = null;
  if (anchor && document.contains(anchor)) anchor.focus();
}
el("groupMenuDelete").addEventListener("click", () => {
  if (!groupMenuCtx) return;
  if (el("groupMenuDelete").disabled) return;
  const name = groupMenuCtx.name;
  hideGroupMenu();
  // S15 (v0.17.2): deleting a group asks first, like deleting
  // a service — even an empty group, because the action cannot
  // be undone and used to happen without a trace.
  openConfirm({
    title: "Hapus kelompok",
    body: "Hapus kelompok \"" + name + "\"? Kelompok ini kosong, jadi tidak ada layanan yang berubah.",
    okLabel: "Hapus",
    fromManage: true,
    onOk: async () => {
      // Deleting an empty group only drops its name from the list —
      // no service references it, so nothing else changes.
      groups = groups.filter(g => !sameGroupName(g, name));
      saveGroups();
      renderManage();
      showToast("Kelompok \"" + name + "\" dihapus.");
    },
  });
});

// Move a whole group (v0.17.0): a non-empty group moves as one
// contiguous block of services, past the nearest non-empty
// group; an empty group swaps its place with the nearest empty
// neighbour in the `groups` order. Services that were split
// into two blocks gather into one block at the destination.
// A live service's webview is not moved — only its order
// changes, like dragging a single service today.
function moveGroup(name, dir) {
  if (groupIsEmpty(name)) {
    const idx = groups.findIndex(g => sameGroupName(g, name));
    if (idx < 0) return;
    // Nearest EMPTY neighbour in the list order — a non-empty
    // neighbour does not count, empty groups always render
    // after the rows.
    let k = idx + dir;
    while (k >= 0 && k < groups.length && !groupIsEmpty(groups[k])) k += dir;
    if (k < 0 || k >= groups.length) return;
    const [it] = groups.splice(idx, 1);
    groups.splice(k, 0, it);
    saveGroups();
  } else {
    const filled = orderedGroupNames().filter(g => !groupIsEmpty(g));
    const i = filled.findIndex(g => sameGroupName(g, name));
    const ni = i + dir;
    if (i < 0 || ni < 0 || ni >= filled.length) return;
    const neighbour = filled[ni];
    const block = services.filter(s => sameGroupName(groupOf(s), name));
    services = services.filter(s => !sameGroupName(groupOf(s), name));
    if (dir < 0) {
      // Insert before the neighbour's first service.
      const at = services.findIndex(s => sameGroupName(groupOf(s), neighbour));
      services.splice(at < 0 ? 0 : at, 0, ...block);
    } else {
      // Insert after the neighbour's last service.
      let at = -1;
      services.forEach((s, idx) => { if (sameGroupName(groupOf(s), neighbour)) at = idx; });
      services.splice(at + 1, 0, ...block);
    }
    store.save(services);
    // S3 (v0.17.2): the move above reorders services, but the
    // `groups` list kept the old position — the group fell back
    // to it the moment it became empty. Sync the list to the
    // new order (empty groups keep their relative order, since
    // orderedGroupNames appends them in `groups` order).
    groups = orderedGroupNames();
    saveGroups();
  }
  render();
  renderManage();
  showToast("Kelompok \"" + name + "\" dipindahkan.");
}
el("groupMenuMoveUp").addEventListener("click", () => {
  if (!groupMenuCtx) return;
  if (el("groupMenuMoveUp").disabled) return;
  const name = groupMenuCtx.name;
  hideGroupMenu();
  moveGroup(name, -1);
});
el("groupMenuMoveDown").addEventListener("click", () => {
  if (!groupMenuCtx) return;
  if (el("groupMenuMoveDown").disabled) return;
  const name = groupMenuCtx.name;
  hideGroupMenu();
  moveGroup(name, 1);
});
el("groupMenuRename").addEventListener("click", async () => {
  if (!groupMenuCtx) return;
  const name = groupMenuCtx.name;
  hideGroupMenu();
  await openGroupNamePrompt(name);
});

// New-group prompt: a small centred modal in the panel system.
// Saving returns to Kelola, where the group appears at once as a
// dimmed header + drop slot; cancelling returns there too.
// Rename mode (v0.17.0): the input is prefilled with the old
// name (text selected, so typing replaces it at once) and the
// panel title changes; saving renames in place instead.
let groupNameMode = null; // { rename: string } | null
async function openGroupNamePrompt(renameOf) {
  groupNameMode = renameOf ? { rename: renameOf } : null;
  el("groupNameInput").value = renameOf ? canonicalGroup(renameOf) : "";
  el("groupNameErr").hidden = true;
  const title = groupNamePanel.querySelector("h2");
  if (title) title.textContent = renameOf ? "Ganti nama kelompok" : "Kelompok baru";
  await openPanel(groupNamePanel);
  el("groupNameInput").focus();
  if (renameOf) el("groupNameInput").select();
}
// R34: the group-name prompt is a draft like the edit panel —
// a name already typed is not thrown away silently.
function groupNameIsDirty() {
  const value = el("groupNameInput").value.trim();
  if (groupNameMode && groupNameMode.rename) {
    return value !== "" && normalizeGroupName(value) !== canonicalGroup(groupNameMode.rename);
  }
  return value !== "";
}
function askDiscardGroupName() {
  openConfirm({
    title: "Buang nama kelompok?",
    body: "Nama kelompok yang sudah diketik akan hilang.",
    okLabel: "Buang",
    onOk: async () => { groupNameMode = null; closePanels(); await openManage(); },
    returnTo: groupNamePanel,
  });
}
function saveGroupName() {
  const name = normalizeGroupName(el("groupNameInput").value);
  const err = el("groupNameErr");
  if (!name) {
    err.textContent = "Nama kelompok wajib diisi.";
    err.hidden = false;
    el("groupNameInput").focus();
    return;
  }
  if (groupNameMode) {
    // Rename: the old name itself is not a duplicate; any other
    // group with this name is. A case-only change ("kerja" typed
    // as "KERJA") normalises to the same name and saves cleanly.
    const old = groupNameMode.rename;
    if (groups.some(g => !sameGroupName(g, old) && sameGroupName(g, name))) {
      err.textContent = "Kelompok \"" + name + "\" sudah ada. Pakai nama lain.";
      err.hidden = false;
      el("groupNameInput").focus();
      return;
    }
    // Rename in place: the group's position in the list does
    // not change, and every service using the old name follows.
    const i = groups.findIndex(g => sameGroupName(g, old));
    if (i >= 0) groups[i] = name; else groups.push(name);
    let servicesChanged = false;
    for (const s of services) {
      if (sameGroupName(groupOf(s), old)) { s.group = name; servicesChanged = true; }
    }
    groupNameMode = null;
    saveGroups();
    if (servicesChanged) store.save(services);
    // S15 (v0.17.2): group actions say what happened.
    showToast("Kelompok diganti namanya menjadi \"" + name + "\".");
    openManage();
    return;
  }
  if (groups.some(g => sameGroupName(g, name))) {
    err.textContent = "Kelompok \"" + name + "\" sudah ada. Pakai nama lain.";
    err.hidden = false;
    el("groupNameInput").focus();
    return;
  }
  groups.push(name);
  saveGroups();
  showToast("Kelompok \"" + name + "\" dibuat.");
  openManage();
}
el("groupNameSave").addEventListener("click", saveGroupName);
el("groupNameCancel").addEventListener("click", async () => {
  // R34: Batal with a typed name asks first, like the edit panel.
  if (groupNameIsDirty()) { askDiscardGroupName(); return; }
  groupNameMode = null;
  await openManage();
});
el("groupNameInput").addEventListener("input", () => { upperGroupInput(el("groupNameInput")); el("groupNameErr").hidden = true; });
el("groupNameInput").addEventListener("keydown", (e) => {
  if (e.key === "Enter") { e.preventDefault(); saveGroupName(); }
});

// Link popup
//
// Links inside a service that ask for a new window (target=_blank,
// window.open) are denied by Rust and reported here as a "link-clicked"
// event instead. The UI shows the link bar and asks Rust to open the
// popup webview floating over the active service.
const linkBar = el("linkBar");
let linkPopupOpen = false;
let currentLink = "";
async function openLinkPopupFromUi(url, source) {
  // Preview bacaan yang sedang membuka atau terbuka
  // menang: popup tautan tidak boleh menyalip antre
  // parkir lalu membatalkan parkir efektif di Rust.
  if (!url || appLocked || modalOpen || inboxPeekItem) return;
  currentLink = url;
  el("linkUrlText").textContent = url;
  el("linkUrlText").title = url;
  el("linkCopy").textContent = "Salin link";
  linkBar.hidden = false;
  linkPopupOpen = true;
  paintLoadBars();
  try { await invoke("open_link_popup", { url, source }); }
  catch (e) {
    // Gerbang kunci/modal menolak atau layout popup belum
    // terbukti mendarat: Rust sudah menutup gerbang popup
    // dan menyembunyikannya, jadi bar ikut tutup. UI tidak
    // mengklaim popup terbuka dan layanan tidak tertahan
    // di belakang popup yang tidak ada. Klik tautan lagi
    // adalah coba lagi yang aman.
    if (String(e).includes("gate-blocked") || isLayoutTimeout(e)) {
      linkPopupOpen = false; linkBar.hidden = true; paintLoadBars();
      if (isLayoutTimeout(e)) layoutTimeoutToast();
    }
    /* popup failed to open; the bar still offers copy / external */
  }
}
window.__TAURI__.event.listen("link-clicked", async (e) => {
  // Payload is [sourceId, url] since v0.18.2 (a plain string stays
  // readable for anything still emitting the old shape).
  const pair = Array.isArray(e.payload) ? e.payload : [null, e.payload];
  const source = typeof pair[0] === "string" && pair[0] ? pair[0] : null;
  const url = String(pair[1] || "");
  await openLinkPopupFromUi(url, source);
});
async function closeLinkPopup() {
  if (!linkPopupOpen) return true;
  linkBar.hidden = true;
  paintLoadBars();
  try {
    await invoke("close_link_popup");
    linkPopupOpen = false;
    return true;
  } catch (err) {
    // Layout sesudah popup tutup belum terbukti: bar tetap
    // tutup, tetapi linkPopupOpen tetap true supaya
    // switch/Esc/unlock berikutnya mengulang invoke tutup
    // yang sama, bukan mengira popup sudah selesai dan
    // lanjut ke pane yang belum terbukti kembali.
    layoutTimeoutToast();
    return false;
  }
}
el("linkClose").addEventListener("click", closeLinkPopup);
el("linkExternal").addEventListener("click", async () => {
  if (currentLink) { try { await invoke("open_external", { url: currentLink }); } catch { /* ignore */ } }
  closeLinkPopup();
});
el("linkCopy").addEventListener("click", async () => {
  if (!currentLink) return;
  try { await navigator.clipboard.writeText(currentLink); }
  catch {
    const ta = document.createElement("textarea");
    ta.value = currentLink;
    document.body.appendChild(ta);
    ta.select();
    document.execCommand("copy");
    ta.remove();
  }
  el("linkCopy").textContent = "Tersalin ✓";
  setTimeout(() => { el("linkCopy").textContent = "Salin link"; }, 1500);
});

// Downloads: Rust reports starts and finishes. Starts drive the
// top-bar pill; finishes feed the toast and the history panel
// (kept in localStorage, newest first, capped at 50).
let toastTimer = null;
// Sebab penolakan dari Rust, apa adanya, untuk toast dan catatan.
function errText(err) {
  return String(err && err.message ? err.message : err || "sebab tidak diketahui");
}
function showToast(text, title) {
  const toast = el("toast");
  toast.textContent = text;
  toast.title = title || text;
  toast.classList.remove("closing");
  toast.hidden = false;
  clearTimeout(toastTimer);
  // Dismissal mirrors the entrance (v0.8.6): a short exit beat
  // through .closing before [hidden] lands.
  toastTimer = setTimeout(() => {
    toast.classList.add("closing");
    toastTimer = setTimeout(() => {
      toast.hidden = true;
      toast.classList.remove("closing");
    }, 100);
  }, 4500);
}

// Downloads drawer (v0.14.0): the old centred .picker
// history panel became a right-side .drawer on the
// notification drawer's machinery (push in single mode,
// both panes shrink in split since v0.19.0, outside clicks
// close it the same way),
// and the rows are live now. Rust's download observer
// (attach_download_observer) subscribes to each WebView2
// DownloadOperation and streams "download-progress" —
// the Tauri handler underneath still owns the Save As
// dialog and the final path, and its download-finished
// event still writes the completed history entries (and
// drives the update-installer flow). The observer owns
// everything else: running rows, pause / resume / cancel,
// and the failed / cancelled history entries.
//
// History stays where it always was — localStorage
// ["sodium.downloads"], newest first, capped at 50 — with
// the entry shape extended by status / size / reason.
// Entries written before v0.14.0 have no status and read
// as "completed". Update-installer downloads (source
// "sodium-update") never enter this drawer: they keep
// their own updater flow, exactly as before.
let downloads = [];
try { downloads = JSON.parse(localStorage.getItem("sodium.downloads") || "[]"); } catch { downloads = []; }
let installerPath = ""; // set when an update installer finishes downloading
// Paths downloaded in THIS session only (T8): the history
// drawer also shows entries from previous sessions and from
// imports, but only a path the app itself saved in this run
// may be opened or installed from here — an imported entry
// can otherwise point at any local file. Populated by the
// download-finished / download-progress handlers below.
// (Deliberately in-memory: it must not survive a restart,
// or an imported fake would survive with it.)
const sessionDownloadPaths = new Set();

// Live downloads by observer id, newest last. A row lives
// here while it can still change: downloading, paused, or
// interrupted-but-resumable. Terminal states move the row
// to history (completed via download-finished, failed /
// cancelled via the observer) or drop it (a download the
// user backed out of at the Save As dialog never had a row
// and leaves no trace — the pre-v0.14.0 behaviour).
const runningDownloads = new Map();
// Final byte counts by path, so the completed history
// entry can carry a size whichever of the two finish
// signals (observer / Tauri) lands second.
const dlFinalSize = new Map();
// path -> bool, refreshed lazily when the drawer renders:
// the stale-row check ("Berkas tidak ditemukan").
const dlExist = new Map();
// Unseen-completed watermark (v0.15.1), the downloads twin
// of the inbox's sodium.notifSeenAt: history entries with
// status "completed" whose time is after dlSeenAt count as
// unread on the #dlBtn badge; opening the drawer moves the
// watermark to now and the count clears. The first run of
// this version seeds the watermark to now, so the existing
// history does not flood the badge.
let dlSeenAt = parseInt(localStorage.getItem("sodium.dlSeenAt") || "", 10);
if (!Number.isFinite(dlSeenAt)) {
  dlSeenAt = Date.now();
  localStorage.setItem("sodium.dlSeenAt", String(dlSeenAt));
}
function dlUnseenCount() {
  return downloads.reduce((n, d) => n + ((d.status || "completed") === "completed" && d.time > dlSeenAt ? 1 : 0), 0);
}
function markDlSeen() {
  dlSeenAt = Date.now();
  localStorage.setItem("sodium.dlSeenAt", String(dlSeenAt));
  scheduleConfigSave();
}

function saveDownloads() {
  storageSet("sodium.downloads", JSON.stringify(downloads.slice(0, 50)));
  scheduleConfigSave();
}

function sourceName(sourceId) {
  if (sourceId === "link-popup") return "Popup link";
  if (sourceId === "sodium-update") return "Update Sodium";
  const s = services.find(x => x.id === sourceId);
  return s ? s.name : sourceId;
}

function fmtBytes(n) {
  if (typeof n !== "number" || n < 0) return "";
  if (n < 1024) return n + " B";
  if (n < 1024 * 1024) return (n / 1024).toLocaleString(window.SodiumI18n.locale(), { maximumFractionDigits: 1 }) + " KB";
  if (n < 1024 * 1024 * 1024) return (n / (1024 * 1024)).toLocaleString(window.SodiumI18n.locale(), { maximumFractionDigits: 1 }) + " MB";
  return (n / (1024 * 1024 * 1024)).toLocaleString(window.SodiumI18n.locale(), { maximumFractionDigits: 2 }) + " GB";
}

function hideDlMenu() {
  dlMenu.hidden = true;
  el("dlMenuBtn").setAttribute("aria-expanded", "false");
}

// The #dlBtn dressing: aggregate ring while anything runs
// (sum of bytes over the downloads whose total is known),
// a count badge for the running set when bytes cannot be
// aggregated, and — when nothing runs — the same badge
// showing how many completed downloads are still unseen
// (v0.15.1, replacing the old "just finished" dot). Called
// on every progress event.
function renderDlBtn() {
  let run = 0, got = 0, tot = 0;
  for (const r of runningDownloads.values()) {
    if (r.status === "downloading") run++;
    if (r.total > 0) { got += r.received; tot += r.total; }
  }
  const ring = el("dlRing");
  const count = el("dlCount");
  if (tot > 0) {
    ring.hidden = false;
    count.hidden = true;
    const pct = Math.max(0, Math.min(1, got / tot));
    el("dlRingFill").style.strokeDashoffset = String(100.53 * (1 - pct));
  } else if (run > 0) {
    ring.hidden = true;
    count.hidden = false;
    count.textContent = String(run);
  } else {
    ring.hidden = true;
    const unseen = dlUnseenCount();
    if (unseen > 0) {
      count.hidden = false;
      count.textContent = unseen > 99 ? "99+" : String(unseen);
    } else count.hidden = true;
  }
}

// The top-bar pill is derived from the running set alone
// (v0.19.8): one downloading row shows its name and
// percent, several collapse to a count with the aggregate
// percent, and no downloading row hides the pill. The old
// separate start/finish counter could disagree with the
// set and leave the pill standing over finished rows.
function renderDlPill() {
  const pill = el("dlPill");
  const rows = [...runningDownloads.values()].filter(r => r.status === "downloading");
  if (rows.length === 0) { pill.hidden = true; return; }
  let got = 0, tot = 0;
  for (const r of rows) if (r.total > 0) { got += r.received; tot += r.total; }
  const pct = tot > 0 ? " — " + Math.floor((got / tot) * 100) + "%" : "";
  if (rows.length === 1) pill.textContent = "Mengunduh: " + (rows[0].name || "file") + pct;
  else pill.textContent = rows.length + " unduhan berjalan" + pct;
  pill.hidden = false;
}

// Paths whose download-finished already landed in this
// session, with the time it landed (v0.19.8). The Rust
// guard can settle a stuck download and the real Tauri
// Finished can still arrive late for the same path; the
// second signal must not write a second history entry or
// toast. Five minutes covers a late signal without
// swallowing a genuine re-download much later.
const dlFinishedAt = new Map();

window.__TAURI__.event.listen("download-started", (e) => {
  // The progress row may not exist yet; show the name
  // until renderDlPill takes over from the running set.
  if ([...runningDownloads.values()].some(r => r.status === "downloading")) {
    renderDlPill();
    return;
  }
  const pill = el("dlPill");
  pill.textContent = "Mengunduh: " + String(e.payload || "file") + "…";
  pill.hidden = false;
});

// A service evicted while it was the active service (or the
// split companion) leaves a blank pane unless the UI clears
// its own pointers too (T7): Rust cleared its slots and says
// so here. Mirrors the active-clearing in setServiceDisabled.
window.__TAURI__.event.listen("service-evicted", async (e) => {
  const id = String(e.payload || "");
  if (!id) return;
  navState.delete(id);
  loadState.delete(id);
  if (companionId === id) await clearCompanion();
  if (activeId === id) {
    if (splitOn) await exitSplit();
    activeId = null;
    if (localStorage.getItem("sodium.lastActive") === id) localStorage.removeItem("sodium.lastActive");
    scheduleConfigSave();
    el("activeName").textContent = "Sodium Dev";
    el("welcome").style.display = "";
    showZoom();
  }
  render();
  refreshAliveMarkers();
});

window.__TAURI__.event.listen("download-finished", (e) => {
  const [path, sourceId, success] = e.payload || [];
  if (success && path) {
    const key = String(path).toLowerCase();
    const duplicate = Date.now() - (dlFinishedAt.get(key) || 0) < 5 * 60 * 1000;
    dlFinishedAt.set(key, Date.now());
    // A running row for this path is done either way;
    // path comparison ignores case, the two finish
    // signals do not always spell it identically.
    for (const [id, r] of runningDownloads) {
      if (String(r.path).toLowerCase() === key) runningDownloads.delete(id);
    }
    if (duplicate) {
      renderDlBtn();
      renderDlPill();
      if (!dlPanel.hidden) renderDownloads();
      return;
    }
    const name = String(path).split(/[\\/]/).pop();
    downloads.unshift({
      name, path: String(path), source: sourceId || "", time: Date.now(),
      status: "completed", size: dlFinalSize.get(String(path)) ?? null,
    });
    saveDownloads();
    // This path really came from the app's own download flow
    // in this session (T8): it may be opened or installed
    // from the history drawer. Imported or older entries are
    // never added here.
    sessionDownloadPaths.add(String(path));
    if (sourceId === "sodium-update") { installerPath = String(path); installerVerified = false; installerDownloaded = false; refreshUpdateButtons(); verifyInstaller(); }
    showToast("Tersimpan: " + path, path);
    renderDlBtn();
    renderDlPill();
    if (!dlPanel.hidden) renderDownloads();
  } else if (!success) {
    showToast("Unduhan gagal atau dibatalkan.");
  }
  renderDlPill();
});

// Progress stream from Rust's observer. Terminal states:
// completed just retires the running row (history belongs
// to download-finished above); cancelled / interrupted
// write their history row here — but only for a download
// that actually had a row, so backing out of the Save As
// dialog leaves no trace.
window.__TAURI__.event.listen("download-progress", (e) => {
  const p = e.payload || {};
  if (!p.id || p.source === "sodium-update") return;
  const prev = runningDownloads.get(p.id);
  const now = Date.now();
  const speed = prev && now > prev.at && p.received >= prev.received
    ? (p.received - prev.received) / ((now - prev.at) / 1000)
    : (prev ? prev.speed : 0);
  if (p.status === "completed") {
    if (p.path) {
      dlFinalSize.set(String(p.path), p.received);
      // If download-finished already wrote the history
      // entry (it carries no size of its own), patch it in.
      const entry = downloads.find(d => d.path === String(p.path) && (d.status || "completed") === "completed" && !d.size);
      if (entry) { entry.size = p.received; saveDownloads(); }
    }
    runningDownloads.delete(p.id);
  } else if (p.status === "cancelled" || (p.status === "interrupted" && !p.can_resume)) {
    runningDownloads.delete(p.id);
    if (prev) {
      downloads.unshift({
        name: p.name || prev.name || "file", path: p.path || prev.path || "",
        source: p.source || "", time: now,
        status: p.status === "cancelled" ? "cancelled" : "failed",
        size: null, reason: p.reason || "",
      });
      saveDownloads();
      // A real download attempt in this session, even though
      // it ended early: its (partial) file may still be
      // opened from the row, like before (T8).
      if (p.path || prev.path) sessionDownloadPaths.add(String(p.path || prev.path));
    }
  } else {
    runningDownloads.set(p.id, {
      id: p.id, source: p.source || "", name: p.name || (prev && prev.name) || "file",
      path: p.path || (prev && prev.path) || "", received: p.received || 0,
      total: typeof p.total === "number" ? p.total : -1,
      status: p.status, canResume: !!p.can_resume, reason: p.reason || "",
      speed, at: now,
    });
  }
  renderDlBtn();
  renderDlPill();
  if (!dlPanel.hidden) renderDownloads();
});

// Retire a running row whose Rust-side operation is gone
// for good (v0.16.1). Two roads lead here: Rust emits
// "download-orphaned" when it drops a tracked download
// because its source webview was destroyed, and the
// drawer-open reconciliation below reaches the same
// conclusion from download_live_ids. Either way the row
// moves to history as failed — never a zombie sitting in
// "Sedang berjalan" with buttons aimed at nothing (the
// frozen popup download: before this fix, closing the
// link popup dropped the operation silently and Jeda /
// Batal became clicks that did nothing, forever).
function retireOrphanedDownload(id, status, reason) {
  const prev = runningDownloads.get(id);
  if (!prev) return;
  runningDownloads.delete(id);
  downloads.unshift({
    name: prev.name || "file", path: prev.path || "",
    source: prev.source || "", time: Date.now(),
    status, size: null, reason: reason || "",
  });
  saveDownloads();
  renderDlBtn();
  renderDlPill();
  if (!dlPanel.hidden) renderDownloads();
}
window.__TAURI__.event.listen("download-orphaned", (e) => {
  retireOrphanedDownload(String(e.payload || ""), "failed", "Sumber unduhan ditutup");
});

// Reconciliation when the drawer opens (v0.16.1): ask
// Rust which downloads it still holds a live operation
// for and retire every running row that is not among
// them. Belt-and-braces next to the orphaned event — a
// row whose operation vanished through any path is
// caught here at the latest when the user looks.
async function reconcileRunningDownloads() {
  const live = await invoke("download_live_ids").catch(() => null);
  if (!Array.isArray(live)) return;
  const liveSet = new Set(live.map(String));
  for (const id of [...runningDownloads.keys()]) {
    if (!liveSet.has(id)) retireOrphanedDownload(id, "failed", "Sumber unduhan ditutup");
  }
}

async function refreshDlExistence() {
  const paths = [...new Set(downloads.map(d => d.path).filter(Boolean))];
  if (!paths.length) return;
  const res = await invoke("files_exist", { paths }).catch(() => null);
  if (!Array.isArray(res)) return;
  let changed = false;
  paths.forEach((p, i) => {
    if (dlExist.get(p) !== res[i]) { dlExist.set(p, res[i]); changed = true; }
  });
  if (changed && !dlPanel.hidden) renderDownloads();
}

function dlActBtn(label, fn) {
  const b = document.createElement("button");
  b.className = "dlActBtn";
  b.textContent = label;
  b.addEventListener("click", fn);
  return b;
}

// Icon-only actions for history rows (folder / trash),
// Feather paths drawn the same way as MG_ICONS/QUICK_ICONS.
const DL_ICONS = {
  folder: '<path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/>',
  trash: '<path d="M3 6h18"/><path d="M8 6V4a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v2"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/>',
};
function dlIconBtn(icon, cls, label, fn) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "dlIconBtn" + (cls ? " " + cls : "");
  b.title = label;
  b.setAttribute("aria-label", label);
  b.innerHTML = '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + DL_ICONS[icon] + "</svg>";
  b.addEventListener("click", fn);
  return b;
}

// Membuka berkas hasil unduhan (v0.19.3): gerbang sesi UI
// tetap untuk pesan cepat, tapi Rust yang memutuskan dari
// catatan unduhannya sendiri. Penolakan Rust ditampilkan
// menyebut sebabnya. Berkas yang bisa menjalankan program
// meminta konfirmasi sekali sebelum dibuka. Installer update
// tidak pernah dibuka dari sini, jalurnya panel update.
const EXECUTABLE_DOWNLOAD_EXTS = new Set(["exe", "msi", "bat", "cmd", "ps1", "scr", "lnk"]);
function isExecutableDownload(d) {
  const name = String((d && d.path) || (d && d.name) || "").split(/[\\/]/).pop() || "";
  const dot = name.lastIndexOf(".");
  return dot > 0 && EXECUTABLE_DOWNLOAD_EXTS.has(name.slice(dot + 1).toLowerCase());
}
async function openDownloadFile(d) {
  if (d.source === "sodium-update") {
    showToast("Installer update hanya bisa dijalankan dari panel update.");
    return;
  }
  if (!sessionDownloadPaths.has(d.path)) {
    showToast("File ini tidak diunduh di sesi ini. Buka lewat File Explorer.");
    return;
  }
  const run = async () => {
    try { await invoke("open_file", { path: d.path }); }
    catch (err) { showToast("File tidak bisa dibuka: " + errText(err) + ". Buka lewat File Explorer."); }
  };
  if (isExecutableDownload(d)) {
    openConfirm({
      title: "Buka berkas program?",
      body: "\"" + d.name + "\" bisa menjalankan program di komputer ini. Buka hanya bila kamu percaya sumber unduhannya.",
      okLabel: "Tetap buka",
      returnTo: dlPanel,
      onOk: run,
    });
    return;
  }
  await run();
}
async function revealDownloadFile(d) {
  if (!sessionDownloadPaths.has(d.path)) {
    showToast("File ini tidak diunduh di sesi ini. Buka lewat File Explorer.");
    return;
  }
  try { await invoke("reveal_file", { path: d.path }); }
  catch (err) { showToast("Folder file tidak bisa dibuka: " + errText(err) + ". Buka lewat File Explorer."); }
}

function renderDownloads() {
  const box = el("dlList");
  const saved = captureFocus(box);
  try { renderDownloadsInner(); } finally { restoreFocus(box, saved); }
}
function renderDownloadsInner() {
  const list = el("dlList");
  list.innerHTML = "";
  const running = [...runningDownloads.values()].reverse();
  if (!running.length && !downloads.length) {
    const d = document.createElement("div");
    d.className = "dlEmpty";
    const ny = themeEmptySticker("downloads");
    if (ny) d.appendChild(ny);
    const tx = document.createElement("div");
    tx.textContent = "Belum ada unduhan.";
    d.appendChild(tx);
    list.appendChild(d);
    return;
  }
  if (running.length) {
    const h = document.createElement("div");
    h.className = "inboxGroupHead";
    h.textContent = "Sedang berjalan";
    list.appendChild(h);
    for (const r of running) {
      const row = document.createElement("div");
      row.className = "dlRow dlRowCol";
      const info = document.createElement("div");
      info.className = "dlInfo";
      const name = document.createElement("div");
      name.className = "dlName";
      name.textContent = r.name;
      if (r.path) name.title = r.path;
      const meta = document.createElement("div");
      meta.className = "dlMeta";
      const src = sourceName(r.source);
      if (r.status === "paused") meta.textContent = src + " · Dijeda · " + fmtBytes(r.received) + " terunduh";
      else if (r.status === "interrupted") meta.textContent = src + " · Terputus" + (r.reason ? " — " + r.reason : "") + " · " + fmtBytes(r.received) + " terunduh";
      else if (r.total > 0) {
        meta.textContent = src + " · " + fmtBytes(r.received) + " dari " + fmtBytes(r.total)
          + (r.speed > 0 ? " · " + fmtBytes(Math.round(r.speed)) + "/dtk" : "");
      } else {
        meta.textContent = src + " · " + fmtBytes(r.received) + " terunduh";
      }
      info.append(name, meta);
      const bar = document.createElement("div");
      bar.className = "dlBar";
      bar.setAttribute("role", "progressbar");
      bar.setAttribute("aria-label", "Progres unduhan " + r.name);
      bar.setAttribute("aria-valuemin", "0");
      bar.setAttribute("aria-valuemax", "100");
      if (r.total > 0) {
        const pct = Math.max(0, Math.min(100, Math.round((r.received / r.total) * 100)));
        bar.setAttribute("aria-valuenow", String(pct));
        bar.setAttribute("aria-valuetext", pct + " persen");
      }
      const fill = document.createElement("div");
      fill.className = "dlBarFill";
      if (r.status === "downloading" && r.total > 0) {
        fill.style.transform = "scaleX(" + Math.max(0, Math.min(100, (r.received / r.total) * 100)) / 100 + ")";
      } else if (r.status === "downloading") {
        fill.classList.add("indet");
      } else {
        // Paused / interrupted: the bar freezes where it was.
        fill.style.transform = "scaleX(" + (r.total > 0 ? Math.max(0, Math.min(100, (r.received / r.total) * 100)) / 100 : 0) + ")";
      }
      bar.appendChild(fill);
      const acts = document.createElement("div");
      acts.className = "dlActs";
      if (r.status === "downloading") {
        acts.appendChild(dlActBtn("Jeda", () => invoke("download_pause", { id: r.id })
          .catch(() => showToast("Jeda gagal — unduhan sudah tidak berjalan."))));
      }
      if ((r.status === "paused" || r.status === "interrupted") && r.canResume) {
        acts.appendChild(dlActBtn("Lanjut", () => invoke("download_resume", { id: r.id })
          .catch(() => showToast("Lanjut gagal — unduhan sudah tidak bisa dilanjutkan."))));
      }
      // Batal always retires the row (v0.16.1): when Rust
      // reports the operation is already gone, the row is
      // retired locally as cancelled instead of the click
      // landing nowhere.
      acts.appendChild(dlActBtn("Batal", () => invoke("download_cancel", { id: r.id })
        .catch(() => retireOrphanedDownload(r.id, "cancelled", ""))));
      row.append(info, bar, acts);
      list.appendChild(row);
    }
  }
  // History under day heads, reusing the notification
  // drawer's grouping helpers (v0.11.1).
  let lastDay = null;
  for (const d of downloads) {
    const key = inboxDayKey(d.time);
    if (key !== lastDay) {
      lastDay = key;
      const h = document.createElement("div");
      h.className = "inboxGroupHead";
      h.textContent = inboxDayLabel(d.time);
      list.appendChild(h);
    }
    const status = d.status || "completed";
    const missing = d.path ? dlExist.get(d.path) === false : false;
    // History rows share the running rows' stacked shape:
    // the name gets the full row width instead of being
    // squeezed by three text buttons. There is no "Buka
    // file" button anymore — clicking the name opens the
    // file — and folder / delete are icon-only buttons on
    // the actions row, where Jeda/Batal sit on running rows.
    const row = document.createElement("div");
    row.className = "dlRow dlRowCol" + (missing ? " stale" : "");
    const info = document.createElement("div");
    info.className = "dlInfo";
    const name = document.createElement("div");
    name.className = "dlName";
    name.textContent = d.name;
    // The name opens the file whenever the file is actually
    // there — any status (a failed row's partial file counts);
    // a missing file's name stays plain text.
    const canOpen = !!d.path && !missing;
    if (canOpen) {
      name.classList.add("dlNameLink");
      name.title = "Buka file";
      name.setAttribute("aria-label", "Buka file " + d.name);
      name.setAttribute("role", "button");
      name.tabIndex = 0;
      const openIt = () => { openDownloadFile(d); };
      name.addEventListener("click", openIt);
      name.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") { e.preventDefault(); openIt(); }
      });
    } else if (d.path) {
      name.title = d.path;
    }
    const meta = document.createElement("div");
    meta.className = "dlMeta";
    let metaText = sourceName(d.source)
      + (d.size ? " · " + fmtBytes(d.size) : "")
      + " · " + window.SodiumI18n.formatDateTime(d.time);
    if (status === "failed") metaText += " · Gagal" + (d.reason ? " — " + d.reason : "");
    if (status === "cancelled") metaText += " · Dibatalkan";
    if (missing) metaText += " · Berkas tidak ditemukan";
    meta.textContent = metaText;
    if (status === "failed") meta.classList.add("dlStatusFail");
    info.append(name, meta);
    const acts = document.createElement("div");
    acts.className = "dlActs";
    if ((status === "completed" && !missing) || (status === "failed" && d.path && !missing)) {
      acts.appendChild(dlIconBtn("folder", "", "Buka folder", () => { revealDownloadFile(d); }));
    }
    acts.appendChild(dlIconBtn("trash", "danger", "Hapus", () => {
      downloads = downloads.filter(x => x !== d);
      saveDownloads();
      renderDownloads();
    }));
    row.append(info, acts);
    list.appendChild(row);
  }
}

// Opening the downloads drawer, shared by the top-bar
// button and the command palette (v0.16.0). Opening marks
// every completed download as seen (v0.15.1): the badge
// count clears.
function openDownloads() {
  markDlSeen();
  renderDlBtn();
  renderDownloads();
  refreshDlExistence();
  reconcileRunningDownloads();
  // Downloads stay temporary (v0.19.0): over a pinned
  // notification panel they swap the drawer content at the
  // same width, and any outside press swaps back.
  showDrawer(inboxPinnedPref && drawerState !== "closed" ? "downloadsOverPin" : "downloads",
    { focus: true });
}
el("dlBtn").addEventListener("click", () => {
  if (drawerState === "downloads") { closeDrawer(); return; }
  if (drawerState === "downloadsOverPin") { showDrawer("inboxPinned", { noAnim: true }); return; }
  openDownloads();
});
el("dlClose").addEventListener("click", () => {
  if (drawerState === "downloadsOverPin") showDrawer("inboxPinned", { noAnim: true });
  else closeDrawer();
});
el("dlMenuBtn").addEventListener("click", () => {
  const show = dlMenu.hidden;
  if (show) {
    dlMenu.hidden = false;
    el("dlMenuBtn").setAttribute("aria-expanded", "true");
    // S20: the arrow-key handler only works on a focused menu —
    // put focus on its first item when it opens.
    const first = dlMenu.querySelector(".popItem:not([disabled])");
    if (first) first.focus();
  } else {
    hideDlMenu();
  }
});
// "Bersihkan yang selesai": only the completed entries go,
// as the label promises — failed and cancelled rows stay,
// they are the ones a user may still want to inspect.
// Entries without a status read as "completed" everywhere
// else in this drawer, so they go too. Running downloads
// are not history and stay untouched.
el("dlClearDone").addEventListener("click", () => {
  hideDlMenu();
  if (!downloads.length) return;
  downloads = downloads.filter(d => (d.status || "completed") !== "completed");
  saveDownloads();
  renderDownloads();
});

// Notification drawer (v0.11.0, Jalur B tahap 2; drawer
// redesign v0.11.1 after the UI research of 28 Nov): every
// page notification the bridge script records, across all
// services, in one right-side drawer. Rust persists the
// store (notifications.json); this side mirrors it for
// rendering. "Unread" = entries that arrived since the
// drawer was last opened; the watermark lives in
// localStorage and rides the config mirror like every other
// durable setting. The drawer only ever shows what the
// page-side hooks caught — a notification born purely
// inside a service worker can slip past it (the Windows
// toasts are unaffected either way).
//
// v0.11.1 shape (the approved research package): the drawer
// PUSHES the active service aside, in split mode both panes
// shrink beside it (v0.19.0) — Rust owns that
// geometry through set_drawer_open, driven from the drawer
// state machine so every transition restores the service
// rect. Unread entries keep a per-item dot for
// the whole open session: the set is snapshotted BEFORE the
// watermark moves (inboxUnreadSnapshot), so the badge can
// clear immediately while the dots stay until the next open.
let inboxItems = [];
let inboxSeenAt = parseInt(localStorage.getItem("sodium.notifSeenAt") || "0", 10) || 0;
let inboxUnreadSnapshot = new Set();

function hideInboxMenu() {
  inboxMenu.hidden = true;
  el("inboxMenuBtn").setAttribute("aria-expanded", "false");
}

function inboxUnreadCount() {
  return inboxItems.reduce((n, x) => n + (x.at_ms > inboxSeenAt ? 1 : 0), 0);
}
function renderInboxBadge(popped) {
  const bd = el("inboxBadge");
  // Mode Senyap (v0.13.0): the badge is not drawn while
  // silence is effective; the count and the watermark keep
  // running underneath and it reappears as it was.
  if (muteOnNow()) { bd.hidden = true; return; }
  const n = inboxUnreadCount();
  if (!n) { bd.hidden = true; return; }
  bd.hidden = false;
  bd.textContent = n > 99 ? "99+" : String(n);
  if (popped) popBadge(bd);
}
function saveInboxSeenAt() {
  localStorage.setItem("sodium.notifSeenAt", String(inboxSeenAt));
  scheduleConfigSave();
}

// "5 mnt lalu" while it is fresh; a plain date + time once it
// is a day old, when a relative label stops meaning anything.
function relTimeNotif(ms, now) {
  const diff = (now == null ? Date.now() : now) - ms;
  if (diff < 60 * 1000) return t("common.justNow");
  if (diff < 60 * 60 * 1000) return t("count.minuteShortAgo", { count: Math.floor(diff / 60000) });
  if (diff < 24 * 60 * 60 * 1000) return t("count.hourAgo", { count: Math.floor(diff / 3600000) });
  return window.SodiumI18n.formatDateTime(ms, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
}

// Day grouping for the drawer list (v0.11.1): "Hari ini" and
// "Kemarin" by local calendar day, a full id-ID date after
// that. Entries arrive newest-first, so equal keys are always
// adjacent and a header goes in whenever the key changes.
function inboxDayKey(ms) {
  const d = new Date(ms);
  return d.getFullYear() + "-" + d.getMonth() + "-" + d.getDate();
}
function inboxDayLabel(ms) {
  const startOf = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((startOf(new Date()) - startOf(new Date(ms))) / 86400000);
  if (days <= 0) return t("common.today");
  if (days === 1) return t("common.yesterday");
  return window.SodiumI18n.formatDate(ms, { day: "numeric", month: "long", year: "numeric" });
}

// Inbox search predicate (v0.19.4): case-insensitive substring
// over the title, the body, and the service name as shown.
// q arrives trimmed and lowercased; an empty q matches all.
// The tag and the relative time are never searched: neither
// is text the user reads as content.
function inboxFilterMatch(n, svcName, q, hideContent) {
  if (!q) return true;
  // Mode Senyap hides title and body alike: neither may leak
  // through search. Only the service name stays searchable.
  if (!hideContent && (n.title || "").toLowerCase().includes(q)) return true;
  if (!hideContent && (n.body || "").toLowerCase().includes(q)) return true;
  return (svcName || "").toLowerCase().includes(q);
}

// Relative time labels are painted once at render, so a pinned
// panel left alone froze on "baru saja" for hours (v0.19.4).
// This refresh touches only the label text nodes, from the
// at_ms stamped on each at render: no list rebuild, so scroll,
// focus, and the search word are all undisturbed.
function refreshInboxTimes(now) {
  if (inboxPanel.hidden) return;
  for (const t of inboxPanel.querySelectorAll(".inboxTime[data-at-ms]")) {
    const label = relTimeNotif(Number(t.dataset.atMs), now);
    if (t.textContent !== label) t.textContent = label;
  }
}
setInterval(() => refreshInboxTimes(), 30000);

// Intip notifikasi: membaca isi tersimpan (judul maks 300,
// isi maks 1000 karakter dari pencatatan native) di dalam
// panel. Teks polos lewat textContent, tautan tidak aktif,
// tidak pindah layanan, tidak menandai chat terbaca, tidak
// membaca halaman layanan. Mode Senyap dan kunci aplikasi
// menyembunyikan isi: bacaan ditutup dan teksnya dibersihkan.
let inboxPeekItem = null;
let inboxPeekReturn = null;
let inboxPeekSeq = 0;
// Arm preview: tombol Baca tidak dapat diklik sebelum
// pane parkir efektif. Hover, fokus, atau sentuhan pada
// Baca memulai arm (intent lalu parkir antre); tombol
// baru aktif sesudah ack parkir dari Rust. Tanpa ini
// jeda klik Baca ke intent adalah celah klik native ke
// halaman layanan yang membuka chat atau tautan dan
// membatalkan preview. Keluar drawer melepas arm.
let previewArmState = "off";
let previewArmPromise = null;
// Generasi token untuk Rust, naik tiap arm dan tiap
// disarm/close. Basis waktu supaya UI yang dimuat ulang
// tidak memakai generasi lebih tua dari yang sudah
// diterima Rust di sesi UI sebelumnya.
let previewArmSeq = Date.now();
let previewDisarmTimer = 0;
let previewArmSuppressFocus = false;
let inboxPeekParkChain = Promise.resolve();
let previewOpsPending = 0;
let peekDownOutside = false;
// Semua invoke preview (intent, parkir, unpark) berjalan
// serial lewat satu antre dengan token generasi. Dulu
// intent terbang di luar antre: disarm mengantre unpark
// yang mendarat duluan, lalu intent lama mendarat dan
// memarkir pane sesudah UI off dan scrim hilang, konten
// kosong tanpa jalan pulih. Sekarang urutan invoke sama
// dengan urutan keputusan UI, generasi lama dibatalkan
// sebelum invoke-nya sempat terbit, dan Rust menolak
// generasi yang lebih tua dari unpark terakhir.
function queuePreviewOp(op) {
  previewOpsPending++;
  paintPreviewArm();
  const run = inboxPeekParkChain.then(op, op);
  inboxPeekParkChain = run.then(() => {}, () => {});
  return run.finally(() => {
    previewOpsPending--;
    paintPreviewArm();
  });
}
function queuePreviewPark(parked, gen) {
  // Nilai balik adalah parkir efektif dari Rust, bukan
  // sekadar invoke selesai: kunci atau popup tautan yang
  // menang membuat Rust menolak parkir, dan preview
  // tidak boleh tampil di atas halaman yang belum
  // parkir. Invoke gagal sama dengan ditolak.
  // Parkir sukses = efektif true. Unpark sukses = invoke
  // selesai (nilai efektifnya false). Timeout sekarang
  // Err dari Rust untuk dua arah, jadi catch = belum
  // terbukti dan pemanggil wajib berhenti, bukan lanjut
  // switch ke pane yang mungkin masih parkir.
  return queuePreviewOp(() => invoke("set_preview_parked", { parked, gen }))
    .then((effective) => parked ? effective === true : true)
    .catch(() => false);
}
function paintPreviewArm() {
  for (const btn of document.querySelectorAll(".inboxReadBtn")) {
    btn.setAttribute("aria-disabled", previewArmState === "armed" ? "false" : "true");
  }
  // Scrim tampil sejak arm mulai dan selama operasi
  // preview masih terbang: pane parkir atau sedang
  // diparkir di luar layar, area konten redup, klik di
  // sana mendarat di shell, bukan di halaman layanan.
  // Scrim baru hilang sesudah unpark mendarat, jadi
  // tidak ada keadaan UI off dengan pane masih parkir
  // dan konten kosong tanpa scrim.
  if (!inboxPeekItem) {
    el("peekScrim").hidden = previewArmState === "off" && previewOpsPending === 0;
  }
}
function armPreview() {
  clearTimeout(previewDisarmTimer);
  if (previewArmState === "armed") return Promise.resolve(true);
  if (previewArmPromise) return previewArmPromise;
  if (appLocked || muteOnNow() || modalOpen || inboxPanel.hidden) return Promise.resolve(false);
  const seq = ++previewArmSeq;
  previewArmState = "arming";
  paintPreviewArm();
  // Intent dan parkir satu langkah antre: disarm yang
  // datang selama langkah ini berjalan mengantre unpark
  // sesudahnya dengan generasi lebih baru, dan cek seq
  // sebelum tiap invoke membatalkan sisa langkah lama
  // supaya tidak ada parkir sesudah switch, drawer
  // tutup, modal, kunci, atau Senyap.
  previewArmPromise = queuePreviewOp(async () => {
    if (seq !== previewArmSeq) return false;
    const intentOk = await invoke("set_preview_intent", { open: true, gen: seq }).catch(() => false);
    if (intentOk !== true || seq !== previewArmSeq) {
      // Intent ditolak kunci atau popup: arm gagal utuh,
      // state kembali off dan Baca tetap aria-disabled
      // sampai hover atau fokus berikutnya arm lagi.
      if (seq === previewArmSeq) { previewArmState = "off"; paintPreviewArm(); }
      return false;
    }
    const parkedOk = await invoke("set_preview_parked", { parked: true, gen: seq })
      .then((effective) => effective === true)
      .catch(() => false);
    if (seq !== previewArmSeq) return false;
    previewArmState = parkedOk ? "armed" : "off";
    paintPreviewArm();
    return parkedOk;
  }).finally(() => { if (seq === previewArmSeq) previewArmPromise = null; });
  return previewArmPromise;
}
function disarmPreview() {
  clearTimeout(previewDisarmTimer);
  if (previewArmState === "off" && !previewArmPromise && previewOpsPending === 0) {
    return inboxPeekParkChain;
  }
  // Generasi naik dulu: arm lama yang masih antre batal
  // sebelum invoke terbit, intent yang sudah terbang
  // selesai di antre yang sama, lalu unpark generasi
  // baru ini mendarat terakhir dan pane selalu pulih.
  const gen = ++previewArmSeq;
  previewArmState = "off";
  previewArmPromise = null;
  paintPreviewArm();
  // Nilai balik selesai sesudah unpark mendarat: switch
  // dan tukar peran menunggu ini supaya invoke mereka
  // tidak mendarat di pane yang masih parkir intent.
  return inboxPeekItem ? inboxPeekParkChain : queuePreviewPark(false, gen);
}
function scheduleDisarmPreview() {
  clearTimeout(previewDisarmTimer);
  previewDisarmTimer = setTimeout(() => {
    if (!inboxPeekItem) disarmPreview();
  }, 500);
}
function setInboxPeekInert(on) {
  // The peek covers the whole drawer and traps Tab, so it is
  // modal within the panel: the drawer behind it goes inert
  // while it is open, matching aria-modal="true". The
  // drawer resize handle stays live: resizing the panel
  // while reading is not an outside click.
  for (const node of inboxPanel.children) {
    if (node.id !== "inboxPeek" && !node.classList.contains("drawerResize")) node.inert = on;
  }
}
function closeInboxPeek(restoreFocus) {
  const peek = el("inboxPeek");
  inboxPeekSeq++;
  peekDownOutside = false;
  setInboxPeekInert(false);
  el("peekScrim").hidden = true;
  const wasOpen = !!(peek && !peek.hidden) || !!inboxPeekItem;
  const wasArmed = previewArmState !== "off" || !!previewArmPromise || previewOpsPending > 0;
  const gen = ++previewArmSeq;
  previewArmState = "off";
  previewArmPromise = null;
  if (peek) peek.hidden = true;
  el("inboxPeekTitle").textContent = "";
  el("inboxPeekBody").textContent = "";
  el("inboxPeekSvc").textContent = "";
  el("inboxPeekTime").textContent = "";
  inboxPeekItem = null;
  if (restoreFocus && inboxPeekReturn && document.contains(inboxPeekReturn)) {
    // Fokus kembali programatik tidak boleh arm lagi:
    // preview baru ditutup, pane harus kembali, bukan
    // parkir lagi karena tombol Baca menerima fokus.
    previewArmSuppressFocus = true;
    inboxPeekReturn.focus();
    previewArmSuppressFocus = false;
  }
  inboxPeekReturn = null;
  paintPreviewArm();
  // Unpark only this preview's own flag in Rust: a modal
  // or the lock screen owning the panes stays in charge.
  // Arm tanpa preview terbuka juga wajib unpark, atau
  // pane terdampar parkir sesudah drawer tutup.
  return (wasOpen || wasArmed) ? queuePreviewPark(false, gen) : inboxPeekParkChain;
}
async function openInboxPeek(n, svc, btn) {
  if (appLocked || muteOnNow() || modalOpen || inboxPanel.hidden) return;
  // Klaim urutan sejak awal dan pasang item sekarang:
  // guard capture langsung aktif selama jeda parkir,
  // jadi klik shell di jeda itu ditelan, dan pembukaan
  // kedua atau penutupan di tengah jalan membatalkan
  // pembukaan ini lewat seq. Isi tetap tersembunyi
  // sampai parkir efektif terbukti.
  const seq = ++inboxPeekSeq;
  inboxPeekItem = n;
  inboxPeekReturn = btn || null;
  el("inboxPeekSvc").textContent = svc ? svc.name : n.service_id;
  el("inboxPeekTime").textContent = relTimeNotif(n.at_ms);
  el("inboxPeekTitle").textContent = n.title || t("inbox.noTitle");
  el("inboxPeekBody").textContent = n.body || "";
  el("inboxPeekOpen").hidden = !(svc && !disabled.has(svc.id));
  const aborted = () => seq !== inboxPeekSeq || appLocked || muteOnNow()
    || modalOpen || linkPopupOpen || inboxPanel.hidden;
  // Baca hanya aktif sesudah arm, tetapi jalur sentuh dan
  // keyboard dapat sampai sini sebelum ack: arm dulu,
  // preview hanya tampil sesudah parkir efektif. Selama
  // arm, guard capture shell aktif dan pane parkir oleh
  // intent di Rust, jadi klik native tidak membuka chat
  // atau tautan dan tidak membatalkan pembukaan ini.
  if (previewArmState !== "armed") {
    const armedOk = await armPreview();
    if (!armedOk || aborted()) {
      // Parkir belum terbukti: isi preview tidak tampil.
      // Hover arm yang gagal diam saja; klik Baca yang
      // gagal memberi tahu dan bisa dicoba lagi.
      if (!armedOk && seq === inboxPeekSeq && !appLocked && !modalOpen) layoutTimeoutToast();
      if (seq === inboxPeekSeq) closeInboxPeek(false);
      return;
    }
  }
  // The link popup is a native webview over the scrim: it
  // closes first, or an outside click would land on it.
  if (linkPopupOpen && !(await closeLinkPopup())) { if (seq === inboxPeekSeq) closeInboxPeek(false); return; }
  if (aborted()) {
    if (seq === inboxPeekSeq) closeInboxPeek(false);
    return;
  }
  // Arm sudah membuktikan intent dan parkir efektif di
  // Rust sebelum Baca aktif. Cek ulang keadaan yang
  // dapat berubah selama await di atas; parkir yang
  // ditolak tidak pernah sampai sini karena arm gagal.
  if (aborted()) {
    if (seq === inboxPeekSeq) closeInboxPeek(false);
    return;
  }
  el("peekScrim").hidden = false;
  el("inboxPeek").hidden = false;
  setInboxPeekInert(true);
  el("inboxPeekBody").scrollTop = 0;
  el("inboxPeekClose").focus();
}
// Outside press while the preview is up: swallow the whole
// gesture in the capture phase so nothing behind it is
// pressed, dragged, or switched, then close on the click.
// A press that starts inside (scroll, select text) and
// releases outside never closes. Right and middle presses
// are swallowed without closing. The drawer resize handle
// is exempt. Window resize edges are native and stay live.
function peekOutsidePath(e) {
  const path = e.composedPath ? e.composedPath() : [e.target];
  if (path.includes(el("inboxPeek"))) return false;
  if (path.some(n => n && n.classList && n.classList.contains("drawerResize"))) return false;
  return true;
}
document.addEventListener("pointerdown", (e) => {
  if (!inboxPeekItem || !peekOutsidePath(e)) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.button === 0) peekDownOutside = true;
}, true);
document.addEventListener("mousedown", (e) => {
  if (!inboxPeekItem || !peekOutsidePath(e)) return;
  e.preventDefault();
  e.stopPropagation();
}, true);
document.addEventListener("contextmenu", (e) => {
  if (!inboxPeekItem || !peekOutsidePath(e)) return;
  e.preventDefault();
  e.stopPropagation();
}, true);
document.addEventListener("auxclick", (e) => {
  if (!inboxPeekItem || !peekOutsidePath(e)) return;
  e.preventDefault();
  e.stopPropagation();
}, true);
document.addEventListener("wheel", (e) => {
  if (!inboxPeekItem || !peekOutsidePath(e)) return;
  e.preventDefault();
  e.stopPropagation();
}, { capture: true, passive: false });
document.addEventListener("click", (e) => {
  if (!inboxPeekItem) return;
  const downOutside = peekDownOutside;
  peekDownOutside = false;
  if (!downOutside || !peekOutsidePath(e)) return;
  e.preventDefault();
  e.stopPropagation();
  closeInboxPeek(true);
}, true);
document.addEventListener("keydown", (e) => {
  // Tab from the exempt drawer handle returns into the
  // preview instead of escaping to the shell behind it.
  if (!inboxPeekItem || e.key !== "Tab") return;
  const ae = document.activeElement;
  if (ae && ae.classList && ae.classList.contains("drawerResize")) {
    e.preventDefault();
    el("inboxPeekClose").focus();
  }
}, true);
el("inboxPeekClose").addEventListener("click", () => closeInboxPeek(true));
el("inboxPeek").addEventListener("keydown", (e) => {
  if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeInboxPeek(true); return; }
  if (e.key !== "Tab") return;
  const items = trapCandidates(el("inboxPeek"));
  if (!items.length) return;
  const first = items[0], last = items[items.length - 1];
  if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
  else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
});
el("inboxPeekOpen").addEventListener("click", async () => {
  const n = inboxPeekItem;
  if (!n) return;
  const svc = services.find(x => x.id === n.service_id);
  await closeInboxPeek(false);
  if (svc && !disabled.has(svc.id)) switchTo(svc);
});
inboxPanel.addEventListener("pointerenter", () => clearTimeout(previewDisarmTimer));
inboxPanel.addEventListener("pointerleave", () => scheduleDisarmPreview());
inboxPanel.addEventListener("focusin", () => clearTimeout(previewDisarmTimer));
inboxPanel.addEventListener("focusout", (e) => {
  if (!inboxPanel.contains(e.relatedTarget)) scheduleDisarmPreview();
});
el("inboxPeekDelete").addEventListener("click", async () => {
  const n = inboxPeekItem;
  if (!n) return;
  await closeInboxPeek(false);
  const ok = await invoke("notifications_delete", {
    serviceId: n.service_id, atMs: n.at_ms, tag: n.tag || "",
    title: n.title || "", body: n.body || "",
  }).catch(() => false);
  if (ok) {
    inboxItems = inboxItems.filter(x => x !== n);
    renderInboxBadge(false);
    renderInbox();
    showToast(t("inbox.deletedOne"));
  }
});

function renderInbox() {
  const box = el("inboxList");
  const saved = captureFocus(box);
  try { renderInboxInner(); } finally { restoreFocus(box, saved); }
}
function renderInboxInner() {
  const list = el("inboxList");
  const searchInput = el("inboxSearch");
  const q = searchInput ? searchInput.value.trim().toLowerCase() : "";
  const filtering = q.length > 0;
  const clearBtn = el("inboxSearchClear");
  if (clearBtn) clearBtn.hidden = !(searchInput && searchInput.value);
  const shownItems = filtering
    ? inboxItems.filter(n => {
        const s = services.find(x => x.id === n.service_id);
        return inboxFilterMatch(n, s ? s.name : n.service_id, q, muteOnNow());
      })
    : inboxItems;
  const count = el("inboxSearchCount");
  if (count) count.textContent = filtering ? shownItems.length + " dari " + inboxItems.length : "";
  list.innerHTML = "";
  if (!inboxItems.length) {
    const wrap = document.createElement("div");
    wrap.className = "inboxEmpty";
    const ic = document.createElement("span");
    ic.className = "inboxEmptyIcon";
    ic.innerHTML = '<svg viewBox="0 0 24 24" width="40" height="40" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M22 12h-6l-2 3h-4l-2-3H2"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/></svg>';
    const t = document.createElement("div");
    t.className = "inboxEmptyTitle";
    t.textContent = "Belum ada notifikasi tercatat";
    const sub = document.createElement("div");
    sub.className = "inboxEmptySub";
    sub.textContent = "Notifikasi dari semua layanan akan terkumpul di sini.";
    const ny = themeEmptySticker("notifications");
    if (ny) wrap.append(ny, t, sub); else wrap.append(ic, t, sub);
    list.appendChild(wrap);
    return;
  }
  if (!shownItems.length) {
    const wrap = document.createElement("div");
    wrap.className = "inboxEmpty";
    const t = document.createElement("div");
    t.className = "inboxEmptyTitle";
    t.textContent = "Tidak ada notifikasi yang cocok dengan kata itu.";
    const sub = document.createElement("div");
    sub.className = "inboxEmptySub";
    sub.textContent = "Coba kata lain, atau bersihkan pencarian untuk melihat semua notifikasi tercatat.";
    const clearSearchBtn = document.createElement("button");
    clearSearchBtn.className = "btnGhost";
    clearSearchBtn.textContent = "Bersihkan pencarian";
    clearSearchBtn.addEventListener("click", () => {
      searchInput.value = "";
      renderInbox();
      searchInput.focus();
    });
    wrap.append(t, sub, clearSearchBtn);
    list.appendChild(wrap);
    return;
  }
  let lastDay = null;
  for (const n of shownItems) {
    const key = inboxDayKey(n.at_ms);
    if (key !== lastDay) {
      lastDay = key;
      const h = document.createElement("div");
      h.className = "inboxGroupHead";
      h.textContent = inboxDayLabel(n.at_ms);
      list.appendChild(h);
    }
    const s = services.find(x => x.id === n.service_id);
    const unread = inboxUnreadSnapshot.has(n);
    const row = document.createElement("div");
    row.className = "inboxRow" + (unread ? " unread" : "");
    const ic = document.createElement("span");
    ic.className = "inboxIcon";
    if (s && s.img) {
      const im = document.createElement("img");
      im.src = s.img; im.alt = "";
      const f = imgFilter(s); if (f) im.style.filter = f;
      im.onerror = () => { im.replaceWith(iconVisual(s, 16)); if (s.color) ic.style.background = s.color; };
      ic.appendChild(im);
    } else if (s) {
      ic.appendChild(iconVisual(s, 16));
      if (s.color) ic.style.background = s.color;
    } else {
      // The owning service was deleted after the notification
      // arrived: the entry stays readable, just without a
      // live icon or a click target.
      const t = document.createElement("span");
      t.className = "txtIcon";
      t.textContent = n.service_id.slice(0, 2);
      ic.appendChild(t);
    }
    const main = document.createElement("div");
    main.className = "inboxMain";
    const head = document.createElement("div");
    head.className = "inboxHead";
    const canOpen = !!(s && !disabled.has(s.id));
    const quiet = muteOnNow();
    // The open control is its own button, sibling of Baca
    // notifikasi: a role=button row wrapping a real button
    // is nested interactive content. Its label never carries
    // the notification title, quiet or not.
    const svc = document.createElement(canOpen ? "button" : "span");
    svc.className = "inboxSvc" + (canOpen ? " inboxOpenBtn" : "");
    svc.textContent = s ? s.name : n.service_id;
    if (canOpen) {
      svc.type = "button";
      svc.title = "Buka " + s.name;
      svc.setAttribute("aria-label", "Buka " + s.name);
      svc.addEventListener("click", (e) => { e.stopPropagation(); switchTo(s); });
    }
    const time = document.createElement("span");
    time.className = "inboxTime";
    time.dataset.atMs = String(n.at_ms);
    time.textContent = relTimeNotif(n.at_ms);
    head.append(svc, time);
    if (unread) {
      const dot = document.createElement("span");
      dot.className = "inboxDot";
      dot.title = "Belum dibaca";
      head.appendChild(dot);
    }
    const title = document.createElement("div");
    title.className = "inboxTitle" + (quiet ? " inboxBodyHidden" : "");
    // Quiet hides the title too, not only the body: a chat
    // title often carries the sender and the message itself.
    title.textContent = quiet ? t("inbox.hiddenQuiet") : (n.title || t("inbox.noTitle"));
    main.append(head, title);
    if (!quiet && (n.body || (n.title || "").length > 40)) {
      if (n.body) {
        const body = document.createElement("div");
        body.className = "inboxBody";
        body.textContent = n.body;
        main.appendChild(body);
      }
      const readBtn = document.createElement("button");
      readBtn.type = "button";
      readBtn.className = "inboxReadBtn";
      readBtn.textContent = t("inbox.read");
      readBtn.setAttribute("aria-disabled", previewArmState === "armed" ? "false" : "true");
      readBtn.addEventListener("pointerenter", () => { armPreview(); });
      readBtn.addEventListener("focus", () => { if (!previewArmSuppressFocus) armPreview(); });
      readBtn.addEventListener("keydown", (e) => {
        if ((e.key === "Enter" || e.key === " ") && previewArmState !== "armed") {
          e.preventDefault();
          e.stopPropagation();
          armPreview().then((ok) => { if (ok) openInboxPeek(n, s, readBtn); });
        }
      });
      readBtn.addEventListener("pointerdown", (e) => {
        e.stopPropagation();
        if (previewArmState !== "armed") {
          // Sentuh: arm dulu, buka sesudah parkir efektif.
          // Klik yang menyusul ditelan guard di bawah.
          armPreview().then((ok) => { if (ok) openInboxPeek(n, s, readBtn); });
        }
      });
      readBtn.addEventListener("click", (e) => {
        e.stopPropagation();
        if (previewArmState !== "armed") return;
        openInboxPeek(n, s, readBtn);
      });
      readBtn.addEventListener("keydown", (e) => e.stopPropagation());
      main.appendChild(readBtn);
    }
    row.append(ic, main);
    if (canOpen) {
      row.classList.add("clickable");
      row.title = "Buka " + s.name;
      // The same path as a sidebar click: switchTo warns
      // instead of switching when this is the split
      // companion, and closes the panels otherwise.
      row.addEventListener("click", () => switchTo(s));
    }
    list.appendChild(row);
  }
}

// Mirror refresh (v0.19.5): re-read the store so the
// panel can never sit on a stale copy. Search word and
// scroll position survive; only the entries change.
async function refreshInboxFromStore() {
  try {
    const list = await invoke("notifications_list");
    if (!Array.isArray(list)) return;
    const scroller = el("inboxList");
    const top = scroller ? scroller.scrollTop : 0;
    inboxItems = list;
    if (!inboxPanel.hidden) {
      renderInbox();
      if (scroller) scroller.scrollTop = top;
    }
    renderInboxBadge(false);
  } catch (_) {}
}

async function openInbox() {
  await refreshInboxFromStore();
  // Snapshot the unread set BEFORE the watermark moves: the
  // badge clears as soon as the drawer opens (as before), but
  // these entries keep their dot + tint for the whole open
  // session and only lose them on the NEXT open (v0.11.1,
  // research decision D3). Entries arriving while the drawer
  // is open are never in the snapshot, so they get no dot.
  inboxUnreadSnapshot = new Set(inboxItems.filter(x => x.at_ms > inboxSeenAt));
  renderInbox();
  await showDrawer(inboxPinnedPref ? "inboxPinned" : "inbox", { focus: true });
  // Opening the drawer reads everything in it: the watermark
  // moves to the newest entry and the badge clears. A pin
  // suspended by a narrow window shows nothing, so it reads
  // nothing either (v0.19.0) — the badge stays honest until
  // the panel is actually on screen.
  if (drawerVisible() && inboxItems.length) inboxSeenAt = Math.max(inboxSeenAt, inboxItems[0].at_ms);
  saveInboxSeenAt();
  renderInboxBadge(false);
}

el("inboxBtn").addEventListener("click", () => {
  // While pinned, the opener button releases the pin and
  // closes the panel (v0.19.0) — the agreed way out, next to
  // the X button. A temporary drawer just toggles.
  if (drawerState === "inboxPinned" || drawerState === "downloadsOverPin") {
    inboxPinnedPref = false;
    saveInboxPinnedPref();
    closeDrawer();
    return;
  }
  if (drawerState === "inbox") { closeDrawer(); return; }
  openInbox();
});
el("inboxClose").addEventListener("click", () => {
  if (inboxPinnedPref) { inboxPinnedPref = false; saveInboxPinnedPref(); }
  closeDrawer();
});
// Inbox search (v0.19.4): live filtering on every keystroke,
// mirroring the Settings manage filter. No autofocus anywhere:
// a pinned panel must never steal typing from the service
// beside it. Escape with a word clears the word first and
// stops there; a second Escape reaches the global handler and
// closes a temporary drawer as before (the pin ignores it).
el("inboxSearch").addEventListener("input", () => renderInbox());
el("inboxSearch").addEventListener("keydown", (e) => {
  if (e.key === "Escape" && el("inboxSearch").value) {
    e.preventDefault();
    e.stopPropagation();
    clearInboxSearch();
    renderInbox();
  }
});
el("inboxSearchClear").addEventListener("click", () => {
  clearInboxSearch();
  renderInbox();
  el("inboxSearch").focus();
});
// The pin button itself only toggles the preference: pinning
// keeps the panel where it is; unpinning leaves it open as a
// temporary drawer that the next outside press dismisses.
el("inboxPinBtn").addEventListener("click", async () => {
  inboxPinnedPref = !inboxPinnedPref;
  saveInboxPinnedPref();
  if (inboxPinnedPref) {
    await showDrawer("inboxPinned", { noAnim: true });
  } else if (drawerState === "inboxPinned") {
    await showDrawer("inbox", { noAnim: true });
  } else {
    paintDrawer();
  }
});
el("inboxMenuBtn").addEventListener("click", () => {
  const show = inboxMenu.hidden;
  if (show) {
    inboxMenu.hidden = false;
    el("inboxMenuBtn").setAttribute("aria-expanded", "true");
    // S20: the arrow-key handler only works on a focused menu —
    // put focus on its first item when it opens.
    const first = inboxMenu.querySelector(".popItem:not([disabled])");
    if (first) first.focus();
  } else {
    hideInboxMenu();
  }
});
// "Tandai semua dibaca": moves the watermark and drops the
// dots in the open drawer — the entries themselves stay.
el("inboxMarkRead").addEventListener("click", () => {
  hideInboxMenu();
  if (inboxItems.length) inboxSeenAt = Math.max(inboxSeenAt, inboxItems[0].at_ms);
  inboxUnreadSnapshot = new Set();
  saveInboxSeenAt();
  renderInboxBadge(false);
  renderInbox();
});
el("inboxClear").addEventListener("click", () => {
  hideInboxMenu();
  if (!inboxItems.length) return;
  openConfirm({
    title: "Bersihkan semua notifikasi?",
    body: "Seluruh riwayat di panel notifikasi dihapus. Notifikasi Windows dari layanannya sendiri tidak terpengaruh.",
    okLabel: "Bersihkan",
    returnTo: inboxPanel,
    onOk: async () => {
      closeInboxPeek(false);
      await invoke("notifications_clear").catch(() => {});
      inboxItems = [];
      renderInboxBadge(false);
      await openInbox();
    },
  });
});

// New entries arrive live from Rust: the badge ticks up, and
// an open drawer re-renders (its entries are read by
// definition, so the watermark follows along; the new entry
// is not in the unread snapshot, so it gets no dot).
window.__TAURI__.event.listen("notif-added", (e) => {
  const n = e.payload;
  if (!n || typeof n.at_ms !== "number") return;
  inboxItems.unshift(n);
  if (inboxItems.length > 200) inboxItems.length = 200;
  if (!inboxPanel.hidden) {
    inboxSeenAt = Math.max(inboxSeenAt, n.at_ms);
    saveInboxSeenAt();
    renderInbox();
  }
  renderInboxBadge(true);
});

// A pointerdown on a service page while the drawer strip is
// taken (v0.12.2; any drawer since v0.14.0): the bridge
// reports the press, Rust gates it on the drawer flag (the
// page itself never learns the drawer state) and forwards it
// here. It is an outside press (v0.19.0): downloads over the
// pin fall back to the pinned notifications, a temporary
// drawer closes, and the pinned panel itself ignores it.
// A tag replacement changed the store (v0.19.5): refresh
// the mirror instead of waiting for a restart.
window.__TAURI__.event.listen("notif-replaced", () => {
  refreshInboxFromStore();
});

window.__TAURI__.event.listen("page-pointer", () => {
  // Backstop while the reading preview is up: the panes
  // are parked, so a page press should not arrive at
  // all; if one does, it closes the preview only and
  // never the drawer behind it.
  if (inboxPeekItem) { closeInboxPeek(true); return; }
  drawerOutsidePress();
});

invoke("notifications_list").then((list) => {
  inboxItems = Array.isArray(list) ? list : [];
  renderInboxBadge(false);
  // A pinned panel may already be up before the list lands.
  if (!inboxPanel.hidden) inboxBecameVisible();
}).catch(() => {});
// A fresh UI always starts with the drawer strip free: reset
// the Rust flag so a UI reload mid-drawer cannot strand the
// active service in its shrunken rect (v0.11.1). A pinned
// panel reopens from the preference once boot restore
// finishes (applyInboxPinnedPref), not from here.
invoke("set_drawer_open", { open: false }).catch(() => {});
paintDrawerWidth();
invoke("set_drawer_width", { width: drawerWidthPref }).catch(() => {});
el("reloadBtn").addEventListener("click", () => { invoke("reload_service").catch(() => {}); });

// Back / forward / copy-address (v0.18.3). The buttons paint
// only from the active service's navState entry — Rust's
// HistoryChanged/SourceChanged watchers are the source of truth,
// so a disabled button is honestly disabled, never a guess.
// While the link popup is open all three disable: they would
// otherwise aim at the service behind the popup, and the popup
// bar already has its own copy-link.
function paintNavButtons() {
  const popupOpen = !el("linkBar").hidden;
  const st = activeId ? navState.get(activeId) : null;
  el("backBtn").disabled = popupOpen || !st || !st.back;
  el("fwdBtn").disabled = popupOpen || !st || !st.fwd;
  el("copyUrlBtn").disabled = popupOpen || !activeId;
}
el("backBtn").addEventListener("click", () => { invoke("service_go_back").catch(() => {}); });
el("fwdBtn").addEventListener("click", () => { invoke("service_go_forward").catch(() => {}); });
el("copyUrlBtn").addEventListener("click", async () => {
  if (!activeId) return;
  const st = navState.get(activeId);
  let url = st && st.url ? st.url : "";
  if (!url) {
    // No watcher report yet (fresh webview): ask Rust for the
    // webview's current URL instead of copying a stale guess.
    try { url = (await invoke("service_current_url", { id: activeId })) || ""; } catch { url = ""; }
  }
  if (!url) { showToast("Alamat belum tersedia."); return; }
  try { await navigator.clipboard.writeText(url); }
  catch {
    const ta = document.createElement("textarea");
    ta.value = url;
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand("copy"); } catch { /* clipboard unavailable */ }
    ta.remove();
  }
  showToast("Alamat tersalin.");
});
window.__TAURI__.event.listen("nav-state", (e) => {
  const [id, back, fwd, url] = e.payload || [];
  if (!id) return;
  navState.set(id, { back: !!back, fwd: !!fwd, url: String(url || "") });
  if (id === activeId) paintNavButtons();
});

// Loading bars (v0.19.1): one 3px accent segment per visible
// pane, on the bottom edge of the chrome that owns the pane
// (topbar for the main pane, companion header for split,
// link bar for the popup) because HTML cannot float over a
// native service webview. Stage targets map to real
// WebView2 events (NavigationStarting / ContentLoading /
// DOMContentLoaded / NavigationCompleted); the fill creeps
// slowly toward each stage ceiling and never goes backward
// inside one navigation. No percentage is ever shown.
function loadVisualFor(id) {
  let v = loadVisual.get(id);
  if (!v) {
    v = { shownAt: 0, scale: 0, timers: [], finishing: false, navKey: "" };
    loadVisual.set(id, v);
  }
  return v;
}
function clearLoadTimers(v) {
  for (const t of v.timers) clearTimeout(t);
  v.timers = [];
}
function loadNavKey(st) {
  return st ? String(st.incarnation) + ":" + String(st.startedMs) + ":" +
    (st.navigationId == null ? "" : String(st.navigationId)) : "";
}
function paintLoadSegment(seg, id, left, width, visible) {
  const fill = seg.firstElementChild;
  const st = id ? loadState.get(id) : null;
  const v = id ? loadVisualFor(id) : null;
  const now = Date.now();
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const active = !!(st && (st.phase === "starting" || st.phase === "content" || st.phase === "dom"));
  const terminal = !!(st && (st.phase === "done" || st.phase === "failed"));
  if (!visible || !id || !st || (!active && !terminal) || width <= 0) {
    seg.hidden = true;
    seg.classList.remove("waiting", "fading", "creeping");
    return;
  }
  seg.style.left = left + "px";
  seg.style.width = width + "px";
  const key = loadNavKey(st);
  if (v.navKey !== key && active) {
    // A new navigation: reset the visual, but only once the
    // anti-flicker delay below decides it is worth showing.
    clearLoadTimers(v);
    v.navKey = key;
    v.shownAt = 0;
    v.scale = 0;
    v.finishing = false;
  }
  if (active) {
    const elapsed = now - st.startedMs;
    if (!v.shownAt && elapsed < LOAD_SHOW_DELAY_MS) {
      seg.hidden = true;
      if (!v.timers.length) {
        v.timers.push(setTimeout(paintLoadBars, LOAD_SHOW_DELAY_MS - elapsed + 5));
      }
      return;
    }
    if (!v.shownAt) v.shownAt = now;
    seg.hidden = false;
    seg.classList.remove("fading");
    seg.classList.toggle("waiting", !reduced && elapsed >= LOAD_PULSE_AFTER_MS);
    if (!reduced && elapsed < LOAD_PULSE_AFTER_MS && !v.timers.length) {
      v.timers.push(setTimeout(paintLoadBars, LOAD_PULSE_AFTER_MS - elapsed + 5));
    }
    const target = Math.max(v.scale, loadStageTarget(st.phase));
    v.scale = target;
    if (reduced) {
      seg.classList.remove("creeping");
      fill.style.transform = "scaleX(" + target + ")";
    } else {
      // Jump to the stage target first, then creep toward
      // the stage ceiling over 2.5s on the next frame.
      seg.classList.remove("creeping");
      fill.style.transform = "scaleX(" + target + ")";
      const ceiling = Math.max(target, loadStageCeiling(st.phase));
      requestAnimationFrame(() => {
        if (loadNavKey(loadState.get(id)) !== key) return;
        seg.classList.add("creeping");
        fill.style.transform = "scaleX(" + ceiling + ")";
        v.scale = ceiling;
      });
    }
    return;
  }
  // Terminal (done or failed; the colour stays accent either
  // way): fill to full, hold the minimum, then fade. A
  // navigation that finished inside the anti-flicker delay
  // never appears at all.
  if (!v.shownAt) { seg.hidden = true; return; }
  if (v.finishing) return;
  v.finishing = true;
  seg.hidden = false;
  seg.classList.remove("waiting", "creeping");
  fill.style.transform = "scaleX(1)";
  v.scale = 1;
  const hold = Math.max(0, LOAD_MIN_HOLD_MS - (now - v.shownAt));
  const fullMs = reduced ? 0 : 160;
  v.timers.push(setTimeout(() => {
    seg.classList.add("fading");
    v.timers.push(setTimeout(() => {
      seg.hidden = true;
      seg.classList.remove("fading");
      v.shownAt = 0;
      v.scale = 0;
      v.finishing = false;
      v.navKey = "";
      fill.style.transform = "scaleX(0)";
    }, reduced ? 0 : 120));
  }, hold + fullMs));
}
function paintLoadBars() {
  const modalOpen = allPanels.some(p => !p.hidden);
  const popupOpen = !el("linkBar").hidden;
  const blocked = modalOpen || appLocked;
  const contentW = Math.max(0, window.innerWidth - railWidthFor() - RIGHT_RAIL_W - drawerWidthPx());
  let mainW = contentW;
  let compLeft = 0;
  let compW = 0;
  if (splitOn && splitGateOk) {
    mainW = splitMainW();
    compLeft = railWidthFor() + mainW + SPLIT_DIVIDER_W;
    compW = Math.max(0, contentW - mainW - SPLIT_DIVIDER_W);
  }
  paintLoadSegment(el("loadBarMain"), activeId, railWidthFor(), mainW,
    !blocked && !popupOpen && !!activeId && !crashedServices.has(activeId));
  paintLoadSegment(el("loadBarCompanion"), companionId, compLeft, compW,
    !blocked && !popupOpen && splitOn && splitGateOk && !!companionId &&
    !splitPicking && !crashedServices.has(companionId));
  const popupW = Math.max(0, window.innerWidth - 100 - 24 - RIGHT_RAIL_W - drawerWidthPx());
  paintLoadSegment(el("loadBarPopup"), "link-popup", 100, popupW,
    !blocked && popupOpen);
}
window.__TAURI__.event.listen("load-state", (e) => {
  const p = e.payload || {};
  const id = String(p.id || "");
  if (!id) return;
  if (p.phase === "idle") {
    loadState.delete(id);
    const v = loadVisual.get(id);
    if (v) { clearLoadTimers(v); loadVisual.delete(id); }
  } else {
    loadState.set(id, {
      phase: String(p.phase || "idle"),
      navigationId: p.navigation_id == null ? null : p.navigation_id,
      startedMs: Number(p.started_ms || Date.now()),
      incarnation: p.incarnation || 0,
    });
  }
  paintLoadBars();
});

// Crash recovery panel (v0.18.3). Rust parks the crashed native
// webview, so this HTML panel is what the user sees in its pane:
// the full content area for the active service, the right pane
// (below the companion strip) for a crashed split companion. A
// background crash never interrupts: it only gets the rail
// marker until the service is opened.
let crashPanelId = null;
let crashPanelRole = "";
function paintCrashPanel() {
  const panel = el("crashPanel");
  let id = null;
  let role = "";
  if (activeId && crashedServices.has(activeId)) { id = activeId; role = "active"; }
  else if (splitOn && splitGateOk && companionId && crashedServices.has(companionId)) { id = companionId; role = "companion"; }
  crashPanelId = id;
  crashPanelRole = role;
  if (!id) { panel.hidden = true; return; }
  const svc = services.find(s => s.id === id);
  const name = svc ? svc.name : "Layanan ini";
  const kind = crashedServices.get(id);
  el("crashTitle").textContent = kind === "unresponsive" ? "Layanan tidak merespons" : "Layanan berhenti";
  el("crashText").textContent = kind === "unresponsive"
    ? name + " tidak merespons. Tunggu sebentar, atau muat ulang layanan. Sesi login tetap tersimpan."
    : name + " berhenti tiba-tiba dan pemulihan otomatisnya tidak berhasil. Sesi login tetap tersimpan, muat ulang untuk melanjutkan.";
  el("crashWait").hidden = kind !== "unresponsive";
  // Geometry mirrors layout_services in Rust: content starts
  // after the 76px rail and 42px topbar; an occupied drawer
  // strip pushes the single-mode service (and this panel) by
  // its width, and in split mode both panes share what the
  // drawer leaves (v0.19.0) at splitRatio with a 6px divider.
  const W = window.innerWidth, H = window.innerHeight;
  let left = railWidthFor(), top = 42, width = W - railWidthFor() - RIGHT_RAIL_W, height = H - 42;
  if (splitOn && splitGateOk) {
    const avail = width - drawerWidthPx() - 6;
    let mainW = avail * splitRatio;
    mainW = Math.max(400, Math.min(avail - 400, mainW));
    if (role === "companion") { left = railWidthFor() + mainW + 6; width = avail - mainW; top = 42 + 32; height = H - 42 - 32; }
    else width = mainW;
  } else {
    width -= drawerWidthPx();
  }
  panel.style.left = left + "px";
  panel.style.top = top + "px";
  panel.style.width = Math.max(0, width) + "px";
  panel.style.height = Math.max(0, height) + "px";
  panel.style.right = "auto";
  panel.style.bottom = "auto";
  panel.hidden = false;
}
el("crashReload").addEventListener("click", () => {
  const id = crashPanelId;
  if (!id) return;
  const role = crashPanelRole;
  // Optimistic: the panel and marker go now; if the reload
  // crashes again, Rust re-marks and the panel returns.
  crashedServices.delete(id);
  render();
  invoke("reload_service_id", { id, role }).catch(() => {});
});
el("crashWait").addEventListener("click", () => {
  const id = crashPanelId;
  if (!id) return;
  crashedServices.delete(id);
  render();
  invoke("service_wait_recovery", { id }).catch(() => {});
});
window.addEventListener("resize", () => scheduleResizePaint(() => { paintCrashPanel(); paintLoadBars(); }));
// Pin suspension at narrow widths (v0.19.0): crossing 1100px
// either way repaints the drawer and re-syncs the strip, so
// the panel hides when the window gets narrow and returns by
// itself when there is room again. The preference is never
// touched by a resize.
window.addEventListener("resize", () => scheduleResizePaint(() => {
  const wasOccupied = drawerStripSent;
  paintDrawer();
  syncDrawerStrip();
  if (drawerVisible() && !wasOccupied) inboxBecameVisible();
}));
window.__TAURI__.event.listen("service-crashed", (e) => {
  const [id, kind] = e.payload || [];
  if (!id) return;
  crashedServices.set(id, kind === "unresponsive" ? "unresponsive" : "crashed");
  render();
  refreshAliveMarkers();
});
window.__TAURI__.event.listen("service-recovered", (e) => {
  const id = String(e.payload || "");
  if (!id) return;
  if (crashedServices.delete(id)) render();
  refreshAliveMarkers();
});

// Bell button (v0.8.5): toggles the notification menu for the
// active service. The menu is a panel like the others — opening
// it parks the service panes — but anchored under the button
// and clamped to the viewport; outside clicks, Escape and
// service switches close it via the shared panel machinery.
el("notifBtn").addEventListener("click", async () => {
  if (!notifMenu.hidden) { await closePanels(); return; }
  const s = services.find(x => x.id === activeId);
  if (!s) return;
  const mode = notifModeOf(s);
  for (const b of notifMenu.querySelectorAll(".popItem")) {
    const on = b.dataset.notifMode === mode;
    b.classList.toggle("on", on);
    b.setAttribute("aria-checked", on ? "true" : "false");
  }
  const r = el("notifBtn").getBoundingClientRect();
  const menuLeft = Math.max(8, Math.min(r.left, window.innerWidth - 224));
  notifMenu.style.left = menuLeft + "px";
  notifMenu.style.top = (r.bottom + 6) + "px";
  // The popover grows from the bell (v0.8.6): origin on the menu's
  // top edge, horizontally at the button's centre (the menu is
  // 208px wide; its left was clamped above, so recompute against
  // the final position).
  const originX = Math.max(0, Math.min(r.left + r.width / 2 - menuLeft, 208));
  notifMenu.style.transformOrigin = originX + "px 0px";
  await openPanel(notifMenu);
  // R32: openPanel resets aria-expanded for every panel change,
  // so set it after the open lands.
  el("notifBtn").setAttribute("aria-expanded", "true");
});
for (const b of notifMenu.querySelectorAll(".popItem")) {
  b.addEventListener("click", async () => {
    const s = services.find(x => x.id === activeId);
    if (s) {
      // Same storage semantics as the edit dialog: "allow" is
      // the absence of the field.
      if (b.dataset.notifMode === "default" || b.dataset.notifMode === "deny") s.notif = b.dataset.notifMode;
      else delete s.notif;
      store.save(services);
      pushNotifPolicy(s);
      refreshNotifBtn();
    }
    await closePanels();
  });
}

// ------------------------------------------------------------------
// Mode Senyap controls (v0.13.0): the moon button in the
// right rail (rel kanan C) opens the duration menu (the same popMenu pattern as
// the bell); the tray item arrives as a "mute-toggle" event
// and flips the manual silence as an until-off toggle; the
// full controls live in Pengaturan → Umum. A 30 s tick
// re-evaluates the effective state so schedule boundaries
// and expiring durations land on time.
el("muteBtn").addEventListener("click", async () => {
  if (!muteMenu.hidden) { await closePanels(); return; }
  el("muteMenuTitle").textContent = muteEff.on ? t("quiet.title") + " — " + muteStatusText() : t("quiet.title");
  const endItem = el("muteEndItem");
  endItem.hidden = !muteEff.manual;
  endItem.textContent = muteEff.manual && muteEff.sched ? t("quiet.endManual") : t("quiet.endNow");
  const r = el("muteBtn").getBoundingClientRect();
  const menuLeft = Math.max(8, Math.min(r.left, window.innerWidth - 224));
  muteMenu.style.left = menuLeft + "px";
  muteMenu.style.top = Math.max(8, Math.min(r.bottom + 6, window.innerHeight - 300)) + "px";
  const originX = Math.max(0, Math.min(r.left + r.width / 2 - menuLeft, 208));
  muteMenu.style.transformOrigin = originX + "px 0px";
  await openPanel(muteMenu);
  // R32: openPanel resets aria-expanded for every panel change,
  // so set it after the open lands.
  el("muteBtn").setAttribute("aria-expanded", "true");
});
for (const b of muteMenu.querySelectorAll("[data-mute-dur]")) {
  b.addEventListener("click", async () => {
    startManualMute(b.dataset.muteDur);
    await closePanels();
  });
}
el("muteEndItem").addEventListener("click", async () => {
  endManualMute();
  await closePanels();
});
window.__TAURI__.event.listen("mute-toggle", () => {
  if (muteEff.manual) endManualMute();
  else startManualMute("on");
});
setInterval(evaluateMute, 30000);

// "Bebaskan RAM" (v0.18.0): one tap closes every alive service
// except the active one, pinned ones, the split companion, and
// services with a download in flight — Rust reuses the eviction
// exemptions (free_ram), so the two paths cannot drift apart.
// Sessions survive in the profile folders, so a closed service
// re-opens in 1-3 s when picked again. The toast says the
// honest count, or that nothing was alive to close.
function aliveClosableIds() {
  const downloading = new Set();
  for (const r of runningDownloads.values()) {
    if (r.status === "downloading" && r.source) downloading.add(r.source);
  }
  return [...aliveIds].filter(id => id !== activeId && id !== companionId
    && !pinned.has(id) && !downloading.has(id));
}
async function doFreeRam(expected) {
  const status = el("freeRamStatus");
  try {
    const n = await invoke("free_ram");
    const text = n > 0 ? t(n === 1 ? "freeRam.closed.one" : "freeRam.closed.other", { count: n }) : t("freeRam.none");
    if (status) { status.textContent = text; status.hidden = false; }
    showToast(text);
    return n;
  } catch {
    if (status) { status.textContent = t("common.failedRetry"); status.hidden = false; }
    showToast(t("common.failedRetry"));
    return 0;
  } finally { refreshAliveMarkers(); }
}
async function freeRam(fromSettings) {
  if (appLocked) return;
  await refreshAliveMarkers();
  const closable = aliveClosableIds();
  if (!closable.length) {
    const status = el("freeRamStatus");
    if (status) { status.textContent = t("freeRam.none"); status.hidden = false; }
    if (!fromSettings) showToast(t("freeRam.none"));
    return;
  }
  openConfirm({
    title: t("freeRam.title"),
    body: t("freeRam.confirmBody", { count: closable.length }),
    okLabel: t("freeRam.closeServices"),
    returnTo: fromSettings ? settingsPanel : null,
    onOk: async () => {
      await refreshAliveMarkers();
      await doFreeRam(aliveClosableIds().length);
      if (fromSettings) await openSettings("performa");
    },
  });
}
el("freeRamBtn").addEventListener("click", () => { freeRam(true); });
// The tray menu's "Bebaskan RAM" arrives as a "free-ram" event
// (Rust forwards it, like tray-mute); same path as the button.
window.__TAURI__.event.listen("free-ram", () => { freeRam(); });

// Pengaturan → Umum: sync every Mode Senyap control from the
// stored model (called on panel paint, on resync, and after
// each change below, so the panel never shows a stale state).
function paintMuteSettings() {
  el("muteStatus").textContent = muteStatusText();
  el("muteStatus").classList.toggle("on", muteEff.on);
  el("muteStopBtn").hidden = !muteEff.manual;
  el("muteSchedOn").checked = muteCfg.schedOn;
  el("muteSchedStart").value = muteCfg.schedStart;
  el("muteSchedEnd").value = muteCfg.schedEnd;
  el("muteSchedDays").value = muteCfg.schedDays;
  el("muteSchedCustom").hidden = muteCfg.schedDays !== "custom";
  for (const c of el("muteSchedCustom").querySelectorAll("input[data-mute-day]")) {
    c.checked = muteCfg.schedCustom.includes(Number(c.dataset.muteDay));
  }
  const warn = el("muteSchedWarn");
  if (warn) {
    let text = "";
    if (muteCfg.schedOn && muteCfg.schedDays === "custom" && !muteCfg.schedCustom.length) {
      text = t("quiet.scheduleNoDays");
    } else if (muteCfg.schedOn && muteCfg.schedStart === muteCfg.schedEnd) {
      text = t("quiet.schedule24h");
    }
    warn.textContent = text;
    warn.hidden = !text;
  }
}
el("muteStartBtn").addEventListener("click", () => startManualMute(el("muteDurSel").value));
el("muteStopBtn").addEventListener("click", () => endManualMute());
el("muteSchedOn").addEventListener("change", () => {
  muteCfg.schedOn = el("muteSchedOn").checked;
  saveMuteCfg(); evaluateMute(); paintMuteSettings();
});
el("muteSchedStart").addEventListener("change", () => {
  if (/^\d{2}:\d{2}$/.test(el("muteSchedStart").value)) muteCfg.schedStart = el("muteSchedStart").value;
  saveMuteCfg(); evaluateMute(); paintMuteSettings();
});
el("muteSchedEnd").addEventListener("change", () => {
  if (/^\d{2}:\d{2}$/.test(el("muteSchedEnd").value)) muteCfg.schedEnd = el("muteSchedEnd").value;
  saveMuteCfg(); evaluateMute(); paintMuteSettings();
});
el("muteSchedDays").addEventListener("change", () => {
  muteCfg.schedDays = el("muteSchedDays").value;
  saveMuteCfg(); evaluateMute(); paintMuteSettings();
});
for (const c of el("muteSchedCustom").querySelectorAll("input[data-mute-day]")) {
  c.addEventListener("change", () => {
    muteCfg.schedCustom = [...el("muteSchedCustom").querySelectorAll("input[data-mute-day]")]
      .filter(x => x.checked).map(x => Number(x.dataset.muteDay));
    saveMuteCfg(); evaluateMute(); paintMuteSettings();
  });
}

// ------------------------------------------------------------------
// App lock (v0.15.0) — Kunci Aplikasi PIN, Opsi B. The UI owns
// the lock SCREEN and the triggers; the credential itself
// lives entirely in Rust (DPAPI blobs in config.json under
// "sodium.lock" — the PIN only ever crosses as a command
// argument and is never stored here). Triggers: the boot gate
// (initLockGate, called from init before any restore), the
// tray item / Alt+Shift+L / idle watcher (all arrive as the
// Rust "lock-app" event), and "Kunci sekarang" in Settings.
// While locked: services are hidden from Rust, Mode Senyap is
// forced on (lockMuteHold — the mute model itself is left
// untouched and restored on unlock), every panel open is
// refused (see openPanel), and the global-shortcut events are
// ignored below. Closing the window to the tray stays allowed;
// reopening it lands on this same screen.
let appLocked = false;
// Gerbang boot fail-closed: sejak paint pertama shell inert
// (sidebar ter-render dari localStorage, terlihat, tidak bisa
// diklik/fokus) sampai initLockGate selesai memeriksa status
// PIN. Jeda config/split sebelum gerbang itu bukan
// lagi celah klik layanan atau Pengaturan, dan PIN tidak
// bisa diisi sebelum layar kunci benar-benar siap.
let bootGatePending = true;
function setShellInert(on) {
  document.body.classList.toggle("bootGate", on);
  for (const node of document.body.children) {
    if (node.id === "lockScreen" || node.id === "bootGate") continue;
    if (node.id === "topbar") {
      // Kontrol jendela tetap hidup: pengguna selalu bisa
      // meminimalkan atau menutup selama gerbang boot.
      for (const child of node.children) {
        if (child.id !== "winControls") child.inert = on;
      }
      continue;
    }
    if (node.tagName !== "SCRIPT") node.inert = on;
  }
  const gate = el("bootGate");
  if (gate) gate.hidden = !on;
}
let lockConfigured = false;
let lockHelloOn = false;
// Sisa tunggu PIN hanya dilukis di sini dari angka Rust
// (waitSecs). Penghitung gagal dan jedanya milik Rust, jadi
// mengunci lagi tidak meng-nol-kan apa pun.
let lockWaitUntil = 0;
let lockWaitTimer = null;
let deferredRestore = null; // boot restore, run on first unlock
let lockFormMode = null;
// Hide pane belum terbukti (timeout/gagal invoke): PIN
// nonaktif, ketikan tidak diklaim masuk PIN, tombol Buka
// menjadi coba lagi membuktikan hide. Fail-closed.
let lockHidePending = false;
// Single-flight transisi kunci: lock, unlock (PIN/Hello/
// Lupa), boot gate, dan retry bukti hide berbagi satu
// gerbang. Klik + Enter + digit keenam, Hello bersamaan
// PIN, atau lock event di tengah unlock tidak pernah
// menjalankan dua invoke transisi paralel. Pemanggil
// unlock/boot yang datang saat sibuk ditolak (false) dan
// pengguna mengulang sesudah kontrol aktif lagi. Intent
// KUNCI tidak pernah ditolak: tray, Alt+Shift+L, idle,
// atau tombol kunci di tengah unlock/boot disimpan
// pending dan dijalankan dalam flight yang sama sesudah
// transisi berjalan selesai, jadi unlock yang berhasil
// tidak menelan perintah kunci yang datang di tengahnya.
let lockBusy = false;
let pendingLockIntent = false;
let lockFocusAfter = null;
function lockWaitActive() { return lockWaitUntil > Date.now(); }
function paintLockControls() {
  const waiting = lockWaitActive();
  const pin = el("lockPin"), unlock = el("lockUnlockBtn");
  const hello = el("lockHelloBtn"), forgot = el("lockForgot");
  pin.disabled = lockBusy || lockHidePending || waiting;
  pin.setAttribute("aria-label", t("lock.pinAria"));
  if (lockHidePending) pin.removeAttribute("aria-invalid");
  // Buka hanya aktif sebagai coba lagi bukti hide selama
  // hide belum terbukti; selama transisi atau jeda PIN
  // tombol ini nonaktif seperti kontrol lain.
  unlock.disabled = lockBusy || (waiting && !lockHidePending);
  unlock.textContent = lockBusy ? t("lock.processing")
    : lockHidePending ? t("common.retry") : t("lock.unlock");
  unlock.setAttribute("aria-label", lockBusy ? t("lock.processingAria")
    : lockHidePending ? t("lock.retryHideAria") : t("lock.unlock"));
  hello.disabled = lockBusy || lockHidePending || waiting;
  forgot.disabled = lockBusy || lockHidePending || waiting;
  el("bootGateRetry").disabled = lockBusy;
  el("lockBtn").disabled = lockBusy;
  el("lockNowBtn").disabled = lockBusy;
  el("lockScreen").setAttribute("aria-busy", String(lockBusy));
  el("bootGate").setAttribute("aria-busy", String(lockBusy));
}
// Fokus tidak pernah diarahkan ke kontrol nonaktif di
// tengah transisi: niat fokus disimpan dan diterapkan
// sesudah busy lepas dan kontrol dilukis ulang.
function focusLockControl(which) {
  if (lockBusy) { lockFocusAfter = which; return; }
  const target = which === "pin" ? el("lockPin")
    : which === "unlock" ? el("lockUnlockBtn")
    : which === "hello" ? el("lockHelloBtn")
    : which === "forgot" ? el("lockForgot")
    : which === "screen" ? el("lockScreen")
    : el("bootGateRetry");
  if (!target || target.disabled || target.hidden) return;
  if ((which === "pin" || which === "unlock" || which === "hello" || which === "forgot" || which === "screen")
      && (!appLocked || el("lockScreen").hidden)) return;
  if (which === "bootRetry" && el("bootGate").hidden) return;
  target.focus();
}
async function runLockTransition(fn) {
  if (lockBusy) return false;
  lockBusy = true;
  lockFocusAfter = null;
  paintLockControls();
  let result, fnErr = null;
  try {
    result = await fn();
  } catch (err) { fnErr = err; }
  try {
    // Drain intent kunci yang datang selama transisi ini,
    // masih di dalam flight yang sama: tidak ada jeda
    // shell bebas yang bisa diklik antara unlock selesai
    // dan kunci pending jalan. Unlock gagal berarti sudah
    // terkunci, lockAppInner menjadi no-op dan intent
    // selesai. Intent baru selama drain ikut putaran ini.
    while (pendingLockIntent && !bootGatePending) {
      pendingLockIntent = false;
      // PIN tidak terkonfigurasi: intent tidak punya
      // layar kunci untuk dijalankan, selesai di sini
      // dan shell tidak ditahan inert selamanya.
      if (!lockConfigured) break;
      await lockAppInner();
    }
    if (fnErr) throw fnErr;
    return result;
  } finally {
    lockBusy = false;
    paintLockControls();
    const which = lockFocusAfter;
    lockFocusAfter = null;
    if (which) focusLockControl(which);
  }
}
async function proveLockedHide(boot, gen) {
  // Bukti dua lapis: gerbang Rust tertutup + hide langsung
  // + fokus OS ke UI (set_app_locked), lalu layout hide
  // mendarat (set_services_visible). Satu gagal = belum
  // terbukti, walau invoke lain Ok.
  try {
    if (boot) {
      await bootSetLocked(true, gen);
      await bootInvoke("set_services_visible", { visible: false, bootGen: gen },
        "boot_set_locked_enter", "boot_set_locked_done",
        "boot_set_locked_timeout", gen);
    } else {
      await lockStateInvoke("set_app_locked", { locked: true, bootGen: null });
      await lockStateInvoke("set_services_visible", { visible: false, bootGen: null });
    }
    return true;
  } catch { return false; }
}
function paintLockHidePending(pending) {
  lockHidePending = pending;
  paintLockControls();
  if (pending) lockMsg(t("layout.timeout"));
} // "setup" | "change" | "disable" | "hello" | "forgot"

function lockAutoMinutes() {
  const v = parseInt(localStorage.getItem("sodium.lockAuto") || "15", 10);
  return [0, 1, 5, 15, 30, 60].includes(v) ? v : 15;
}
// Lock trigger (v0.16.12, corrected in v0.19.1): the stored
// value only decides whether the PIN lock appears when the
// app opens — "startup" locks on every app open (the
// behaviour since v0.15.0), "idle" opens without the lock.
// The idle autolock below is independent and can run in
// either mode, as it did before v0.16.12. Default "startup"
// so existing PIN users see no silent change at open.
function lockTriggerMode() {
  const v = localStorage.getItem("sodium.lockTrigger") || "startup";
  return v === "idle" ? "idle" : "startup";
}
function pushLockIdle() {
  // The idle watcher always follows the chosen duration. The
  // startup choice must not cancel it: a duration the user
  // set is a lock they asked for.
  invoke("set_lock_idle", { minutes: lockAutoMinutes() }).catch(() => {});
}
// Lock note (S12, v0.17.2; wording corrected in v0.19.1): the
// two settings can run together, and the one combination
// that never locks at all still gets a warning. Pure, so the
// logic test can cover every combination.
function lockNoteText(trigger, minutes) {
  if (trigger === "idle" && minutes === 0) return "Peringatan: kunci tidak akan pernah aktif. Pilih durasi kunci otomatis di atas, atau aktifkan kunci saat aplikasi dibuka.";
  if (trigger === "startup" && minutes === 0) return "Aplikasi terkunci saat dibuka. Kunci otomatis tidak aktif karena durasinya Nonaktif.";
  if (trigger === "startup") return "Keduanya aktif: aplikasi terkunci saat dibuka dan terkunci lagi setelah " + minutes + " menit tidak aktif.";
  return "";
}
function paintLockNote() {
  const n = el("lockTriggerNote");
  if (!n) return;
  const text = lockNoteText(lockTriggerMode(), lockAutoMinutes());
  n.textContent = text;
  n.hidden = !text;
}

async function lockAppInner() {
  if (!lockConfigured || appLocked) return false;
  appLocked = true;
  // Timer jeda siklus sebelumnya mati sebelum paint apa
  // pun: callback lama tidak boleh mengaktifkan PIN,
  // mencuri fokus, atau menimpa pesan hide-pending.
  if (lockWaitTimer) { clearInterval(lockWaitTimer); lockWaitTimer = null; }
  lockWaitUntil = 0;
  // Shell inert dan layar kunci tampil sejak transisi
  // mulai, bukan sesudah hide terbukti: klik selama jeda
  // layout tidak menyentuh layanan atau Pengaturan, dan
  // gerbang Rust di bawah menutup show pane native.
  setShellInert(true);
  el("bootGate").hidden = true;
  el("lockScreen").hidden = false;
  // PIN nonaktif sampai hide pane terbukti: pane native
  // masih dapat menutup layar kunci selama transisi, dan
  // ketikan tidak boleh diklaim masuk PIN sebelum fokus
  // OS terbukti di UI.
  paintLockHidePending(true);
  el("lockMsg").hidden = true;
  // The drawer hides for the lock (v0.19.0): a temporary
  // drawer ends, downloads over the pin collapse back to it,
  // and the pinned panel itself waits behind the lock screen
  // with its preference untouched.
  drawerLocked = true;
  closeInboxPeek(false);
  if (drawerState === "inbox" || drawerState === "downloads") drawerState = "closed";
  if (drawerState === "downloadsOverPin") drawerState = "inboxPinned";
  paintDrawer();
  syncDrawerStrip();
  // Gerbang Rust ditutup lebih dulu dan ditunggu: switch
  // dan popup ditolak sejak titik ini, bukan sesudah
  // layar kunci tampil.
  // Gagal di sini bukan ditelan: bukti akhir di bawah
  // mengulang gerbang + hide dan PIN tetap nonaktif
  // selama belum terbukti.
  let gateOk = true;
  try { await lockStateInvoke("set_app_locked", { locked: true, bootGen: null }); } catch { gateOk = false; }
  // The Rust counter itself survives relocking: the next
  // attempt is answered with the remaining wait.
  await closePanels();
  // Kunci mengambil alih modal: scrim dan klaim modal
  // tidak boleh tertinggal di atas layar kunci.
  modalOpen = false;
  el("scrim").hidden = true;
  // Popup tautan ikut ditutup; timeout mempertahankan
  // linkPopupOpen supaya unlock mengulang tutupnya
  // sebelum layanan ditampilkan lagi.
  if (linkPopupOpen) await closeLinkPopup();
  lockMuteHold = true;
  evaluateMute();
  el("lockPin").value = "";
  el("lockMsg").hidden = true;
  el("lockForgotText").hidden = true;
  el("lockHelloBtn").hidden = !lockHelloOn;
  document.body.classList.add("locked");
  document.title = t("topbar.lockedTitle");
  paintLoadBars();
  // Layanan sembunyi dulu, layar kunci kemudian: await
  // ini selesai hanya sesudah layout pemilik menerapkan
  // hide, jadi tidak ada kilatan chat di atas layar kunci
  // dan tidak ada pane yang menutupinya. Timeout bukan
  // sukses: layar kunci tetap tampil dan shell tetap
  // inert (fail-closed), pesan layout terbaca, dan
  // percobaan buka kunci berikutnya mengulang jalur
  // visible yang sama. Ketikan tetap ke PIN karena Rust
  // mengembalikan fokus ke UI saat hide dimulai.
  const hideOk = gateOk && await proveLockedHide();
  setShellInert(true);
  el("bootGate").hidden = true;
  el("lockScreen").hidden = false;
  paintLockHidePending(!hideOk);
  if (hideOk) { el("lockMsg").hidden = true; focusLockControl("pin"); }
  else focusLockControl("unlock");
  return true;
}
function lockApp() {
  // Sibuk atau gerbang boot belum selesai: simpan intent,
  // jangan tolak. Selama boot status PIN belum tentu
  // terbaca (lockConfigured bisa masih false), jadi
  // memeriksa configured di sini akan membuang intent;
  // lockAppInner yang memeriksa sesudah boot selesai.
  if (lockBusy || bootGatePending) {
    pendingLockIntent = true;
    // Tutup gerbang Rust sekarang juga bila PIN sudah
    // diketahui terkonfigurasi dan shell belum terkunci
    // (jalur bebas boot idle, deferred restore sesudah
    // unlock): pane native sembunyi dan fokus OS ke UI
    // tanpa menunggu transisi berjalan selesai, jadi
    // jeda drain bukan celah klik layanan. Gagal invoke
    // tidak membuang intent: pending tetap, keputusan
    // sesudah await dan drain mengulang kunci terbukti.
    // PIN belum diketahui/tidak terkonfigurasi tidak
    // ditutup di sini: tidak ada layar kunci untuk
    // membukanya lagi, keputusan boot yang memeriksa.
    if (lockConfigured && !appLocked) {
      // Lewat antre serial yang sama: invoke intent tidak
      // boleh mendarat sesudah keputusan retry yang lebih
      // baru. Selama boot ia membawa generasi percobaan
      // berjalan; retry menaikkan generasi dan intent basi
      // tidak dikirim, pendingLockIntent yang mengemudikan
      // keputusan retry ke jalur terkunci.
      if (bootGatePending) {
        enqueueLockInvoke(() => {
          if (bootInvokeGen !== bootAttemptGen) throw new Error("boot-invoke-stale");
          return invoke("set_app_locked", { locked: true, bootGen: bootAttemptGen });
        }).catch(() => {});
      } else {
        lockStateInvoke("set_app_locked", { locked: true, bootGen: null }).catch(() => {});
      }
    }
    return Promise.resolve(false);
  }
  return runLockTransition(lockAppInner);
}

// unlockAppInner hanya dipanggil dari dalam transisi
// single-flight tryUnlock/Hello/Lupa yang sudah memegang
// gerbang busy; jangan panggil langsung dari handler lain.
async function unlockAppInner() {
  if (!appLocked) return false;
  // PIN sudah benar, tetapi shell belum bebas sebelum
  // layout layanan terbukti mendarat. Urutan fail-closed:
  // gerbang Rust dibuka, layanan ditampilkan dan ditunggu,
  // baru appLocked false, inert lepas, restore jalan.
  // Timeout di tengah: tetap terkunci, layar kunci tetap
  // tampil, PIN dikosongkan, pengguna mengulang PIN
  // sebagai coba lagi yang aman.
  try {
    // Popup yang gagal ditutup saat lock ditutup ulang
    // lebih dulu; timeout berarti tetap terkunci.
    if (linkPopupOpen && !(await closeLinkPopup())) throw new Error("layout-timeout");
    await lockStateInvoke("set_app_locked", { locked: false, bootGen: null });
    await lockStateInvoke("set_services_visible", { visible: true, bootGen: null });
    // Intent kunci datang selama unlock: jangan bebaskan
    // shell dulu baru mengunci di drain. Perlakukan sama
    // seperti unlock gagal di bawah: kunci ulang terbukti,
    // tetap terkunci, intent selesai di sini.
    if (pendingLockIntent) {
      pendingLockIntent = false;
      throw new Error("lock-intent-pending");
    }
  } catch (err) {
    // Fail-closed penuh: kunci lagi di Rust dan sembunyikan
    // layanan lagi, supaya trailing pass tidak menampilkan
    // pane di atas layar kunci. Shell tetap inert, drawer
    // dan Senyap tetap tertahan kunci, PIN dikosongkan.
    // Kunci ulang dibuktikan, bukan ditelan catch: dua
    // percobaan gerbang + hide; belum terbukti berarti
    // PIN nonaktif dan tombol Buka menjadi coba lagi.
    let relockOk = await proveLockedHide();
    if (!relockOk) relockOk = await proveLockedHide();
    drawerLocked = true;
    lockMuteHold = true;
    evaluateMute();
    document.body.classList.add("locked");
    setShellInert(true);
    el("bootGate").hidden = true;
    el("lockScreen").hidden = false;
    el("lockPin").value = "";
    paintLockHidePending(!relockOk);
    if (relockOk && err && err.message === "lock-intent-pending") {
      // PIN benar, kunci pending yang menang: bukan pesan
      // timeout, layar kunci bersih siap PIN berikutnya.
      el("lockMsg").hidden = true;
      focusLockControl("pin");
    } else if (relockOk) { lockMsg(t("layout.timeout")); focusLockControl("pin"); }
    else focusLockControl("unlock");
    return false;
  }
  appLocked = false;
  if (lockWaitTimer) { clearInterval(lockWaitTimer); lockWaitTimer = null; }
  lockWaitUntil = 0;
  lockMuteHold = false;
  evaluateMute();
  document.body.classList.remove("locked");
  document.title = "Sodium Dev";
  el("lockScreen").hidden = true;
  el("lockPin").value = "";
  // Shell tetap inert selama deferred restore dan strip
  // drawer ditunggu: intent kunci yang datang di jeda
  // itu tidak menemukan shell bebas yang bisa diklik
  // sebelum drain mengunci. Overlay boot tetap sembunyi,
  // ini bukan gerbang boot lagi.
  setShellInert(true);
  el("bootGate").hidden = true;
  if (deferredRestore) {
    const f = deferredRestore;
    deferredRestore = null;
    await f();
  }
  // The pinned panel returns after unlock (v0.19.0), once any
  // deferred boot restore has had its say.
  drawerLocked = false;
  paintDrawer();
  const stripOk = await syncDrawerStrip();
  if (!stripOk) layoutTimeoutToast();
  // Intent kunci selama restore/strip menang sebelum
  // shell bebas: kunci lagi di dalam flight ini, bukan
  // bebas dulu baru drain. Pemanggil (PIN/Hello/Lupa)
  // menerima false dan tidak membuka Pengaturan.
  if (pendingLockIntent && lockConfigured) {
    pendingLockIntent = false;
    await lockAppInner();
    return false;
  }
  pendingLockIntent = false;
  setShellInert(false);
  paintLoadBars();
  inboxBecameVisible();
  return true;
}

// Invoke gerbang boot berbatas waktu dan serial bergenerasi:
// thread utama Rust yang macet tidak boleh meninggalkan teks
// Checking selamanya tanpa tombol coba lagi. Timeout atau
// gagal sama-sama jatuh ke overlay fail-closed yang sudah
// ada, shell tetap inert.
//
// Race yang ditutup (penahan Mika): invoke percobaan lama
// yang timeout dapat mendarat terlambat di Rust sesudah
// retry mengirim keputusan berlawanan (false lalu true,
// atau true lalu false), membebaskan gerbang Rust di bawah
// layar kunci atau mengunci Rust di bawah shell bebas.
// Dua lapis penutup:
// 1. Antre serial: semua invoke keadaan kunci (boot,
//    intent, lock, unlock, bukti hide) dikirim satu-satu.
//    Retry tidak mengirim invoke baru sebelum invoke lama
//    yang timeout benar-benar selesai di Rust, jadi urutan
//    mendarat sama dengan urutan keputusan. Invoke yang
//    belum terkirim saat generasinya basi dibatalkan
//    sebelum dikirim, bukan dikirim lalu diabaikan.
// 2. Token generasi ke Rust (bootGen): Rust menolak
//    generasi lebih tua dari yang sudah diterapkan,
//    atomik dengan flip gerbangnya, jadi invoke basi yang
//    entah bagaimana tetap mendarat tidak membalik keadaan.
// Timeout mencakup tunggu antre: retry saat invoke lama
// belum selesai kembali ke overlay coba lagi, shell tetap
// inert, tidak ada keputusan baru yang dikirim mendahului.
const BOOT_INVOKE_TIMEOUT_MS = 6000;
let bootAttemptGen = 0;
let bootInvokeGen = 0;
let lockInvokeQueue = Promise.resolve();
function enqueueLockInvoke(task) {
  const run = lockInvokeQueue.then(task, task);
  lockInvokeQueue = run.then(() => {}, () => {});
  return run;
}
function lockStateInvoke(cmd, args) {
  return enqueueLockInvoke(() => invoke(cmd, args));
}
async function bootInvoke(cmd, args, enterStage, doneStage, timeoutStage, gen) {
  startupLog(enterStage);
  let timedOut = false;
  const queued = enqueueLockInvoke(() => {
    if (gen !== bootAttemptGen) {
      startupLog("boot_invoke_stale");
      throw new Error("boot-invoke-stale");
    }
    bootInvokeGen = gen;
    return invoke(cmd, args);
  });
  const guarded = queued.then(
    value => { startupLog(doneStage); return value; },
    err => { if (!timedOut) startupLog(timeoutStage); throw err; }
  );
  return Promise.race([
    guarded,
    new Promise((_, reject) => setTimeout(() => {
      timedOut = true;
      startupLog(timeoutStage);
      reject(new Error("boot-invoke-timeout"));
    }, BOOT_INVOKE_TIMEOUT_MS)),
  ]);
}
function bootLockStatus(gen) {
  return bootInvoke("lock_status", { bootGen: gen },
    "boot_lock_status_enter", "boot_lock_status_done",
    "boot_lock_status_timeout", gen);
}
function bootSetLocked(locked, gen) {
  return bootInvoke("set_app_locked", { locked, bootGen: gen },
    "boot_set_locked_enter", "boot_set_locked_done",
    "boot_set_locked_timeout", gen);
}

// The boot gate: asked BEFORE the pinned services start and
// before the session restore, so a locked startup never shows
// a frame of chat content — the restore is deferred whole and
// runs on the first unlock instead.
async function initLockGateInner() {
  const gen = ++bootAttemptGen;
  pushLockIdle();
  // Shell inert sejak paint; status pemeriksaan terbaca di
  // overlay boot. Kegagalan membaca status = tetap inert
  // (fail-closed) dengan tombol coba lagi, bukan shell bebas.
  setShellInert(true);
  el("bootGateText").textContent = t("lock.checking");
  el("bootGateRetry").hidden = true;
  let st = null;
  try { st = await bootLockStatus(gen); } catch { st = null; }
  if (!st) {
    el("bootGateText").textContent = t("lock.checkFailed");
    el("bootGateRetry").hidden = false;
    focusLockControl("bootRetry");
    return;
  }
  lockConfigured = !!st.configured;
  lockHelloOn = !!st.hello_on;
  // Startup lock choice: "idle" opens without the lock; the
  // independent idle watcher above still follows its duration.
  if (!lockConfigured || (lockTriggerMode() !== "startup" && !pendingLockIntent)) {
    // Laporkan gerbang selesai ke Rust sebelum shell bebas:
    // switch Rust menolak selama boot gate belum dilaporkan.
    // Laporan gagal = shell tetap inert dengan coba lagi,
    // bukan bebas klik sementara Rust masih menolak switch.
    // Intent yang datang selama await ini (tray,
    // Alt+Shift+L, idle) membuat keputusan bebas basi:
    // jangan buang pending dan jangan bebaskan shell,
    // jatuh ke jalur terkunci di bawah. PIN tidak
    // terkonfigurasi tidak punya layar kunci, intent
    // selesai dan shell bebas seperti biasa.
    let reportOk = true;
    try {
      await bootSetLocked(false, gen);
    } catch (err) { reportOk = false; }
    if (!reportOk) {
      el("bootGateText").textContent = t("lock.checkFailed");
      el("bootGateRetry").hidden = false;
      focusLockControl("bootRetry");
      return;
    }
    if (!(pendingLockIntent && lockConfigured)) {
      bootGatePending = false;
      pendingLockIntent = false;
      // Retry sesudah gerbang boot gagal: deferred
      // restore yang ditahan init jalan di sini, shell
      // tetap inert selama restore ditunggu dan intent
      // baru di jeda itu mengunci sebelum shell bebas.
      if (deferredRestore) {
        const f = deferredRestore;
        deferredRestore = null;
        setShellInert(true);
        el("bootGate").hidden = true;
        await f();
        if (pendingLockIntent && lockConfigured) {
          pendingLockIntent = false;
          await lockAppInner();
          return;
        }
        pendingLockIntent = false;
      }
      setShellInert(false);
      return;
    }
  }
  // Intent kunci selama boot dengan mode idle, atau
  // intent yang datang selama laporan bebas di atas:
  // jalur terkunci di bawah yang menjalankannya. Pending
  // baru selesai sesudah layar kunci tercapai, supaya
  // invoke terkunci yang gagal dan overlay coba lagi
  // tidak membuang intent pada retry berikutnya.
  appLocked = true;
  drawerLocked = true; // a pinned panel waits behind the lock
  lockMuteHold = true;
  evaluateMute();
  el("lockHelloBtn").hidden = !lockHelloOn;
  document.body.classList.add("locked");
  document.title = t("topbar.lockedTitle");
  // Layanan sembunyi dulu, layar kunci kemudian, gerbang
  // boot selesai terakhir: appLocked false tidak pernah
  // mendahului status PIN yang selesai. Hide timeout
  // tetap fail-closed: layar kunci tampil, shell inert,
  // pesan layout terbaca. Laporan gerbang ke Rust gagal
  // berarti overlay boot tetap tampil dengan coba lagi;
  // PIN tidak bisa diisi sebelum gerbang terbukti.
  // Gerbang Rust ditutup lebih dulu (flag sembunyi atomik
  // + hide langsung), baru hide layout ditunggu sebagai
  // bukti. Laporan gagal: overlay boot tetap tampil,
  // shell inert, gerbang boot Rust tetap tertutup.
  try {
    await bootSetLocked(true, gen);
  } catch (err) {
    el("bootGateText").textContent = t("lock.checkFailed");
    el("bootGateRetry").hidden = false;
    focusLockControl("bootRetry");
    return;
  }
  const hideOk = await proveLockedHide(true, gen);
  pendingLockIntent = false;
  bootGatePending = false;
  el("bootGate").hidden = true;
  el("lockScreen").hidden = false;
  paintLockHidePending(!hideOk);
  if (hideOk) focusLockControl("pin");
  else focusLockControl("unlock");
}
function initLockGate() { return runLockTransition(initLockGateInner); }

function lockMsg(text, pinInvalid) {
  const m = el("lockMsg");
  m.textContent = text;
  m.hidden = false;
  // aria-invalid hanya untuk PIN yang benar-benar salah,
  // bukan pesan layout, jeda, atau Hello gagal.
  if (pinInvalid) el("lockPin").setAttribute("aria-invalid", "true");
  else el("lockPin").removeAttribute("aria-invalid");
}
function shakePin() {
  const p = el("lockPin");
  p.classList.remove("shake");
  void p.offsetWidth;
  p.classList.add("shake");
  focusLockControl("pin");
}
function paintLockWait() {
  const left = Math.ceil((lockWaitUntil - Date.now()) / 1000);
  if (left <= 0) {
    if (lockWaitTimer) { clearInterval(lockWaitTimer); lockWaitTimer = null; }
    lockWaitUntil = 0;
    paintLockControls();
    // Pesan dan fokus hide-pending tidak ditimpa timer:
    // PIN tetap nonaktif dan Buka tetap coba lagi bukti.
    if (lockHidePending) { lockMsg(t("layout.timeout")); focusLockControl("unlock"); return; }
    el("lockMsg").hidden = true;
    focusLockControl("pin");
    return;
  }
  paintLockControls();
  if (!lockHidePending) lockMsg(t("lock.wait", { seconds: left }), true);
}

async function tryUnlockInner() {
  if (!appLocked) return;
  if (lockHidePending) {
    // Tombol Buka = coba lagi membuktikan hide pane.
    const ok = await proveLockedHide();
    paintLockHidePending(!ok);
    if (ok) { el("lockMsg").hidden = true; focusLockControl("pin"); }
    else focusLockControl("unlock");
    return;
  }
  if (lockWaitActive()) return;
  const pin = el("lockPin").value.trim();
  if (!/^\d{4,6}$/.test(pin)) { lockMsg(t("lock.pinWrong"), true); shakePin(); return; }
  let res = null;
  try { res = await invoke("lock_verify", { pin }); } catch { res = null; }
  if (res && res.ok) { await unlockAppInner(); return; }
  el("lockPin").value = "";
  const waitSecs = res && typeof res.waitSecs === "number" ? res.waitSecs : 0;
  if (waitSecs > 0) {
    // Rust owns the escalating pause. The UI only paints the
    // countdown from the seconds Rust reported.
    lockWaitUntil = Date.now() + waitSecs * 1000;
    lockMsg(t("lock.pinWrong"), true);
    paintLockWait();
    if (lockWaitTimer) clearInterval(lockWaitTimer);
    lockWaitTimer = setInterval(paintLockWait, 500);
    focusLockControl("screen");
  } else {
    lockMsg(t("lock.pinWrong"), true);
    shakePin();
  }
}
function tryUnlock() { return runLockTransition(tryUnlockInner); }

async function tryHelloUnlockInner() {
  if (!appLocked || lockHidePending || lockWaitActive()) return;
  let ok = false;
  try { ok = await invoke("lock_hello_verify"); } catch { ok = false; }
  if (ok) { await unlockAppInner(); return; }
  lockMsg(t("lock.helloFailed"));
  focusLockControl("hello");
}
function tryHelloUnlock() { return runLockTransition(tryHelloUnlockInner); }

el("lockUnlockBtn").addEventListener("click", tryUnlock);
el("lockHelloBtn").addEventListener("click", tryHelloUnlock);
el("lockPin").addEventListener("keydown", (e) => {
  if (e.key === "Enter") tryUnlock();
});
el("lockPin").addEventListener("input", () => {
  const p = el("lockPin");
  p.value = p.value.replace(/\D/g, "").slice(0, 6);
  p.removeAttribute("aria-invalid");
  // A 6-digit PIN submits itself on the last digit; shorter
  // PINs use Enter / the Buka button.
  if (p.value.length === 6) tryUnlock();
});
el("lockForgot").addEventListener("click", () => {
  runLockTransition(async () => {
    if (!appLocked || lockHidePending || lockWaitActive()) return;
    el("lockForgotText").hidden = false;
    if (!lockHelloOn) { focusLockControl("forgot"); return; }
    let ok = false;
    try { ok = await invoke("lock_forgot_hello_verify"); } catch { ok = false; }
    if (!ok) { lockMsg(t("lock.helloFailed")); focusLockControl("forgot"); return; }
    if (!(await unlockAppInner())) return;
    await openSettings("keamanan");
    // Intent kunci selama Pengaturan dibuka: drain
    // mengunci sesudah flight ini, form PIN baru tidak
    // dibuka di shell yang akan terkunci.
    if (pendingLockIntent) return;
    openLockForm("forgot");
  });
});
paintLockControls();
// Tray "Kunci Sodium", Alt+Shift+L and the Rust idle watcher
// all arrive as this one event; lockApp no-ops when no PIN is
// configured or the app is already locked.
window.__TAURI__.event.listen("lock-app", () => { lockApp(); });

// Pengaturan → Keamanan: the lock controls (moved out of
// Umum in v0.15.1). Painted from the Rust
// credential state on every Settings paint; the PIN form is
// one inline form reused by setup / change / disable / hello
// (each mode shows only the fields it needs).
async function paintLockSettings() {
  let st = null;
  try { st = await invoke("lock_status", { bootGen: null }); } catch { st = null; }
  lockConfigured = !!(st && st.configured);
  lockHelloOn = !!(st && st.hello_on);
  el("lockOnToggle").checked = lockConfigured;
  el("lockControls").hidden = !lockConfigured;
  el("lockAutoSel").value = String(lockAutoMinutes());
  el("lockTriggerSel").value = lockTriggerMode();
  el("lockTriggerToggle").checked = lockTriggerMode() === "startup";
  if (!st) {
    el("lockOnToggle").disabled = true;
    const note = el("lockHelloNote"); note.hidden = false; note.textContent = t("common.statusUnavailable");
  } else el("lockOnToggle").disabled = false;
  paintLockNote();
  // Right-rail lock button title follows the PIN state (v0.16.12):
  // "Kunci aplikasi" locks at once, "Atur kunci aplikasi" opens
  // the PIN setup. Placed before the early return below so it
  // updates even when no PIN is configured yet.
  const lockBtn = el("lockBtn");
  if (lockBtn) {
    const lockLabel = lockConfigured ? t("lock.lockApp") : t("lock.setupApp");
    lockBtn.title = lockLabel;
    lockBtn.setAttribute("aria-label", lockLabel);
  }
  const helloToggle = el("lockHelloToggle");
  helloToggle.checked = lockHelloOn;
  const note = el("lockHelloNote");
  if (!lockConfigured) {
    // S22: the reason the toggle is dead must be visible —
    // "set a PIN first" is the actionable next step, and the
    // disabled switch itself gets a dimmed look (style.css).
    helloToggle.disabled = true;
    note.hidden = false;
    note.textContent = "Atur PIN dulu untuk memakai Windows Hello.";
    return;
  }
  let avail = false;
  try { avail = await invoke("lock_hello_available"); } catch { avail = false; }
  helloToggle.disabled = !avail && !lockHelloOn;
  if (!avail) {
    note.hidden = false;
    note.textContent = "Windows Hello belum diatur di perangkat ini — atur dulu di Pengaturan Windows → Akun → Opsi masuk, lalu kembali ke sini.";
  } else if (lockHelloOn) {
    note.hidden = true;
  } else {
    note.hidden = false;
    note.textContent = "Hello membuka kunci tanpa PIN dan menjadi jalan pemulihan bila PIN lupa. Mengaktifkannya meminta PIN sekali.";
  }
}

function openLockForm(mode) {
  lockFormMode = mode;
  // The PIN form lives inside the "kunci" group, which starts
  // folded (T2): open the group first, or the form unhides
  // into a hidden container and focus lands on an invisible
  // input.
  openSetGroup("kunci");
  el("lockPinForm").hidden = false;
  el("lockFormErr").hidden = true;
  const old = el("lockOldPin"), nw = el("lockNewPin"), nw2 = el("lockNewPin2");
  old.value = ""; nw.value = ""; nw2.value = "";
  old.hidden = mode === "setup" || mode === "forgot";
  nw.hidden = nw2.hidden = mode === "disable" || mode === "hello";
  (mode === "setup" || mode === "forgot" ? nw : old).focus();
}
function closeLockForm() {
  lockFormMode = null;
  el("lockPinForm").hidden = true;
  paintLockSettings();
}
function lockFormError(text) {
  const e = el("lockFormErr");
  e.textContent = text;
  e.hidden = false;
  for (const id of ["lockOldPin", "lockNewPin", "lockNewPin2"]) {
    el(id).setAttribute("aria-invalid", "true");
  }
}

async function saveLockForm() {
  const old = el("lockOldPin").value.trim();
  const nw = el("lockNewPin").value.trim();
  const nw2 = el("lockNewPin2").value.trim();
  const pinRe = /^\d{4,6}$/;
  try {
    if (lockFormMode === "setup") {
      if (!pinRe.test(nw)) return lockFormError("PIN harus 4–6 digit angka.");
      if (nw !== nw2) return lockFormError("Ulangi PIN baru tidak sama.");
      await invoke("lock_setup", { pin: nw });
      lockConfigured = true;
      showToast("Kunci aplikasi aktif.");
    } else if (lockFormMode === "forgot") {
      if (!pinRe.test(nw)) return lockFormError(t("lock.newPinMustDigits"));
      if (nw !== nw2) return lockFormError(t("lock.repeatMismatch"));
      let ok = false;
      try { ok = await invoke("lock_reset_pin", { newPin: nw }); }
      catch { return lockFormError(t("lock.resetFailed")); }
      if (!ok) return lockFormError(t("lock.resetPermitExpired"));
      showToast(t("lock.pinChangedToast"));
    } else if (lockFormMode === "change") {
      if (!pinRe.test(nw)) return lockFormError("PIN baru harus 4–6 digit angka.");
      if (nw !== nw2) return lockFormError("Ulangi PIN baru tidak sama.");
      const ok = await invoke("lock_change", { oldPin: old, newPin: nw });
      if (!ok) return lockFormError("PIN lama salah.");
      showToast("PIN diganti.");
    } else if (lockFormMode === "disable") {
      const ok = await invoke("lock_disable", { pin: old });
      if (!ok) return lockFormError("PIN salah.");
      lockConfigured = false;
      lockHelloOn = false;
      showToast("Kunci aplikasi dimatikan.");
    } else if (lockFormMode === "hello") {
      const ok = await invoke("lock_hello_setup", { pin: old });
      if (!ok) return lockFormError("PIN salah.");
      lockHelloOn = true;
      showToast("Windows Hello aktif untuk membuka kunci.");
    } else {
      return;
    }
    lockFormMode = null;
    el("lockPinForm").hidden = true;
    paintLockSettings();
  } catch (err) {
    lockFormError(String(err));
  }
}

el("lockOnToggle").addEventListener("change", () => {
  if (el("lockOnToggle").checked && !lockConfigured) openLockForm("setup");
  else if (!el("lockOnToggle").checked && lockConfigured) openLockForm("disable");
});
el("lockChangeBtn").addEventListener("click", () => openLockForm("change"));
el("lockNowBtn").addEventListener("click", () => { lockApp(); });
// Arrow-key navigation in every popMenu (S11, v0.17.2): the
// menus carry role="menu", so ARIA expects Up/Down/Home/End,
// not just Tab. One delegated listener covers the notif, mute,
// and group menus alike.
function nextMenuIndex(items, current, dir) {
  if (!items.length) return -1;
  // No item focused yet: Down starts at the first, Up at the last.
  let i = current < 0 ? (dir > 0 ? -1 : 0) : current;
  for (let step = 0; step < items.length; step++) {
    i = (i + dir + items.length) % items.length;
    if (!items[i].disabled) return i;
  }
  return current;
}
document.addEventListener("keydown", (e) => {
  const menu = e.target && e.target.closest ? e.target.closest(".popMenu") : null;
  if (!menu || menu.hidden) return;
  const items = [...menu.querySelectorAll(".popItem")].filter(b => !b.disabled && b.offsetParent !== null);
  if (!items.length) return;
  const cur = items.indexOf(document.activeElement);
  let next = -1;
  if (e.key === "ArrowDown") next = nextMenuIndex(items, cur, 1);
  else if (e.key === "ArrowUp") next = nextMenuIndex(items, cur, -1);
  else if (e.key === "Home") next = 0;
  else if (e.key === "End") next = items.length - 1;
  else return;
  if (next >= 0) { e.preventDefault(); items[next].focus(); }
});

el("lockAutoSel").addEventListener("change", () => {
  localStorage.setItem("sodium.lockAuto", el("lockAutoSel").value);
  scheduleConfigSave();
  pushLockIdle();
  paintLockNote();
});
el("lockTriggerToggle").addEventListener("change", () => {
  el("lockTriggerSel").value = el("lockTriggerToggle").checked ? "startup" : "idle";
  el("lockTriggerSel").dispatchEvent(new Event("change", { bubbles: true }));
});
el("lockTriggerSel").addEventListener("change", () => {
  localStorage.setItem("sodium.lockTrigger", el("lockTriggerSel").value === "idle" ? "idle" : "startup");
  scheduleConfigSave();
  pushLockIdle();
  paintLockNote();
});
el("lockHelloToggle").addEventListener("change", async () => {
  if (el("lockHelloToggle").checked) {
    openLockForm("hello");
  } else {
    try { await invoke("lock_hello_disable"); } catch {}
    lockHelloOn = false;
    paintLockSettings();
  }
});
el("lockFormSave").addEventListener("click", saveLockForm);
el("lockFormCancel").addEventListener("click", closeLockForm);
for (const inp of [el("lockOldPin"), el("lockNewPin"), el("lockNewPin2")]) {
  inp.addEventListener("keydown", (e) => { if (e.key === "Enter") saveLockForm(); });
  inp.addEventListener("input", () => { inp.value = inp.value.replace(/\D/g, "").slice(0, 6); });
}

// ------------------------------------------------------------------
// Split view controls (v0.9.0). The toggle only exists while
// the double gate passes (Rust reports it at startup and on
// every "split-gate" change). The divider's drag is NOT tracked
// here: native service webviews swallow pointer events, so a
// pointer-capture drag would die mid-gesture — the strip's
// pointerdown only starts Rust's cursor-polling session, and
// the strip follows the "split-ratio" events it emits.
el("splitBtn").addEventListener("click", async () => {
  if (splitOn) await exitSplit();
  else await enterSplit();
});
// Companion header strip controls (v0.9.1): Ganti re-opens
// the picker over the parked companion, Tutup leaves split
// exactly like the top-bar toggle, and the picker's Batal
// returns to the companion that is already open.
el("compChange").addEventListener("click", startReplacePick);
el("compClose").addEventListener("click", async () => { await exitSplit(); });
el("splitPickCancel").addEventListener("click", cancelSplitPick);
const splitDivider = el("splitDivider");
splitDivider.addEventListener("pointerdown", (e) => {
  if (e.button !== 0 || !splitOn) return;
  e.preventDefault();
  splitDivider.classList.add("dragging");
  invoke("split_drag_start").catch(() => splitDivider.classList.remove("dragging"));
});
// Fallback cleanup if the pointer comes up over the UI itself;
// the authoritative end is Rust's "split-drag-end" event.
splitDivider.addEventListener("pointerup", () => splitDivider.classList.remove("dragging"));
splitDivider.addEventListener("dblclick", async () => {
  splitRatio = 0.5;
  saveSplitPrefs();
  try { await invoke("split_set_ratio", { ratio: 0.5 }); } catch { /* layout keeps the old ratio */ }
  layoutSplitChrome();
});
splitDivider.addEventListener("keydown", async (e) => {
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
  e.preventDefault();
  const avail = Math.max(1, window.innerWidth - railWidthFor() - RIGHT_RAIL_W - drawerWidthPx() - SPLIT_DIVIDER_W);
  const cur = splitMainW() / avail;
  const next = Math.min(0.95, Math.max(0.05, cur + (e.key === "ArrowRight" ? 0.02 : -0.02)));
  splitRatio = next;
  saveSplitPrefs();
  try { await invoke("split_set_ratio", { ratio: next }); } catch { /* layout keeps the old ratio */ }
  layoutSplitChrome();
});
window.__TAURI__.event.listen("split-ratio", (e) => {
  const r = Number(e.payload);
  if (Number.isFinite(r) && r > 0 && r < 1) splitRatio = r;
  layoutSplitChrome();
});
window.__TAURI__.event.listen("split-drag-end", (e) => {
  const r = Number(e.payload);
  if (Number.isFinite(r) && r > 0 && r < 1) splitRatio = r;
  saveSplitPrefs();
  splitDivider.classList.remove("dragging");
  layoutSplitChrome();
});
window.__TAURI__.event.listen("split-gate", (e) => {
  splitGateOk = !!e.payload;
  if (!splitGateOk && splitOn) {
    // The gate collapsed under an active split: Rust already
    // parked the companion and restored the single layout.
    // Mirror it here — the companion choice stays stored, so
    // re-entering split (once the gate passes again) brings
    // the same companion back.
    splitOn = false;
    applySidebarMode(true);
    splitPicking = false;
    layoutSplitChrome();
  }
  refreshSplitBtn();
});
window.addEventListener("resize", () => scheduleResizePaint(() => layoutSplitChrome()));

// ------------------------------------------------------------------
// First-open permission dialog (v0.8.8). WebView2 has no native
// permission prompt, so Sodium asks once itself: the first time a
// service is opened successfully and it has never been asked
// (permAsked absent), this centred modal offers Izinkan / Tolak
// for notifications, microphone and camera. Microphone and camera
// share the one media policy, so their two segmented rows move
// together. ANY way out of the dialog — Simpan, Escape, outside
// click, another panel taking over — saves the choices currently
// shown: openPanel and closePanels both call savePermChoices()
// before doing anything else, and it no-ops once saved.
let permSvc = null;
let permChoice = { notif: "allow", media: "allow" };
function openPermDialog(s) {
  permSvc = s;
  // Initial values come from the service's stored modes; the
  // dialog only knows Izinkan / Tolak, so a stored "default"
  // starts at Izinkan (the historical behaviour).
  permChoice = {
    notif: notifModeOf(s) === "deny" ? "deny" : "allow",
    media: mediaModeOf(s) === "deny" ? "deny" : "allow",
  };
  el("permTitle").textContent = "Izin untuk " + s.name;
  paintPermDialog();
  openPanel(permPanel);
}
function paintPermDialog() {
  for (const b of permPanel.querySelectorAll("[data-perm-kind]")) {
    const on = permChoice[b.dataset.permKind] === b.dataset.permVal;
    b.classList.toggle("sel", on);
    b.setAttribute("aria-checked", on ? "true" : "false");
  }
}
function savePermChoices() {
  const s = permSvc;
  if (!s) return;
  permSvc = null;
  // Same storage semantics as the edit dialog: "allow" (and the
  // dialog's Izinkan) is the absence of the field.
  if (permChoice.notif === "deny") s.notif = "deny"; else delete s.notif;
  if (permChoice.media === "deny") s.media = "deny"; else delete s.media;
  s.permAsked = true;
  store.save(services);
  pushNotifPolicy(s);
  pushMediaPolicy(s);
  render();
}
for (const b of permPanel.querySelectorAll("[data-perm-kind]")) {
  b.addEventListener("click", () => {
    permChoice[b.dataset.permKind] = b.dataset.permVal;
    paintPermDialog();
  });
}
// R31: a radiogroup moves with the arrow keys — Tab enters the
// group once, arrows move within it (and choose, like a native
// radio group), following the S11 menu pattern.
for (const seg of permPanel.querySelectorAll(".permSeg")) {
  seg.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowRight" && e.key !== "ArrowLeft" && e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const btns = [...seg.querySelectorAll("[data-perm-kind]")];
    const i = btns.indexOf(document.activeElement);
    if (i === -1) return;
    const dir = (e.key === "ArrowRight" || e.key === "ArrowDown") ? 1 : -1;
    const next = btns[(i + dir + btns.length) % btns.length];
    next.focus();
    next.click();
    e.preventDefault();
  });
}
el("permSave").addEventListener("click", async () => {
  savePermChoices();
  await closePanels();
});

// Update check against the public GitHub repo: the latest release
// is compared with the running version. The installer downloads
// inside Sodium (the UI webview has the same download handler as
// the service webviews); once it lands, the panel offers to run it.
let appVer = "";
let updateAssetUrl = "";
let updateReleaseUrl = ""; // S26: the release page, for "Buka di browser"
let updateAssetSha256 = ""; // S7: digest GitHub publishes for the setup asset
let pendingLatest = "";
// Status installer adalah cermin tampilan dari Rust
// (v0.19.3): registrasi hash, ukuran, dan versi dicatat Rust
// lewat register_update_installer, path unduhan dicatat Rust
// sendiri, dan verify_pending_installer melaporkan hasil
// pemeriksaan ukuran dan hash. Flag di sini tidak menentukan
// apa pun, run_installer memeriksa ulang semuanya di Rust.
let installerVerified = false; // cermin hashOk dari Rust
let installerDownloaded = false; // cermin downloaded dari Rust
let installerRegistered = false; // cermin registered dari Rust
function installerReady() {
  return installerDownloaded && installerVerified;
}
function refreshUpdateButtons() {
  // Tombol Instal hanya tampil bila Rust melaporkan installer
  // sudah terunduh dan hash-nya cocok.
  const ready = installerReady();
  el("updateInstall").hidden = !ready;
  // S26: with no setup.exe asset there is nothing to download —
  // hide the button instead of pointing it at a web page.
  el("updateDownload").hidden = ready || !updateAssetUrl;
}
function updateNote(text) {
  const n = el("updateNote");
  if (!n) return;
  n.textContent = text;
  n.hidden = !text;
  const st = el("updateStatus");
  if (st && text) { st.textContent = text; st.hidden = false; }
}
async function verifyInstaller() {
  let st = null;
  try {
    st = await invoke("verify_pending_installer", {});
  } catch (err) {
    installerVerified = false;
    installerDownloaded = false;
    installerRegistered = false;
    updateNote("Status installer tidak bisa diperiksa: " + errText(err) + ". Tombol Instal tidak tersedia.");
    refreshUpdateButtons();
    return;
  }
  installerRegistered = !!(st && st.registered);
  installerDownloaded = !!(st && st.downloaded);
  const versionOk = !pendingLatest || !st || !st.version
    || String(st.version) === pendingLatest;
  installerVerified = !!(st && st.hashOk) && versionOk;
  if (installerReady()) {
    updateNote("Hash installer cocok (SHA-256) dan sudah diperiksa Sodium. Aman dijalankan.");
  } else if (installerDownloaded && !versionOk) {
    updateNote("Installer yang terunduh bukan untuk versi update ini. File ini tidak akan dijalankan. Unduh lagi.");
  } else if (installerDownloaded && st && !st.sizeOk) {
    updateNote("Ukuran installer tidak cocok dengan rilis di GitHub. File ini tidak akan dijalankan. Unduh lagi.");
  } else if (installerDownloaded) {
    updateNote("Hash installer tidak cocok. File ini tidak akan dijalankan. Unduh lagi.");
  } else if (installerRegistered && installerPath) {
    updateNote("Installer dari sesi sebelumnya tidak bisa dipakai. Unduh lagi untuk memasang update.");
  } else if (!installerRegistered && pendingLatest) {
    updateNote("Installer belum terdaftar untuk diverifikasi. Tombol Instal tidak tersedia.");
  } else {
    updateNote("");
  }
  refreshUpdateButtons();
}
// Persistent dot on the right-rail Info button while a newer
// version is known to exist: it survives the panel being closed
// and only clears once Sodium is up to date again. Versi dan
// cek pembaruan tinggal di Pengaturan, Data dan Tentang.
function refreshUpdateDot() {
  el("updateDot").hidden = !pendingLatest;
  const btn = el("infoBtn");
  const label = pendingLatest
    ? t("rightRail.infoUpdate", { version: pendingLatest })
    : t("rightRail.info");
  btn.title = label;
  btn.setAttribute("aria-label", label);
  el("updateSr").textContent = pendingLatest
    ? t("rightRail.infoUpdateSr", { version: pendingLatest }) : "";
}
function versionNewer(latest, current) {
  const a = String(latest).split(".").map(n => parseInt(n, 10) || 0);
  const b = String(current).split(".").map(n => parseInt(n, 10) || 0);
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) > (b[i] || 0);
  }
  return false;
}

function paintUpdateStatus(text) {
  const n = el("updateStatus"); if (!n) return;
  n.textContent = text || ""; n.hidden = !text;
  const note = el("updateNote");
  if (note && text) { note.textContent = text; note.hidden = false; }
}
async function checkUpdate(manual) {
  if (manual) { el("updateSr").textContent = t("common.working"); paintUpdateStatus(t("common.working")); el("settingsUpdateBtn").disabled = true; }
  try {
    const res = await fetch("https://api.github.com/repos/aindranto/Sodium/releases/latest", {
      headers: { "Accept": "application/vnd.github+json" },
    });
    if (!res.ok) throw new Error("http " + res.status);
    const rel = await res.json();
    // The fetch succeeded: only now is the check schedule consumed.
    // A failed check (offline at startup, say) must not burn the
    // day's slot the way the pre-v0.8.0 code did.
    localStorage.setItem("sodium.lastUpdateCheck", new Date().toDateString()); scheduleConfigSave();
    const latest = String(rel.tag_name || "").replace(/^v/, "");
    if (!latest || !appVer) throw new Error("no version");
    if (!versionNewer(latest, appVer)) {
      pendingLatest = "";
      installerVerified = false;
      installerDownloaded = false;
      installerRegistered = false;
      try { await invoke("clear_update_installer", {}); } catch { /* slot sudah kosong */ }
      refreshUpdateDot();
      refreshUpdateButtons();
      if (manual) { const msg = t("update.upToDate", { version: "v" + appVer }); showToast(msg); el("updateSr").textContent = msg; paintUpdateStatus(msg); }
      return;
    }
    const asset = (rel.assets || []).find(a => /setup\.exe$/i.test(a.name));
    // S7 (v0.17.2): no "first asset" fallback — only a setup
    // installer is accepted. The digest GitHub publishes for
    // the asset is the trust anchor for the Install button.
    // S26: no fallback to the release page — a Download button
    // that opens a web page is not a download. The release page
    // stays reachable through "Buka di browser" (updateReleaseUrl).
    updateAssetUrl = asset ? asset.browser_download_url : "";
    updateReleaseUrl = rel.html_url || "";
    updateAssetSha256 = asset && typeof asset.digest === "string"
      ? String(asset.digest).replace(/^sha256:/i, "").toLowerCase() : "";
    pendingLatest = latest;
    // Daftarkan installer ke Rust begitu asetnya ditemukan,
    // sebelum tombol Unduh bisa diklik. Hash, ukuran, dan
    // versi dari API GitHub menjadi acuan pemeriksaan Rust.
    // Tanpa aset, registrasi lama dibersihkan supaya tidak ada
    // installer basi yang bisa dijalankan.
    let registerError = null;
    if (asset) {
      try {
        await invoke("register_update_installer", {
          sha256: updateAssetSha256,
          size: Number(asset.size) || 0,
          version: latest,
        });
      } catch (err) { registerError = err; }
    } else {
      try { await invoke("clear_update_installer", {}); } catch { /* slot sudah kosong */ }
    }
    // An installer for this exact version may already sit in the
    // download history (e.g. downloaded in a previous session).
    if (!installerPath) {
      const d = downloads.find(x => x.source === "sodium-update" && x.name.includes(latest));
      if (d) installerPath = d.path;
    }
    refreshUpdateButtons();
    if (registerError) {
      installerVerified = false;
      installerDownloaded = false;
      installerRegistered = false;
      refreshUpdateButtons();
      updateNote("Installer tidak bisa didaftarkan untuk diverifikasi: " + errText(registerError) + ". Tombol Instal tidak tersedia.");
    } else if (asset) {
      await verifyInstaller();
    }
    // S26: say plainly when the release carries no setup.exe.
    // The Download button is hidden, the browser link is the way.
    if (!asset) updateNote("Rilis ini tidak membawa installer setup.exe. Unduh dari halaman rilis lewat \"Buka di browser\".");
    refreshUpdateDot();
    el("updateTitle").textContent = "Sodium v" + latest + " tersedia";
    el("updateBody").textContent = (rel.body || "").trim() || t("update.releaseNotesUnavailable");
    // Automatic checks only light the dot; the panel opens from the
    // button (or a manual check), never by popping up on its own.
    paintUpdateStatus("Sodium v" + latest + " tersedia");
    if (manual) openPanel(updatePanel);
  } catch {
    if (manual) { showToast(t("update.checkFailed")); el("updateSr").textContent = t("update.checkFailed"); paintUpdateStatus(t("update.checkFailed")); }
  }
}

// (settingsUpdateBtn re-enabled in checkUpdate wrapper below)
// Automatic checks: once shortly after startup, then every 6 hours
// while Sodium keeps running — a release dropped mid-day is noticed
// without waiting for a restart or the next day.
function scheduleAutoUpdateChecks() {
  setTimeout(() => checkUpdate(false), 5000);
  setInterval(() => checkUpdate(false), 6 * 60 * 60 * 1000);
}

el("infoBtn").addEventListener("click", () => { openSettings("data"); });
el("updateLater").addEventListener("click", closePanels);
el("updateBrowser").addEventListener("click", () => {
  if (updateReleaseUrl) invoke("open_external", { url: updateReleaseUrl }).catch(() => {});
  closePanels();
});
el("updateDownload").addEventListener("click", () => {
  if (!updateAssetUrl) return;
  // Anchor navigation to the asset: GitHub serves it as an
  // attachment, so the UI webview's download handler takes over
  // (Save As dialog, progress pill, history) instead of navigating.
  const a = document.createElement("a");
  a.href = updateAssetUrl;
  document.body.appendChild(a);
  a.click();
  a.remove();
  closePanels();
});
el("updateInstall").addEventListener("click", async () => {
  // Tanpa path dan tanpa hash di UI: Rust memeriksa ukuran
  // dan hash berkas yang ia catat sendiri, lalu menjalankan
  // atau menolak dengan sebabnya.
  try {
    await invoke("run_installer", {});
  } catch (err) {
    paintUpdateStatus(t("update.installFailed")); showToast("Instalasi ditolak: " + errText(err) + ". Unduh lagi installer dari panel update.");
    await verifyInstaller();
  }
});

// YouTube adblock (v0.8.0): a small script maintained in the repo
// (adblock/youtube.js) and injected by Rust into YouTube service
// webviews at creation time. It updates independently of app
// releases: this UI periodically downloads the newest script from
// the repo, stores it in localStorage only (M1, 5 Des 2026: never
// mirrored to config.json, imported, or exported) and hands it to
// Rust via set_adblock_script. The copy bundled with
// the app is the fallback until a download succeeds. The on/off
// switch is global for every youtube.com service.
const ADBLOCK_BUNDLED_VERSION = "1.0.0";
const ADBLOCK_MANIFEST_URL = "https://raw.githubusercontent.com/aindranto/Sodium/main/adblock/manifest.json";
const ADBLOCK_SCRIPT_URL = "https://raw.githubusercontent.com/aindranto/Sodium/main/adblock/youtube.js";
// S6 (v0.17.2): the expected SHA-256 of the adblock script in
// the repo (adblock/youtube.js v1.1.0). A downloaded script
// whose hash does not match is refused, so a compromised repo
// or a corrupted download cannot inject code into YouTube
// webviews. Changing the script means shipping a new app
// release carrying the new hash (see BLUEPRINT §48).
const ADBLOCK_EXPECTED_SHA256 = "9af071a83286acdb9dcefa929f7fa6d846a917b2b4a13bd81cd8c568df35cb94";
async function sha256Hex(text) {
  if (!window.crypto || !crypto.subtle) throw new Error("no subtle crypto");
  const buf = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(buf)].map(b => b.toString(16).padStart(2, "0")).join("");
}
let ytAdblockEnabled = localStorage.getItem("sodium.ytAdblock") !== "0";
function ytAdblockInfo() {
  try { return JSON.parse(localStorage.getItem("sodium.ytAdblockInfo") || "{}"); } catch { return {}; }
}
function saveYtAdblockInfo(info) {
  localStorage.setItem("sodium.ytAdblockInfo", JSON.stringify(info)); scheduleConfigSave();
}
function ytAdblockVersion() {
  return ytAdblockInfo().version || ADBLOCK_BUNDLED_VERSION;
}
async function pushAdblockToRust() {
  startupLog("yt_script_push_enter");
  await invokeWithTimeout(invoke("set_adblock_enabled", { enabled: ytAdblockEnabled }), 1500, null);
  startupLog("yt_script_push_enabled_done");
  const script = localStorage.getItem("sodium.ytAdblockScript");
  if (!script) return;
  // R41: the stored script may predate the hash pin (or have
  // been edited by hand) — verify it before handing it to Rust.
  // A mismatch is dropped and the version reset, so the next
  // check re-downloads; Rust keeps its bundled script meanwhile.
  try {
    if ((await sha256Hex(script)) !== ADBLOCK_EXPECTED_SHA256) {
      localStorage.removeItem("sodium.ytAdblockScript");
      const info = ytAdblockInfo();
      info.version = ADBLOCK_BUNDLED_VERSION;
      saveYtAdblockInfo(info);
      return;
    }
  } catch { return; }
  await invokeWithTimeout(invoke("set_adblock_script", { script }), 1500, null);
  startupLog("yt_script_push_done");
}
async function checkYtAdblock(manual) {
  try {
    const res = await fetch(ADBLOCK_MANIFEST_URL);
    if (!res.ok) throw new Error("http " + res.status);
    const man = await res.json();
    const latest = String(man.version || "").trim();
    if (!latest) throw new Error("no version");
    const info = ytAdblockInfo();
    info.lastCheck = Date.now();
    if (versionNewer(latest, ytAdblockVersion())) {
      const sres = await fetch(ADBLOCK_SCRIPT_URL);
      if (!sres.ok) throw new Error("http " + sres.status);
      const text = await sres.text();
      if (!text || !text.includes("youtube.com")) throw new Error("bad script");
      // S6: the download is only trusted when its SHA-256
      // matches the hash pinned above; anything else is refused
      // before it is stored or handed to Rust.
      const hash = await sha256Hex(text);
      if (hash !== ADBLOCK_EXPECTED_SHA256) throw new Error("bad hash");
      localStorage.setItem("sodium.ytAdblockScript", text); scheduleConfigSave();
      info.version = latest;
      info.source = "Unduhan";
      saveYtAdblockInfo(info);
      try { await invoke("set_adblock_script", { script: text }); } catch { /* older Rust */ }
      if (manual) showToast("Pemblokir iklan YouTube diperbarui ke v" + latest + ".");
    } else {
      saveYtAdblockInfo(info);
      if (manual) showToast("Pemblokir iklan YouTube sudah versi terbaru (v" + ytAdblockVersion() + ").");
    }
  } catch (err) {
    if (manual) showToast(String(err && err.message) === "bad hash"
      ? "Pemblokir iklan YouTube gagal diperbarui — skrip tidak cocok (hash salah)."
      : "Gagal memeriksa update adblock — periksa koneksi internet.");
  }
  if (!settingsPanel.hidden && settingsSectionName === "adblock") paintAdblockPanel();
}
function scheduleYtAdblockCheck() {
  const last = ytAdblockInfo().lastCheck || 0;
  if (Date.now() - last < 24 * 60 * 60 * 1000) return;
  setTimeout(() => checkYtAdblock(false), 7000);
}

function paintAdblockPanel() {
  const info = ytAdblockInfo();
  el("adblockToggle").checked = ytAdblockEnabled;
  el("adblockVersion").textContent = "v" + ytAdblockVersion() + " (" + (info.source || t("adblock.bundled")) + ")";
  el("adblockChecked").textContent = info.lastCheck ? window.SodiumI18n.formatDateTime(info.lastCheck) : t("common.never");
}
el("adblockToggle").addEventListener("change", async () => {
  ytAdblockEnabled = el("adblockToggle").checked;
  localStorage.setItem("sodium.ytAdblock", ytAdblockEnabled ? "1" : "0"); scheduleConfigSave();
  try { await invoke("set_adblock_enabled", { enabled: ytAdblockEnabled }); } catch { /* older Rust */ }
});
el("adblockCheckBtn").addEventListener("click", () => checkYtAdblock(true));

// Read the version from the app so it cannot go stale.
window.__TAURI__.app.getVersion()
  .then(v => { appVer = v; el("settingsVersion").textContent = "Sodium Dev v" + v; refreshUpdateDot(); })
  .catch(() => {});

// Unread badge counts from Rust (page-title watcher in each service
// webview). Only the affected tile's badge is updated (v0.8.6);
// popId still marks the tile whose count just rose so a full
// render (e.g. a service switch racing the event) pops it too.
let popId = null;
window.__TAURI__.event.listen("unread-changed", (e) => {
  const [id, count] = e.payload;
  const prev = unread.get(id) || 0;
  if (count > 0) unread.set(id, count); else unread.delete(id);
  if (count > prev) popId = id;
  updateBadge(id, count > prev);
});

// Ctrl+1..9 also arrives from Rust as a global shortcut while the
// Sodium window is focused (registered on window focus, released on
// blur), because keydown inside a service webview never reaches this UI.
// S25 (v0.17.2): one helper for "switch, or open the menu when
// the service is off" — the sidebar click, the JS shortcut, the
// palette and the global Rust shortcut all share it, so the
// S17 rule cannot drift apart again.
async function switchOrOpenCtx(s) {
  if (!s) return;
  if (disabled.has(s.id)) { await openCtx(s); return; }
  await switchTo(s);
}

// Hasil akhir worker shortcut fokus: combo yang disimpan
// saat blur, retry sesudah swap gagal, dan unregister
// blur dilaporkan apa adanya. Kegagalan tidak tampil
// sebagai sukses di Pengaturan dan toast tidak berulang
// untuk kegagalan yang sama sampai ada sukses.
window.__TAURI__.event.listen("quick-shortcut-worker", (e) => {
  const payload = e.payload || {};
  // Event worker basi: combo sudah diganti atau seq
  // permintaan lebih baru sudah jalan. Hasil lama
  // tidak menimpa status, error, atau toast baru.
  if (!payload.combo || typeof payload.seq !== "number" || payload.seq < quickShortcutSeq) return;
  if (quickShortcutConfigInvalid) return;
  if (payload.combo !== quickShortcut) {
    // Hasil worker mendahului hasil invoke hanya dibuffer
    // bila pending ini pemilik seq-nya. Tanpa pending,
    // combo beda adalah hasil basi: buang, jangan buffer.
    if ((quickShortcutPending && payload.seq === quickShortcutPendingSeq)
        || payload.combo === quickShortcutInFlightCombo) {
      quickShortcutWorkerBuffer = payload;
      startupLog("quick_shortcut_worker_buffered");
    }
    return;
  }
  if (payload.ok) {
    quickShortcutStatus = payload.focused ? "registered" : "stored";
    quickShortcutFailureToastKey = "";
    if (quickShortcutErrorState && [
      "hotkey.workerFailed", "hotkey.workerUnregisterFailed",
      "hotkey.timeoutPending", "hotkey.oldStillRegistered",
      "hotkey.swapFailedUnrestored",
    ].includes(quickShortcutErrorState.key)) {
      quickShortcutErrorState = null;
    }
  } else {
    quickShortcutStatus = "failed";
    const key = payload.focused ? "hotkey.workerFailed" : "hotkey.workerUnregisterFailed";
    quickShortcutErrorState = { key, params: { combo: quickShortcutLabel(quickShortcut) } };
    quickShortcutToastOnce(key, { combo: quickShortcutLabel(quickShortcut) });
  }
  paintQuickShortcut();
});

window.__TAURI__.event.listen("shortcut-switch", (e) => {
  if (appLocked) return; // v0.15.0: all global shortcuts are dead while locked
  // Ctrl+1..9 follows the main rail (v0.19.0), parked
  // disabled services hold no number — same list the JS
  // fallback shortcut uses.
  const s = mainRailServices()[Number(e.payload)];
  if (s) switchOrOpenCtx(s);
});

// Ctrl+Tab / Ctrl+Shift+Tab from Rust (global shortcut while the
// window is focused, v0.18.0): step through the services in
// sidebar order — the order set in Settings — NOT the
// most-recently-used order (Agung, 8 Des 2026). Wraps around
// (last to first, first to last); disabled services are skipped,
// and a service not yet alive opens when reached, like a
// sidebar click. Known trade-off (from the 7 Dec research):
// the global shortcut takes Ctrl+Tab from service pages that
// use it themselves; WhatsApp and Sheets do not.
function cycleStep(n, cur, dir) {
  return ((cur + dir) % n + n) % n;
}
window.__TAURI__.event.listen("shortcut-cycle", (e) => {
  if (appLocked) return; // v0.15.0: all global shortcuts are dead while locked
  const dir = Number(e.payload) >= 0 ? 1 : -1;
  const enabled = services.filter(s => !disabled.has(s.id) && !isSplitCompanion(s));
  if (enabled.length < 2) return;
  let idx = enabled.findIndex(s => s.id === activeId);
  if (idx < 0) idx = dir > 0 ? -1 : 0;
  switchOrOpenCtx(enabled[cycleStep(enabled.length, idx, dir)]);
});

// Ctrl+, from Rust (global shortcut while the window is
// focused, v0.12.0): open the Settings panel.
window.__TAURI__.event.listen("shortcut-settings", () => { if (!appLocked) openSettings(); });

// "Mulai kelompok": right-clicking a named group separator in the
// sidebar opens this panel; confirming starts every (enabled)
// member hidden, then switches to the first one. switch_service's
// own eviction trims the alive set to the "Hidup bareng" limit.
let groupCtx = null;
async function openGroupPanel(name) {
  groupCtx = name;
  el("groupTitle").textContent = "Kelompok " + name;
  await openPanel(groupPanel);
}
el("groupCancel").addEventListener("click", closePanels);
// Starting a group, shared by the group panel's confirm
// button and the command palette's "Mulai kelompok …"
// rows (v0.16.0): every enabled member starts hidden, then
// the first one is switched to. switch_service's own
// eviction trims the alive set to the "Hidup bareng" limit.
async function startGroup(name) {
  const members = services.filter(s => groupOf(s) === name && !disabled.has(s.id));
  await closePanels();
  for (const m of members) {
    // The first member is opened by the switchTo below, so
    // it is not started hidden first. A http member then
    // asks its one confirmation once, not twice on refusal.
    if (m.id === activeId || m === members[0]) continue;
    enqueueHidden(m).then((opened) => {
      if (!opened) showToast("Layanan \"" + m.name + "\" tidak dibuka karena koneksi http belum disetujui. Layanan tetap tersimpan.");
    });
  }
  if (members.length) switchTo(members[0]);
}
el("groupStart").addEventListener("click", () => { if (groupCtx) startGroup(groupCtx); });

// Command palette (v0.16.0; the Quick Switcher grown up):
// Alt+Space (arriving from Rust as a global shortcut while
// the window is focused) opens one centred panel that finds
// SERVICES and runs app COMMANDS. Matching is a scored,
// case-insensitive subsequence ("fuzzy") — exact name >
// prefix > word boundary > scattered, with plain substring
// caught as a contiguous run — and the matched letters are
// bolded in the row. A leading ">" forces command-only mode.
// With an empty query the panel is a browse list: the
// Settings command first (the habit since v0.12.0), then up
// to five most recently used services, then the rest of the
// list. Every command rides a path that already exists (a
// UI function or an invoke) — the palette adds no Rust
// surface at all. Per-service quick actions live in the
// footer; see quickActionKeys for their trigger rule.
const quickList = el("quickList");
const quickSearch = el("quickSearch");
const quickActs = el("quickActs");
let quickRows = []; // { svc | cmd, row } entries currently shown (post-filter)
let quickSel = 0;
let quickAlive = new Set();
const QUICK_MAX_RESULTS = 12;

// --- Fuzzy matching ------------------------------------------
// { score, positions } for query in text (both already
// lowercased), or null when query is not a subsequence of
// text. Tiers: an exact match towers over everything, a
// prefix over a contiguous substring, that over hits on
// word boundaries (after a space / hyphen / slash, or at a
// letter<->digit seam), and scattered hits score by how
// tight and how early they land.
function fuzzyMatch(query, text) {
  if (!query) return { score: 0, positions: [] };
  if (query === text) {
    return { score: 100000, positions: [...text].map((_, i) => i) };
  }
  const positions = [];
  let ti = 0;
  for (let qi = 0; qi < query.length; qi++) {
    let found = -1;
    while (ti < text.length) {
      if (text[ti] === query[qi]) { found = ti; ti++; break; }
      ti++;
    }
    if (found < 0) return null;
    positions.push(found);
  }
  let score = 0;
  if (text.startsWith(query)) score += 50000;
  else if (text.includes(query)) score += 30000;
  let boundary = 0, runs = 0;
  for (let i = 0; i < positions.length; i++) {
    const p = positions[i];
    if (i > 0 && p === positions[i - 1] + 1) runs++;
    if (p === 0) { boundary++; continue; }
    const prev = text[p - 1], cur = text[p];
    if (/[\s\-_/]/.test(prev) || (/\d/.test(cur) && !/\d/.test(prev)) || (/\d/.test(prev) && !/\d/.test(cur))) boundary++;
  }
  score += boundary * 4000 + runs * 1200;
  const span = positions[positions.length - 1] - positions[0] + 1;
  score -= (span - query.length) * 150 + positions[0] * 100 + text.length;
  return { score, positions };
}

// A fragment of `text` with the matched characters wrapped
// in <b>. Positions index the original text; matching ran
// on its lowercase form (same length for the names and
// labels Sodium deals with).
function highlightedText(text, positions) {
  const frag = document.createDocumentFragment();
  if (!positions || !positions.length) {
    frag.appendChild(document.createTextNode(text));
    return frag;
  }
  const set = new Set(positions);
  let run = "", runBold = null;
  const flush = () => {
    if (!run) return;
    if (runBold) {
      const b = document.createElement("b");
      b.textContent = run;
      frag.appendChild(b);
    } else {
      frag.appendChild(document.createTextNode(run));
    }
    run = "";
  };
  for (let i = 0; i < text.length; i++) {
    const bold = set.has(i);
    if (runBold === null || bold === runBold) { run += text[i]; runBold = bold; }
    else { flush(); run = text[i]; runBold = bold; }
  }
  flush();
  return frag;
}

// --- Command registry ----------------------------------------
// Stroke icons for command rows, drawn the same way as the
// gear the Settings row has always used.
function quickIcon(inner) {
  return '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + inner + "</svg>";
}
const QUICK_ICONS = {
  gear: '<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"/>',
  lock: '<rect x="3" y="11" width="18" height="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>',
  moon: '<path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>',
  bell: '<path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>',
  download: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/>',
  update: '<circle cx="12" cy="12" r="10"/><polyline points="16 12 12 8 8 12"/><line x1="12" y1="16" x2="12" y2="8"/>',
  reload: '<polyline points="1 4 1 10 7 10"/><path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10"/>',
  plus: '<line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>',
  export: '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="17 8 12 3 7 8"/><line x1="12" y1="3" x2="12" y2="15"/>',
  import: '<line x1="12" y1="3" x2="12" y2="15"/><polyline points="7 10 12 15 17 10"/><line x1="5" y1="21" x2="19" y2="21"/>',
  play: '<polygon points="5 3 19 12 5 21 5 3"/>',
  split: '<rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><line x1="12" y1="3" x2="12" y2="21"/>',
  single: '<rect x="3" y="3" width="18" height="18" rx="2" ry="2"/>',
  tray: '<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>',
};

// Group names worth a "Mulai kelompok" command: the stored
// order first, then any group only services know about —
// and only groups that actually have a member (starting an
// empty group would do nothing).
function quickGroupNames() {
  const out = [];
  const push = (name) => {
    if (name && !out.some(x => sameGroupName(x, name))) out.push(name);
  };
  for (const g of groups) if (services.some(s => sameGroupName(groupOf(s), g))) push(canonicalGroup(g));
  for (const s of services) push(groupOf(s));
  return out;
}

// The palette's Mode Senyap command flips the EFFECTIVE
// state (its label promises exactly that): turning off ends
// the manual silence AND switches off a Jadwal Tenang that
// is active right now — it can be re-enabled in Pengaturan
// → Umum. Turning on starts the manual until-off silence,
// the same gesture as the tray item.
function toggleMuteEffective() {
  if (muteOnNow()) {
    if (muteEff.sched) muteCfg.schedOn = false;
    muteCfg.manualOn = false;
    muteCfg.manualUntil = 0;
    saveMuteCfg();
    evaluateMute();
    paintMuteSettings();
  } else {
    startManualMute("on");
  }
}

// The v1 command registry, rebuilt on every render so
// state-dependent labels (Mode Senyap) and availability
// (Kunci only when a PIN exists, split only when it can
// apply) are never stale. `keywords` carries the English
// aliases; `shortcut` is display-only — the real shortcuts
// live in Rust's focus_shortcuts and the UI fallbacks.
function quickCommands() {
  const tr = (x) => window.SodiumI18n.translateText(x);
  const cmds = [];
  cmds.push({
    id: "settings", label: tr("Pengaturan"), caption: tr("Perintah"),
    keywords: "settings preferences setelan konfigurasi options",
    shortcut: "Ctrl+,", icon: QUICK_ICONS.gear,
    run: async () => { await closePanels(); await openSettings(); },
  });
  if (lockConfigured) cmds.push({
    id: "lock", label: tr("Kunci Sodium"), caption: tr("Perintah"),
    keywords: "lock kunci pin gembok lock app",
    shortcut: "Alt+Shift+L", icon: QUICK_ICONS.lock,
    run: async () => { await closePanels(); await lockApp(); },
  });
  cmds.push({
    id: "mute", label: tr(muteOnNow() ? "Matikan Mode Senyap" : "Nyalakan Mode Senyap"), caption: tr("Perintah"),
    keywords: "mute unmute senyap quiet diam bisukan notifikasi silent",
    icon: QUICK_ICONS.moon,
    run: async () => { await closePanels(); toggleMuteEffective(); },
  });
  cmds.push({
    id: "inbox", label: tr("Buka Notifikasi"), caption: tr("Perintah"),
    keywords: "notifications inbox notifikasi laci pemberitahuan",
    icon: QUICK_ICONS.bell,
    run: async () => { await closePanels(); await openInbox(); },
  });
  cmds.push({
    id: "downloads", label: tr("Buka Unduhan"), caption: tr("Perintah"),
    keywords: "downloads download unduhan unduh berkas file",
    icon: QUICK_ICONS.download,
    run: async () => { await closePanels(); openDownloads(); },
  });
  cmds.push({
    id: "update", label: tr("Cek pembaruan sekarang"), caption: tr("Perintah"),
    keywords: "update check pembaruan versi terbaru upgrade periksa",
    icon: QUICK_ICONS.update,
    run: async () => { await closePanels(); await checkUpdate(true); },
  });
  if (activeId) cmds.push({
    id: "reload", label: tr("Muat ulang layanan aktif"), caption: tr("Perintah"),
    keywords: "reload refresh muat ulang segarkan restart",
    icon: QUICK_ICONS.reload,
    run: async () => { await closePanels(); invoke("reload_service").catch(() => {}); },
  });
  cmds.push({
    id: "add", label: tr("Tambah layanan…"), caption: tr("Perintah"),
    keywords: "add new tambah layanan baru service",
    icon: QUICK_ICONS.plus,
    run: async () => { await closePanels(); openPicker(); },
  });
  cmds.push({
    id: "export", label: tr("Ekspor konfigurasi…"), caption: tr("Perintah"),
    keywords: "export ekspor backup cadangan simpan konfigurasi",
    icon: QUICK_ICONS.export,
    run: async () => { await closePanels(); await exportConfig(); },
  });
  cmds.push({
    id: "import", label: tr("Impor konfigurasi…"), caption: tr("Perintah"),
    keywords: "import impor restore pulihkan konfigurasi",
    icon: QUICK_ICONS.import,
    run: async () => { await closePanels(); await importConfig(); },
  });
  for (const name of quickGroupNames()) cmds.push({
    id: "group:" + name, label: tr("Mulai kelompok ") + name, caption: tr("Aksi · Kelompok"),
    keywords: "mulai kelompok grup group start jalankan " + name.toLowerCase(),
    icon: QUICK_ICONS.play,
    run: async () => { await startGroup(name); },
  });
  if (splitGateOk && activeId && !splitOn) cmds.push({
    id: "split-enter", label: tr("Buka split view"), caption: tr("Perintah"),
    keywords: "split view buka dua panel pendamping berdampingan",
    icon: QUICK_ICONS.split,
    run: async () => { await closePanels(); await enterSplit(); },
  });
  if (splitOn) cmds.push({
    id: "split-exit", label: tr("Keluar dari split view"), caption: tr("Perintah"),
    keywords: "split view keluar tutup selesai single",
    icon: QUICK_ICONS.single,
    run: async () => { await closePanels(); await exitSplit(); },
  });
  cmds.push({
    id: "tray", label: tr("Sembunyikan ke tray"), caption: tr("Perintah"),
    keywords: "tray hide sembunyikan minimize perkecil latar",
    icon: QUICK_ICONS.tray,
    // window.close() in the UI webview lands in Rust's
    // CloseRequested, which hides to the tray — the same
    // path as the window's own close button.
    run: async () => { await closePanels(); window.close(); },
  });
  return cmds;
}

async function openQuickSwitch() {
  try {
    const labels = await invoke("alive_services");
    quickAlive = new Set(labels.map(l => l.startsWith("service-") ? l.slice("service-".length) : l));
  } catch { quickAlive = new Set(); }
  quickSearch.value = "";
  renderQuickList("");
  await openPanel(quickPanel);
  quickSearch.focus();
}

function quickServiceEntry(s, namePos, groupPos) {
  const row = document.createElement("div");
  row.className = "qRow" + (disabled.has(s.id) ? " off" : "");
  // Listbox semantics (v0.8.6): the container is role=listbox
  // in the markup, rows are options, and paintQuickSel keeps
  // aria-selected + the search input's aria-activedescendant
  // in step with the visual selection.
  row.setAttribute("role", "option");
  row.id = "qrow-" + s.id;
  row.setAttribute("aria-selected", "false");
  const tile = document.createElement("span");
  tile.className = "tileIcon qTile";
  if (s.img) {
    const im = document.createElement("img");
    im.className = "svcImg"; im.src = s.img; im.alt = "";
    const f = imgFilter(s); if (f) im.style.filter = f;
    // Same broken-favicon fallback as the sidebar.
    im.onerror = () => {
      im.replaceWith(iconVisual(s, 20));
      if (s.color) tile.style.background = s.color;
    };
    tile.appendChild(im);
  } else {
    if (s.color) tile.style.background = s.color;
    tile.appendChild(iconVisual(s, 20));
  }
  const info = document.createElement("div");
  info.className = "qInfo";
  const nm = document.createElement("div");
  nm.className = "qName";
  nm.appendChild(highlightedText(s.name, namePos));
  info.appendChild(nm);
  const cap = document.createElement("div");
  cap.className = "qGroup";
  const g = groupOf(s);
  if (g) {
    cap.appendChild(document.createTextNode("Layanan · "));
    const gs = document.createElement("span");
    gs.className = "qGroupName";
    gs.appendChild(highlightedText(g, groupPos));
    cap.appendChild(gs);
  } else {
    cap.textContent = t("common.service");
  }
  info.appendChild(cap);
  row.append(tile, info);
  if (quickAlive.has(s.id)) {
    const dot = document.createElement("span");
    dot.className = "qAlive";
    dot.title = "Sedang hidup";
    row.appendChild(dot);
  }
  if (s.id === activeId) {
    const p = document.createElement("span");
    p.className = "mgPill pin";
    p.textContent = "Aktif";
    row.appendChild(p);
  }
  if (isSplitCompanion(s)) {
    const p = document.createElement("span");
    p.className = "mgPill pin";
    p.textContent = t("split.companionLabel") + " 2";
    row.appendChild(p);
  }
  return { svc: s, row };
}

function quickCommandEntry(c, labelPos) {
  const row = document.createElement("div");
  row.className = "qRow";
  row.setAttribute("role", "option");
  row.id = "qrow-cmd-" + c.id.replace(/[^a-z0-9-]/gi, "-");
  row.setAttribute("aria-selected", "false");
  const tile = document.createElement("span");
  tile.className = "tileIcon qTile";
  tile.innerHTML = quickIcon(c.icon);
  const info = document.createElement("div");
  info.className = "qInfo";
  const nm = document.createElement("div");
  nm.className = "qName qCmdName";
  nm.appendChild(highlightedText(c.label, labelPos));
  const cap = document.createElement("div");
  cap.className = "qGroup";
  cap.textContent = c.caption;
  info.append(nm, cap);
  row.append(tile, info);
  if (c.shortcut) {
    const k = document.createElement("span");
    k.className = "qKey";
    k.textContent = c.shortcut;
    row.appendChild(k);
  }
  return { cmd: c, row };
}

function renderQuickList(q, keepId) {
  const raw = (q || "").trim();
  const cmdMode = raw.startsWith(">");
  const query = (cmdMode ? raw.slice(1).trim() : raw).toLowerCase();
  quickList.innerHTML = "";
  quickRows = [];
  const addRow = (entry) => {
    entry.row.addEventListener("click", () => activateQuick(entry));
    entry.row.addEventListener("mouseenter", () => {
      const i = quickRows.indexOf(entry);
      if (i >= 0) { quickSel = i; paintQuickSel(); }
    });
    quickRows.push(entry);
    quickList.appendChild(entry.row);
  };
  if (cmdMode && !query) {
    // ">" alone enumerates the registry, in registry order.
    for (const c of quickCommands()) addRow(quickCommandEntry(c, null));
  } else if (!query) {
    // Browse mode: Settings first, then up to five most
    // recently used services (the persisted lastActive seeds
    // the session order), then every remaining service.
    const settings = quickCommands().find(c => c.id === "settings");
    if (settings) addRow(quickCommandEntry(settings, null));
    const recentIds = [];
    for (const id of [localStorage.getItem("sodium.lastActive"), ...recentUse]) {
      if (id && !recentIds.includes(id)) recentIds.push(id);
    }
    const shown = new Set();
    for (const id of recentIds.slice(0, 5)) {
      const s = services.find(x => x.id === id);
      if (s) { addRow(quickServiceEntry(s, null, null)); shown.add(s.id); }
    }
    for (const s of services) {
      if (!shown.has(s.id)) addRow(quickServiceEntry(s, null, null));
    }
  } else {
    // Search mode: fuzzy over services (name first, group
    // name as the fallback field) and commands (label first,
    // keywords as the fallback field). Services before
    // commands, each by score; the fallback field carries a
    // flat penalty so a name/label hit always outranks it.
    const svcHits = [];
    if (!cmdMode) {
      services.forEach((s, idx) => {
        const m = fuzzyMatch(query, s.name.toLowerCase());
        if (m) { svcHits.push({ s, score: m.score, pos: m.positions, gPos: null, idx }); return; }
        const g = groupOf(s);
        if (g) {
          const gm = fuzzyMatch(query, g.toLowerCase());
          if (gm) svcHits.push({ s, score: gm.score - 20000, pos: null, gPos: gm.positions, idx });
        }
      });
      svcHits.sort((a, b) => b.score - a.score || a.idx - b.idx);
    }
    const cmdHits = [];
    quickCommands().forEach((c, idx) => {
      const m = fuzzyMatch(query, c.label.toLowerCase());
      if (m) { cmdHits.push({ c, score: m.score, pos: m.positions, idx }); return; }
      const km = fuzzyMatch(query, c.keywords);
      if (km) cmdHits.push({ c, score: km.score - 20000, pos: null, idx });
    });
    cmdHits.sort((a, b) => b.score - a.score || a.idx - b.idx);
    const makers = [
      ...svcHits.map(h => () => quickServiceEntry(h.s, h.pos, h.gPos)),
      ...cmdHits.map(h => () => quickCommandEntry(h.c, h.pos)),
    ].slice(0, QUICK_MAX_RESULTS);
    for (const make of makers) addRow(make());
  }
  if (!quickRows.length) {
    const d = document.createElement("div");
    d.className = "dlEmpty";
    d.textContent = cmdMode ? "Tidak ada perintah yang cocok." : "Tidak ada layanan atau perintah yang cocok.";
    quickList.appendChild(d);
  }
  // Keep the acted-on row selected after an in-palette
  // action re-render; otherwise start on the active service
  // when it is in the list, else the first row.
  let sel = keepId
    ? quickRows.findIndex(r => (r.svc && "svc:" + r.svc.id === keepId) || (r.cmd && "cmd:" + r.cmd.id === keepId))
    : -1;
  if (sel < 0) sel = quickRows.findIndex(r => r.svc && r.svc.id === activeId);
  quickSel = Math.max(0, sel);
  paintQuickSel();
}

function paintQuickSel() {
  quickRows.forEach((r, i) => {
    const on = i === quickSel;
    r.row.classList.toggle("sel", on);
    r.row.setAttribute("aria-selected", on ? "true" : "false");
    if (on) {
      quickSearch.setAttribute("aria-activedescendant", r.row.id);
      r.row.scrollIntoView({ block: "nearest" });
    }
  });
  paintQuickFoot();
}

// Quick-action letters for the selected service row:
// P pin, D nonaktifkan/aktifkan, R muat ulang, S pendamping
// split, E kelola — the same paths as the right-click menu
// and Kelola. The letters are live ONLY while the search
// box is empty: every one of them is also an ordinary query
// character (P in "WhatsApp", E almost everywhere), so any
// scheme where a bare letter both types and acts would eat
// keystrokes unpredictably. With an empty query the panel
// is a browse list — recents first, then every service —
// so each service is reachable by arrows alone and the
// letters can be commands; the moment typing starts, the
// letters are text again and the footer stops offering
// them. R is offered only for the active service:
// reload_service in Rust reloads the active service, and
// there is no per-service reload path without new Rust.
function quickActionKeys(entry) {
  if (!entry || !entry.svc) return null;
  if (quickSearch.value.trim() !== "") return null;
  const s = entry.svc;
  const acts = [
    { key: "p", label: pinned.has(s.id) ? "lepas pin" : "pin" },
    { key: "d", label: disabled.has(s.id) ? "aktifkan" : "nonaktifkan" },
  ];
  if (s.id === activeId) acts.push({ key: "r", label: "muat ulang" });
  if (splitGateOk && !disabled.has(s.id) && s.id !== activeId && !(splitOn && s.id === companionId)) {
    acts.push({ key: "s", label: "pendamping split" });
  }
  acts.push({ key: "e", label: "kelola" });
  return acts;
}

function paintQuickFoot() {
  const acts = quickActionKeys(quickRows[quickSel]);
  if (!acts) { quickActs.hidden = true; quickActs.textContent = ""; return; }
  quickActs.textContent = acts.map(a => a.key.toUpperCase() + " " + a.label).join(" · ");
  quickActs.hidden = false;
}

async function runQuickAction(entry, key) {
  const s = entry.svc;
  if (key === "p") {
    togglePin(s);
    renderQuickList(quickSearch.value, "svc:" + s.id);
  } else if (key === "d") {
    await setServiceDisabled(s, !disabled.has(s.id));
    renderQuickList(quickSearch.value, "svc:" + s.id);
  } else if (key === "r") {
    invoke("reload_service").catch(() => {});
  } else if (key === "s") {
    // The right-click "Buka di panel kanan" path, verbatim.
    await closePanels();
    if (!activeId) { switchTo(s); return; }
    if (!splitOn) await enterSplit(false);
    // R36: same as the menu path — the gate can fail between
    // render and keypress; say so instead of doing nothing.
    if (!splitOn) { showToast("Tampilan split tidak tersedia di ukuran jendela ini."); return; } // the gate failed between render and keypress
    if (companionId !== s.id) await setCompanion(s);
  } else if (key === "e") {
    await closePanels();
    await openEditDialog(s);
  }
}

async function activateQuick(entry) {
  if (!entry) return;
  if (entry.cmd) { await entry.cmd.run(); return; }
  const s = entry.svc;
  await closePanels();
  // Disabled services open their menu instead, like a sidebar click.
  await switchOrOpenCtx(s);
}

quickSearch.addEventListener("input", () => renderQuickList(quickSearch.value));
quickSearch.addEventListener("keydown", (e) => {
  if (e.key === "ArrowDown") {
    e.preventDefault();
    if (quickSel < quickRows.length - 1) { quickSel++; paintQuickSel(); }
  } else if (e.key === "ArrowUp") {
    e.preventDefault();
    if (quickSel > 0) { quickSel--; paintQuickSel(); }
  } else if (e.key === "Enter") {
    e.preventDefault();
    activateQuick(quickRows[quickSel]);
  } else if (!e.ctrlKey && !e.metaKey && !e.altKey && !e.isComposing && e.key.length === 1) {
    // Quick-action letters (see quickActionKeys): keydown
    // runs before the character lands in the input, so the
    // empty-query check still sees the pre-keystroke value.
    const entry = quickRows[quickSel];
    const acts = quickActionKeys(entry);
    const key = e.key.toLowerCase();
    if (acts && acts.some(a => a.key === key)) {
      e.preventDefault();
      runQuickAction(entry, key);
    }
  }
});

window.__TAURI__.event.listen("quick-switch", () => { if (!appLocked) openQuickSwitch(); });

// Export / import the whole configuration (services, groups, pins,
// zoom, settings) as one JSON file — the same snapshot shape that
// config.json uses. Login sessions live in the per-service profile
// folders and deliberately do NOT travel with it.
el("exportBtn").addEventListener("click", exportConfig);
el("importBtn").addEventListener("click", importConfig);
// Restore the pre-import backup (T5): backupCurrentConfig
// writes sodium.preImportBackup on every confirmed import, and
// until now nothing ever read it back — the dialog's promise
// of a backup had no path to redeem it. The button lives in
// Data & Tentang and is only enabled while a backup exists.
function readPreImportBackup() {
  try {
    const b = JSON.parse(localStorage.getItem("sodium.preImportBackup") || "null");
    if (!b || typeof b !== "object" || !b.data || typeof b.data !== "object") return null;
    return b;
  } catch { return null; }
}
function paintRestoreBackupBtn() {
  const b = readPreImportBackup();
  const btn = el("restoreBackupBtn");
  btn.disabled = !b;
  btn.title = b ? "Cadangan dari " + window.SodiumI18n.formatDateTime(b.at) : t("data.noBackup");
  const note = el("restoreBackupNote");
  if (note) note.hidden = !!b;
}
function paintDataStatus(text) {
  const n = el("dataStatus"); if (!n) return;
  n.textContent = text || ""; n.hidden = !text;
}
function importSummaryText(snap, failed) {
  const report = snap._report || { rejected: 0, unknown: 0 };
  const applied = failed ? 0 : (typeof report.applied === "number" ? report.applied
    : Object.keys(snap.data).filter(k => CFG_KEYS.includes(k)).length);
  let text = t("data.importSummary", { applied, rejected: report.rejected || 0, failed: failed ? 1 : 0 });
  if (report.unknown) text += " " + t("data.unknownRemoved", { count: report.unknown });
  text += " " + t("data.autostartLockNotImported");
  if (failed) text += " " + t("data.importFailedOld");
  return text;
}
async function importImpact(snap, importedServices) {
  await refreshAliveMarkers();
  const byId = new Map(importedServices.map(x => [x.id, x]));
  let importedDisabled = new Set(), importedPinned = new Set();
  try { importedDisabled = new Set(JSON.parse(snap.data["sodium.disabled"] || "[]")); } catch {}
  try { importedPinned = new Set(JSON.parse(snap.data["sodium.pinned"] || "[]")); } catch {}
  const closing = new Set();
  for (const id of aliveIds) {
    const now = byId.get(id);
    const before = services.find(x => x.id === id);
    if (!now || (before && before.url !== now.url) || importedDisabled.has(id)) closing.add(id);
  }
  const nextMax = Number(snap.data["sodium.maxAlive"] || localStorage.getItem("sodium.maxAlive") || "1");
  if (nextMax > 0) {
    const aliveNonPinned = [...aliveIds].filter(id => !importedPinned.has(id) && !closing.has(id)).length;
    const excess = Math.max(0, aliveNonPinned - nextMax);
    const closable = aliveClosableIds().filter(id => !closing.has(id) && !importedPinned.has(id));
    for (const id of closable.slice(0, excess)) closing.add(id);
  }
  return { closeCount: closing.size };
}
function importDialogBody(snap, importedServices, impact, restore) {
  const parts = [restore ? t("data.restoreReplace") : t("data.importReplace", { count: importedServices.length })];
  if (impact.closeCount > 0) parts.push(t("data.closeImpact", { count: impact.closeCount }));
  parts.push(restore ? t("data.autostartLockUnchanged") : t("data.autostartLockNotImported"));
  parts.push(t("data.sessionUnchanged"));
  return parts.join(" ");
}
el("restoreBackupBtn").addEventListener("click", async () => {
  const b = readPreImportBackup();
  if (!b) { showToast("Belum ada cadangan impor."); return; }
  // Pemeriksaan yang sama seperti impor, sampul dulu, sebelum
  // dialog konfirmasi. Cadangan lama tanpa schemaVersion
  // diterima sebagai versi 0.
  const snap = { schemaVersion: b.schemaVersion, rev: b.rev, data: { ...b.data } };
  let importedServices;
  try { importedServices = validateImport(snap); }
  catch (err) {
    showToast(err && err.message === "schema-newer"
      ? "Cadangan ini dari versi Sodium yang lebih baru. Perbarui Sodium dulu, lalu pulihkan lagi. Konfigurasi saat ini tidak berubah."
      : "Cadangan sebelum impor tidak valid.");
    return;
  }
  const impact = await importImpact(snap, importedServices);
  openConfirm({
    title: t("data.restoreBackup"),
    body: importDialogBody(snap, importedServices, impact, true),
    okLabel: "Pulihkan",
    returnTo: settingsPanel,
    onOk: async () => {
      // Baca ulang saat Pulihkan ditekan: cadangan bisa sudah
      // diganti impor lain selagi dialog terbuka.
      const fresh = readPreImportBackup();
      if (!fresh) { paintDataStatus(t("data.noBackup")); showToast(t("data.noBackup")); return; }
      const freshSnap = { schemaVersion: fresh.schemaVersion, rev: fresh.rev, data: { ...fresh.data } };
      try { validateImport(freshSnap); }
      catch { paintDataStatus(t("data.fileUnreadable")); showToast(t("data.fileUnreadable")); return; }
      try { await applyImport(freshSnap, true); }
      catch { paintDataStatus(importSummaryText(freshSnap, true)); showToast(t("data.importFailedOld")); return; }
      await openSettings("data");
      paintDataStatus(importSummaryText(freshSnap, false));
      showToast("Cadangan sebelum impor dipulihkan.");
    },
  });
});

const EXPORT_KEYS = ["sodium.services","sodium.pinned","sodium.disabled","sodium.groups","sodium.zoom","sodium.zoomByService","sodium.maxAlive","sodium.iconSize","sodium.ytAdblock","sodium.ytAdblockInfo","sodium.inboxPinned","sodium.drawerWidth","sodium.mute","sodium.theme","sodium.customTheme","sodium.newYearStickers","sodium.quickShortcut","sodium.language"];
async function exportConfig() {
  const data = {};
  for (const k of EXPORT_KEYS) {
    const v = localStorage.getItem(k);
    if (v !== null) data[k] = v;
  }
  try {
    const done = await invoke("export_config", { data: JSON.stringify({ schemaVersion: 1, rev: cfgRev, data }) });
    if (done) { showToast("Konfigurasi diekspor."); paintDataStatus(t("data.exportWarn") + " " + t("data.exportNameWarn")); }
  } catch { paintDataStatus(t("common.failedRetry")); showToast("Gagal mengekspor konfigurasi."); }
}

// Import hardening (v0.12.0, from the external plan review):
// an imported file replaces EVERYTHING, so it is validated
// before the confirm dialog — snapshot shape, a numeric rev
// when present, and per-service: id matching ^[a-z0-9-]+$, a
// non-empty name, and an http/https URL only. Colour fields
// are coerced to safe hex values instead of rejected: they
// feed innerHTML in iconVisual, so a malformed one is a
// markup-injection hole, not a cosmetic issue (iconVisual
// also sanitises at render, as defence in depth). The file
// size is capped here and again in Rust's import_config.
const IMPORT_MAX_CHARS = 16 * 1024 * 1024;
function validateImport(snap) {
  if (!snap || typeof snap !== "object" || Array.isArray(snap)) throw new Error("shape");
  // Sampul diperiksa sebelum isi (v0.19.3). Tanpa
  // schemaVersion berarti file lama sebelum 0.19.3, diterima
  // sebagai versi 0 dengan jalur validasi yang sama. Versi 1
  // diterima. Lebih besar dari 1 berarti file dari Sodium
  // yang lebih baru, ditolak sebelum apa pun berubah. Bukan
  // angka bulat positif berarti file rusak. rev tidak
  // disentuh: ia penghitung revisi, bukan versi skema.
  if (snap.schemaVersion !== undefined) {
    if (typeof snap.schemaVersion !== "number"
        || !Number.isInteger(snap.schemaVersion)
        || snap.schemaVersion < 1) throw new Error("schema-invalid");
    if (snap.schemaVersion > 1) throw new Error("schema-newer");
  }
  if (!snap.data || typeof snap.data !== "object" || Array.isArray(snap.data)) throw new Error("data");
  const beforeData = { ...snap.data };
  // Lock asing tingkat atas berkas impor tidak pernah
  // dipercaya/dihitung terpasang; hanya sodium.lock disk.
  const hadTopLock = "sodium.lock" in snap;
  if (hadTopLock) delete snap["sodium.lock"];
  const knownKeys = new Set([...CFG_KEYS, "sodium.sidebarMode", "sodium.showNames", "sodium.dnsMode", "sodium.ytAdblockScript", "sodium.lock", "sodium.adblock", "sodium.adblockPausedUntil", "sodium.adblockInfo"]);
  let unknownCount = 0;
  for (const k of Object.keys(snap.data)) {
    if (!knownKeys.has(k)) { delete snap.data[k]; unknownCount++; }
  }
  // Rahasia tidak pernah ikut impor, walau berkas jahat membawanya.
  for (const k of ["sodium.lock", "sodium.ytAdblockScript", "sodium.dnsMode"]) {
    if (k in snap.data) { delete snap.data[k]; unknownCount++; }
  }
  if (hadTopLock) unknownCount++;
  snap._report = { rejected: unknownCount, unknown: unknownCount, themeRejected: false };
  if (snap.rev !== undefined && typeof snap.rev !== "number") throw new Error("rev");
  const raw = snap.data["sodium.services"];
  if (typeof raw !== "string") throw new Error("services");
  const list = JSON.parse(raw);
  if (!Array.isArray(list) || !list.length) throw new Error("services list");
  if (list.length > 500) throw new Error("too-many");
  const hex = /^#[0-9a-fA-F]{3,8}$/;
  for (const s of list) {
    if (!s || typeof s !== "object" || Array.isArray(s)) throw new Error("entry");
    if (typeof s.id !== "string" || !/^[a-z0-9-]+$/.test(s.id)) throw new Error("id");
    if (typeof s.name !== "string" || !s.name.trim()) throw new Error("name");
    if (typeof s.url !== "string" || !/^https?:\/\//i.test(s.url)) throw new Error("url");
    // R43: the import path used to skip the URL validator the
    // add/edit paths use — a host-less or userinfo URL slipped
    // through. And s.img rode in unchecked (a file:// or a
    // tracking pixel would load on every sidebar render).
    if (!validateServiceUrl(s.url).ok) throw new Error("url");
    // Pengakuan http adalah keputusan pengguna di mesin ini,
    // bukan data yang bisa dibawa file. Layanan http hasil
    // impor meminta konfirmasi sekali saat pertama dibuka.
    delete s.httpAck;
    delete s.adblock; // pengecualian adblock lama diabaikan
    if (s.notif !== undefined && s.notif !== "default" && s.notif !== "deny") delete s.notif;
    if (s.media !== undefined && s.media !== "default" && s.media !== "deny") delete s.media;
    if (s.img !== undefined) {
      const img = String(s.img);
      // Hanya data:image dari berkas sendiri. URL https
      // adalah piksel pelacak tiap render sidebar; favicon
      // sah diturunkan ulang dari host.
      const imgOk = img.startsWith("data:image/") && img.includes(";base64,") && img.length <= 700 * 1024;
      if (!imgOk) { delete s.img; snap._report.rejected++; }
    }
    for (const f of ["icon", "glyph", "slug", "brand"]) {
      if (s[f] !== undefined && (typeof s[f] !== "string" || s[f].length > 80)) { delete s[f]; snap._report.rejected++; }
    }
    if (s.color !== undefined && !hex.test(String(s.color))) { s.color = "#262a33"; snap._report.rejected++; }
    if (s.iconColor !== undefined && !hex.test(String(s.iconColor))) s.iconColor = "#ffffff";
  }
  // Duplicate ids inside the file are healed, not rejected
  // (v0.16.6) — the same coercive style as the colour fields
  // above: the first occurrence keeps its id, later twins are
  // minted fresh ones before the list is stored.
  healDuplicateIds(list);
  // M1 (5 Des 2026): drop any adblock script the file carries.
  // The script key is not in CFG_KEYS, so applyImport would
  // ignore it — but strip it here too, so no later code path
  // can ever pick it up from the snapshot.
  delete snap.data["sodium.ytAdblockScript"];
  // Group names are stored title-cased (v0.17.0): an old export
  // carrying lowercase names is normalised on import, in the
  // services and in the group list alike.
  for (const s of list) {
    if (s.group) s.group = normalizeGroupName(s.group);
  }
  try {
    const importedGroups = JSON.parse(snap.data["sodium.groups"] || "[]");
    if (Array.isArray(importedGroups)) {
      snap.data["sodium.groups"] = JSON.stringify(importedGroups.map(g => normalizeGroupName(g)).filter(Boolean));
    }
  } catch { /* leave the group list as the file has it */ }
  {
    const groupNames = new Set();
    for (const svc of list) if (svc.group) groupNames.add(String(svc.group).trim().toLowerCase());
    try {
      for (const g of JSON.parse(snap.data["sodium.groups"] || "[]")) {
        const n = String(g || "").trim().toLowerCase(); if (n) groupNames.add(n);
      }
    } catch { snap._report.rejected++; delete snap.data["sodium.groups"]; }
    if (groupNames.size > 100) throw new Error("too-many");
  }
  // The sanitised list is what applyImport will store.
  snap.data["sodium.services"] = JSON.stringify(list);
  // sodium.maxAlive must be one of the values the settings
  // select can hold ("0" is ∞). Anything else in the file is
  // coerced to the current value, like the colour fields
  // above: a hand-edited "abc" would otherwise become NaN on
  // its way into set_max_alive (a usize parameter) and fail
  // silently at the serde bridge — Rust would keep its old
  // limit while the UI believes the imported one applies.
  const MAX_ALIVE_VALUES = ["1", "2", "3", "5", "0"];
  if (snap.data["sodium.maxAlive"] !== undefined
      && !MAX_ALIVE_VALUES.includes(String(snap.data["sodium.maxAlive"]))) {
    const curMax = localStorage.getItem("sodium.maxAlive");
    snap.data["sodium.maxAlive"] = MAX_ALIVE_VALUES.includes(String(curMax)) ? String(curMax) : "1";
  }
  // S1 (v0.17.2): the keys below used to ride the import
  // unvalidated. A wild zoom ("abc" or 999) failed serde in
  // Rust and the service could not be opened at all; wild
  // pinned/disabled/split values could do the same elsewhere.
  // Coercive style, like the colour and maxAlive fields above:
  // drop what cannot be trusted, keep the rest.
  const serviceIds = new Set(list.map(s => s.id));
  try {
    const rawZoom = snap.data["sodium.zoomByService"];
    if (rawZoom !== undefined) {
      const parsedZoom = JSON.parse(rawZoom);
      if (!parsedZoom || typeof parsedZoom !== "object" || Array.isArray(parsedZoom)) {
        delete snap.data["sodium.zoomByService"];
      } else {
        const cleanZoom = {};
        for (const [id, v] of Object.entries(parsedZoom)) {
          if (serviceIds.has(id) && typeof v === "number" && ZOOM_STEPS.includes(v)) cleanZoom[id] = v;
        }
        snap.data["sodium.zoomByService"] = JSON.stringify(cleanZoom);
      }
    }
  } catch { delete snap.data["sodium.zoomByService"]; }
  for (const key of ["sodium.pinned", "sodium.disabled"]) {
    try {
      const rawIds = snap.data[key];
      if (rawIds !== undefined) {
        const parsed = JSON.parse(rawIds);
        snap.data[key] = JSON.stringify(
          Array.isArray(parsed) ? [...new Set(parsed.filter(x => typeof x === "string" && serviceIds.has(x)))] : []);
      }
    } catch { snap.data[key] = "[]"; }
  }
  // The pinned notification panel (v0.19.0): only the exact
  // value "1" pins; anything else in the file is dropped, so
  // a hand-edited value can never pin by accident.
  if (snap.data["sodium.inboxPinned"] !== undefined
      && snap.data["sodium.inboxPinned"] !== "1") {
    delete snap.data["sodium.inboxPinned"];
  }
  // Lebar panel bersama: nilai rusak dibuang (jatuh bawaan
  // 360), nilai sah dijepit 280 sampai 360.
  if (snap.data["sodium.drawerWidth"] !== undefined) {
    const dw = parseFloat(snap.data["sodium.drawerWidth"]);
    if (Number.isFinite(dw)) snap.data["sodium.drawerWidth"] = String(normalizeDrawerWidth(dw));
    else delete snap.data["sodium.drawerWidth"];
  }
  const splitR = parseFloat(snap.data["sodium.splitRatio"]);
  if (snap.data["sodium.splitRatio"] !== undefined && !(Number.isFinite(splitR) && splitR > 0 && splitR < 1)) {
    delete snap.data["sodium.splitRatio"];
  }
  if (snap.data["sodium.splitCompanion"] !== undefined) {
    // R38: the companion must exist, not be disabled, and not be
    // the imported last-active service — otherwise it is dropped
    // here instead of being cleaned up at the next split entry.
    const comp = String(snap.data["sodium.splitCompanion"]);
    let compBad = !list.some(s => s.id === comp);
    if (!compBad) {
      try {
        const dis = JSON.parse(snap.data["sodium.disabled"] || "[]");
        if (Array.isArray(dis) && dis.includes(comp)) compBad = true;
      } catch { /* treated as not disabled */ }
      if (String(snap.data["sodium.lastActive"] || "") === comp) compBad = true;
    }
    if (compBad) delete snap.data["sodium.splitCompanion"];
  }
  // S29 (v0.17.2): the global zoom and icon size also ride the
  // import unvalidated — a wild zoom ("999") breaks every
  // service view, a wild icon size blows up the sidebar.
  if (snap.data["sodium.zoom"] !== undefined) {
    const z = parseFloat(snap.data["sodium.zoom"]);
    if (!ZOOM_STEPS.includes(z)) delete snap.data["sodium.zoom"];
  }
  if (snap.data["sodium.iconSize"] !== undefined) {
    const iz = parseInt(snap.data["sodium.iconSize"], 10);
    if (![32, 40, 48, 56].includes(iz)) delete snap.data["sodium.iconSize"];
  }
  if (snap.data["sodium.quickShortcut"] !== undefined) {
    const qs = normalizeQuickShortcut(String(snap.data["sodium.quickShortcut"]));
    if (qs) snap.data["sodium.quickShortcut"] = qs;
    else delete snap.data["sodium.quickShortcut"];
  }
  // Impor lama boleh membawa kunci mode sidebar: diabaikan,
  // bukan ditolak. Pengguna Lengkap dapat catatan sekali.
  if (snap.data["sodium.sidebarMode"] === "lengkap" || snap.data["sodium.showNames"] === "1") {
    localStorage.setItem("sodium.sidebarMigrateNote", "1");
  }
  delete snap.data["sodium.sidebarMode"];
  delete snap.data["sodium.showNames"];
  if (snap.data["sodium.customTheme"] !== undefined) {
    try {
      const ct = validateCustomTheme(JSON.parse(snap.data["sodium.customTheme"]));
      delete ct.warnings;
      snap.data["sodium.customTheme"] = JSON.stringify(ct);
    } catch { delete snap.data["sodium.customTheme"]; }
  }
  if (snap.data["sodium.newYearStickers"] !== undefined
      && !["0", "1"].includes(snap.data["sodium.newYearStickers"])) {
    delete snap.data["sodium.newYearStickers"];
  }
  if (snap.data["sodium.theme"] !== undefined) {
    const tv = snap.data["sodium.theme"];
    if (!THEMES.includes(tv) && !(tv === "custom" && snap.data["sodium.customTheme"])) delete snap.data["sodium.theme"];
  }
  // S5 (v0.17.2): lock settings never ride an import — the
  // user's own lock stays exactly as it is. Overwrite with
  // the current values (or drop the keys when no lock is set,
  // so applyImport leaves them untouched either way).
  for (const k of ["sodium.lockTrigger", "sodium.lockAuto"]) {
    const cur = localStorage.getItem(k);
    if (cur === null) delete snap.data[k];
    else snap.data[k] = cur;
  }
  // Download history rides the import (T8): an imported entry
  // can point open_file / run_installer at any local file, so
  // entries must be well-shaped and their source must be one
  // the file itself knows — a service it carries, the updater,
  // or blank. Anything else is dropped, never rejected whole:
  // the coercive style of the colour and maxAlive fields above.
  // (Path existence cannot be checked here — that is the
  // session gate at open/install time.)
  const DL_STATUSES = ["completed", "failed", "cancelled"];
  try {
    const rawDl = snap.data["sodium.downloads"];
    if (rawDl !== undefined) {
      const parsedDl = JSON.parse(rawDl);
      if (!Array.isArray(parsedDl)) {
        snap.data["sodium.downloads"] = "[]";
      } else {
        const knownSources = new Set(list.map(s => s.id));
        knownSources.add("sodium-update");
        knownSources.add("");
        const cleanDl = parsedDl.filter(d => {
          if (!d || typeof d !== "object" || Array.isArray(d)) return false;
          if (typeof d.name !== "string" || typeof d.path !== "string") return false;
          if (typeof d.time !== "number") return false;
          if (d.status !== undefined && !DL_STATUSES.includes(d.status)) return false;
          if (d.source !== undefined && !knownSources.has(String(d.source))) return false;
          return true;
        });
        // R38: the download history is capped at 50 like the live
        // store (saveDownloads) — an import must not grow it
        // without bound.
        snap.data["sodium.downloads"] = JSON.stringify(cleanDl.slice(0, 50));
      }
    }
  } catch { snap.data["sodium.downloads"] = "[]"; }
  // R44: a hand-edited version newer than the bundled script
  // freezes adblock updates forever (nothing is ever "newer"),
  // and a lastCheck in the future skips the 24h check — drop
  // the whole record so the next check starts from the bundle.
  if (snap.data["sodium.ytAdblockInfo"] !== undefined) {
    try {
      const info = JSON.parse(snap.data["sodium.ytAdblockInfo"]);
      const verOk = info && typeof info.version === "string"
        && /^\d+\.\d+\.\d+$/.test(info.version)
        && !versionNewer(info.version, ADBLOCK_BUNDLED_VERSION);
      const checkOk = !info || typeof info.lastCheck !== "number" || info.lastCheck <= Date.now();
      if (!verOk || !checkOk) delete snap.data["sodium.ytAdblockInfo"];
    } catch { delete snap.data["sodium.ytAdblockInfo"]; }
  }
  // Pilihan Cloudflare dicabut: kunci DNS lama dari impor
  // dibuang, resolver selalu mengikuti sistem.
  delete snap.data["sodium.dnsMode"];
  // Kunci adblock penuh lama diabaikan: tidak error, tidak
  // diterapkan, tidak ditulis lagi. Berkas impor lama tetap sah.
  delete snap.data["sodium.adblock"];
  delete snap.data["sodium.adblockPausedUntil"];
  delete snap.data["sodium.adblockInfo"];
  if (snap.data["sodium.mute"] !== undefined) {
    try {
      const mute = JSON.parse(snap.data["sodium.mute"]);
      const daysOk = ["everyday","weekdays","weekend","custom"].includes(mute && mute.schedDays);
      const timeOk = v => typeof v === "string" && /^\d{2}:\d{2}$/.test(v);
      if (!mute || typeof mute !== "object" || Array.isArray(mute) || !daysOk || !timeOk(mute.schedStart) || !timeOk(mute.schedEnd)) throw new Error("mute");
    } catch { delete snap.data["sodium.mute"]; }
  }
  for (const k of ["sodium.splitOn", "sodium.onboarded", "sodium.ytAdblock"]) {
    if (snap.data[k] !== undefined && !["0","1"].includes(String(snap.data[k]))) { delete snap.data[k]; }
  }
  if (snap.data["sodium.lastActive"] !== undefined && !serviceIds.has(String(snap.data["sodium.lastActive"]))) {
    delete snap.data["sodium.lastActive"];
  }
  if (snap.data["sodium.customTheme"] === undefined && beforeData["sodium.customTheme"] !== undefined) {
    snap._report.themeRejected = true;
  }
  // Isian pilihan yang dibuang/dikoersi di atas dihitung dari
  // selisih data, di luar inti layanan/kelompok dan kunci yang
  // sengaja ditimpa nilai saat ini.
  for (const k of Object.keys(beforeData)) {
    if (["sodium.services","sodium.groups","sodium.language","sodium.lockAuto","sodium.lockTrigger","sodium.lock","sodium.ytAdblockScript","sodium.dnsMode"].includes(k)) continue;
    if (beforeData[k] !== snap.data[k] && knownKeys.has(k)) snap._report.rejected++;
  }
  // Bahasa (v0.23.0): nilai sah auto/id/en dipertahankan, nilai
  // rusak jatuh Indonesia, file lama tanpa bahasa adalah config
  // lama berisi data jadi dimigrasi Indonesia eksplisit. Impor
  // tidak pernah gagal karena bahasa.
  snap.data["sodium.language"] =
    window.SodiumI18n.normalizePref(snap.data["sodium.language"], true);
  // Diterapkan = kunci CFG yang dibawa berkas dan lolos.
  // Kunci kunci ditimpa nilai kini, bahasa suntikan migrasi
  // tidak dihitung.
  snap._report.applied = Object.keys(snap.data).filter(k =>
    CFG_KEYS.includes(k) && k in beforeData
    && k !== "sodium.lockAuto" && k !== "sodium.lockTrigger").length;
  return list;
}

// Snapshot of the configuration as it is right now, kept in
// localStorage (deliberately NOT a CFG_KEYS entry: it must
// not ride exports or the config.json mirror). Overwritten
// by every import; the recovery path if an import goes wrong.
function backupCurrentConfig() {
  const data = {};
  for (const k of CFG_KEYS) {
    const v = localStorage.getItem(k);
    if (v !== null) data[k] = v;
  }
  try {
    localStorage.setItem("sodium.preImportBackup", JSON.stringify({ schemaVersion: 1, rev: cfgRev, data, at: Date.now() }));
    return true;
  } catch {
    // R35: the caller now knows the backup failed, so the
    // dialog's promise ("a backup is saved first") is corrected
    // instead of failing silently. The import itself still
    // proceeds — it validates first.
    return false;
  }
}

async function importConfig() {
  let text;
  try { text = await invoke("import_config"); }
  catch { paintDataStatus(t("data.fileUnreadable")); showToast(t("data.fileUnreadable")); return; }
  if (!text) return; // dialog cancelled
  if (new Blob([text]).size > 16 * 1024 * 1024 || text.length > IMPORT_MAX_CHARS) { paintDataStatus(t("data.fileTooLarge")); showToast(t("data.fileTooLarge")); return; }
  let snap;
  let importedServices;
  try {
    snap = JSON.parse(text);
    importedServices = validateImport(snap);
  } catch (err) {
    // Penolakan sampul terjadi sebelum dialog konfirmasi dan
    // sebelum cadangan pra-impor ditulis, jadi tidak ada yang
    // berubah.
    const msg = err && err.message === "schema-newer"
      ? "File ini dari versi Sodium yang lebih baru. Perbarui Sodium dulu, lalu impor lagi. Konfigurasi saat ini tidak berubah."
      : err && err.message === "too-many" ? t("data.tooMany")
      : err && err.message === "url" ? t("data.addressRejected")
      : t("data.fileUnreadable");
    paintDataStatus(msg); showToast(msg);
    return;
  }

  const impact = await importImpact(snap, importedServices);
  openConfirm({
    title: t("data.import"),
    body: importDialogBody(snap, importedServices, impact, false),
    okLabel: "Impor",
    returnTo: settingsPanel,
    onOk: async () => {
      if (!backupCurrentConfig()) {
        // Tanpa cadangan tidak ada jalan pulang: berhenti.
        paintDataStatus(t("data.backupFailedStopped"));
        showToast(t("data.backupFailedStopped"));
        return;
      }
      try {
        await applyImport(snap);
        await openSettings("data");
        paintDataStatus(importSummaryText(snap, false));
      } catch {
        await openSettings("data");
        paintDataStatus(importSummaryText(snap, true));
        showToast(t("data.importFailedOld"));
      }
    },
  });
}

async function applyImport(snap, fullReplace) {
  const oldUrls = new Map(services.map(s => [s.id, s.url]));
  const oldPinned = new Set(pinned);
  // Snapshot the current configuration before touching it
  // (T5): if anything fails mid-way, the stored config rolls
  // back to this snapshot instead of ending up half-old,
  // half-new — and the in-memory state is reloaded from it.
  const prevSnap = snapshotConfigData();
  const restorePrevConfig = () => restoreConfigSnapshot(prevSnap.data, prevSnap.rev);
  applyingConfig = true;
  try {
    for (const k of CFG_KEYS) {
      if (k in snap.data) localStorage.setItem(k, snap.data[k]);
      // Berkas ekspor tidak membawa semua CFG: kunci yang
      // tidak ada tetap, bukan dihapus. Pulihkan cadangan
      // salinan penuh, di sana tidak ada berarti dulu tidak ada.
      else if (fullReplace) localStorage.removeItem(k);
    }
    if (typeof snap.rev === "number") cfgRev = snap.rev;
    localStorage.setItem("sodium.cfgRev", String(cfgRev));
    applyingConfig = false;
    scheduleConfigSave();
    await reloadImportedState(oldUrls, oldPinned);
  } catch (err) {
    applyingConfig = false;
    // Roll the stored configuration back, re-mirror it, and
    // reload the in-memory state from it — the app ends up on
    // the old configuration, not a half-applied mix. Webviews
    // the failed run already closed stay closed (their
    // sessions survive in the profile folders; re-clicking the
    // service recreates them).
    restorePrevConfig();
    scheduleConfigSave();
    try { await reloadImportedState(oldUrls, oldPinned); } catch {}
    throw err;
  }
  showToast("Konfigurasi diimpor.");
}

// Snapshot / restore of the stored configuration (T5): the
// rollback pair for applyImport. Kept as named helpers so the
// logic is testable on its own (see /tmp/test-audit-01700.js).
function snapshotConfigData() {
  const data = {};
  for (const k of CFG_KEYS) {
    const v = localStorage.getItem(k);
    if (v !== null) data[k] = v;
  }
  return { data, rev: cfgRev };
}
function restoreConfigSnapshot(prevData, prevRev) {
  for (const k of CFG_KEYS) {
    try {
      if (k in prevData) localStorage.setItem(k, prevData[k]);
      else localStorage.removeItem(k);
    } catch {}
  }
  cfgRev = prevRev;
  try { localStorage.setItem("sodium.cfgRev", String(cfgRev)); } catch {}
}

// Reload the in-memory state from localStorage after an import
// (or after a rollback): services, pins, groups, prefs, and the
// Rust-side settings. Split out of applyImport so a failed
// import can run it a second time against the restored config.
async function reloadImportedState(oldUrls, oldPinned) {
  services = store.load();
  if (healDuplicateIds(services) > 0) store.save(services);
  pinned = store.pinned();
  disabled = store.disabled();
  loadGroups();
  reloadSplitPrefs();
  applyDrawerWidthPref();
  migrateSidebarKeys();
  iconSize = parseInt(localStorage.getItem("sodium.iconSize") || "48", 10) || 48;
  applyIconSize();
  customTheme = loadStoredCustomTheme();
  previewCustomTheme = null;
  theme = localStorage.getItem("sodium.theme") || "obsidian";
  if (!THEMES.includes(theme) && !(theme === "custom" && customTheme)) theme = "obsidian";
  themeStickers = localStorage.getItem("sodium.newYearStickers") !== "0";
  applyTheme();
  try { zoomByService = JSON.parse(localStorage.getItem("sodium.zoomByService") || "{}"); } catch { zoomByService = {}; }
  try { downloads = JSON.parse(localStorage.getItem("sodium.downloads") || "[]"); } catch { downloads = []; }
  renderDlBtn();
  paintSidebarMigrateNote();
  el("themeSel").value = theme;
  el("maxAlive").value = localStorage.getItem("sodium.maxAlive") || "1";

  // Push the restored settings into Rust. The maxAlive value
  // goes through parseInt with a hard fallback so a corrupt
  // stored string can never reach set_max_alive as NaN.
  const importedMax = parseInt(localStorage.getItem("sodium.maxAlive") || "1", 10);
  invoke("set_max_alive", { max: Number.isNaN(importedMax) ? 1 : importedMax });
  // Impor di tengah pending: combo impor B diantre,
  // variabel/label tetap combo pending A sampai drain
  // menjalankan B dengan prevCombo A yang benar.
  const prevInvalidFlag = quickShortcutConfigInvalid;
  const importedCombo = storedQuickShortcut();
  const importedInvalid = quickShortcutConfigInvalid;
  if (quickShortcutBusy()) {
    quickShortcutConfigInvalid = prevInvalidFlag;
    if (importedInvalid) queueQuickShortcutApply(importedCombo, true, true, quickShortcutReserved(importedCombo) || "hotkey.fromConfigFailed");
    else applyQuickShortcut(importedCombo, { fromConfig: true });
    paintQuickShortcut();
  } else {
    if (!quickShortcutConfigInvalid) {
      quickShortcut = importedCombo;
      paintQuickShortcut();
      applyQuickShortcut(quickShortcut, { fromConfig: true });
    } else {
      // Impor invalid: combo lama wajib dilepas di Rust,
      // bukan hanya label failed di atas combo lama hidup.
      applyQuickShortcut(importedCombo, { fromConfig: true, invalid: true });
    }
  }
  resyncMute();
  resyncLanguage(true);
  ytAdblockEnabled = localStorage.getItem("sodium.ytAdblock") !== "0";
  await invokeWithTimeout(pushAdblockToRust(), 2500, null, () => startupLog("yt_script_push_late_done"));
  startupLog("yt_script_push_done_or_timeout", performance.now() - initStarted);
  repaintLanguageChrome();
  for (const id of pinned) invoke("set_pinned", { id, pinned: true });
  for (const s of services) { pushNotifPolicy(s); pushMediaPolicy(s); }
  for (const id of oldPinned) {
    if (!pinned.has(id)) invoke("set_pinned", { id, pinned: false });
  }

  // Webviews of services that vanished or changed URL must stop;
  // close_webview keeps their profile folders (sessions survive).
  let activeGone = false;
  for (const [id, url] of oldUrls) {
    const now = services.find(s => s.id === id);
    if (!now || now.url !== url) {
      await invoke("close_webview", { id });
      if (activeId === id) activeGone = true;
    }
  }
  if (activeId && !services.some(s => s.id === activeId)) activeGone = true;
  if (activeGone) {
    activeId = null;
    el("activeName").textContent = "Sodium Dev";
    el("welcome").style.display = "";
    showZoom();
  }
  // Split view follows the imported snapshot: a companion that
  // no longer exists (or is now the main service) is cleared,
  // and losing the main service collapses split.
  if (companionId && (!services.some(s => s.id === companionId) || companionId === activeId)) {
    companionId = null;
    splitPicking = false;
    saveSplitPrefs();
    await invoke("split_set_companion", { id: null, url: null, httpAck: false }).catch(() => layoutTimeoutToast());
  }
  if (activeGone && splitOn) await exitSplit();
  // A service the import disabled must not stay alive behind
  // its parked icon (v0.19.0): close its webview (profile
  // kept), clear crash state, and hand the screen back to the
  // welcome view if it was the active one.
  for (const s of services) {
    if (!disabled.has(s.id)) continue;
    crashedServices.delete(s.id);
    await invoke("close_webview", { id: s.id }).catch(() => {});
    if (activeId === s.id) {
      activeId = null;
      el("activeName").textContent = "Sodium Dev";
      el("welcome").style.display = "";
      showZoom();
      if (splitOn) await exitSplit();
    }
    if (companionId === s.id) {
      companionId = null;
      splitPicking = false;
      saveSplitPrefs();
      await invoke("split_set_companion", { id: null, url: null, httpAck: false }).catch(() => layoutTimeoutToast());
    }
  }
  layoutSplitChrome();

  render();
  renderManage();
  // The pinned notification panel follows the imported
  // preference (v0.19.0); a modal still up keeps it suspended
  // until it closes.
  await applyInboxPinnedPref();
}

// Keyboard: Escape closes the link popup or any open panel;
// Ctrl/Cmd + 1..9 switches services; Alt+Space opens the quick
// switcher (fallback for when focus sits in this UI webview —
// inside a service webview the Rust global shortcut covers it).
window.addEventListener("keydown", async (e) => {
  // App lock (v0.15.0): every UI-side shortcut fallback below
  // is dead while locked; the lock screen's own PIN field has
  // its own key handler and is unaffected.
  if (appLocked) return;
  if (quickShortcut !== "off" && comboFromKeyEvent(e) === quickShortcut) {
    e.preventDefault();
    openQuickSwitch();
    return;
  }
  if (e.key === "Escape") {
    // Replace-picking has its own Esc: back to the companion
    // that is parked behind the picker (v0.9.1).
    if (!el("inboxPeek").hidden) { closeInboxPeek(true); return; }
    if (splitPicking) { await cancelSplitPick(); return; }
    if (!groupMenu.hidden) { hideGroupMenu(); return; }
    if (!inboxMenu.hidden) { hideInboxMenu(); return; }
    if (!dlMenu.hidden) { hideDlMenu(); return; }
    if (linkPopupOpen) { await closeLinkPopup(); return; }
    if (!settingsPanel.hidden && !el("themePreviewBox").hidden) { el("themePreviewCancel").click(); return; }
    if (!settingsPanel.hidden && settingsSearchQuery) {
      settingsSearchQuery = ""; paintSettingsSearch(); el("settingsSearch").focus(); return;
    }
    const open = allPanels.find(p => !p.hidden);
    // Modal gagal buka/tutup: panel hidden tetapi pane
    // masih parkir. Esc adalah coba lagi unpark, bukan
    // perintah drawer di geometri parkir.
    if (!open && modalOpen) { await closePanels(); return; }
    if (open) {
      // Same implicit-dismiss guards as the outside-click path:
      // Escape on the discard confirmation cancels back to the
      // edit dialog; Escape on a dirty edit draft asks first.
      if (open === confirmPanel && (confirmReturnTo || confirmCancelAction)) { await cancelConfirm(); return; }
      if (open === editPanel && editIsDirty()) { confirmDiscardEdit(); return; }
      // R34: Escape on a typed group name asks first, like edit.
      if (open === groupNamePanel && groupNameIsDirty()) { askDiscardGroupName(); return; }
      if (open === settingsPanel && settingsReturnEditId) { await closeSettingsOrReturn(); return; }
      if (open === quickPanel) { await dismissQuickSwitch(); return; }
      await closePanels();
      return;
    }
    // No modal: Escape is an outside press for the drawer
    // (v0.19.0) — downloads over the pin fall back to the
    // pinned notifications, a temporary drawer closes, and
    // the pinned panel itself ignores Escape.
    if (drawerState !== "closed") {
      if (drawerState === "downloadsOverPin") { showDrawer("inboxPinned", { noAnim: true }); return; }
      if (inboxPinnedPref) { inboxPinnedPref = false; saveInboxPinnedPref(); }
      closeDrawer();
      return;
    }
  }
  if ((e.ctrlKey || e.metaKey) && /^[1-9]$/.test(e.key)) {
    // Ctrl+1..9 follows the main rail (v0.19.0): parked
    // disabled services are not on it, so they hold no number.
    const s = mainRailServices()[Number(e.key) - 1];
    if (s) switchOrOpenCtx(s);
  }
  // Ctrl+, opens Settings (v0.12.0) — same fallback role as
  // Alt+Space above: inside a service webview the Rust global
  // shortcut ("shortcut-settings") covers it instead.
  if ((e.ctrlKey || e.metaKey) && e.key === ",") {
    e.preventDefault();
    openSettings();
  }
});

// Zoom for the service view (browser-style page zoom), remembered PER
// SERVICE: WhatsApp can sit at 125% while Gmail stays at 100%. The old
// single "sodium.zoom" value remains as the default for services that
// have never been adjusted individually.
const ZOOM_STEPS = [0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];
function getDefaultZoom() { return parseFloat(localStorage.getItem("sodium.zoom") || "1") || 1; }
let zoomByService = {};
try { zoomByService = JSON.parse(localStorage.getItem("sodium.zoomByService") || "{}"); } catch { zoomByService = {}; }
function zoomFor(id) { return (id && zoomByService[id]) || getDefaultZoom(); }
function zoomIdxFor(id) {
  const i = ZOOM_STEPS.indexOf(zoomFor(id));
  return i < 0 ? ZOOM_STEPS.indexOf(1.0) : i;
}
function showZoom() { el("zoomLabel").textContent = Math.round(zoomFor(activeId) * 100) + "%"; }
async function setZoomIdx(idx) {
  const scale = ZOOM_STEPS[idx];
  if (activeId) {
    zoomByService[activeId] = scale;
    localStorage.setItem("sodium.zoomByService", JSON.stringify(zoomByService)); scheduleConfigSave();
    await invoke("set_service_zoom", { id: activeId, scale });
  } else {
    // No service open: the buttons adjust the default for new services.
    localStorage.setItem("sodium.zoom", String(scale)); scheduleConfigSave();
  }
  showZoom();
}
el("zoomIn").addEventListener("click", () => { const i = zoomIdxFor(activeId); if (i < ZOOM_STEPS.length - 1) setZoomIdx(i + 1); });
el("zoomOut").addEventListener("click", () => { const i = zoomIdxFor(activeId); if (i > 0) setZoomIdx(i - 1); });
el("zoomLabel").addEventListener("click", () => setZoomIdx(ZOOM_STEPS.indexOf(1.0)));
showZoom();

// Startup: a newer config.json (Rust side) replaces the local
// working copy first; only then are settings pushed to Rust and
// the last session restored.
init();
// Boot-restore note (S18, v0.17.2): when the last service
// cannot be restored, say why instead of showing a bare
// welcome screen. Pure, so the logic test can cover it.
function bootRestoreNote(last, isDisabled) {
  if (!last) return "Layanan terakhir sudah tidak ada — pilih layanan di sidebar.";
  if (isDisabled) return "Layanan terakhir (" + last.name + ") nonaktif dan ada di tombol layanan nonaktif di bawah sidebar.";
  return "";
}

async function init() {
  // Inert sebelum render pertama: render tetap jalan dan
  // sidebar tampil, klik/fokus menunggu gerbang PIN.
  setShellInert(true);
  el("bootGateRetry").addEventListener("click", () => { initLockGate(); });
  const initStarted = performance.now();
  startupLog("ui_init_enter", initStarted);
  // Blur Glass/Graphite dan bayangan berat mati sampai
  // shell sempat paint dan merespons; pulih otomatis.
  setTimeout(() => {
    document.body.classList.remove("startupLite");
    startupLog("shell_lite_off", performance.now() - initStarted);
  }, 1200);
  // Sidebar dari localStorage tampil sebelum await Rust apa pun.
  // Thread utama Rust yang macet tidak boleh meninggalkan
  // sidebar kosong; config yang lebih baru me-render ulang.
  const renderStarted = performance.now();
  try {
    render(); renderDlBtn();
    startupLog("render_first", performance.now() - renderStarted);
    requestAnimationFrame(() => requestAnimationFrame(() => {
      startupLog("shell_responsive", performance.now() - initStarted);
    }));
  } catch { startupLog("render_first_failed"); }
  const configStarted = performance.now();
  const configApplied = await applyConfigFromRust();
  startupLog("config_apply_done", performance.now() - configStarted);
  resyncLanguage(configApplied || window.SodiumI18n.hadExistingData);
  try { render(); renderDlBtn(); startupLog("render_after_config"); } catch {}

  // Split gate, asked once up front; Rust recomputes it on
  // resize / move / scale changes and reports flips as
  // "split-gate" events.
  startupLog("split_gate_enter");
  splitGateOk = await invokeWithTimeout(invoke("split_gate"), 1500, false, late => {
    splitGateOk = !!late;
    refreshSplitBtn();
    startupLog("split_gate_late_done");
  });
  startupLog("split_gate_done_or_timeout", performance.now() - initStarted);
  refreshSplitBtn();

  // YouTube script state goes to Rust before any service webview is
  // created below: the script and the switch only apply at
  // webview-creation time.
  ytAdblockEnabled = localStorage.getItem("sodium.ytAdblock") !== "0";
  await invokeWithTimeout(pushAdblockToRust(), 2500, null, () => startupLog("yt_script_push_late_done"));
  startupLog("yt_script_push_done_or_timeout", performance.now() - initStarted);

  // "Hidup bareng" setting: how many non-pinned services may stay
  // alive. Stored locally, pushed to Rust on startup and on change.
  const maxAliveSel = el("maxAlive");
  const savedMax = localStorage.getItem("sodium.maxAlive") || "1";
  maxAliveSel.value = savedMax;
  const savedMaxParsed = parseInt(savedMax, 10);
  invoke("set_max_alive", { max: Number.isNaN(savedMaxParsed) ? 1 : savedMaxParsed });
  let appliedMaxAlive = savedMax;
  function maxAliveCloseCount(nextN) {
    if (nextN === 0) return 0;
    const aliveNonPinned = [...aliveIds].filter(id => !pinned.has(id)).length;
    return Math.max(0, Math.min(aliveClosableIds().length, aliveNonPinned - nextN));
  }
  async function applyMaxAlive(next, nextN) {
    appliedMaxAlive = next;
    localStorage.setItem("sodium.maxAlive", next); scheduleConfigSave();
    invoke("set_max_alive", { max: nextN });
    await refreshAliveMarkers(); paintPerfStatus();
  }
  maxAliveSel.addEventListener("change", async () => {
    const next = maxAliveSel.value;
    const nextN = Number(next);
    const prevN = Number(appliedMaxAlive);
    const lowering = nextN !== 0 && (prevN === 0 || nextN < prevN);
    if (lowering) {
      await refreshAliveMarkers();
      const count = maxAliveCloseCount(nextN);
      if (count > 0) {
        maxAliveSel.value = appliedMaxAlive; paintPerfStatus();
        openConfirm({
          title: t("keepAwake.lower"),
          body: t("keepAwake.confirmBody", { count }),
          okLabel: t("keepAwake.lower"),
          returnTo: settingsPanel,
          onOk: async () => {
            await refreshAliveMarkers();
            maxAliveSel.value = next;
            await applyMaxAlive(next, nextN);
            await openSettings("performa");
          },
          onCancel: () => { maxAliveSel.value = appliedMaxAlive; paintPerfStatus(); },
        });
        return;
      }
    }
    await applyMaxAlive(next, nextN);
  });
  // Pintasan ganti cepat: dorong kombinasi tersimpan ke Rust
  // supaya pendaftaran yang bentrok aplikasi lain dilaporkan,
  // bukan diam. Kegagalan tidak mengubah kombinasi tersimpan.
  paintQuickShortcut();
  // Rust sumber kebenaran combo startup (config B vs
  // lokal A, off/reserved/unreadable): sinkronkan
  // variabel+lokal+label dari Rust, baru buktikan apply.
  const startupSeq = quickShortcutSeq;
  const startupTouched = quickShortcutUserTouched;
  invoke("quick_shortcut_state").then(state => {
    // Balapan startup async: pengguna sudah mengganti/
    // apply combo selagi state Rust terbang, hasil lama
    // tidak menimpa variabel/lokal/label pengguna.
    if (quickShortcutSeq !== startupSeq || quickShortcutUserTouched !== startupTouched || quickShortcutBusy()) {
      startupLog("quick_shortcut_state_stale");
      return;
    }
    if (state && typeof state.combo === "string") {
      const clean = normalizeQuickShortcut(state.combo);
      const display = typeof state.display === "string" && state.display
        ? state.display : (clean || "off");
      quickShortcutConfigInvalid = !!state.invalid || (!clean && state.combo !== "off");
      // Label reserved apa adanya; combo effective tetap
      // off di Rust dan tidak didaftarkan. Unreadable:
      // label off + failed, lokal tidak ditimpa off.
      quickShortcut = quickShortcutConfigInvalid ? display : (clean || "off");
      if (!quickShortcutConfigInvalid) {
        storeQuickShortcutLocal(quickShortcut);
      } else if (display !== "off") {
        storeQuickShortcutLocal(display);
      }
      paintQuickShortcut();
    }
    if (quickShortcutConfigInvalid) {
      quickShortcutStatus = "failed";
      quickShortcutError("hotkey.fromConfigFailed", { combo: quickShortcutLabel(quickShortcut) });
    } else if (state && ["registered", "stored"].includes(state.status)) {
      // Rust sudah membuktikan set fokus terdaftar/
      // tersimpan tray: status dipakai apa adanya,
      // startup tidak invoke swap/noop ulang.
      quickShortcutStatus = state.status;
      paintQuickShortcut();
    } else {
      applyQuickShortcut(quickShortcut, { fromConfig: true });
    }
  }).catch(() => {
    if (quickShortcutSeq !== startupSeq || quickShortcutUserTouched !== startupTouched || quickShortcutBusy()) return;
    if (!quickShortcutConfigInvalid) applyQuickShortcut(quickShortcut, { fromConfig: true });
  });
  el("quickShortcutChange").addEventListener("click", () => {
    quickShortcutCapturing = !quickShortcutCapturing;
    quickShortcutError(quickShortcutCapturing ? "hotkey.pressNewNow" : "");
  });
  el("quickShortcutReset").addEventListener("click", () => applyQuickShortcut(QUICK_SHORTCUT_DEFAULT));
  el("quickShortcutToggle").addEventListener("click", () => {
    const shownCombo = quickShortcutPendingCombo || quickShortcutInFlightCombo || quickShortcut;
    applyQuickShortcut(shownCombo === "off" ? QUICK_SHORTCUT_DEFAULT : "off");
  });

  // Restore pinned flags into the Rust side on startup
  for (const id of pinned) invoke("set_pinned", { id, pinned: true });

  // Notification and media policies go to Rust too, before any
  // service webview is created below: the permission handler on
  // each webview reads them on every request.
  for (const s of services) { pushNotifPolicy(s); pushMediaPolicy(s); }
  // Mode Senyap (v0.13.0): config.json may have replaced the
  // stored model during applyConfigFromRust, so reload it and
  // push the effective bool before any webview exists.
  resyncMute();
  render();
  renderDlBtn();

  // App lock gate (v0.15.0): if a PIN credential exists, the
  // app starts locked — lock screen up, services hidden —
  // BEFORE anything below can show content. The session
  // restore further down is deferred until the first unlock.
  await initLockGate();

  // One-time favicon fetch for services that still have no icon image
  // (new custom services fetch theirs when they are added).
  setTimeout(() => { for (const s of services) fetchFaviconFor(s); }, 2000);

  // Pinned services start hidden so their notifications work from
  // boot; the visible restore below reuses the webview if the
  // restored service is the pinned one.
  // Pinned hidden masuk antrean yang sama, tidak ditunggu di
  // sini: shell tampil dan bisa diklik lebih dulu. Layanan
  // terakhir aktif diantrekan restoreSession di bawah; bila
  // terkunci, pinned tetap jalan di latar seperti sebelumnya.
  const enqueuePinnedHidden = () => {
    for (const id of pinned) {
      const s = services.find(x => x.id === id);
      if (s && !disabled.has(id)) enqueueHidden(s);
    }
  };

  // First run: show the service picker once. Otherwise reopen the
  // service that was active when Sodium was closed, like Ferdium
  // does, instead of landing on the welcome screen. When the
  // boot gate locked the app, the whole restore is deferred and
  // runs on unlock (pinned services above still start hidden —
  // they are parked, never shown, while locked).
  const restoreSession = async () => {
    startupLog("restore_start");
    if (!localStorage.getItem("sodium.onboarded")) {
      openPicker();
    } else {
      const lastId = localStorage.getItem("sodium.lastActive");
      const last = services.find(s => s.id === lastId);
      let mainRestored = false;
      if (last && !disabled.has(last.id)) { mainRestored = await switchTo(last); }
      else if (lastId) {
        // S18 (v0.17.2): say why the welcome screen is showing
        // instead of the last service.
        el("ramNote").textContent = bootRestoreNote(last, last ? disabled.has(last.id) : false);
      }
      // Split view restore: the mode only comes back when it
      // was still ON when Sodium was closed — the
      // persisted sodium.splitOn flag (v0.15.1) decides, not
      // the mere existence of a stored companion (the choice
      // is kept across exits on purpose, so re-entering split
      // restores the same companion). enterSplit additionally
      // checks the gate right now and that the stored
      // companion is still usable next to the restored main.
      // R37: split can only come back with a main service — if
      // the main restore failed, say so instead of silently
      // leaving the flag set for next boot.
      if (localStorage.getItem("sodium.splitOn") === "1") {
        if (mainRestored) await enterSplit();
        else el("ramNote").textContent += " Tampilan split tidak dipulihkan karena layanan terakhir tidak bisa dibuka.";
      }
    }
  };
  const restoreSessionLogged = async () => {
    try { await restoreSession(); } finally { startupLog("restore_done"); }
  };
  if (appLocked) { deferredRestore = restoreSessionLogged; enqueuePinnedHidden(); }
  else if (bootGatePending) {
    // Gerbang boot gagal dan overlay coba lagi tampil:
    // status PIN belum terbukti, restore dan pinned
    // hidden tidak jalan di belakang overlay. Keduanya
    // ditahan sebagai deferred restore: retry bebas
    // menjalankannya sebelum shell bebas, retry
    // terkunci menjalankannya pada unlock pertama.
    deferredRestore = async () => { await restoreSessionLogged(); enqueuePinnedHidden(); };
  }
  else {
    // Jangan tunggu antrean selesai: shell, sidebar, panel, dan
    // title bar harus responsif sementara layanan memuat.
    const restoring = restoreSessionLogged();
    enqueuePinnedHidden();
    restoring.catch(() => {});
  }
  // A pinned notification panel reopens now (v0.19.0): config
  // is loaded and the last session restored, so it never
  // flashes over the welcome screen or steals focus. Behind
  // the lock or the first-run picker it stays suspended and
  // returns when they close.
  drawerBootReady = true;
  setTimeout(() => { applyInboxPinnedPref().catch(() => {}); }, 600);
  scheduleAutoUpdateChecks();
  scheduleYtAdblockCheck();
  applyIconSize();
  refreshAliveMarkers();
}

async function applyConfigFromRust() {
  try {
    // load_config settles fast with null when config.json does
    // not exist yet (first run: the local snapshot then seeds
    // it via scheduleConfigSave) — but a null produced by the
    // race timer while the invoke is STILL in flight means
    // Rust is merely slow, and the on-disk config may be newer
    // than the local snapshot: pushing the snapshot in that
    // case (the old behaviour) could roll the user's settings
    // back. A settled flag tells the two nulls apart; a slow
    // load gets one longer chance, and if it still has not
    // answered, this cycle applies nothing and saves nothing.
    let loadSettled = false;
    const loadP = invoke("load_config").then(v => { loadSettled = true; return v; });
    let text = await Promise.race([
      loadP,
      new Promise(r => setTimeout(() => r(null), 800)),
    ]);
    if (!loadSettled) {
      text = await Promise.race([
        loadP,
        new Promise(r => setTimeout(() => r(null), 2500)),
      ]);
      if (!loadSettled) return;
    }
    if (!text) { scheduleConfigSave(); return; }
    const snap = JSON.parse(text);
    if (!snap || !snap.data || typeof snap.data !== "object" || Array.isArray(snap.data) || !(snap.rev > cfgRev)) return false;
    const localServicesRaw = localStorage.getItem("sodium.services");
    const localServices = healthyServicesRaw(localServicesRaw);
    applyingConfig = true;
    for (const k of CFG_KEYS) {
      // Snapshot parsial tidak menghapus kunci yang absen.
      if (!(k in snap.data) || typeof snap.data[k] !== "string") continue;
      if (k === "sodium.services") {
        const incoming = healthyServicesRaw(snap.data[k]);
        if (!incoming) continue;
        // Daftar sehat lokal tidak ditimpa [] tanpa bukti
        // eksplisit penghapusan semua layanan.
        if (incoming.length === 0 && localServices && localServices.length > 0) continue;
      }
      localStorage.setItem(k, snap.data[k]);
    }
    cfgRev = snap.rev;
    localStorage.setItem("sodium.cfgRev", String(cfgRev));
    // Config B menang atas variabel lokal A: variabel,
    // label, dan apply startup wajib combo segar config,
    // bukan mendorong A balik menimpa pendaftaran Rust B.
    const prevInvalidFlag = quickShortcutConfigInvalid;
    const configCombo = storedQuickShortcut();
    const configInvalid = quickShortcutConfigInvalid;
    if (quickShortcutBusy()) {
      // Config B di tengah pending/flight A: antre B, label
      // dan variabel tetap A sampai pending lepas.
      quickShortcutConfigInvalid = prevInvalidFlag;
      if (configInvalid) queueQuickShortcutApply(configCombo, true, true, quickShortcutReserved(configCombo) || "hotkey.fromConfigFailed");
      else applyQuickShortcut(configCombo, { fromConfig: true });
    } else {
      quickShortcut = configCombo;
      quickShortcutStatus = null;
    }
    paintQuickShortcut();
    applyingConfig = false;
    services = store.load();
    if (healDuplicateIds(services) > 0) store.save(services);
    pinned = store.pinned();
    disabled = store.disabled();
    loadGroups();
    reloadSplitPrefs();
    applyDrawerWidthPref();
    migrateSidebarKeys();
    iconSize = parseInt(localStorage.getItem("sodium.iconSize") || "48", 10) || 48;
    applyIconSize();
    customTheme = loadStoredCustomTheme();
    previewCustomTheme = null;
    theme = localStorage.getItem("sodium.theme") || "obsidian";
    if (!THEMES.includes(theme) && !(theme === "custom" && customTheme)) theme = "obsidian";
    themeStickers = localStorage.getItem("sodium.newYearStickers") !== "0";
    applyTheme();
    try { zoomByService = JSON.parse(localStorage.getItem("sodium.zoomByService") || "{}"); } catch { zoomByService = {}; }
    paintSidebarMigrateNote();
    el("themeSel").value = theme;
    cfgLastGood = cfgDataNow();
    cfgFailedData = null;
    startupLog("config_applied");
    return true;
  } catch (err) {
    applyingConfig = false;
    // Config ada tetapi tidak terbaca: jangan seed
    // snapshot lokal di atasnya; Rust save juga menolak.
    if (String(err && err.message ? err.message : err || "").includes("config-unreadable")) {
      showToast(t("config.unreadable"));
      startupLog("config_apply_unreadable");
    }
    return false;
  }
}

// Title bar varian A: caption buttons, drag area kosong, klik dua
// kali maximize atau restore. Tombol HTML bukan caption native,
// jadi snap flyout hover Windows 11 tidak muncul; Win+panah dan
// seret ke tepi tetap ditangani Windows.
(function wireWindowControls() {
  const maxBtn = el("winMax");
  function paintMaximized(maximized) {
    el("winMaxIcon").hidden = !!maximized;
    el("winRestoreIcon").hidden = !maximized;
    const key = maximized ? "topbar.restoreWindow" : "topbar.maximizeWindow";
    maxBtn.title = t(key);
    maxBtn.setAttribute("aria-label", t(key));
    maxBtn.dataset.i18nTitle = key;
    maxBtn.dataset.i18nAriaLabel = key;
  }
  async function control(action) {
    try { paintMaximized(await invoke("window_control", { action })); } catch { /* abaikan */ }
  }
  el("winMin").addEventListener("click", () => control("minimize"));
  maxBtn.addEventListener("click", () => control("toggle-maximize"));
  el("winClose").addEventListener("click", () => control("close"));
  invoke("window_is_maximized").then(paintMaximized).catch(() => {});
  let resizeTimer = null;
  window.addEventListener("resize", () => {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      invoke("window_is_maximized").then(paintMaximized).catch(() => {});
    }, 120);
  });
  const bar = el("topbar");
  const brand = el("brand");
  if (brand) {
    brand.addEventListener("mousedown", (e) => {
      if (e.button !== 0) return;
      invoke("window_drag_start").catch(() => {});
    });
    brand.addEventListener("dblclick", () => control("toggle-maximize"));
  }
  bar.addEventListener("mousedown", (e) => {
    if (e.button !== 0) return;
    if (e.target.closest("button, a, input, select, textarea, [role='button']")) return;
    invoke("window_drag_start").catch(() => {});
  });
  bar.addEventListener("dblclick", (e) => {
    if (e.target.closest("button, a, input, select, textarea, [role='button']")) return;
    control("toggle-maximize");
  });
})();
