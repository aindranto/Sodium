# Rencana Fitur: Sodium AI Agent
Disusun: 30 Nov 2026 · **Keputusan Agung dikunci 30 Nov 2026 malam**
Status: **Siap diimplementasi**

---

## 0. Keputusan yang Sudah Dikunci

| Topik | Keputusan |
|---|---|
| Persepsi halaman | **DOM scraper JS** (bukan vision/screenshot-to-AI) |
| Daftar model | **Tarik dinamis** dari endpoint `GET /v1/models` milik provider |
| Konfirmasi aksi tulis | **Ya** — agent tanya dulu via Telegram DAN via panel Agent |
| Polling otomatis | **Setiap 10 menit** — cek pesanan baru; kirim notif hanya kalau ada |
| Multi-akun | **Sebanyak layanan yang didaftarkan** di Sodium — dinamis, tidak hardcoded |
| Antarmuka tambahan | **Panel Agent di dalam Sodium** (drawer kanan, selain Telegram) |

---

## 1. Apa yang Mau Dicapai

Agent menerima perintah dari dua sumber:
- **Telegram**: pesan teks dari satu chat ID yang diizinkan
- **Panel Agent Sodium**: chat interface langsung di dalam aplikasi

Kedua sumber masuk ke antrian yang sama, diproses Agent Core yang sama,
hasilnya muncul di **keduanya** secara bersamaan.

Polling mandiri tiap 10 menit: cek pesanan baru di semua akun Shopee/Tokopedia
yang terdaftar. Kalau ada → kirim notif ke Telegram + tampilkan di panel Agent.

---

## 2. Arsitektur Komponen

```
┌─────────────────────────────────────────────────────────────────┐
│  Input                                                          │
│  ┌─────────────────┐  ┌──────────────────────────────────────┐  │
│  │  Telegram Bot   │  │  Panel Agent (drawer kanan Sodium)   │  │
│  │  (long-polling) │  │  Chat input + riwayat percakapan     │  │
│  └────────┬────────┘  └──────────────┬───────────────────────┘  │
│           └──────────────┬───────────┘                          │
│                          ▼                                      │
│              ┌───────────────────────┐                          │
│              │  Task Queue (mpsc)    │◄── Poller 10 menit       │
│              └──────────┬────────────┘                          │
│                         ▼                                       │
│              ┌───────────────────────┐                          │
│              │  Agent Core           │                          │
│              │  - conversation hist  │                          │
│              │  - tool registry      │                          │
│              │  - konfirmasi guard   │                          │
│              └──────────┬────────────┘                          │
│                         │  tool calls                           │
│                    ┌────┴─────┐                                  │
│                    ▼          ▼                                  │
│          AI API (9router) Browser Controller                    │
│          OpenAI-compat    webview.eval JS                       │
│                               │                                 │
│                    ┌──────────┴───────────────────┐             │
│                    │  WebView2 services (Sodium)   │             │
│                    │  Shopee-1 · Shopee-2 · Toped-1│             │
│                    └──────────────────────────────┘             │
│                                                                 │
│  Output: Telegram + Panel Agent (bersamaan)                     │
└─────────────────────────────────────────────────────────────────┘
```

---

## 3. Panel Agent di Sodium UI

### 3.1 Anatomi

Drawer kanan baru — **bukan** laci notifikasi atau unduhan. Lebar sama
(`min(380px, calc(100vw - 108px))`). Dibuka dari tombol ⚡ baru di sidebar
bawah (di antara tombol + dan ⚙) atau dari bar atas.

