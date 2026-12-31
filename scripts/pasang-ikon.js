#!/usr/bin/env node
// Pasang ikon logo Sodium baru (spiral obat nyamuk, titik kuning
// di ujung luar) ke src-tauri/icons sebelum bundling.
//
// Kenapa ada script ini: workflow CI menggambar ulang ikon lama
// ("Na" kuning) setiap build dan file workflow hanya bisa diubah
// lewat web UI GitHub. Script ini berjalan sebagai
// beforeBuildCommand, sesudah langkah ikon workflow, jadi ikon
// yang dibundel adalah logo baru. Bila workflow nanti diperbarui
// untuk memakai logo baru langsung, script ini boleh dihapus.
//
// Geometri sama dengan paket logo final: spiral 1,65 putaran,
// garis meruncing 40 ke 30, jari-jari 152 ke 32 pada kanvas 512,
// tile penuh tanpa margin. Varian Dev (productName mengandung
// "Dev") memakai titik cincin supaya beda bentuk dari Standard.
// Tanpa dependensi: PNG/ICO/ICNS ditulis langsung.
const fs = require("fs");
const path = require("path");
const zlib = require("zlib");

const ROOT = path.join(__dirname, "..");
const DARK = [20, 22, 26];
const WARM = [247, 243, 232];
const YELLOW = [245, 197, 24];
const TURNS = 1.65, R_OUT = 152, R_IN = 32, W_OUT = 40, W_IN = 30;
const SCALE = 512 / 464; // tile penuh: desain margin diskalakan

function isDev() {
  try {
    const conf = JSON.parse(fs.readFileSync(path.join(ROOT, "src-tauri/tauri.conf.json"), "utf8"));
    return /dev/i.test(conf.productName || "");
  } catch { return false; }
}

// Jarak bertanda ke garis spiral pada koordinat desain 512.
function spiralDist(x, y) {
  const dx = x - 256, dy = y - 256;
  const r = Math.hypot(dx, dy);
  let theta = Math.atan2(dy, dx) * 180 / Math.PI; // -180..180
  let best = Infinity;
  for (let k = -1; k <= 2; k++) {
    const unwrapped = theta + 360 * k; // sudut dari sumbu x
    const t = (unwrapped + 45) / (TURNS * 360);
    if (t < -0.02 || t > 1.02) continue;
    const tc = Math.max(0, Math.min(1, t));
    const rExp = R_OUT + (R_IN - R_OUT) * tc;
    const w = (W_OUT + (W_IN - W_OUT) * tc) / 2;
    // Ujung garis membulat: jarak ke titik ujung bila t di luar 0..1
    let d;
    if (t < 0 || t > 1) {
      const a = (-45 + tc * TURNS * 360) * Math.PI / 180;
      const ex = 256 + rExp * Math.cos(a), ey = 256 + rExp * Math.sin(a);
      d = Math.hypot(x - ex, y - ey) - w;
    } else {
      d = Math.abs(r - rExp) - w;
    }
    if (d < best) best = d;
  }
  return best;
}

function render(size, dev) {
  const SS = 2; // supersample 2x per sumbu
  const big = size * SS;
  const px = new Uint8Array(size * size * 4);
  const dotA = -45 * Math.PI / 180;
  const dotX = 256 + R_OUT * Math.cos(dotA), dotY = 256 + R_OUT * Math.sin(dotA);
  for (let j = 0; j < big; j++) {
    for (let i = 0; i < big; i++) {
      // koordinat kanvas 512 tile penuh -> koordinat desain margin
      const cx = (i + 0.5) / big * 512, cy = (j + 0.5) / big * 512;
      const x = 256 + (cx - 256) / SCALE, y = 256 + (cy - 256) / SCALE;
      // tile membulat penuh: SDF persegi membulat radius 108 (desain)
      const qx = Math.abs(x - 256) - (232 - 108), qy = Math.abs(y - 256) - (232 - 108);
      const tileD = Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - 108;
      let col = null;
      if (tileD <= 0) {
        col = DARK;
        if (spiralDist(x, y) <= 0) col = WARM;
        const dd = Math.hypot(x - dotX, y - dotY);
        if (dev ? (dd <= 30 && dd >= 17) : dd <= 30) col = YELLOW;
        else if (dev && dd < 17) col = DARK;
      }
      if (!col) continue;
      const o = ((j >> 1) * size + (i >> 1)) * 4;
      px[o] += col[0] / (SS * SS); px[o + 1] += col[1] / (SS * SS);
      px[o + 2] += col[2] / (SS * SS); px[o + 3] += 255 / (SS * SS);
    }
  }
  return px;
}

