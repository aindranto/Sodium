// Kru Uji Dev UI. Mesin estafet ada di sini, Rust hanya
// membuka panel dan meneruskan perintah probe ke muse.ai.
(function () {
  "use strict";
  var invoke = window.__TAURI__.core.invoke;
  var listen = window.__TAURI__.event.listen;
  var PANELS = ["kru-1", "kru-2"];
  var state = {};
  PANELS.forEach(function (p) {
    state[p] = {
      started: false, status: "belum-mulai", reason: "", url: "",
      lastExtract: null, sendVerified: null, markers: null
    };
  });
  var logEntries = [];
  var relay = { running: false, stop: false };

  function $(id) { return document.getElementById(id); }
  function card(panel) { return $("card-" + panel); }
  function now() { return new Date().toLocaleTimeString("id-ID"); }
  function addLog(kind, title, detail) {
    var entry = { when: now(), kind: kind, title: title, detail: detail || "" };
    logEntries.push(entry);
    var div = document.createElement("div");
    div.className = "log-entry" + (kind === "lolos" ? " pass" : kind === "gagal" ? " fail" : "");
    var head = document.createElement("div");
    head.innerHTML = "";
    var when = document.createElement("span");
    when.className = "when";
    when.textContent = entry.when + " ";
    var strong = document.createElement("strong");
    strong.textContent = title;
    head.appendChild(when);
    head.appendChild(strong);
    div.appendChild(head);
    if (entry.detail) {
      var body = document.createElement("div");
      body.textContent = entry.detail;
      div.appendChild(body);
    }
    var log = $("log");
    log.insertBefore(div, log.firstChild);
    return entry;
  }
  var STATUS_LABEL = {
    "belum-mulai": "belum mulai",
    "belum-login": "belum login",
    "siap": "siap",
    "sedang-bekerja": "sedang bekerja",
    "selesai": "selesai",
    "butuh-approval": "butuh approval",
    "kena-batas": "kena batas",
    "error": "error",
    "tidak-yakin": "tidak yakin"
  };
  function paintPanel(panel) {
    var s = state[panel];
    var badge = card(panel).querySelector("[data-status]");
    badge.textContent = STATUS_LABEL[s.status] || s.status;
    badge.className = "badge" +
      (s.status === "siap" || s.status === "selesai" ? " ok" :
       s.status === "sedang-bekerja" ? " work" :
       ["butuh-approval", "kena-batas", "error", "belum-login"].indexOf(s.status) !== -1 ? " bad" : "");
    card(panel).querySelector("[data-url]").textContent =
      s.started ? (s.url || "panel berjalan, alamat belum terbaca") : "panel belum berjalan";
    card(panel).querySelector("[data-reason]").textContent = s.reason || "";
  }
  function pathOf(url) {
    try { return new URL(url).pathname; } catch (e) { return ""; }
  }
  function probe(panel, command) {
    return invoke("probe_command", { panel: panel, command: command });
  }
  function sleep(ms) { return new Promise(function (r) { setTimeout(r, ms); }); }

  PANELS.forEach(function (panel) {
    card(panel).addEventListener("click", async function (ev) {
      var btn = ev.target.closest("button[data-act]");
      if (!btn) return;
      var act = btn.getAttribute("data-act");
      try {
        if (act === "start") {
          var proxy = card(panel).querySelector("[data-proxy]").value;
          await invoke("start_panel", { panel: panel, proxy: proxy });
          state[panel].started = true;
          state[panel].status = "tidak-yakin";
          state[panel].reason = proxy.trim()
            ? "panel dimulai dengan proxy, menunggu laporan halaman"
            : "panel dimulai tanpa proxy, menunggu laporan halaman";
          addLog("info", panel + " dimulai", proxy.trim() ? "dengan proxy" : "tanpa proxy");
        } else if (act === "stop") {
          await invoke("stop_panel", { panel: panel });
          state[panel].started = false;
          state[panel].status = "belum-mulai";
          state[panel].reason = "";
          state[panel].url = "";
          addLog("info", panel + " ditutup", "");
        } else if (act === "home") {
          await invoke("panel_navigate", { panel: panel, url: "https://muse.ai/" });
        } else if (act === "newchat") {
          await probe(panel, { cmd: "new-chat" });
        } else if (act === "scan") {
          await probe(panel, { cmd: "scan" });
        } else if (act === "diag") {
          await probe(panel, { cmd: "diagnostics" });
        }
      } catch (e) {
        addLog("gagal", panel + " " + act + " gagal", String(e));
      }
      paintPanel(panel);
    });
  });

  listen("panel-url", function (e) {
    var p = e.payload;
    if (!state[p.panel]) return;
    state[p.panel].url = p.url;
    paintPanel(p.panel);
  });
  listen("panel-link", function (e) {
    addLog("info", e.payload.panel + " membuka tautan jendela baru, ditahan", e.payload.url);
  });
  listen("probe-report", function (e) {
    var p = e.payload;
    var s = state[p.panel];
    if (!s) return;
    var d = p.data || {};
    if (p.kind === "status") {
      var changed = s.status !== d.status;
      s.status = d.status;
      s.reason = d.reason || "";
      s.markers = d.markers || null;
      if (d.markers && d.markers.path) {
        s.url = "https://muse.ai" + d.markers.path;
      }
      if (changed) {
        addLog(d.status === "butuh-approval" ? "gagal" : "info",
          p.panel + " status " + (STATUS_LABEL[d.status] || d.status), d.reason || "");
        if (d.status === "butuh-approval") {
          relay.stop = true;
          $("relay-state").textContent =
            "Berhenti. Panel " + p.panel + " butuh approval. Tangani sendiri di panel, aplikasi tidak menyetujui apa pun.";
        }
      }
      paintPanel(p.panel);
    } else if (p.kind === "hello") {
      addLog("info", p.panel + " probe aktif di muse.ai", d.path || "");
    } else if (p.kind === "extract") {
      s.lastExtract = d;
      $("extract-meta").textContent =
        p.panel + ", peran terbaca " + (d.role || "tidak diketahui") +
        ", jumlah pesan terbaca " + d.messageCount +
        ", status " + (STATUS_LABEL[d.status] || d.status) +
        (!d.found
          ? ", balasan tidak ditemukan, tidak yakin"
          : (d.done ? ", balasan ditandai selesai" : ", balasan belum ditandai selesai")) +
        ", keyakinan " + (d.confidence || "tidak diketahui") +
        ", penanda " + (d.selector || "tidak ada") +
        (d.suspectTruncated ? ", DUGAAN TERPOTONG: " + (d.suspectReason || "") : "");
      $("extract-text").value = d.text || "";
      addLog(!d.found || d.suspectTruncated ? "gagal" : "info",
        p.panel + " balasan ditarik",
        d.found ? d.text.length + " karakter, keyakinan " +
                  (d.confidence || "tidak diketahui") +
                  ", selesai: " + (d.done ? "ya" : "belum") +
                  (d.suspectTruncated
                    ? ", DUGAAN TERPOTONG: " + (d.suspectReason || "") +
                      ". Ekspor diagnostik dan kirim ke Vega."
                    : "")
                : "tidak ada blok pesan yang dikenali");
    } else if (p.kind === "send-result") {
      addLog(d.ok ? "info" : "gagal", p.panel + " kirim: " + d.stage,
        JSON.stringify(d));
    } else if (p.kind === "send-verified") {
      s.sendVerified = d;
      addLog(d.ok ? "lolos" : "gagal",
        p.panel + (d.ok ? " pesan terbukti muncul" : " pesan tidak terbukti muncul"),
        JSON.stringify(d));
    } else if (p.kind === "new-chat") {
      addLog(d.ok ? "info" : "gagal", p.panel + " chat baru: " + d.via, "");
      if (!d.ok) {
        invoke("panel_navigate", { panel: p.panel, url: "https://muse.ai/" })
          .catch(function (err) { addLog("gagal", p.panel + " ke muse.ai gagal", String(err)); });
      }
    } else if (p.kind === "diagnostics") {
      addLog("info", p.panel + " diagnostik penanda",
        "status " + d.status + ". Penanda: " + JSON.stringify(d.markers) +
        " Label tombol: " + (d.buttonLabels || []).join(" | ") +
        " Kandidat tombol kirim: " + JSON.stringify(d.sendCandidates || null) +
        " Struktur DOM: " + JSON.stringify(d.domStructure || null));
    }
  });

  async function sendTo(panel, text, fillOnly) {
    var expectedPath = pathOf(state[panel].url);
    state[panel].sendVerified = null;
    await probe(panel, {
      cmd: "send", text: text, fillOnly: !!fillOnly,
      expectedPath: expectedPath || undefined
    });
  }
  $("btn-send").addEventListener("click", async function () {
    var panel = $("send-target").value;
    var text = $("send-text").value.trim();
    if (!text) { addLog("gagal", "kirim dibatalkan", "isi pesan kosong"); return; }
    try { await sendTo(panel, text, false); }
    catch (e) { addLog("gagal", panel + " kirim ditolak", String(e)); }
  });
  $("btn-fill").addEventListener("click", async function () {
    var panel = $("send-target").value;
    var text = $("send-text").value.trim();
    if (!text) { addLog("gagal", "isi draft dibatalkan", "isi pesan kosong"); return; }
    try { await sendTo(panel, text, true); }
    catch (e) { addLog("gagal", panel + " isi draft ditolak", String(e)); }
  });
  document.querySelectorAll("button[data-extract]").forEach(function (btn) {
    btn.addEventListener("click", async function () {
      var panel = btn.getAttribute("data-extract");
      try { await probe(panel, { cmd: "extract" }); }
      catch (e) { addLog("gagal", panel + " tarik balasan ditolak", String(e)); }
    });
  });

  function readyPanels() {
    return PANELS.filter(function (p) {
      return state[p].started &&
        (state[p].status === "siap" || state[p].status === "selesai");
    });
  }
  async function waitDone(panel, timeoutMs, label, textBeforeSend) {
    var started = Date.now();
    var lastText = "";
    var stable = 0;
    await sleep(6000);
    while (Date.now() - started < timeoutMs) {
      if (relay.stop) throw new Error("dihentikan Agung atau ketemu approval");
      var s = state[panel];
      if (s.status === "butuh-approval") throw new Error(panel + " butuh approval, berhenti");
      if (s.status === "kena-batas") throw new Error(panel + " kena batas pemakaian, berhenti");
      if (s.status === "belum-login") throw new Error(panel + " belum login, berhenti");
      if (s.status === "selesai" || s.status === "siap") {
        await probe(panel, { cmd: "extract" });
        await sleep(1200);
        var ex = state[panel].lastExtract;
        if (ex && ex.found && ex.text) {
          if (ex.text === lastText) {
            stable++;
            if (stable >= 2) {
              if (ex.suspectTruncated) {
                throw new Error(label + " hasil " + panel +
                  " diduga terpotong (" + (ex.suspectReason || ex.confidence) +
                  "), " + ex.text.length + " karakter. Berhenti, ekspor diagnostik.");
              }
              if (textBeforeSend && ex.text === textBeforeSend) {
                throw new Error(label + " hasil " + panel +
                  " sama persis dengan tarikan sebelum kirim, diduga basi atau terpotong. Berhenti, ekspor diagnostik.");
              }
              return ex;
            }
          } else {
            lastText = ex.text;
            stable = 0;
          }
        }
      }
      $("relay-state").textContent =
        label + " Status " + panel + ": " + (STATUS_LABEL[s.status] || s.status) +
        ". Menunggu balasan selesai dan stabil.";
      await sleep(3000);
    }
    throw new Error(label + " melewati batas waktu");
  }
  async function sendAndWait(panel, text, timeoutMs, label) {
    var before = state[panel].lastExtract;
    var textBeforeSend = before && before.text ? before.text : "";
    await sendTo(panel, text, false);
    var started = Date.now();
    while (!state[panel].sendVerified && Date.now() - started < 20000) {
      if (relay.stop) throw new Error("dihentikan sebelum kirim terbukti");
      await sleep(500);
    }
    if (!state[panel].sendVerified || !state[panel].sendVerified.ok) {
      throw new Error(label + " pesan tidak terbukti terkirim, berhenti tanpa kirim ulang");
    }
    return waitDone(panel, timeoutMs, label, textBeforeSend);
  }

  $("btn-stop").addEventListener("click", function () {
    relay.stop = true;
    $("relay-state").textContent = "Berhenti diminta. Pengiriman berikutnya tidak dilakukan.";
    addLog("info", "tombol berhenti ditekan", "");
  });

  $("btn-relay").addEventListener("click", async function () {
    if (relay.running) return;
    var task = $("relay-task").value.trim();
    if (!task) { addLog("gagal", "estafet dibatalkan", "tugas contoh kosong"); return; }
    var ready = readyPanels();
    if (ready.length < 2) {
      addLog("gagal", "estafet dibatalkan",
        "kedua panel harus berjalan dan berstatus siap atau selesai. Siap sekarang: " +
        (ready.join(", ") || "tidak ada"));
      return;
    }
    var timeoutMs = Math.max(1, Number($("relay-timeout").value) || 5) * 60000;
    relay.running = true;
    relay.stop = false;
    $("btn-stop").disabled = false;
    $("btn-relay").disabled = true;
    $("relay-plan").value = "";
    $("relay-result").value = "";
    try {
      $("relay-state").textContent = "Koordinator kru-1 menganalisis dan membagi tugas.";
      var coordPrompt =
        "Kamu koordinator untuk satu tugas uji. Analisis tugas ini, lalu bagikan ke satu member bernama kru-2.\n\n" +
        "Tugas dari Agung:\n" + task + "\n\n" +
        "Balas HANYA dengan JSON valid tanpa teks lain, bentuk persis:\n" +
        '{"tugas":"judul singkat","member":[{"akun":"kru-2","peran":"peran member","tugas":"tugas persisnya","bahan":"bahan yang dipakai","hasil":"bentuk hasil yang diminta","batas":"batas yang tidak boleh dilampaui","selesai":"tanda selesai yang bisa diperiksa","menunggu":[]}]}\n\n' +
        "Peran dan tugas member wajib jelas. Jangan memakai alat apa pun untuk langkah ini.";
      var coordReply = await sendAndWait("kru-1", coordPrompt, timeoutMs, "Langkah koordinator.");
      var parsed = window.KruPlan.parsePlan(coordReply.text);
      if (!parsed.ok) throw new Error("rencana koordinator tidak terbaca: " + parsed.error);
      $("relay-plan").value = JSON.stringify(parsed.plan, null, 2);
      var errors = window.KruPlan.validatePlan(parsed.plan, PANELS, readyPanels());
      if (errors.length) {
        throw new Error("rencana ditolak pemeriksaan: " + errors.join("; "));
      }
      var member = parsed.plan.member[0];
      if (member.akun !== "kru-2") {
        throw new Error("uji ini hanya satu member kru-2, rencana menyebut " + member.akun);
      }
      addLog("lolos", "rencana koordinator terbaca dan lolos pemeriksaan",
        "peran " + member.peran + ", tugas " + member.tugas);
      if (relay.stop) throw new Error("dihentikan sebelum member berangkat");
      $("relay-state").textContent = "Member kru-2 bekerja: " + member.peran + ".";
      var memberPrompt =
        "Kamu member kru-2 dalam satu tugas uji.\n" +
        "Peranmu: " + member.peran + "\n" +
        "Tugasmu: " + member.tugas + "\n" +
        "Bahan: " + member.bahan + "\n" +
        "Bentuk hasil: " + member.hasil + "\n" +
        "Batas: " + member.batas + "\n" +
        "Tanda selesai: " + member.selesai + "\n\n" +
        "Tugas asal dari Agung:\n" + task;
      var memberReply = await sendAndWait("kru-2", memberPrompt, timeoutMs, "Langkah member.");
      $("relay-result").value = "Hasil kru-2:\n\n" + memberReply.text;
      addLog("lolos", "hasil member tertarik", memberReply.text.length + " karakter, keyakinan " + (memberReply.confidence || "tidak diketahui"));
      if ($("relay-summary").checked && !relay.stop) {
        $("relay-state").textContent = "Koordinator kru-1 merangkum hasil member.";
        var summaryPrompt =
          "Member kru-2 selesai. Rangkum hasilnya untuk Agung, sebut apakah tanda selesai terpenuhi.\n\n" +
          "Tanda selesai: " + member.selesai + "\n\nHasil kru-2:\n" + memberReply.text;
        var summary = await sendAndWait("kru-1", summaryPrompt, timeoutMs, "Langkah rangkuman.");
        $("relay-result").value += "\n\nRangkuman koordinator:\n\n" + summary.text;
        addLog("lolos", "rangkuman koordinator tertarik", summary.text.length + " karakter, keyakinan " + (summary.confidence || "tidak diketahui"));
      }
      $("relay-state").textContent = "Estafet selesai. Periksa rencana, hasil, dan catatan sebelum menilai lolos.";
      addLog("lolos", "estafet satu langkah selesai", "");
    } catch (e) {
      $("relay-state").textContent = "Estafet berhenti: " + e.message;
      addLog("gagal", "estafet berhenti", e.message);
    } finally {
      relay.running = false;
      $("btn-stop").disabled = true;
      $("btn-relay").disabled = false;
    }
  });

  function manualLog(kind) {
    var item = $("log-item").value;
    var note = $("log-note").value.trim();
    addLog(kind, "butir " + item + " dicatat " + kind, note);
    $("log-note").value = "";
  }
  $("btn-log-pass").addEventListener("click", function () { manualLog("lolos"); });
  $("btn-log-fail").addEventListener("click", function () { manualLog("gagal"); });
  $("btn-export").addEventListener("click", async function () {
    var lines = ["# Catatan uji Kru Uji Dev", ""];
    logEntries.forEach(function (e) {
      lines.push("- " + e.when + " [" + e.kind + "] " + e.title +
        (e.detail ? "\n  " + e.detail.replace(/\n/g, "\n  ") : ""));
    });
    lines.push("", "## Rencana koordinator", "", $("relay-plan").value || "(kosong)");
    lines.push("", "## Hasil estafet", "", $("relay-result").value || "(kosong)");
    try {
      var path = await invoke("export_log", { content: lines.join("\n") });
      addLog("info", "catatan diekspor", path);
    } catch (e) {
      addLog("gagal", "ekspor catatan gagal", String(e));
    }
  });

  PANELS.forEach(paintPanel);
  invoke("app_info").then(function (info) {
    $("app-info").textContent =
      info.name + " " + info.version + ", identitas " + info.identifier +
      ", data di " + info.dataDir;
  }).catch(function () {});
  addLog("info", "Kru Uji Dev siap", "mulai kedua panel, lalu login sendiri di tiap panel");
})();