```
┌─ Agent ──────────────────────────── [⋯] [×] ─┐
│                                               │
│  🤖  Halo! Saya siap membantu kelola toko.   │
│                                               │
│  👤  cek pesanan baru shopee                 │
│                                               │
│  🤖  Memeriksa Shopee Seller 1...            │
│      ✅ 3 pesanan baru ditemukan:             │
│         • Order #SHP001 — Budi, Rp 150.000   │
│         • Order #SHP002 — Ani, Rp 89.000     │
│         • Order #SHP003 — Citra, Rp 230.000  │
│                                               │
│  🤖  [Shopee Seller 2] Tidak ada pesanan     │
│      baru.                                   │
│                                 10 mnt lalu  │
│ ─────────────────────────────────────────── │
│  🤖  ⚠️ Konfirmasi aksi:                     │
│      Balas chat Budi dengan:                 │
│      "Halo kak, pesanan sedang diproses"     │
│                                               │
│  [✅ Ya, lakukan]  [❌ Batalkan]              │
│ ─────────────────────────────────────────── │
│                                               │
│  ● Menunggu perintah     [Hentikan] ← bila  │
│    agent sedang jalan                         │
│                                               │
│ ┌─────────────────────────────────────────┐  │
│ │ Ketik perintah...                  [→]  │  │
│ └─────────────────────────────────────────┘  │
└───────────────────────────────────────────────┘
```

### 3.2 Elemen UI

| Elemen | Detail |
|---|---|
| `#agentPanel` | `.drawer` kanan, kelas baru; ikut mesin `allPanels` |
| Riwayat percakapan | List bubble — user (kanan, aksen) / agent (kiri, chrome) |
| Status bar | "Menunggu" / "Berpikir..." / "Mengeksekusi [tool]..." |
| Input field | Teks bebas + Enter/tombol kirim |
| Bubble konfirmasi | Dua tombol Ya/Batalkan inline di dalam chat |
| Sumber notif polling | Bubble agent otomatis bertanda jam |
| Tombol Hentikan | Abort task yang sedang jalan |

### 3.3 Event Baru

| Event (Rust → UI) | Kapan |
|---|---|
| `agent-message` | Setiap pesan baru dari agent (teks, status, konfirmasi) |
| `agent-status` | Idle / thinking / executing `{tool_name}` |
| `agent-confirm` | Meminta konfirmasi aksi tulis (payload: deskripsi aksi) |

Command baru (UI → Rust):

| Command | Fungsi |
|---|---|
| `agent_send(text)` | Kirim perintah ke agent dari panel |
| `agent_confirm(task_id, yes)` | Jawab konfirmasi Ya/Tidak |
| `agent_abort()` | Hentikan task yang sedang jalan |
| `agent_history()` | Ambil riwayat percakapan (maks 100 entri) |

---

## 4. Multi-Akun: Deteksi Otomatis

Agent tidak punya daftar hardcoded. Ia membaca **daftar layanan Sodium**
dan mengklasifikasi berdasarkan URL:

```rust
fn classify_service(url: &str) -> ServiceKind {
    if url.contains("seller.shopee.co.id") { ServiceKind::ShopeeSeller }
    else if url.contains("seller.tokopedia.com") { ServiceKind::TokopediaSeller }
    else if url.contains("web.whatsapp.com") { ServiceKind::WhatsApp }
    // dst.
    else { ServiceKind::Unknown }
}
```

Contoh: Agung punya 3 layanan Shopee → agent otomatis tahu ada 3 toko Shopee.

System prompt digenerate dinamis setiap task:

```
Kamu adalah asisten pengelola toko online di dalam aplikasi Sodium.
Layanan yang tersedia saat ini:
- shopee-seller-1 (Shopee Seller - "Toko Sepatu Agung")
- shopee-seller-2 (Shopee Seller - "Toko Tas Agung")  
- tokopedia-1 (Tokopedia Seller - "Agung Official")

Kamu bisa mengeksekusi tool browser di layanan-layanan di atas.
Selalu minta konfirmasi sebelum aksi yang mengubah data toko.
```

Nama toko diambil dari field `name` layanan di Sodium config.

---

## 5. Daftar Tool untuk AI (DOM Scraper)

