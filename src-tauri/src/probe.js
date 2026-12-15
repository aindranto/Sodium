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
  // PURE-SEND-PICK-BEGIN
  // Pure candidate scoring for the composer send button. No DOM
  // access here: the caller passes plain descriptors so this logic
  // is unit-tested outside the page (tests/sendpick.test.cjs).
  // Lesson from Agung's first test (15 Dec 2026): scanning every
  // button on the page matched the word "kirim" inside a task
  // card titled "Kirim ulang 60 order..." and clicked the card,
  // while the real send button is an icon with no text at the
  // right edge of the composer. So: candidates must live in the
  // composer scope or right beside it, long button text is
  // rejected outright, and send/kirim words count only from
  // aria-label/title, never from long inner text.
  var PICK_APPROVE = ["approve", "allow", "setujui", "izinkan", "accept"];
  function pickHasWord(label, words) {
    for (var i = 0; i < words.length; i++) {
      if (label.indexOf(words[i]) !== -1) return true;
    }
    return false;
  }
  function pickSendCandidate(candidates, cr) {
    var verdicts = [];
    var tier1 = [], tier2 = [], tier3 = [];
    for (var i = 0; i < candidates.length; i++) {
      var c = candidates[i];
      var r = c.rect;
      var aria = (c.ariaLabel || "").trim().toLowerCase();
      var title = (c.title || "").trim().toLowerCase();
      var text = (c.text || "").trim();
      var centerY = r.top + r.height / 2;
      var vertNear = centerY >= cr.top - 10 && centerY <= cr.bottom + 10;
      var rightSide = r.left >= cr.left + cr.width * 0.4 &&
        r.right >= cr.right - 160 && r.right <= cr.right + 120;
      var geoNear = vertNear && rightSide;
      var why = "";
      if (c.disabled) why = "nonaktif";
      else if (pickHasWord(aria + " " + title, PICK_APPROVE) ||
               (text.length <= 30 && pickHasWord(text.toLowerCase(), PICK_APPROVE)))
        why = "tombol persetujuan, tidak pernah diklik";
      else if (text.length > 24) why = "teks tombol panjang, bukan tombol kirim";
      else if (!c.inScope && !geoNear) why = "di luar lingkungan kolom ketik";
      else if (!vertNear) why = "tidak sejajar vertikal dengan kolom ketik";
      else if (!rightSide) why = "bukan di sisi kanan kolom ketik";
      if (why) { verdicts.push({ index: c.index, verdict: "tolak: " + why }); continue; }
      var named = aria || title;
      var sendNamed = named.length <= 24 &&
        (named === "send" || named === "kirim" ||
         named.indexOf("send ") === 0 || named.indexOf("kirim ") === 0);
      if (sendNamed) { tier1.push(c); verdicts.push({ index: c.index, verdict: "kandidat label kirim" }); }
      else if (c.type === "submit") { tier2.push(c); verdicts.push({ index: c.index, verdict: "kandidat submit" }); }
      else if (text.length <= 2 && r.width >= 20 && r.width <= 72 &&
               r.height >= 20 && r.height <= 72) {
        tier3.push(c); verdicts.push({ index: c.index, verdict: "kandidat ikon tepi kanan" });
      } else verdicts.push({ index: c.index, verdict: "tolak: bukan ikon dan tanpa label kirim" });
    }
    function rightmost(list) {
      var best = null;
      for (var j = 0; j < list.length; j++) {
        if (!best || list[j].rect.right > best.rect.right + 4) best = list[j];
        else if (Math.abs(list[j].rect.right - best.rect.right) <= 4) {
          var dyNew = Math.abs((list[j].rect.top + list[j].rect.height / 2) - (cr.top + cr.height / 2));
          var dyBest = Math.abs((best.rect.top + best.rect.height / 2) - (cr.top + cr.height / 2));
          if (dyNew < dyBest - 4) best = list[j];
        }
      }
      return best;
    }
    var chosen = rightmost(tier1) || rightmost(tier2) || rightmost(tier3);
    if (!chosen) return { index: -1, tier: 0, reason: "tidak ada kandidat meyakinkan di sekitar kolom ketik", verdicts: verdicts };
    var tier = tier1.indexOf(chosen) !== -1 ? 1 : (tier2.indexOf(chosen) !== -1 ? 2 : 3);
    return { index: chosen.index, tier: tier, reason: "kandidat tingkat " + tier, verdicts: verdicts };
  }
  // PURE-SEND-PICK-END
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
      hasSendButton: composer ? pickSendCandidate(sendCandidates(composer).list, rectOf(composer)).index !== -1 : false,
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
  function fallbackBlock(composer) {
    // Conservative fallback when no message marker matches, which
    // is what Agung's first test found on the real muse.ai DOM:
    // zero blocks for every selector tried. A candidate must sit
    // in the chat column above the composer, aligned with it, so
    // side panels and task lists are excluded by geometry. When
    // in doubt this returns null: empty and unsure beats pulling
    // the wrong panel. Confidence is always reported as low.
    if (!composer) return null;
    var cr = rectOf(composer);
    var els = document.querySelectorAll("div, section, article, li, p, pre");
    var best = null;
    for (var i = 0; i < els.length; i++) {
      var el = els[i];
      if (!visible(el) || el.contains(composer) || composer.contains(el)) continue;
      if (el.closest && el.closest("aside, nav, header, footer")) continue;
      var r = rectOf(el);
      if (r.bottom > cr.top + 10) continue;
      if (r.left < cr.left - 40 || r.left > cr.left + 120) continue;
      if (r.width < 200 || r.width > cr.width + 240) continue;
      var t = textOf(el);
      if (t.length < 20 || t.length > 30000) continue;
      if (!best || r.bottom > best.r.bottom + 8 ||
          (Math.abs(r.bottom - best.r.bottom) <= 8 && t.length < best.t.length)) {
        best = { el: el, r: r, t: t };
      }
    }
    return best;
  }
  function extractLast() {
    var msgs = messageBlocks();
    var blocks = msgs.blocks;
    var chosen = null;
    var role = "";
    var confidence = "tidak-ditemukan";
    for (var i = blocks.length - 1; i >= 0; i--) {
      var r = (blocks[i].getAttribute("data-message-author-role") || "").toLowerCase();
      if (r === "assistant") { chosen = blocks[i]; role = r; break; }
    }
    if (!chosen && blocks.length) {
      chosen = blocks[blocks.length - 1];
      role = (chosen.getAttribute("data-message-author-role") || "tidak-diketahui").toLowerCase();
    }
    var text = chosen ? textOf(chosen).slice(0, 30000) : "";
    if (chosen) confidence = "penanda";
    if (!chosen) {
      var fb = fallbackBlock(findComposer());
      if (fb) {
        chosen = fb.el;
        role = "tidak-diketahui";
        text = fb.t.slice(0, 30000);
        confidence = "cadangan-rendah";
      }
    }
    var s = scan();
    return {
      found: !!chosen,
      role: role,
      selector: msgs.selector,
      messageCount: blocks.length,
      status: s.status,
      confidence: confidence,
      // Never claim done when nothing was found. Agung's test
      // showed zero messages labelled done, which is wrong.
      done: !!chosen && (s.status === "selesai" || s.status === "siap"),
      text: text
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
  function rectOf(el) {
    var r = el.getBoundingClientRect();
    return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height };
  }
  function composerScope(composer) {
    // Nearest ancestor that still hugs the composer. Climbing stops
    // as soon as an ancestor grows far beyond the composer, so a
    // page-wide form or layout wrapper never becomes the scope.
    var cr = rectOf(composer);
    var scope = composer.parentElement;
    var el = composer.parentElement;
    for (var i = 0; i < 8 && el; i++) {
      var r = rectOf(el);
      if (r.height > cr.height + 140 || r.width > cr.width + 320) break;
      scope = el;
      el = el.parentElement;
    }
    return scope;
  }
  function sendCandidates(composer) {
    var scope = composerScope(composer);
    var cr = rectOf(composer);
    var list = [];
    var els = [];
    var all = buttons();
    for (var i = 0; i < all.length; i++) {
      var el = all[i];
      if (el === composer) continue;
      var r = rectOf(el);
      var inScope = !!(scope && scope.contains(el));
      var nearBox = r.right >= cr.left - 40 && r.left <= cr.right + 200 &&
        r.bottom >= cr.top - 80 && r.top <= cr.bottom + 80;
      if (!inScope && !nearBox) continue;
      els.push(el);
      list.push({
        index: list.length,
        ariaLabel: el.getAttribute("aria-label") || "",
        title: el.getAttribute("title") || "",
        text: textOf(el).slice(0, 200),
        disabled: !!el.disabled || el.getAttribute("aria-disabled") === "true",
        type: (el.getAttribute("type") || "").toLowerCase(),
        inScope: inScope,
        rect: r
      });
    }
    return { list: list, els: els, scopeTag: scope ? scope.tagName.toLowerCase() : "" };
  }
  function candidateDiagnostics(composer) {
    var built = sendCandidates(composer);
    var cr = rectOf(composer);
    var picked = pickSendCandidate(built.list, cr);
    var verdictByIndex = {};
    picked.verdicts.forEach(function (v) { verdictByIndex[v.index] = v.verdict; });
    return {
      scopeTag: built.scopeTag,
      composerRect: { width: Math.round(cr.width), height: Math.round(cr.height) },
      pickedIndex: picked.index,
      pickedTier: picked.tier,
      candidates: built.list.map(function (c) {
        return {
          index: c.index,
          ariaLabel: c.ariaLabel.slice(0, 60),
          title: c.title.slice(0, 60),
          text: c.text.slice(0, 40),
          textLength: c.text.length,
          disabled: c.disabled,
          type: c.type,
          inScope: c.inScope,
          width: Math.round(c.rect.width),
          height: Math.round(c.rect.height),
          dxFromComposerRight: Math.round(c.rect.right - cr.right),
          dyFromComposerCenter: Math.round((c.rect.top + c.rect.height / 2) - (cr.top + cr.height / 2)),
          verdict: verdictByIndex[c.index] || ""
        };
      })
    };
  }
  function findSendButton(composer) {
    var built = sendCandidates(composer);
    var picked = pickSendCandidate(built.list, rectOf(composer));
    if (picked.index === -1) return { button: null, picked: picked, built: built };
    return { button: built.els[picked.index], picked: picked, built: built };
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
    var found = findSendButton(composer);
    if (!found.button) {
      // Never click anything else and never try Enter blindly.
      // The draft stays in the composer; Agung decides.
      report("send-result", {
        ok: false, stage: "tombol-kirim-tidak-yakin",
        reason: found.picked.reason,
        sendCandidates: candidateDiagnostics(composer)
      });
      return;
    }
    found.button.click();
    report("send-result", {
      ok: true, stage: "tombol-kirim-diklik", path: location.pathname,
      pickedTier: found.picked.tier
    });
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
      if (label.length <= 40 && (label.indexOf("new chat") !== -1 || label.indexOf("chat baru") !== -1 ||
          label.indexOf("percakapan baru") !== -1)) {
        btns[i].click();
        report("new-chat", { ok: true, via: "tombol" });
        setTimeout(function () { reportScan(true); }, 800);
        return;
      }
    }
    report("new-chat", { ok: false, via: "tombol-tidak-ditemukan" });
  }
  function domStructure() {
    // Structure-only snapshot Agung can safely share: attribute
    // names, role values, frequent class tokens, and a shallow
    // skeleton of the main scroll container with text lengths.
    // No text content is included anywhere.
    var dataAttrs = {}, roles = {}, classes = {};
    var all = document.querySelectorAll("*");
    var limit = Math.min(all.length, 6000);
    for (var i = 0; i < limit; i++) {
      var el = all[i];
      for (var j = 0; j < el.attributes.length; j++) {
        var name = el.attributes[j].name;
        if (name.indexOf("data-") === 0) dataAttrs[name] = (dataAttrs[name] || 0) + 1;
      }
      var role = el.getAttribute && el.getAttribute("role");
      if (role) roles[role] = (roles[role] || 0) + 1;
      if (typeof el.className === "string" && el.className) {
        var toks = el.className.split(/\s+/);
        for (var k = 0; k < toks.length; k++) {
          var tok = toks[k];
          if (tok && tok.length <= 60) classes[tok] = (classes[tok] || 0) + 1;
        }
      }
    }
    function topCounts(obj, n) {
      return Object.keys(obj).map(function (key) { return [key, obj[key]]; })
        .sort(function (a, b) { return b[1] - a[1]; }).slice(0, n)
        .map(function (pair) { return pair[0] + " x" + pair[1]; });
    }
    var scroller = null, bestArea = 0;
    for (var m = 0; m < limit; m++) {
      var cand = all[m];
      if (cand.scrollHeight > cand.clientHeight + 100 && cand.clientHeight > 200) {
        var area = cand.clientWidth * cand.clientHeight;
        if (area > bestArea) { bestArea = area; scroller = cand; }
      }
    }
    function skeleton(el, depth) {
      if (!el || depth > 3) return null;
      var node = {
        tag: el.tagName.toLowerCase(),
        cls: typeof el.className === "string" ? el.className.slice(0, 120) : "",
        role: el.getAttribute ? (el.getAttribute("role") || "") : "",
        children: el.children.length,
        textLength: textOf(el).length,
        width: Math.round(rectOf(el).width),
        height: Math.round(rectOf(el).height)
      };
      if (depth < 3) {
        node.kids = [];
        for (var c = 0; c < Math.min(el.children.length, 30); c++) {
          node.kids.push(skeleton(el.children[c], depth + 1));
        }
      }
      return node;
    }
    return {
      elementCount: all.length,
      scanned: limit,
      dataAttributes: topCounts(dataAttrs, 60),
      roles: topCounts(roles, 40),
      classTokens: topCounts(classes, 60),
      scroller: scroller ? skeleton(scroller, 0) : null
    };
  }
  function diagnostics() {
    var s = scan();
    var labels = buttons().map(labelOf)
      .filter(function (l) { return l && l.length <= 60; })
      .slice(0, 60);
    var composer = findComposer();
    report("diagnostics", {
      status: s.status, reason: s.reason, markers: s.markers,
      buttonLabels: labels,
      sendCandidates: composer ? candidateDiagnostics(composer) : null,
      domStructure: domStructure()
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
