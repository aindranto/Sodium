// Sodium i18n: kamus di ui/lang/id.js dan ui/lang/en.js
// (kunci semantik sama persis, placeholder {sepertiIni}).
// Pilihan tersimpan sodium.language: "auto" (ikut sistem),
// "id", atau "en". Pengguna lama tanpa pilihan tetap Bahasa
// Indonesia; instalasi baru mengikuti sistem. Ganti bahasa
// berlaku langsung: apply() menerjemahkan DOM statis yang
// berdata-i18n, permukaan dinamis dicat ulang pemanggil.
(function () {
  var DICTS = {
    id: window.SODIUM_LANG_ID || {},
    en: window.SODIUM_LANG_EN || {},
  };
  // Balik kamus Indonesia untuk translateText: teks Indonesia
  // persis -> kunci, hanya bila nilainya unik.
  var reverse = {};
  var seen = {};
  for (var k in DICTS.id) {
    var v = DICTS.id[k];
    if (typeof v !== "string" || v.indexOf("{") >= 0) continue;
    if (seen[v]) { delete reverse[v]; continue; }
    seen[v] = true;
    reverse[v] = k;
  }
  function systemLang() {
    var langs = (navigator.languages && navigator.languages.length)
      ? navigator.languages : [navigator.language || ""];
    for (var i = 0; i < langs.length; i++) {
      var code = String(langs[i] || "").toLowerCase();
      if (code.indexOf("id") === 0 || code.indexOf("in") === 0) return "id";
      if (code.indexOf("en") === 0) return "en";
    }
    return "en";
  }
  function normalizePref(raw, hadData) {
    if (raw === "auto" || raw === "id" || raw === "en") return raw;
    return hadData ? "id" : "auto";
  }
  var hadExistingData = false;
  try {
    hadExistingData = !!(
      localStorage.getItem("sodium.services") ||
      localStorage.getItem("sodium.onboarded") ||
      localStorage.getItem("sodium.cfgRev"));
  } catch (e) { /* localStorage tidak terbaca: anggap baru */ }
  var pref = "auto";
  try {
    pref = normalizePref(localStorage.getItem("sodium.language"), hadExistingData);
  } catch (e) { pref = normalizePref(null, hadExistingData); }
  var active = pref === "auto" ? systemLang() : pref;

  function t(key, params) {
    var text = DICTS[active][key];
    if (typeof text !== "string") text = DICTS.id[key];
    if (typeof text !== "string") return key;
    if (params) {
      text = text.replace(/\{(\w+)\}/g, function (m, name) {
        return params[name] === undefined || params[name] === null
          ? m : String(params[name]);
      });
    }
    return text;
  }
  function translateText(text) {
    if (active === "id" || typeof text !== "string") return text;
    var key = reverse[text];
    return key ? t(key) : text;
  }
  function locale() { return active === "en" ? "en-US" : "id-ID"; }
  function formatClock(ms) {
    var d = new Date(ms);
    return String(d.getHours()).padStart(2, "0") + "." +
      String(d.getMinutes()).padStart(2, "0");
  }
  function formatTimeString(hhmm) {
    return String(hhmm || "").replace(":", ".");
  }
  function formatDateTime(ms, opts) {
    try {
      return new Date(ms).toLocaleString(locale(), opts || undefined);
    } catch (e) { return new Date(ms).toLocaleString(); }
  }
  function formatDate(ms, opts) {
    try {
      return new Date(ms).toLocaleDateString(locale(), opts || undefined);
    } catch (e) { return new Date(ms).toLocaleDateString(); }
  }
  function applyDom(root) {
    var scope = root || document;
    var nodes = scope.querySelectorAll(
      "[data-i18n],[data-i18n-title],[data-i18n-aria-label],[data-i18n-placeholder]");
    for (var i = 0; i < nodes.length; i++) {
      var n = nodes[i];
      var key = n.getAttribute("data-i18n");
      if (key) n.textContent = t(key);
      key = n.getAttribute("data-i18n-title");
      if (key) n.title = t(key);
      key = n.getAttribute("data-i18n-aria-label");
      if (key) n.setAttribute("aria-label", t(key));
      key = n.getAttribute("data-i18n-placeholder");
      if (key) n.setAttribute("placeholder", t(key));
    }
  }
  function apply(nextPref) {
    pref = normalizePref(nextPref, true);
    active = pref === "auto" ? systemLang() : pref;
    window.SodiumI18n.pref = pref;
    window.SodiumI18n.active = active;
    document.documentElement.lang = active;
    applyDom(document);
    return active;
  }
  window.SodiumI18n = {
    pref: pref,
    active: active,
    hadExistingData: hadExistingData,
    normalizePref: normalizePref,
    apply: apply,
    applyDom: applyDom,
    t: t,
    translateText: translateText,
    locale: locale,
    formatClock: formatClock,
    formatTimeString: formatTimeString,
    formatDateTime: formatDateTime,
    formatDate: formatDate,
  };
  document.documentElement.lang = active;
  // DOM statis diterjemahkan sesudah parse; main.js memanggil
  // apply lagi sesudah config terbaca (resyncLanguage).
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", function () { applyDom(document); });
  } else {
    applyDom(document);
  }
})();