Semua tool hanya membaca DOM / mengeksekusi JS terbatas. Tidak ada tool
yang langsung mengubah data — aksi tulis memerlukan konfirmasi dulu.

```json
[
  {
    "name": "navigate",
    "description": "Arahkan webview ke URL tertentu (hanya domain yang diizinkan)",
    "parameters": {
      "service_id": "string — ID layanan Sodium",
      "url": "string — URL tujuan (harus domain yang sama dengan layanan)"
    }
  },
  {
    "name": "scrape_text",
    "description": "Ambil teks visible dari halaman atau elemen tertentu",
    "parameters": {
      "service_id": "string",
      "selector": "string? — CSS selector opsional; kosong = seluruh body"
    }
  },
  {
    "name": "scrape_structured",
    "description": "Jalankan scraper terstruktur yang sudah ada (Shopee orders, Tokopedia orders, dsb)",
    "parameters": {
      "service_id": "string",
      "scraper": "string — nama scraper: shopee_orders | shopee_chat | tokopedia_orders | tokopedia_chat | generic"
    }
  },
  {
    "name": "click",
    "description": "Klik elemen — WAJIB confirm dulu bila aksi ini mengubah data",
    "parameters": {
      "service_id": "string",
      "selector": "string"
    }
  },
  {
    "name": "type_text",
    "description": "Ketik teks ke dalam input — WAJIB confirm dulu",
    "parameters": {
      "service_id": "string",
      "selector": "string",
      "text": "string"
    }
  },
  {
    "name": "wait_for_element",
    "description": "Tunggu elemen muncul (maks 10 detik)",
    "parameters": {
      "service_id": "string",
      "selector": "string"
    }
  },
  {
    "name": "get_current_url",
    "description": "Ambil URL halaman yang sedang terbuka di webview",
    "parameters": { "service_id": "string" }
  },
  {
    "name": "request_confirm",
    "description": "Minta konfirmasi user sebelum melanjutkan aksi tulis",
    "parameters": {
      "action_description": "string — deskripsi aksi dalam bahasa Indonesia yang jelas",
      "details": "string? — detail tambahan (isi pesan, nilai yang diubah, dsb)"
    }
  }
]
```

**Aturan konfirmasi** (di-enforce Agent Core, bukan di AI):
- `click` atau `type_text` → Agent Core **selalu** panggil `request_confirm` dulu
  sebelum mengeksekusi, kecuali hanya aksi navigasi/scroll
- `request_confirm` memblokir eksekusi sampai user jawab Ya/Tidak

---

## 6. DOM Scraper JS — Detail Implementasi

### 6.1 Scraper Generik

```javascript
(function sodiumScrapeGeneric(rootSelector) {
  const SKIP_TAGS = new Set(['SCRIPT','STYLE','NOSCRIPT','SVG','PATH']);
  const root = rootSelector ? document.querySelector(rootSelector) : document.body;
  if (!root) return JSON.stringify({ error: 'selector not found' });

  const lines = [];
  const walk = (el, depth) => {
    if (!el || SKIP_TAGS.has(el.tagName)) return;
    // Hidden check
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden') return;

    const tag = el.tagName.toLowerCase();
    const text = (el.getAttribute('aria-label') || el.textContent || '').trim();
    const role = el.getAttribute('role') || '';
    const href = el.href || '';

    if (text && text.length < 500) {
      lines.push({ depth, tag, role, text, href: href || undefined });
    }
    for (const child of el.children) walk(child, depth + 1);
  };
  walk(root, 0);
  return JSON.stringify({ url: location.href, lines: lines.slice(0, 300) });
})
```

### 6.2 Shopee Seller — Scraper Pesanan

