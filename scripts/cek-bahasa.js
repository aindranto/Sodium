// Cek dwibahasa Sodium (v0.23.0): paritas kamus id/en,
// placeholder, jamak, kunci data-i18n dan t(), pemindaian
// string Indonesia hardcoded yang belum tercakup kamus atau
// pola runtime, dan laporan pseudo-localization teks panjang.
//
// Jalankan: node scripts/cek-bahasa.js
// Keluar bukan nol bila ada yang tidak sepasang atau string
// hardcoded belum ditinjau. Pengecualian pemindaian ada di
// PENGECUALIAN dengan alasan; tambah hanya sesudah ditinjau.
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const ROOT = path.join(__dirname, "..");
let gagal = 0;
function laporkan(judul, daftar) {
  if (!daftar.length) {
    console.log(`OK  ${judul}`);
    return;
  }
  gagal += daftar.length;
  console.log(`GAGAL  ${judul} (${daftar.length})`);
  for (const d of daftar.slice(0, 60)) console.log(`  - ${d}`);
  if (daftar.length > 60) console.log(`  ... dan ${daftar.length - 60} lagi`);
}

function muatKamus(file, nama) {
  const sandbox = { window: {} };
  vm.runInNewContext(fs.readFileSync(path.join(ROOT, file), "utf8"), sandbox);
  return sandbox.window[nama] || {};
}
const ID = muatKamus("ui/lang/id.js", "SODIUM_LANG_ID");
const EN = muatKamus("ui/lang/en.js", "SODIUM_LANG_EN");
const kunciId = Object.keys(ID).sort();
const kunciEn = Object.keys(EN).sort();
console.log(`Kamus: ${kunciId.length} kunci id, ${kunciEn.length} kunci en.`);

// 1. Paritas kunci.
laporkan("paritas kunci id/en", [
  ...kunciId.filter((k) => !(k in EN)).map((k) => `hanya di id: ${k}`),
  ...kunciEn.filter((k) => !(k in ID)).map((k) => `hanya di en: ${k}`),
]);

// 2. Nilai kosong dan placeholder sepasang.
const placeholder = (teks) =>
  (String(teks).match(/\{[a-zA-Z]+\}/g) || []).sort().join(",");
laporkan(
  "nilai tidak kosong",
  kunciId
    .filter((k) => !String(ID[k]).trim() || !String(EN[k] || "").trim())
    .map((k) => `kosong: ${k}`)
);
laporkan(
  "placeholder sepasang",
  kunciId
    .filter((k) => k in EN && placeholder(ID[k]) !== placeholder(EN[k]))
    .map((k) => `${k}: id ${placeholder(ID[k])} vs en ${placeholder(EN[k])}`)
);

// 3. Jamak: setiap .one berpasangan .other di dua bahasa.
const jamak = [];
for (const k of kunciId) {
  if (k.endsWith(".one") && !(k.slice(0, -4) + ".other" in ID))
    jamak.push(`id tanpa other: ${k}`);
  if (k.endsWith(".other") && !(k.slice(0, -6) + ".one" in ID))
    jamak.push(`id tanpa one: ${k}`);
}
for (const k of kunciEn) {
  if (k.endsWith(".one") && !(k.slice(0, -4) + ".other" in EN))
    jamak.push(`en tanpa other: ${k}`);
  if (k.endsWith(".other") && !(k.slice(0, -6) + ".one" in EN))
    jamak.push(`en tanpa one: ${k}`);
}
laporkan("jamak one/other berpasangan", jamak);

// 4. Glosarium terkunci.
const glosarium = [
  ["keepAwake.title", "Running service limit"],
  ["freeRam.title", "Free up RAM"],
  ["quiet.title", "Quiet mode"],
  ["quiet.scheduleTitle", "Quiet schedule"],
  ["settings.sectionAdblock", "YouTube script"],
];
laporkan(
  "glosarium Inggris",
  glosarium
    .filter(([k, v]) => EN[k] !== v)
    .map(([k, v]) => `${k} harus "${v}", sekarang "${EN[k]}"`)
);

