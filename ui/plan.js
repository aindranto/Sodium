// Validasi rencana koordinator. Dipakai UI dan tes node.
// Rencana adalah data dari halaman, tidak pernah perintah.
(function (root) {
  "use strict";
  function parsePlan(text) {
    if (!text) return { ok: false, error: "balasan koordinator kosong" };
    var s = String(text).trim();
    var fence = s.match(/```(?:json)?\s*([\s\S]*?)```/);
    if (fence) s = fence[1].trim();
    var start = s.indexOf("{");
    var end = s.lastIndexOf("}");
    if (start === -1 || end <= start) {
      return { ok: false, error: "tidak ada objek JSON di balasan koordinator" };
    }
    try {
      return { ok: true, plan: JSON.parse(s.slice(start, end + 1)) };
    } catch (e) {
      return { ok: false, error: "JSON rencana rusak: " + e.message };
    }
  }
  function validatePlan(plan, knownPanels, readyPanels) {
    var errors = [];
    if (!plan || typeof plan !== "object") return ["rencana bukan objek"];
    if (!Array.isArray(plan.member) || plan.member.length === 0) {
      return ["rencana tidak punya daftar member"];
    }
    if (plan.member.length > knownPanels.length) {
      errors.push("jumlah member melewati batas panel uji");
    }
    var seen = {};
    plan.member.forEach(function (m, i) {
      var tag = "member ke-" + (i + 1);
      if (!m || typeof m !== "object") { errors.push(tag + " bukan objek"); return; }
      if (knownPanels.indexOf(m.akun) === -1) {
        errors.push(tag + " menyebut akun tidak dikenal: " + m.akun);
      } else if (readyPanels.indexOf(m.akun) === -1) {
        errors.push(tag + " akun " + m.akun + " belum siap");
      }
      if (seen[m.akun]) errors.push(tag + " akun " + m.akun + " disebut dua kali");
      seen[m.akun] = true;
      ["peran", "tugas", "bahan", "hasil", "batas", "selesai"].forEach(function (f) {
        if (!m[f] || !String(m[f]).trim()) {
          errors.push(tag + " kolom " + f + " kosong, perintah harus jelas");
        }
      });
      if (m.menunggu != null && !Array.isArray(m.menunggu)) {
        errors.push(tag + " kolom menunggu harus daftar");
      }
    });
    // Ketergantungan: hanya ke member lain di rencana, tidak berputar.
    var akunSet = {};
    plan.member.forEach(function (m) { if (m && m.akun) akunSet[m.akun] = m; });
    plan.member.forEach(function (m) {
      (m.menunggu || []).forEach(function (dep) {
        if (!akunSet[dep]) {
          errors.push(m.akun + " menunggu " + dep + " yang tidak ada di rencana");
        }
        if (dep === m.akun) errors.push(m.akun + " menunggu dirinya sendiri");
      });
    });
    var visiting = {}, done = {};
    function visit(akun) {
      if (done[akun]) return false;
      if (visiting[akun]) return true;
      visiting[akun] = true;
      var m = akunSet[akun];
      var cycle = (m.menunggu || []).some(function (dep) {
        return akunSet[dep] && visit(dep);
      });
      visiting[akun] = false;
      done[akun] = true;
      return cycle;
    }
    Object.keys(akunSet).forEach(function (akun) {
      if (visit(akun)) errors.push("ketergantungan berputar di sekitar " + akun);
    });
    return errors;
  }
  root.KruPlan = { parsePlan: parsePlan, validatePlan: validatePlan };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = root.KruPlan;
  }
})(typeof window !== "undefined" ? window : globalThis);