const CRC_TABLE = (() => {
  const t = new Int32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c;
  }
  return t;
})();
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4); len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
  const crc = Buffer.alloc(4); crc.writeUInt32BE(crc32(body));
  return Buffer.concat([len, body, crc]);
}
function png(size, px) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; ihdr[9] = 6; // 8-bit RGBA
  const raw = Buffer.alloc(size * (size * 4 + 1));
  for (let j = 0; j < size; j++) {
    raw[j * (size * 4 + 1)] = 0;
    Buffer.from(px.buffer, j * size * 4, size * 4).copy(raw, j * (size * 4 + 1) + 1);
  }
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", ihdr),
    chunk("IDAT", zlib.deflateSync(raw, { level: 9 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
function ico(pngs) { // pngs: [{size, data}]
  const head = Buffer.alloc(6 + pngs.length * 16);
  head.writeUInt16LE(0, 0); head.writeUInt16LE(1, 2); head.writeUInt16LE(pngs.length, 4);
  let offset = head.length;
  pngs.forEach((p, i) => {
    const o = 6 + i * 16;
    head[o] = p.size >= 256 ? 0 : p.size;
    head[o + 1] = p.size >= 256 ? 0 : p.size;
    head.writeUInt16LE(1, o + 4); head.writeUInt16LE(32, o + 6);
    head.writeUInt32LE(p.data.length, o + 8);
    head.writeUInt32LE(offset, o + 12);
    offset += p.data.length;
  });
  return Buffer.concat([head, ...pngs.map(p => p.data)]);
}
function icns(entries) { // entries: [{type, data}]
  const total = 8 + entries.reduce((s, e) => s + 8 + e.data.length, 0);
  const head = Buffer.alloc(8);
  head.write("icns", 0, "ascii"); head.writeUInt32BE(total, 4);
  const parts = [head];
  for (const e of entries) {
    const h = Buffer.alloc(8);
    h.write(e.type, 0, "ascii"); h.writeUInt32BE(8 + e.data.length, 4);
    parts.push(h, e.data);
  }
  return Buffer.concat(parts);
}

const dev = isDev();
const sizes = [16, 24, 32, 48, 64, 128, 256, 512, 1024];
const pngs = {};
for (const s of sizes) pngs[s] = png(s, render(s, dev));

const iconsDir = path.join(ROOT, "src-tauri/icons");
fs.mkdirSync(iconsDir, { recursive: true });
fs.writeFileSync(path.join(iconsDir, "32x32.png"), pngs[32]);
fs.writeFileSync(path.join(iconsDir, "128x128.png"), pngs[128]);
fs.writeFileSync(path.join(iconsDir, "128x128@2x.png"), pngs[256]);
fs.writeFileSync(path.join(iconsDir, "icon.ico"),
  ico([16, 24, 32, 48, 64, 128, 256].map(s => ({ size: s, data: pngs[s] }))));
fs.writeFileSync(path.join(iconsDir, "icon.icns"), icns([
  { type: "ic07", data: pngs[128] },
  { type: "ic08", data: pngs[256] },
  { type: "ic09", data: pngs[512] },
  { type: "ic10", data: pngs[1024] },
]));
fs.writeFileSync(path.join(ROOT, "app-icon.png"), pngs[512]);
// Paksa build script Tauri jalan lagi supaya ikon exe ikut baru,
// bukan ikon hasil langkah workflow yang sudah terkompilasi.
const now = new Date();
fs.utimesSync(path.join(ROOT, "src-tauri/build.rs"), now, now);
console.log(`Ikon logo baru terpasang (${dev ? "Dev cincin" : "Standard"}).`);