```javascript
(function shopeeOrders() {
  // Halaman: seller.shopee.co.id/portal/sale/order
  const result = [];
  // Coba selector v1 (2026)
  const cards = document.querySelectorAll('[class*="order-item"]');
  cards.forEach(card => {
    result.push({
      orderId: card.querySelector('[class*="order-id"]')?.textContent?.trim(),
      buyer: card.querySelector('[class*="buyer"]')?.textContent?.trim(),
      status: card.querySelector('[class*="status"]')?.textContent?.trim(),
      total: card.querySelector('[class*="total"]')?.textContent?.trim(),
      items: card.querySelector('[class*="product-name"]')?.textContent?.trim(),
      time: card.querySelector('[class*="time"]')?.textContent?.trim(),
    });
  });
  // Fallback: aria scrape bila tidak ketemu
  if (!result.length) {
    const rows = document.querySelectorAll('[role="row"], [role="listitem"]');
    rows.forEach(r => result.push({ text: r.textContent.trim().slice(0, 200) }));
  }
  return JSON.stringify({ count: result.length, orders: result });
})
```

### 6.3 Tokopedia Seller — Scraper Pesanan

```javascript
(function tokopediaOrders() {
  // Halaman: seller.tokopedia.com/order
  const result = [];
  const cards = document.querySelectorAll('[data-testid*="order"]');
  cards.forEach(card => {
    result.push({
      orderId: card.querySelector('[data-testid*="order-id"]')?.textContent?.trim(),
      buyer: card.querySelector('[data-testid*="buyer"]')?.textContent?.trim(),
      status: card.querySelector('[data-testid*="status"]')?.textContent?.trim(),
      total: card.querySelector('[data-testid*="total"]')?.textContent?.trim(),
    });
  });
  if (!result.length) {
    // Fallback aria
    const rows = document.querySelectorAll('[role="row"]');
    rows.forEach(r => result.push({ text: r.textContent.trim().slice(0, 200) }));
  }
  return JSON.stringify({ count: result.length, orders: result });
})
```

> **Catatan**: Selector platform e-commerce berubah sering. Strategi:
> (1) selector spesifik dulu, (2) fallback `data-testid` partial match,
> (3) fallback aria/teks generik. AI tetap bisa kerja walau fallback,
> hanya hasilnya kurang terstruktur.

---

## 7. Daftar Model Dinamis

Saat user membuka Pengaturan → Agent dan mengisi API Base URL + Key,
Sodium otomatis fetch:

```
GET {api_base}/models
Authorization: Bearer {api_key}
```

Response (OpenAI-compatible):
```json
{
  "data": [
    { "id": "gpt-4o", "created": ... },
    { "id": "gpt-4o-mini", "created": ... },
    { "id": "claude-3-5-sonnet", "created": ... }
  ]
}
```

Hasilnya dirender sebagai `<select>` di UI. Tombol refresh untuk tarik ulang.
Model yang dipilih disimpan di `sodium.agent.model`.

Filter: hanya tampilkan model yang `id`-nya tidak mengandung `embedding`
atau `whisper` — itu bukan model chat.

---

## 8. Polling 10 Menit

```rust
fn spawn_order_poller(app: AppHandle) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(600)); // 10 menit
            if !agent_enabled(&app) { continue; }

            // Ambil semua layanan Shopee/Tokopedia dari config
            let seller_services = get_seller_services(&app);
            for svc in seller_services {
                // Jalankan scraper pesanan di webview-nya
                // Bandingkan dengan snapshot terakhir (disimpan di AppState)
                // Kalau ada order ID baru:
                //   → emit "agent-message" ke UI panel
                //   → kirim notif Telegram
            }
        }
    });
}
```

**State polling** (di AppState):
```rust
last_order_snapshot: Mutex<HashMap<String, HashSet<String>>>
// key: service_id, value: Set<order_id> yang sudah diketahui
```

Hanya kirim notif kalau ada order ID baru yang belum pernah ada di snapshot.
Snapshot di-seed dari scrape pertama (supaya baris lama tidak dianggap baru).

Polling tidak jalan kalau:
- Agent tidak aktif
- Layanan webview tidak hidup (belum dibuka)
- Sodium terkunci (app lock aktif)

