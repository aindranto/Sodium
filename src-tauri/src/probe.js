// Kru Uji probe (spike). Injected as an initialization script into
// panel webviews. It activates ONLY on the muse.ai origin; on
// every other origin (login redirects included) it does nothing
// and accepts no command. Page content is data: this script reads
// markers and reports them, it never approves anything, and the
// only clicks it can make are the composer send button and a
// new-chat button, both after explicit host commands.
(function () {
  "use strict";
  if (window.__kruUjiProbe) return;
  window.__kruUjiProbe = true;
  if (location.hostname !== "muse.ai") return;

  function host() {
    try {
      return window.chrome && window.chrome.webview ? window.chrome.webview : null;
    } catch (e) {
      return null;
    }
  }
  function report(type, data) {
    var h = host();
    if (!h) return;
    try {
      h.postMessage(JSON.stringify({ v: 1, t: type, d: data || {} }));
    } catch (e) {}
  }
  function visible(el) {
    if (!el) return false;
    var r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) return false;
    var s = getComputedStyle(el);
    return s.visibility !== "hidden" && s.display !== "none";
  }
  function textOf(el) {
    return (el && (el.innerText || el.textContent) || "").trim();
  }
  function findComposer() {
    var sels = [
      "textarea",
      "[contenteditable='true'][role='textbox']",
      "[contenteditable='true']",
      "[role='textbox']",
      "input[type='text']"
    ];
    for (var i = 0; i < sels.length; i++) {
      var els = document.querySelectorAll(sels[i]);
      for (var j = 0; j < els.length; j++) {
        if (visible(els[j])) return els[j];
      }
    }
    return null;
  }
  function buttons() {
    return Array.prototype.slice.call(
      document.querySelectorAll("button, [role='button'], input[type='submit']")
    ).filter(visible);
  }
  function labelOf(el) {
    return (
      el.getAttribute("aria-label") ||
      el.getAttribute("title") ||
      textOf(el) ||
      ""
    ).trim().toLowerCase();
  }
  var APPROVE_WORDS = ["approve", "allow", "setujui", "izinkan", "accept"];
  var STOP_WORDS = ["stop", "berhenti", "hentikan", "cancel response", "batalkan respons"];
  var SEND_WORDS = ["send", "kirim"];
  function hasWord(label, words) {
    for (var i = 0; i < words.length; i++) {
      if (label.indexOf(words[i]) !== -1) return true;
    }
    return false;
  }
  function bodyTextSample() {
    // Bounded sample for keyword markers only. Never reported raw.
    var t = document.body ? document.body.innerText || "" : "";
    return t.slice(0, 20000).toLowerCase();
  }
  function messageBlocks() {
    var sels = [
      "[data-message-author-role]",
      "[data-testid*='message']",
      "article",
      "[role='article']"
    ];
    for (var i = 0; i < sels.length; i++) {
      var els = Array.prototype.slice.call(document.querySelectorAll(sels[i]))
        .filter(function (el) { return visible(el) && textOf(el).length > 0; });
      if (els.length) return { selector: sels[i], blocks: els };
    }
    return { selector: "", blocks: [] };
  }
  function scan() {
    var composer = findComposer();
    var btns = buttons();
    var labels = btns.map(labelOf);
    var sample = bodyTextSample();
    var msgs = messageBlocks();
    var markers = {
      path: location.pathname,
      title: document.title.slice(0, 120),
      hasComposer: !!composer,
      composerTag: composer ? composer.tagName.toLowerCase() : "",
      composerEditable: composer
        ? composer.getAttribute("contenteditable") === "true"
        : false,
      buttonCount: btns.length,
      hasStopButton: labels.some(function (l) { return hasWord(l, STOP_WORDS); }),
      hasSendButton: labels.some(function (l) { return hasWord(l, SEND_WORDS); }),
      hasApproveButton: labels.some(function (l) { return hasWord(l, APPROVE_WORDS); }),
      hasPasswordInput: !!document.querySelector("input[type='password']"),
      ariaBusy: !!document.querySelector("[aria-busy='true']"),
      progressbar: !!document.querySelector("[role='progressbar']"),
      alertText: "",
      messageSelector: msgs.selector,
      messageCount: msgs.blocks.length,
      keywordApproval: /approval|persetujuan|membutuhkan izin|needs your permission|approve this/.test(sample),
      keywordLimit: /limit reached|usage limit|kuota habis|batas pemakaian|rate limit|too many requests/.test(sample),
      keywordLogin: /sign in|log in|masuk ke akun|login untuk/.test(sample),
      keywordError: /something went wrong|terjadi kesalahan|gagal memuat|failed to load/.test(sample)
    };
    var alert = document.querySelector("[role='alert']");
    if (alert && visible(alert)) markers.alertText = textOf(alert).slice(0, 200);

    var status = "tidak-yakin";
    var reason = "penanda tidak cukup";
    if (markers.hasApproveButton && markers.keywordApproval) {
      status = "butuh-approval";
      reason = "tombol persetujuan dan teks persetujuan ditemukan";
    } else if (markers.keywordLimit) {
      status = "kena-batas";
      reason = "teks batas pemakaian ditemukan";
    } else if (markers.hasPasswordInput || (markers.keywordLogin && !markers.hasComposer)) {
      status = "belum-login";
      reason = "formulir masuk ditemukan, kolom chat tidak ada";
    } else if (markers.hasStopButton || markers.ariaBusy || markers.progressbar) {
      status = "sedang-bekerja";
      reason = markers.hasStopButton
        ? "tombol berhenti terlihat"
        : "penanda sibuk halaman aktif";
    } else if (markers.alertText && markers.keywordError) {
      status = "error";
      reason = "peringatan error terlihat";
    } else if (markers.hasComposer && markers.messageCount > 0) {
      status = "selesai";
      reason = "kolom chat siap dan sudah ada pesan, tidak ada penanda bekerja";
    } else if (markers.hasComposer) {
      status = "siap";
      reason = "kolom chat siap, belum ada pesan";
    }
    return { status: status, reason: reason, markers: markers };
  }
  var lastStatusKey = "";
  function reportScan(force) {
    var s = scan();
    var key = s.status + "|" + s.markers.path + "|" + s.markers.messageCount;
    if (force || key !== lastStatusKey) {
      lastStatusKey = key;
      report("status", s);
    }
    return s;
  }
  function extractLast() {
    var msgs = messageBlocks();
    var blocks = msgs.blocks;
    var chosen = null;
    var role = "";
    for (var i = blocks.length - 1; i >= 0; i--) {
      var r = (blocks[i].getAttribute("data-message-author-role") || "").toLowerCase();
      if (r === "assistant") { chosen = blocks[i]; role = r; break; }
    }
    if (!chosen && blocks.length) {
      chosen = blocks[blocks.length - 1];
      role = (chosen.getAttribute("data-message-author-role") || "tidak-diketahui").toLowerCase();
    }
    var s = scan();
    return {
      found: !!chosen,
      role: role,
      selector: msgs.selector,
      messageCount: blocks.length,
      status: s.status,
      done: s.status === "selesai" || s.status === "siap",
      text: chosen ? textOf(chosen).slice(0, 30000) : ""
    };
  }
  function setComposerText(composer, text) {
    composer.focus();
    if (composer.tagName === "TEXTAREA" || composer.tagName === "INPUT") {
      var proto = composer.tagName === "TEXTAREA"
        ? window.HTMLTextAreaElement.prototype
        : window.HTMLInputElement.prototype;
      var setter = Object.getOwnPropertyDescriptor(proto, "value").set;
      setter.call(composer, text);
      composer.dispatchEvent(new Event("input", { bubbles: true }));
      composer.dispatchEvent(new Event("change", { bubbles: true }));
      return composer.value === text;
    }
    document.execCommand("selectAll", false, null);
    var ok = document.execCommand("insertText", false, text);
    composer.dispatchEvent(new InputEvent("input", { bubbles: true, data: text }));
    return ok && textOf(composer).indexOf(text.slice(0, 40)) !== -1;
  }
  function findSendButton(composer) {
    var btns = buttons();
    var i, label;
    for (i = 0; i < btns.length; i++) {
      label = labelOf(btns[i]);
      if (hasWord(label, APPROVE_WORDS)) continue;
      if (hasWord(label, SEND_WORDS) && !btns[i].disabled) return btns[i];
    }
    // Fallback: an enabled submit button near the composer.
    var form = composer.closest ? composer.closest("form") : null;
    if (form) {
      var subs = form.querySelectorAll("button[type='submit'], input[type='submit']");
      for (i = 0; i < subs.length; i++) {
        if (visible(subs[i]) && !subs[i].disabled) return subs[i];
      }
    }
    return null;
  }
  function sendMessage(cmd) {
    var text = String(cmd.text || "");
    if (!text) { report("send-result", { ok: false, stage: "isi-kosong" }); return; }
    if (cmd.expectedPath && location.pathname !== cmd.expectedPath) {
      report("send-result", {
        ok: false, stage: "sasaran-berbeda",
        expectedPath: cmd.expectedPath, path: location.pathname
      });
      return;
    }
    var before = scan();
    if (before.status === "butuh-approval") {
      report("send-result", { ok: false, stage: "butuh-approval", status: before.status });
      return;
    }
    var composer = findComposer();
    if (!composer) {
      report("send-result", { ok: false, stage: "kolom-chat-tidak-ditemukan", status: before.status });
      return;
    }
    if (!setComposerText(composer, text)) {
      report("send-result", { ok: false, stage: "gagal-mengisi-kolom" });
      return;
    }
    if (cmd.fillOnly) {
      report("send-result", { ok: true, stage: "draft-terisi", path: location.pathname });
      return;
    }
    var btn = findSendButton(composer);
    if (!btn) {
      // Last resort many chat UIs accept: Enter in the composer.
      composer.dispatchEvent(new KeyboardEvent("keydown", {
        key: "Enter", code: "Enter", bubbles: true, cancelable: true
      }));
      report("send-result", { ok: false, stage: "tombol-kirim-tidak-ditemukan-enter-dicoba" });
      verifySent(text);
      return;
    }
    btn.click();
    report("send-result", { ok: true, stage: "tombol-kirim-diklik", path: location.pathname });
    verifySent(text);
  }
  function verifySent(text) {
    var needle = text.replace(/\s+/g, " ").trim().slice(0, 60);
    var tries = 0;
    var timer = setInterval(function () {
      tries++;
      var composer = findComposer();
      var composerText = composer
        ? (composer.value || textOf(composer) || "")
        : "";
      var body = (document.body.innerText || "").replace(/\s+/g, " ");
      var inBody = needle && body.indexOf(needle) !== -1;
      var stillInComposer = composerText.replace(/\s+/g, " ").indexOf(needle) !== -1;
      if (inBody && !stillInComposer) {
        clearInterval(timer);
        report("send-verified", { ok: true, path: location.pathname, tries: tries });
        reportScan(true);
      } else if (tries >= 20) {
        clearInterval(timer);
        report("send-verified", {
          ok: false, path: location.pathname, tries: tries,
          inBody: inBody, stillInComposer: stillInComposer
        });
      }
    }, 500);
  }
  function newChat() {
    var btns = buttons();
    for (var i = 0; i < btns.length; i++) {
      var label = labelOf(btns[i]);
      if (label.indexOf("new chat") !== -1 || label.indexOf("chat baru") !== -1 ||
          label.indexOf("percakapan baru") !== -1) {
        btns[i].click();
        report("new-chat", { ok: true, via: "tombol" });
        setTimeout(function () { reportScan(true); }, 800);
        return;
      }
    }
    report("new-chat", { ok: false, via: "tombol-tidak-ditemukan" });
  }
  function diagnostics() {
    var s = scan();
    var labels = buttons().map(labelOf)
      .filter(function (l) { return l && l.length <= 60; })
      .slice(0, 60);
    report("diagnostics", {
      status: s.status, reason: s.reason, markers: s.markers,
      buttonLabels: labels
    });
  }

  window.__kruUjiCmd = function (json) {
    var cmd;
    try { cmd = JSON.parse(json); } catch (e) { return; }
    if (location.hostname !== "muse.ai") return;
    if (cmd.cmd === "scan") reportScan(true);
    else if (cmd.cmd === "extract") report("extract", extractLast());
    else if (cmd.cmd === "send") sendMessage(cmd);
    else if (cmd.cmd === "new-chat") newChat();
    else if (cmd.cmd === "diagnostics") diagnostics();
  };

  report("hello", { path: location.pathname });
  reportScan(true);
  setInterval(function () { reportScan(false); }, 2000);
  setInterval(function () { reportScan(true); }, 15000);
  try {
    var mo = new MutationObserver(function () { reportScan(false); });
    mo.observe(document.documentElement, { childList: true, subtree: true });
  } catch (e) {}
})();