// 5. Kunci yang dirujuk HTML dan t() harus ada.
function baca(file) {
  return fs.readFileSync(path.join(ROOT, file), "utf8");
}
const html = baca("ui/index.html");
const rujukHtml = new Set();
for (const m of html.matchAll(/data-i18n(?:-[a-z-]+)?="([^"]+)"/g))
  rujukHtml.add(m[1]);
laporkan(
  "kunci data-i18n ada di kamus",
  [...rujukHtml].filter((k) => !(k in ID)).map((k) => `hilang: ${k}`)
);
const rujukT = new Set();
for (const file of ["ui/main.js", "ui/i18n.js"]) {
  for (const m of baca(file).replace(/\/\*[\s\S]*?\*\//g, "").split("\n").filter((b) => !/^\s*\/\//.test(b)).join("\n").matchAll(/\bt\("([a-zA-Z0-9_.]+)"/g))
    rujukT.add(m[1]);
}
laporkan(
  "kunci t() ada di kamus",
  [...rujukT]
    .filter((k) => !(k in ID) && !(k + ".other" in ID))
    .map((k) => `hilang: ${k}`)
);

// 6. Pemindaian hardcoded. String Indonesia yang tampil harus
// tercakup: nilai persis kamus id, pola kamus berparameter,
// potongan nilai kamus (fragmen gabungan dinamis), atau daftar
// pengecualian yang sudah ditinjau di bawah.
const KATA_ID = new Set(
  (
    "yang dan atau untuk dengan tanpa dari pada ini itu tidak akan sudah belum " +
    "bisa dapat harus perlu jangan hanya juga lagi saja dulu nanti sekarang " +
    "saat ketika karena jika kalau maka agar supaya seperti lebih kurang paling " +
    "semua setiap beberapa banyak sedikit lain baru lama pertama kedua " +
    "buka tutup tambah hapus simpan batal keluar masuk pilih ganti ubah buat " +
    "lihat tampil sembunyi hidup mati aktif nonaktif senyap tenang kunci " +
    "layanan kelompok tema bahasa pengaturan unduhan notifikasi pesan " +
    "berkas nama alamat kata sandi pengguna akun jendela layar " +
    "gagal berhasil selesai berjalan berhenti mulai lanjut jeda " +
    "periksa coba ulangi tunggu muat kirim terima pasang lepas " +
    "hari jam menit detik kemarin besok pagi malam jadwal " +
    "bebaskan memori ruang disk jaringan akses izin " +
    "gambar suara ikon warna ukuran lebar tinggi kecil besar " +
    "aman berbahaya peringatan galat rusak hilang ditemukan cocok " +
    "impor ekspor cadangan pulihkan unduh unggah salin tempel " +
    "cari hasil kata kunci pintasan tombol bilah " +
    "selamat datang terima kasih silakan mohon maaf halo " +
    "isi kosong penuh bebas sibuk istirahat tidur bangun " +
    "gratis bayar harga versi pembaruan rilis catatan " +
    "tandai baca belum dibaca arsip sematkan lepas sematan " +
    "sembunyikan tampilkan perkecil perbesar gulir seret " +
    "kembali berikutnya sebelumnya terakhir awal akhir " +
    "kiri kanan atas bawah tengah samping depan belakang " +
    "cepat lambat mudah sulit ringan berat gelap terang " +
    "sistem bawaan khusus umum keamanan tampilan tentang " +
    "pemblokir iklan pelacak privasi riwayat sesi profil " +
    "halaman situs tautan alamat surel telepon nomor " +
    "pasti yakin setuju tolak izinkan blokir lewati " +
    "wajib opsional contoh petunjuk bantuan panduan langkah " +
    "sekali selalu pernah tidak pernah setiap hari kerja " +
    "senin selasa rabu kamis jumat sabtu minggu " +
    "januari februari maret april mei juni juli agustus september oktober november desember " +
    "baru saja lalu yang lalu terhubung terputus memuat menghubungkan"
  ).split(/\s+/)
);

// Pengecualian ditinjau: pola baris/konten yang memang bukan
// teks chrome yang harus diterjemahkan.
const PENGECUALIAN = [
  // Sinonim pencarian Pengaturan dan perintah cepat: dwibahasa
  // dengan sengaja, bukan teks tampil.
  { pola: /keys:/, alasan: "sinonim pencarian dwibahasa" },
  { pola: /["'][.\[#-]/, alasan: "selector CSS" },
  { pola: /section: "|group: "/, alasan: "id seksi/grup Pengaturan" },
  { pola: /keywords\s*:/, alasan: "kata kunci perintah cepat dwibahasa" },
  // Nama layanan katalog dan merek: tidak diterjemahkan.
  { pola: /^\s*\{ name: "/, alasan: "katalog layanan/merek" },
  // Kunci penyimpanan, nama command, selector, kelas CSS.
  { pola: /sodium\.[a-zA-Z]/, alasan: "kunci config" },
  // Komentar sudah dibuang sebelum pindai; baris ini jaga-jaga.
  { pola: /^\s*\/\//, alasan: "komentar" },
  { pola: /^\s*\*/, alasan: "komentar blok" },
];

// Literal id internal yang kebetulan kata Indonesia: id seksi
// dan grup Pengaturan, bukan teks tampil.
const LITERAL_ID_INTERNAL = new Set(["umum", "bahasa"]);

const nilaiId = Object.values(ID);
const nilaiSet = new Set(nilaiId.map((v) => v.trim()));
const polaKamus = nilaiId
  .filter((v) => v.includes("{"))
  .map(
    (v) =>
      new RegExp(
        "^" +
          v
            .replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
            .replace(/\\\{[a-zA-Z]+\\\}/g, ".+?") +
          "$"
      )
  );

function tercakup(teks) {
  const t = teks.trim().replace(/^["']+|["']+$/g, "").trim();
  if (nilaiSet.has(t)) return true;
  if (polaKamus.some((re) => re.test(t))) return true;
  // Fragmen gabungan dinamis: potongan berarti dari nilai kamus,
  // atau nilai kamus utuh di dalam string yang lebih panjang.
  if (t.length >= 4 && nilaiId.some((v) => v.includes(t))) return true;
  if (nilaiId.some((v) => v.length >= 8 && t.includes(v))) return true;
  return false;
}

function adaKataIndonesia(teks) {
  const kata = teks
    .toLowerCase()
    .replace(/[^a-zà-ÿ\s-]/g, " ")
    .split(/[\s-]+/)
    .filter(Boolean);
  // Satu kata Indonesia kuat cukup untuk string pendek; string
  // panjang butuh dua supaya nama/merek tidak ikut tertandai.
  const cocok = kata.filter((k) => KATA_ID.has(k));
  return kata.length <= 3 ? cocok.length >= 1 : cocok.length >= 2;
}

function buangKomentarJs(src) {
  return src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .split("\n")
    .map((baris) => {
      // Buang komentar // di luar string secara kasar: cukup
      // untuk pemindaian, string berisi // (URL) tetap utuh
      // karena didahului tanda kutip pada baris yang sama.
      const idx = baris.indexOf("//");
      if (idx === -1) return baris;
      const sebelum = baris.slice(0, idx);
      const kutip = (sebelum.match(/"/g) || []).length;
      return kutip % 2 === 1 ? baris : sebelum;
    })
    .join("\n");
}

function literalString(src) {
  const hasil = [];
  const re = /"((?:[^"\\\n]|\\.)*)"|'((?:[^'\\\n]|\\.)*)'|`((?:[^`\\]|\\.)*)`/g;
  let m;
  while ((m = re.exec(src))) {
    const teks = (m[1] ?? m[2] ?? m[3] ?? "")
      .replace(/\$\{[^}]*\}/g, " ")
      .replace(/\\n/g, " ")
      .replace(/\\"/g, '"')
      .replace(/\\'/g, "'");
    if (teks.trim().length >= 3) hasil.push(teks);
  }
  return hasil;
}

function pindai(file, ambilLiteral) {
  const src = baca(file);
  const temuan = [];
  const barisSrc = src.split("\n");
  for (const teks of ambilLiteral(src)) {
    if (LITERAL_ID_INTERNAL.has(teks.trim())) continue;
    if (!adaKataIndonesia(teks)) continue;
    if (tercakup(teks)) continue;
    // Baris asal untuk cek pengecualian.
    const potong = teks.trim().slice(0, 40);
    const baris = barisSrc.find((b) => b.includes(potong)) || "";
    const kecuali = PENGECUALIAN.find((p) => p.pola.test(baris));
    if (kecuali) continue;
    temuan.push(`${file}: ${JSON.stringify(teks.trim().slice(0, 90))}`);
  }
  return [...new Set(temuan)];
}

const hardcoded = [
  ...pindai("ui/main.js", (src) => literalString(buangKomentarJs(src))),
  ...pindai("ui/icons.js", (src) => literalString(buangKomentarJs(src))),
  ...pindai("src-tauri/src/lib.rs", (src) =>
    literalString(
      src
        .split("\n")
        .filter((b) => !/^\s*\/\//.test(b))
        .join("\n")
    )
  ),
  // HTML: teks daun dan atribut title/aria-label/placeholder.
  ...pindai("ui/index.html", (src) => {
    const bersih = src.replace(/<!--[\s\S]*?-->/g, "").replace(/&amp;/g, "&").replace(/&gt;/g, ">").replace(/&lt;/g, "<").replace(/&quot;/g, '"');
    const teks = [];
    for (const m of bersih.matchAll(/>([^<]+)</g)) teks.push(m[1]);
    for (const m of bersih.matchAll(
      /\s(?:title|aria-label|placeholder|alt)="([^"]+)"/g
    ))
      teks.push(m[1]);
    return teks.filter((t) => t.trim().length >= 3);
  }),
];
laporkan("hardcoded Indonesia belum tercakup/ditinjau", hardcoded);

// 7. Pseudo-localization: Inggris diperpanjang 40 persen,
// ditandai kurung. Laporan teks terpanjang dan label pendek
// yang jauh lebih panjang, untuk cek tombol/panel sempit.
console.log("\nPseudo-localization (Inggris +40 persen):");
const pseudo = (teks) => {
  const isi = String(teks).replace(/\{[a-zA-Z]+\}/g, "XX");
  const tambah = "·".repeat(Math.ceil(isi.length * 0.4));
  return `⟦${isi}${tambah}⟧`;
};
const terpanjang = kunciId
  .map((k) => [k, EN[k].length, ID[k].length])
  .sort((a, b) => b[1] - a[1])
  .slice(0, 10);
for (const [k, en, id] of terpanjang)
  console.log(`  panjang en ${en} (id ${id}) ${k}: ${pseudo(EN[k]).slice(0, 110)}`);
const labelRisiko = kunciId
  .filter((k) => ID[k].length <= 16 && EN[k].length >= ID[k].length * 1.7)
  .map((k) => [k, ID[k], EN[k]])
  .sort((a, b) => b[2].length - a[2].length)
  .slice(0, 15);
console.log("  label pendek Inggris jauh lebih panjang:");
for (const [k, id, en] of labelRisiko)
  console.log(`  - ${k}: "${id}" -> "${en}" (${pseudo(en)})`);
const rasio = kunciId.map((k) => EN[k].length / Math.max(1, ID[k].length));
const rata = rasio.reduce((a, b) => a + b, 0) / rasio.length;
console.log(
  `  rasio panjang en/id rata-rata ${rata.toFixed(2)}, maks ${Math.max(...rasio).toFixed(2)}.`
);

console.log(
  gagal === 0
    ? "\nSemua cek bahasa lolos."
    : `\n${gagal} masalah bahasa ditemukan.`
);
process.exit(gagal === 0 ? 0 : 1);