---

## 9. Konfirmasi Dua Jalur

Konfirmasi selalu muncul di **keduanya** — panel Agent dan Telegram:

```
Panel Agent:
  ┌─ Konfirmasi ───────────────────────────────┐
  │ ⚠️ Agent ingin mengirim pesan ke Budi:      │
  │ "Halo kak, pesanan sedang diproses ya 😊"   │
  │                                             │
  │  [✅ Ya, kirim]      [❌ Batalkan]           │
  └─────────────────────────────────────────────┘

Telegram:
  ⚠️ *Konfirmasi diperlukan*
  Agent ingin mengirim pesan ke pembeli Budi:
  _"Halo kak, pesanan sedang diproses ya 😊"_
  
  Balas *YA* untuk melanjutkan atau *TIDAK* untuk membatalkan.
  (Kadaluarsa dalam 60 detik)
```

Jawaban bisa dari salah satu — panel atau Telegram. Yang lebih cepat menang.
Kalau tidak ada jawaban dalam 60 detik → otomatis dibatalkan.

---

## 10. Pengaturan Agent UI — Detail Seksi Baru

Tambahkan tab "Agent" (ikon petir ⚡) di panel Pengaturan:

```
[ Layanan ] [ Umum ] [ Keamanan ] [ Tampilan ] [ Adblock ] [ Data ] [ Agent ]

┌─ Agent ───────────────────────────────────────────────────────────────────┐
│                                                                           │
│  Aktifkan Sodium Agent    [toggle ON/OFF]                                 │
│                                                                           │
│ ─── Telegram ──────────────────────────────────────────────────────────── │
│  Bot Token     [••••••••••••••••••••••] [👁] [Simpan]                    │
│  Chat ID       [123456789           ] [🔄 Ambil otomatis]                │
│  Status        🟢 Terhubung · @namatoko_bot                              │
│                                                                           │
│ ─── Model AI ──────────────────────────────────────────────────────────── │
│  API Base URL  [https://api.9router.xxx/v1       ]                       │
│  API Key       [••••••••••••••••••••••] [👁]                             │
│  Model         [gpt-4o-mini                   ▼] [🔄 Muat model]        │
│                 Model tersedia: 12 model                                  │
│                                                                           │
│ ─── Layanan yang bisa diakses Agent ───────────────────────────────────── │
│  Agent hanya bertindak pada layanan yang dicentang:                       │
│  [✓] Shopee Seller 1    seller.shopee.co.id  [Shopee]                   │
│  [✓] Tokopedia Agung    seller.tokopedia.com [Tokopedia]                 │
│  [ ] Gmail              mail.google.com       [—]                        │
│  [✓] Shopee Seller 2    seller.shopee.co.id  [Shopee]                   │
│                                                                           │
│ ─── Polling Otomatis ──────────────────────────────────────────────────── │
│  Cek pesanan baru setiap 10 menit                                         │
│  Polling terakhir: 5 menit lalu · Ditemukan: 2 pesanan baru              │
│                                                                           │
│ ─── Log ───────────────────────────────────────────────────────────────── │
│  [Lihat log aksi agent] ← buka panel Agent langsung ke tab Log           │
│                                                                           │
└───────────────────────────────────────────────────────────────────────────┘
```

---

## 11. Config Keys Baru

Semua masuk `CFG_KEYS` dan ikut `config.json`, **kecuali** token yang dienkripsi DPAPI:

```
sodium.agent.enabled          → "0" / "1"
sodium.agent.tgChatId         → chat_id string
sodium.agent.apiBase          → URL string
sodium.agent.model            → model id string
sodium.agent.allowedServices  → JSON array ["shopee-1", "tokopedia-1"]
sodium.agent.pollEnabled      → "1" (default)
```

Yang **tidak** masuk CFG_KEYS (tidak ter-ekspor, disimpan DPAPI di config.json):
```
sodium.agent.tgToken   → terenkripsi DPAPI (pola sama dengan PIN kunci)
sodium.agent.apiKey    → terenkripsi DPAPI
```

