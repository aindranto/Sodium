// Sodium dwibahasa (v0.23.0): kamus terpusat tanpa framework.
// ui/lang/id.js sumber, ui/lang/en.js pasangan Inggrisnya, kunci
// semantik sama. Teks statis HTML memakai data-i18n, teks baru
// memakai t("kunci", {nama}) dengan placeholder bernama dan jamak
// .one/.other. String dinamis lama yang masih ditulis Bahasa
// Indonesia oleh main.js diterjemahkan lapisan runtime di bawah:
// peta persis dari kamus plus pola berparameter. Nama layanan,
// nama kelompok, nama tema custom, isi notifikasi, nama berkas
// unduhan, dan isi webview tidak pernah diterjemahkan (daftar
// pengecualian EXCLUDE_TEXT). Kunci Inggris yang hilang jatuh ke
// Indonesia, tidak pernah tampil kosong atau nama kunci.
(function () {
  "use strict";
  const ID = window.SODIUM_LANG_ID || {};
  const EN = window.SODIUM_LANG_EN || {};
  const VALID = ["auto", "id", "en"];

  // Keadaan sebelum main.js menulis apa pun: config lama yang
  // sudah punya data tetapi belum punya bahasa dimigrasi ke
  // Indonesia eksplisit, pengguna baru tanpa config Ikut sistem,
  // nilai rusak jatuh Indonesia.
  const hadExistingData = (() => {
    try {
      return Object.keys(localStorage).some(
        (k) => k.startsWith("sodium.") && k !== "sodium.language"
      );
    } catch { return false; }
  })();

  function normalizePref(value, hadData) {
    if (VALID.includes(value)) return value;
    if (value !== undefined && value !== null) return "id";
    return hadData ? "id" : "auto";
  }
  function systemLanguage() {
    const first = String(
      (navigator.languages && navigator.languages[0]) || navigator.language || ""
    ).toLowerCase();
    return first.startsWith("en") ? "en" : "id";
  }

  let pref = null;
  try { pref = localStorage.getItem("sodium.language"); } catch { /* abaikan */ }
  let migrated = false;
  if (!VALID.includes(pref)) {
    pref = normalizePref(pref, hadExistingData);
    migrated = true;
    try { localStorage.setItem("sodium.language", pref); } catch { /* abaikan */ }
  }
  let active = pref === "auto" ? systemLanguage() : pref;

  function locale() { return active === "en" ? "en-GB" : "id-ID"; }

  function formatNumber(value, opts) {
    return new Intl.NumberFormat(locale(), opts).format(value);
  }
  function formatDate(ms, opts) {
    return new Intl.DateTimeFormat(locale(), opts).format(new Date(ms));
  }
  function formatDateTime(ms, opts) {
    return new Intl.DateTimeFormat(locale(), opts).format(new Date(ms));
  }
  // Jam selalu 24 jam di dua bahasa; pemisah mengikuti bahasa
  // (Indonesia 07.00, Inggris 07:00), termasuk Jadwal Tenang.
  function formatClock(ms) {
    const parts = new Intl.DateTimeFormat(locale(), {
      hour: "2-digit", minute: "2-digit", hourCycle: "h23",
    }).format(new Date(ms));
    return active === "en" ? parts : parts.replace(":", ".");
  }
  function formatTimeString(hhmm) {
    const m = /^(\d{2}):(\d{2})$/.exec(String(hhmm || ""));
    if (!m) return String(hhmm || "");
    return active === "en" ? m[1] + ":" + m[2] : m[1] + "." + m[2];
  }

  function lookup(dict, key, params) {
    if (params && typeof params.count === "number" && (key + ".other") in dict) {
      let cat = "other";
      try { cat = new Intl.PluralRules(locale()).select(params.count); } catch { /* other */ }
      if ((key + "." + cat) in dict) return dict[key + "." + cat];
      return dict[key + ".other"];
    }
    return dict[key];
  }
  function t(key, params) {
    const dict = active === "en" ? EN : ID;
    let text = lookup(dict, key, params);
    if (text === undefined) text = lookup(ID, key, params);
    if (text === undefined) {
      if (window.console) console.warn("[sodium i18n] kunci hilang:", key);
      return "";
    }
    return String(text).replace(/\{(\w+)\}/g, (_, name) => {
      const v = params ? params[name] : undefined;
      if (v === undefined || v === null) return "";
      if (name === "count" && typeof v === "number") return formatNumber(v);
      return String(v);
    });
  }

  // Peta persis teks Indonesia -> Inggris dari kamus. Kunci pola
  // dan jamak dilewati (placeholder tidak pernah tampil mentah),
  // teks yang sama dengan Inggris berbeda (Buka, Layanan) memakai
  // entri pertama dan konteksnya diatur data-i18n atau t().
  const exact = new Map();
  for (const key of Object.keys(ID)) {
    if (key.startsWith("pattern.") || key.startsWith("count.")) continue;
    const idText = ID[key];
    if (!idText || idText.includes("{")) continue;
    if (!exact.has(idText) && EN[key] !== undefined) exact.set(idText, EN[key]);
  }

  exact.set("Layanan", "Services");
  exact.set("Kelompok", "Group");
  exact.set("Buka", "Open");
  exact.set("Nonaktif", "Off");

  const MONTHS_ID_EN = {
    Januari: "January", Februari: "February", Maret: "March", April: "April",
    Mei: "May", Juni: "June", Juli: "July", Agustus: "August",
    September: "September", Oktober: "October", November: "November",
    Desember: "December", Jan: "Jan", Feb: "Feb", Mar: "Mar", Apr: "Apr",
    Jun: "Jun", Jul: "Jul", Agu: "Aug", Sep: "Sep", Okt: "Oct", Nov: "Nov",
    Des: "Dec",
  };
  function translateMonths(text) {
    return text.replace(
      /\b(Januari|Februari|Maret|April|Mei|Juni|Juli|Agustus|September|Oktober|November|Desember|Jan|Feb|Mar|Apr|Jun|Jul|Agu|Sep|Okt|Nov|Des)\b/g,
      (m) => MONTHS_ID_EN[m] || m
    );
  }
  function enClock(text) { return String(text).replace(".", ":"); }
  function enSize(text) {
    // Ukuran lama terformat id-ID (1,5 MB) menjadi en (1.5 MB).
    return String(text).replace(/(\d),(\d)/g, "$1.$2");
  }

  // Pola string dinamis lama: [regex, kunci, nama parameter].
  // Parameter name/title/path/source/query tidak diterjemahkan;
  // parameter error/status/reason/days diterjemahkan rekursif.
  const RECURSIVE = new Set(["error", "status", "reason", "days", "mode", "label", "surface"]);
  const PATTERNS = [
    [/^Mode Senyap — (.+)$/, "pattern.quietStatusTitle", ["status"]],
    [/^Senyap sampai (\d{2}\.\d{2})$/, "pattern.quietUntilClock", ["time"], (p) => { p.time = enClock(p.time); }],
    [/^Jadwal Tenang aktif · (\d{2}\.\d{2})–(\d{2}\.\d{2})$/, "pattern.quietScheduleActive", ["start", "end"], (p) => { p.start = enClock(p.start); p.end = enClock(p.end); }],
    [/^Nonaktif · Jadwal Tenang (\d{2}\.\d{2})–(\d{2}\.\d{2}) · (.+)$/, "pattern.quietScheduleOff", ["start", "end", "days"], (p) => { p.start = enClock(p.start); p.end = enClock(p.end); }],
    [/^Notifikasi: (.+) — klik untuk mengubah$/, "pattern.notifModeTitle", ["mode"]],
    [/^Hapus "(.+)" dari Sodium\? Webview-nya akan ditutup dan layanan hilang dari daftar\. Sesi login tetap tersimpan di perangkat ini, jadi menambah layanan yang sama lagi akan memulihkan loginnya\.$/, "pattern.deleteServiceConfirm", ["name"]],
    [/^Hapus kelompok "(.+)"\? Kelompok ini kosong, jadi tidak ada layanan yang berubah\.$/, "pattern.deleteGroupConfirm", ["name"]],
    [/^Tema custom "(.+)" dihapus dan tampilan kembali ke tema dasarnya\. File tema di website atau folder unduhan tidak berubah\. Lanjutkan\?$/, "pattern.deleteCustomThemeConfirm", ["name"]],
    [/^"(.+)" memakai http:\/\/, bukan https:\/\/, jadi data yang dikirim bisa disadap di jaringan\. Sodium sekarang meminta persetujuan ini sekali untuk tiap layanan http karena pembaruan keamanan\. Bila kamu menolak, layanan tetap tersimpan tapi tidak dibuka\. Lanjutkan hanya bila kamu percaya jaringan ini\.$/, "pattern.httpConfirmNamed", ["name"]],
    [/^"(.+)" bisa menjalankan program di komputer ini\. Buka hanya bila kamu percaya sumber unduhannya\.$/, "pattern.programFileConfirm", ["name"]],
    [/^"(.+)" tidak dibuka karena koneksi http belum disetujui\. Layanan tetap tersimpan\.$/, "pattern.serviceNotOpenedHttp", ["name"]],
    [/^"(.+)" sudah ada\. Pakai nama lain\.$/, "pattern.nameInUse", ["name"]],
    [/^Kelompok "(.+)" sudah ada\. Pakai nama lain\.$/, "pattern.groupExists", ["name"]],
    [/^Kelompok diganti namanya menjadi "(.+)"\.$/, "pattern.groupRenamed", ["name"]],
    [/^Kelompok "(.+)" dibuat\.$/, "pattern.groupCreated", ["name"]],
    [/^Kelompok "(.+)" dihapus\.$/, "pattern.groupDeleted", ["name"]],
    [/^Kelompok "(.+)" dipindahkan\.$/, "pattern.groupMoved", ["name"]],
    [/^URL ini sudah dipakai layanan "(.+)"\. Tambah sebagai layanan baru\?$/, "pattern.urlUsedAdd", ["name"]],
    [/^URL ini sudah dipakai layanan "(.+)"\. Simpan "(.+)" dengan URL yang sama\?$/, "pattern.urlUsedSave", ["other", "name"]],
    [/^Host berubah \((.+) → (.+)\): webview layanan ditutup dan dibuka ulang pakai alamat baru\. Sesi login lama tetap tersimpan di profil layanan ini\.$/, "pattern.hostChanged", ["old", "new"]],
    [/^(.+) tidak merespons\. Tunggu sebentar, atau muat ulang layanan\. Sesi login tetap tersimpan\.$/, "pattern.crashNotResponding", ["name"]],
    [/^(.+) berhenti tiba-tiba dan pemulihan otomatisnya tidak berhasil\. Sesi login tetap tersimpan, muat ulang untuk melanjutkan\.$/, "pattern.crashStopped", ["name"]],
    [/^Tidak ada layanan yang cocok dengan "(.+)"\. Coba kata lain, atau tambah lewat form custom URL di bawah\.$/, "pattern.noServiceMatchQuery", ["query"]],
    [/^Tidak ada pengaturan untuk "(.+)"\.$/, "pattern.noSettingMatchQuery", ["query"]],
    [/^Tema custom "(.+)" dipakai\.$/, "pattern.customThemeUsed", ["name"]],
    [/^Pratinjau tema "(.+)" \(basis (.+)\)$/, "pattern.themePreviewNamed", ["name", "base"]],
    [/^Custom: (.+)$/, "pattern.customThemeOption", ["name"]],
    [/^Kunci berbahaya ditolak: (.+)$/, "pattern.themeDangerousKey", ["name"]],
    [/^Kunci token berbahaya ditolak: (.+)$/, "pattern.themeDangerousTokenKey", ["name"]],
    [/^Kunci tidak dikenal: (.+)$/, "pattern.themeUnknownKey", ["name"]],
    [/^Token tidak dikenal: (.+)$/, "pattern.themeUnknownToken", ["name"]],
    [/^Token wajib hilang: (.+)$/, "pattern.themeRequiredTokenMissing", ["name"]],
    [/^Warna token (.+) tidak sah\.$/, "pattern.themeTokenColourInvalid", ["name"]],
    [/^Radius (.+) harus angka 0 sampai 28\.$/, "pattern.themeRadiusRange", ["name"]],
    [/^Permukaan (.+) terlalu tembus untuk blur, alpha minimal 0,55\.$/, "pattern.themeSurfaceAlpha", ["name"]],
    [/^Kunci bayangan tidak dikenal: (.+)$/, "pattern.themeUnknownShadowKey", ["name"]],
    [/^(.+) di atas (.+) kontrasnya ([\d,]+) banding 1, target ([\d,]+)\.$/, "pattern.themeContrastWarn", ["label", "surface", "ratio", "target"], (p) => { p.ratio = enSize(p.ratio); p.target = enSize(p.target); }],
    [/^Angka badge putih kontrasnya ([\d,]+) banding 1, target 4,5\.$/, "pattern.themeBadgeContrastWarn", ["ratio"], (p) => { p.ratio = enSize(p.ratio); }],
    [/^Pintasan ganti cepat (.+) tidak bisa didaftarkan, kemungkinan sudah dipakai aplikasi lain\. Ganti di Pengaturan, bagian Umum\.$/, "pattern.hotkeyRegisterFailedSettings", ["combo"]],
    [/^Pintasan (.+) tidak bisa didaftarkan, kemungkinan sudah dipakai aplikasi lain\. Kombinasi lama tetap berlaku\.$/, "pattern.hotkeyRegisterFailed", ["combo"]],
    [/^(.+) sudah dipakai berpindah layanan\.$/, "pattern.hotkeyReservedSwitch", ["combo"]],
    [/^Terlalu banyak percobaan, tunggu (\d+) detik lagi\.$/, "pattern.lockWait", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Keduanya aktif: aplikasi terkunci saat dibuka dan terkunci lagi setelah (\d+) menit tidak aktif\.$/, "pattern.lockNoteBoth", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Versi baru Sodium v(.+) tersedia\. Klik untuk melihat pembaruan$/, "pattern.updateAvailableClick", ["version"]],
    [/^Versi baru tersedia, Sodium v(.+)\.$/, "pattern.updateAvailableSr", ["version"]],
    [/^Sodium v(.+) tersedia$/, "pattern.updateAvailableVersion", ["version"]],
    [/^Sodium sudah versi terbaru \(v(.+)\)\.$/, "pattern.upToDateVersion", ["version"]],
    [/^Installer tidak bisa didaftarkan untuk diverifikasi: (.+)\. Tombol Instal tidak tersedia\.$/, "pattern.installerRegisterFailed", ["error"]],
    [/^Status installer tidak bisa diperiksa: (.+)\. Tombol Instal tidak tersedia\.$/, "pattern.installerStatusFailed", ["error"]],
    [/^Instalasi ditolak: (.+)\. Unduh lagi installer dari panel update\.$/, "pattern.installRejected", ["error"]],
    [/^Pemblokir iklan YouTube diperbarui ke v(.+)\.$/, "pattern.adblockUpdated", ["version"]],
    [/^Pemblokir iklan YouTube sudah versi terbaru \(v(.+)\)\.$/, "pattern.adblockUpToDate", ["version"]],
    [/^v(.+) \(Bawaan\)$/, "pattern.adblockVersionBundled", ["version"]],
    [/^Cadangan dari (.+)$/, "pattern.backupFrom", ["when"], (p) => { p.when = translateMonths(p.when); }],
    [/^Mengembalikan konfigurasi ke keadaan sebelum impor terakhir \((.+)\)\. Konfigurasi saat ini akan diganti\. Sesi login di tiap layanan tidak berubah\. Lanjutkan\?$/, "pattern.restoreBackupBody", ["when"], (p) => { p.when = translateMonths(p.when); }],
    [/^Impor akan mengganti seluruh konfigurasi Sodium saat ini — daftar layanan, pin, kelompok, zoom, dan pengaturan — dengan isi file ini: (\d+) layanan dan (\d+) kelompok\. Sesi login di tiap layanan tidak berubah\. Cadangan konfigurasi saat ini disimpan otomatis sebelum impor\. Lanjutkan\?$/, "pattern.importConfirmBody", ["services", "groups"]],
    [/^(\d+) layanan yang hidup akan ditutup\. Audio yang sedang diputar berhenti dan draf pesan yang belum terkirim bisa hilang\. Sesi login tetap tersimpan\.$/, "pattern.freeRamConfirmBody", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Bebaskan RAM: (\d+) layanan ditutup, sesi tetap tersimpan\.$/, "pattern.freeRamDone", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Batas baru (\d+) akan langsung menutup layanan yang melebihi batas\. Audio yang sedang diputar berhenti dan draf pesan yang belum terkirim bisa hilang\. Sesi login tetap tersimpan\.$/, "pattern.lowerKeepAwakeBody", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Layanan terakhir \((.+)\) nonaktif dan parkir di tombol layanan nonaktif di bawah sidebar\.$/, "pattern.lastServiceInactive", ["name"]],
    [/^Layanan nonaktif \((\d+)\)$/, "pattern.inactiveServicesCount", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Buka layanan nonaktif, (\d+) layanan$/, "pattern.openInactiveCount", ["count"], (p) => { p.count = Number(p.count); }],
    [/^Gagal membuka (.+): (.+)$/, "pattern.openFailed", ["name", "error"]],
    [/^Tindakan gagal: (.+)$/, "pattern.actionFailed", ["error"]],
    [/^File tidak bisa dibuka: (.+)\. Buka lewat File Explorer\.$/, "pattern.fileOpenFailed", ["error"]],
    [/^Folder file tidak bisa dibuka: (.+)\. Buka lewat File Explorer\.$/, "pattern.folderOpenFailed", ["error"]],
    [/^Installer gagal dijalankan: (.+)$/, "rust.installerRunFailed", ["error"]],
    [/^Tersimpan: (.+)$/, "pattern.savedPath", ["path"]],
    [/^Mengunduh: (.+)…$/, "pattern.downloadingNamedEllipsis", ["name"]],
    [/^Mengunduh: (.+)$/, "pattern.downloadingNamed", ["name"]],
    [/^Jadikan (.+) pendamping di panel kanan$/, "pattern.makeCompanion", ["name"]],
    [/^Aktifkan dan buka (.+)$/, "pattern.activateOpenService", ["name"]],
    [/^Pilihan lain untuk (.+)$/, "pattern.moreOptionsFor", ["name"]],
    [/^Klik untuk menambah (.+)$/, "pattern.clickAddService", ["name"]],
    [/^Ganti nama kelompok (.+)$/, "pattern.renameGroupNamed", ["name"]],
    [/^Pindah kelompok (.+) ke atas$/, "pattern.moveGroupUp", ["name"]],
    [/^Pindah kelompok (.+) ke bawah$/, "pattern.moveGroupDown", ["name"]],
    [/^Ubah urutan (.+) \(seret, atau fokus lalu tekan panah atas\/bawah\)$/, "pattern.reorderService", ["name"]],
    [/^Izin untuk (.+)$/, "pattern.permFor", ["name"]],
    [/^Progres unduhan (.+)$/, "pattern.downloadProgressFor", ["name"]],
    [/^Buka file (.+)$/, "pattern.openFileNamed", ["name"]],
    [/^Warna (#[0-9a-fA-F]+)$/, "pattern.colourNamed", ["name"]],
    [/^Mulai kelompok (.+)$/, "pattern.startGroup", ["name"]],
    [/^Kelompok (.+)$/, "pattern.groupNamed", ["name"]],
    [/^Buka (.+): (.+)$/, "pattern.inboxOpenAria", ["name", "title"]],
    [/^Buka (.+)$/, "pattern.openService", ["name"]],
    [/^(.+) ditambahkan\.$/, "pattern.serviceAdded", ["name"]],
    [/^(.+) ganti cepat$/, "pattern.hotkeyCombo", ["combo"]],
    // Meta unduhan: sumber (nama layanan) dipertahankan.
    [/^(.+?) · Dijeda · (.+) terunduh$/, "pattern.dlMetaPaused", ["source", "size"], (p) => { p.size = enSize(p.size); }],
    [/^(.+?) · Terputus — (.+) · (.+) terunduh$/, "pattern.dlMetaInterruptedReason", ["source", "reason", "size"], (p) => { p.size = enSize(p.size); }],
    [/^(.+?) · Terputus · (.+) terunduh$/, "pattern.dlMetaInterrupted", ["source", "size"], (p) => { p.size = enSize(p.size); }],
    [/^(.+?) · (.+) dari (.+) · (.+)\/dtk$/, "pattern.dlMetaProgressSpeed", ["source", "received", "total", "speed"], (p) => { p.received = enSize(p.received); p.total = enSize(p.total); p.speed = enSize(p.speed); }],
    [/^(.+?) · (.+) dari (.+)$/, "pattern.dlMetaProgress", ["source", "received", "total"], (p) => { p.received = enSize(p.received); p.total = enSize(p.total); }],
    [/^(.+?) · (.+) terunduh$/, "pattern.dlMetaDownloaded", ["source", "size"], (p) => { p.size = enSize(p.size); }],
    // Hitungan dan jamak.
    [/^(\d+) dari (\d+) layanan$/, "count.servicesOfTotal", ["shown", "total"], (p) => { p.count = Number(p.total); }],
    [/^(\d+) dari (\d+)$/, "count.ofTotal", ["shown", "total"], (p) => { p.count = Number(p.total); }],
    [/^(\d+) layanan$/, "count.service", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) kelompok$/, "count.group", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) hasil$/, "count.result", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) belum dibaca$/, "count.unread", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) unduhan berjalan$/, "count.downloadRunning", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) menit lalu$/, "count.minuteAgo", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) jam lalu$/, "count.hourAgo", ["count"], (p) => { p.count = Number(p.count); }],
    [/^(\d+) persen$/, "pattern.percentValue", ["count"], (p) => { p.count = Number(p.count); }],
  ];

  function translateCore(text) {
    if (active !== "en" || !text) return text;
    if (exact.has(text)) return exact.get(text);
    for (const [re, key, names, fix] of PATTERNS) {
      const m = re.exec(text);
      if (!m) continue;
      const params = {};
      names.forEach((name, i) => {
        let v = m[i + 1];
        if (RECURSIVE.has(name)) v = translateCore(v);
        params[name] = v;
      });
      if (fix) fix(params);
      return t(key, params);
    }
    // Akhiran label sidebar: nama layanan di depan dipertahankan.
    let out = text;
    out = out.replace(/, (\d+) belum dibaca(?= \(|$)/, (_, n) =>
      ", " + t("count.unread", { count: Number(n) }));
    const suffixes = [
      [" (di-pin, tetap hidup)", "svc.pinnedSuffix"],
      [" (sedang dibuka)", "svc.openSuffix"],
      [" (berhenti, klik untuk memulihkan)", "svc.crashedSuffix"],
      [" (sedang hidup)", "svc.aliveSuffix"],
      [" (tidur)", "svc.sleepingSuffix"],
    ];
    for (const [idSuffix, key] of suffixes) {
      if (out.endsWith(idSuffix)) {
        out = out.slice(0, -idSuffix.length) + t(key);
        return out;
      }
    }
    if (out !== text) return out;
    // Suffix meta riwayat unduhan sesudah tanggal.
    const dlSuffix = [
      [/ · Gagal — (.+)$/, (r) => " · Failed — " + translateCore(r)],
      [/ · Gagal$/, () => " · Failed"],
      [/ · Dibatalkan$/, () => " · Cancelled"],
      [/ · Berkas tidak ditemukan$/, () => " · File not found"],
    ];
    for (const [re, make] of dlSuffix) {
      const m = re.exec(out);
      if (m) return translateMonths(enSize(out.slice(0, m.index))) + make(m[1]);
    }
    // Kaki quick switcher: "P lepas pin · D nonaktifkan".
    if (/^[A-Z] (lepas pin|pin|aktifkan|nonaktifkan|muat ulang|pendamping split|kelola)( · [A-Z] (lepas pin|pin|aktifkan|nonaktifkan|muat ulang|pendamping split|kelola))*$/.test(out)) {
      const words = {
        "lepas pin": t("quick.actUnpin"), pin: t("quick.actPin"),
        aktifkan: t("quick.actActivate"), nonaktifkan: t("quick.actDeactivate"),
        "muat ulang": t("quick.actReload"), "pendamping split": t("quick.actCompanion"),
        kelola: t("quick.actManage"),
      };
      return out.replace(/(lepas pin|muat ulang|pendamping split|aktifkan|nonaktifkan|kelola|pin)/g,
        (w) => words[w]);
    }
    // Tanggal terformat id-ID yang sudah terlanjur tampil.
    const withMonths = translateMonths(out);
    if (withMonths !== out) return enSize(withMonths);
    return text;
  }
  function translateText(text) {
    const raw = String(text == null ? "" : text);
    const m = /^(\s*)([\s\S]*?)(\s*)$/.exec(raw);
    if (!m || !m[2]) return raw;
    return m[1] + translateCore(m[2]) + m[3];
  }

  // --- Penerapan ke DOM ---
  const EXCLUDE_TEXT = [
    "[data-no-i18n]", "[data-i18n]", "#activeName", "#companionName",
    "#ctxTitle", "#customThemeName", "#linkUrlText", "#updateBody",
    ".tileName", ".parkedName", ".mgName", ".mgSub", ".mgGroupName",
    ".inboxSvc", ".inboxTitle", ".inboxBody", ".dlName",
    ".qName:not(.qCmdName)", ".qGroupName", ".tileIcon", ".txtIcon",
    "datalist", "script", "style",
  ].join(",");
  const textOriginals = new WeakMap();
  const attrOriginals = new WeakMap();
  const ATTRS = ["title", "aria-label", "placeholder", "alt"];

  function isExcludedText(node) {
    const el = node.parentElement;
    return !el || !!el.closest(EXCLUDE_TEXT);
  }
  function processTextNode(node, force) {
    if (isExcludedText(node)) return;
    const rec = textOriginals.get(node);
    if (rec && node.nodeValue === rec.shown && !force) return;
    const orig = rec && node.nodeValue === rec.shown ? rec.orig : node.nodeValue;
    const shown = active === "en" ? translateText(orig) : orig;
    textOriginals.set(node, { orig, shown });
    if (node.nodeValue !== shown) node.nodeValue = shown;
  }
  function processAttrs(el, force) {
    if (!el || el.nodeType !== 1) return;
    let map = attrOriginals.get(el);
    if (!map) { map = new Map(); attrOriginals.set(el, map); }
    for (const attr of ATTRS) {
      if (el.hasAttribute("data-i18n-" + attr)) continue;
      const current = el.getAttribute(attr);
      if (current === null) continue;
      const rec = map.get(attr);
      if (rec && current === rec.shown && !force) continue;
      const orig = rec && current === rec.shown ? rec.orig : current;
      const shown = active === "en" ? translateText(orig) : orig;
      map.set(attr, { orig, shown });
      if (current !== shown) el.setAttribute(attr, shown);
    }
  }
  function processTree(root, force) {
    if (!root) return;
    if (root.nodeType === 3) { processTextNode(root, force); return; }
    if (root.nodeType !== 1 && root.nodeType !== 9) return;
    if (root.nodeType === 1) processAttrs(root, force);
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) processTextNode(node, force);
    if (root.querySelectorAll) {
      for (const el of root.querySelectorAll("*")) processAttrs(el, force);
    }
  }
  function applyStatic(root) {
    const scope = root && root.querySelectorAll ? root : document;
    for (const el of scope.querySelectorAll("[data-i18n]")) {
      el.textContent = t(el.getAttribute("data-i18n"));
    }
    for (const attr of ATTRS) {
      for (const el of scope.querySelectorAll("[data-i18n-" + attr + "]")) {
        el.setAttribute(attr, t(el.getAttribute("data-i18n-" + attr)));
      }
    }
  }

  let observer = null;
  function startObserver() {
    if (observer || !document.body) return;
    observer = new MutationObserver((mutations) => {
      for (const mut of mutations) {
        if (mut.type === "characterData") processTextNode(mut.target, false);
        else if (mut.type === "attributes") processAttrs(mut.target, false);
        else {
          for (const added of mut.addedNodes) {
            if (added.nodeType === 1 && added.querySelector &&
                (added.hasAttribute("data-i18n") || added.querySelector("[data-i18n]"))) {
              applyStatic(added.parentElement || document);
            }
            processTree(added, false);
          }
        }
      }
    });
    observer.observe(document.body, {
      subtree: true, childList: true, characterData: true,
      attributes: true, attributeFilter: ATTRS,
    });
  }

  function apply(nextPref) {
    if (VALID.includes(nextPref)) pref = nextPref;
    active = pref === "auto" ? systemLanguage() : pref;
    document.documentElement.lang = active;
    document.title = "Sodium Dev";
    applyStatic(document);
    processTree(document.body, true);
    startObserver();
    return active;
  }

  window.SodiumI18n = {
    t, translateText, apply, normalizePref, systemLanguage,
    locale, formatNumber, formatDate, formatDateTime, formatClock,
    formatTimeString, hadExistingData,
    get pref() { return pref; },
    get active() { return active; },
    get migrated() { return migrated; },
  };

  if (document.body) apply(pref);
  else document.addEventListener("DOMContentLoaded", () => apply(pref));
})();