---

## 12. Fase Implementasi (Urutan)

### Fase 1 — Telegram + Panel Agent (tanpa AI)
- [ ] `spawn_telegram_poller` — long polling sederhana, reply "pong"
- [ ] `#agentPanel` drawer kanan: chat bubbles + input field
- [ ] Command `agent_send`, `agent_abort`
- [ ] Event `agent-message`, `agent-status`
- [ ] Config UI: seksi Agent, token + chat_id + test koneksi
- [ ] Ambil Chat ID otomatis (kirim `/start`, polling 30 detik)
- [ ] **Test**: "ping" dari Telegram → Sodium jawab "pong" di keduanya

### Fase 2 — AI + Tool Dasar
- [ ] Panggil OpenAI-compatible API dari Rust
- [ ] Tool `scrape_text` + `get_current_url`
- [ ] Fetch daftar model dari `/v1/models`, render di dropdown
- [ ] System prompt dinamis dari daftar layanan aktif
- [ ] Tool `request_confirm` + UI bubble konfirmasi + Telegram konfirmasi
- [ ] **Test**: "URL apa yang terbuka di Shopee?" → agent jawab URL

### Fase 3 — Scraper Shopee + Tokopedia
- [ ] Scraper `shopee_orders`, `shopee_chat`
- [ ] Scraper `tokopedia_orders`, `tokopedia_chat`
- [ ] Tool `navigate` + `wait_for_element`
- [ ] Tool `click` + `type_text` (dengan konfirmasi wajib)
- [ ] **Test**: "cek pesanan Shopee" → agent buka halaman, scrape, laporkan

### Fase 4 — Polling Otomatis
- [ ] `spawn_order_poller` — 10 menit
- [ ] Snapshot tracking `last_order_snapshot` di AppState
- [ ] Notif ke panel Agent + Telegram kalau ada pesanan baru
- [ ] Status polling di UI (waktu terakhir cek, hasil)
- [ ] **Test**: tunggu 10 menit → notif pesanan baru muncul

### Fase 5 — Hardening + Polish
- [ ] Token/API key via DPAPI (pola kunci aplikasi)
- [ ] Log aksi agent (tab Log di panel Agent)
- [ ] Guard maks iterasi (10x per task) + timeout (60 detik per tool)
- [ ] Whitelist domain per service (agent tidak bisa navigate ke luar domain)
- [ ] Polling tidak jalan saat terkunci / agent dinonaktifkan
- [ ] Versi: **v0.17.0**

---

## 13. Hal yang TIDAK Dibangun

- Tidak ada screenshot → AI (hanya DOM scraper)
- Tidak ada auto-login / simpan password
- Tidak ada aksi di luar layanan yang di-whitelist
- Tidak ada multiple Telegram chat ID
- Tidak ada scheduling kustom (hanya polling 10 menit tetap)
- Tidak ada computer use di luar Sodium

---

## 14. Risiko & Mitigasi

| Risiko | Mitigasi |
|---|---|
| Selector DOM Shopee/Tokopedia berubah | 3 lapis fallback (spesifik → data-testid → aria) |
| Bot Telegram diakses orang lain | Hanya 1 chat_id; pesan lain dibuang tanpa respons |
| Agent loop selamanya | Maks 10 iterasi + timeout 60 detik per tool |
| AI "ngaco" merusak data toko | Semua aksi tulis wajib konfirmasi; tidak ada bypass |
| Token bocor | Disimpan DPAPI, tidak ter-ekspor |
| Webview belum hidup saat polling | Cek `alive_services` sebelum poll; skip kalau tidak hidup |
| AI navigate ke domain berbahaya | Whitelist domain: hanya domain yang sama dengan layanan |

---

*Dokumen ini final dan siap dijadikan basis implementasi Fase 1.*
