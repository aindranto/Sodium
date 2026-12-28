# Sodium — Blueprint Rebuild Ringan (basis: Ferdium)
Dibedah dari: github.com/ferdium/ferdium-app (branch develop, v7.2.4-nightly.4, Electron 44.2.0) — 21 Nov 2026

## 1. Kenapa Ferdium berat (hasil bedah repo asli)

1. **Electron = bawa Chromium sendiri.** Installer ~150-200 MB, shell kosong aja ~200 MB RAM sebelum ada layanan apa pun.
2. **Tiap layanan = 1 proses Chromium hidup.** Setiap service adalah `<webview>` Electron dengan partition terisolasi (cookie/storage sendiri) di `src/components/services/content/ServiceWebview.tsx`. WhatsApp Web / Telegram / Gmail sendiri memang berat: ~150-250 MB per layanan aktif. 6 layanan = 0,9-1,5 GB. Ini biaya terbesar, bukan UI-nya.
3. **Hibernasi ada tapi MATI secara default per layanan.** `src/config.ts`: `DEFAULT_SERVICE_SETTINGS.isHibernationEnabled: false`. Strategi global 300 detik & `hibernateOnStartup: true` tidak menolong kalau per-service-nya off. Secara default semua layanan tetap hidup bersamaan.
4. **Shell-nya sendiri gemuk.** 498 file / ~38 ribu baris di `src/`, 82 dependencies + 63 devDependencies: React 18 + MobX + MUI 5 + Emotion, PLUS server internal AdonisJS 5 + SQLite yang jalan di localhost (`src/internal-server/`) cuma buat mode lokal, PLUS sistem recipes (submodule ferdium-recipes, ratusan layanan), workspaces, todos, translator, dark reader, Sentry, dll.

Kesimpulan jujur: mengganti Electron -> Tauri SAJA tidak menyelesaikan masalah di Windows, karena WebView2 di Windows juga Chromium — 1 halaman WhatsApp Web tetap ~150-250 MB di shell apa pun. Yang bikin jauh lebih ringan adalah **arsitekturnya**, bukan cuma framework-nya.

## 2. Desain rebuild: Sodium

**Stack:** Tauri 2 (Rust) + WebView bawaan OS (WebView2 di Windows / WebKitGTK di Linux / WKWebView di macOS) + UI sidebar polos (HTML/CSS/JS kecil, tanpa React/MUI/MobX).

**Prinsip hemat RAM:**
1. **Hanya 1 webview hidup dalam satu waktu** (mode Ultra), atau maks 2-3 untuk layanan yang di-pin (mode Seimbang). Layanan lain **dimusnahkan total** (bukan disembunyikan) — RAM-nya benar-benar bebas.
2. **Sesi tetap awet:** cookie/localStorage tiap layanan disimpan per-partisi di disk, jadi pas balik ke layanan itu tetap login, tinggal reload 1-3 detik.
3. **Tanpa server internal, tanpa database server.** Konfigurasi = 1 file JSON lokal. Daftar layanan = URL custom, bukan sistem recipes ratusan layanan.
4. **Fitur dipangkas ke yang dipakai harian:** sidebar layanan, tambah/hapus layanan custom, badge judul (dari title halaman), tray, shortcut pindah layanan (Ctrl+1..9), dark mode sederhana.
5. **Yang dikorbankan (disadari):** layanan non-aktif tidak mengirim notifikasi/unread real-time (karena memang tidak hidup). Di mode Seimbang, layanan prioritas (mis. WhatsApp) bisa di-pin tetap hidup supaya notifikasinya jalan.

**Target realistis (Windows, 6 layanan terdaftar):**
| | Ferdium asli | Sodium Ultra (1 aktif) | Sodium Seimbang (2 aktif) |
|---|---|---|---|
| Installer | ~150-200 MB | ~5-15 MB | ~5-15 MB |
| RAM total | ~1,1-1,7 GB | ~250-350 MB | ~400-550 MB |
| Pindah layanan | instan | reload 1-3 detik | pin = instan, lain reload |

Angka layanan aktif per halaman adalah sifat web app-nya sendiri (WhatsApp Web dkk), bukan klaim framework — makanya jumlah webview hidup yang dikunci.

## 3. Keputusan Agung (21 Nov 2026)
- OS target: **Windows** (WebView2)
- Layanan default: **WhatsApp saja** — tapi Sodium tetap mendukung **banyak layanan tanpa batas**: layanan lain ditambah sendiri lewat custom URL ("+ Tambah layanan"); yang dibatasi cuma jumlah yang *hidup bersamaan* (default 1), bukan jumlah yang terdaftar
- Mode: jumlah layanan hidup bersamaan **bisa di-custom user** (keputusan Agung 21 Nov) — setting *Hidup bareng* 1/2/3/5/∞ di sidebar, default 1; yang kena eviction = non-pin paling lama tidak dipakai (LRU); pin selalu bebas eviction

## 4. Rencana build v1
1. Scaffold Tauri 2 + sidebar layanan dari config JSON
2. Webview per layanan dengan data-directory terpisah, destroy-on-switch
3. Pin service, tray, shortcut, persist sesi
4. Build installer Windows (.msi/.exe) — verifikasi ukuran + ukur RAM dengan layanan nyata Agung

## Versioning (aturan sejak 23 Nov 2026, keputusan Agung)

- **Patch (0.6.x)** — perbaikan, poles UI, penyempurnaan fitur yang
  sudah ada. Mayoritas rilis di sini.
- **Minor (0.x.0)** — hanya untuk kemampuan yang benar-benar baru.
- **1.0** — keputusan sadar Agung bahwa Sodium matang untuk publik,
  bukan hasil kehabisan angka.

## 6. Catatan v0.8.0 (25 Nov 2026)

- **Panel Kelola gaya Container** (Firefox/Zen): daftar seret-untuk-urut
  (handle grip; tombol naik/turun pensiun), pensil membuka satu dialog
  edit per layanan, tempat sampah menghapus lewat dialog konfirmasi.
  Panel ikon terpisah dihapus — editor ikon menyatu ke dialog edit.
- **Editor ikon**: sumber logo brand / glyph SVG / teks inisial /
  gambar upload (draft, berlaku saat Simpan). Pilihan eksplisit selalu
  menang atas logo brand (memperbaiki bug teks tak pernah tampil untuk
  layanan ber-brand). **Slider hue** -180..+180 untuk ikon gambar,
  disimpan per layanan (`hue`), diterapkan sebagai CSS `hue-rotate()`.
- **Katalog 31 layanan** (+Lazada, Blibli, Bukalapak, Threads, ChatGPT,
  Gemini, Claude, Notion, Zoom, Google Drive). Tokopedia/Lazada/ChatGPT
  tidak ada di Simple Icons → glyph bawaan. **Emoji dihapus total**
  (keputusan Agung: terkesan jadul); ikon tersimpan yang emoji
  dimigrasi lembut ke inisial nama.
- **Notifikasi update aplikasi**: titik penanda persisten di tombol
  update, cek otomatis saat startup + tiap 6 jam, cek gagal tidak
  menghanguskan jadwal, panel tidak lagi auto-popup.
- **Adblock khusus YouTube**: script di `adblock/youtube.js` (repo)
  di-inject Rust hanya ke webview ber-host youtube.com; panel sendiri
  (saklar global, versi skrip, cek manual) dan **update terpisah**
  dari rilis aplikasi lewat `adblock/manifest.json`. Adblock umum +
  DNS tetap tidak dibangun (keputusan lama Agung).

## 7. Catatan v0.8.2 (25 Nov 2026)

- **Parkir off-screen menggantikan hide** untuk webview layanan
  non-aktif: layanan yang tidak sedang ditampilkan kini dipindah ke
  posisi jauh di luar layar (tetap shown, ukuran tetap), bukan
  di-`hide()`. Alasan: controller WebView2 yang hidden membuat
  halaman berstatus "tidak terlihat" dan Chromium merem aktivitas
  latarnya setelah beberapa menit — WhatsApp (termasuk yang di-pin,
  yang tidak pernah dimusnahkan tapi duduk hidden sejak startup)
  kehilangan sesi dan minta scan QR ulang. Dengan parkir, halaman
  tetap dianggap terlihat dan berjalan normal. Hide asli hanya
  tersisa untuk panel modal UI dan popup link. Resize jendela hanya
  memperbarui ukuran webview terparkir, posisinya tidak ditarik
  kembali ke layar.

## 8. Catatan v0.8.3 (26 Nov 2026)

- **Keluar anggun (graceful shutdown)**: semua jalur keluar — menu
  tray "Keluar", shutdown/logoff Windows, dan app.exit lain —
  sekarang menutup semua webview layanan + popup link lebih dulu,
  memberi jeda ±1,2 detik agar WebView2 sempat men-flush profil ke
  disk, baru proses mati. Alasan: pola pakai Agung hanya menutup
  jendela (aplikasi bersembunyi ke tray, tetap jalan) lalu mematikan
  laptop, sehingga proses terbunuh paksa; sesi WhatsApp yang
  tersimpan lintas database tertinggal sebagai state campur dan
  ditolak WA pada run berikutnya (sudah keluar sejak pertama
  dibuka). Jeda ±1,2 detik dipilih agar tetap muat dalam tenggang
  yang Windows berikan saat shutdown. Perilaku tutup jendela
  (sembunyi ke tray) tidak berubah sama sekali.

## 9. Catatan v0.8.4 (27 Nov 2026)

- **Izin notifikasi akhirnya benar-benar berlaku di webview
  layanan.** Temuan: Shopee Seller Chat menampilkan banner
  "browser memblokir notifikasi" di dalam Sodium. Penyebabnya,
  handler `on_permission_request` yang menjawab Allow untuk
  notifikasi selama ini terdaftar satu kali di level
  `tauri::Builder` aplikasi — handler itu tidak menjangkau webview
  layanan yang dibuat saat runtime (`create_service_webview` tidak
  membawa handler izin sama sekali), dan default WebView2 untuk
  permintaan yang tak terjawab adalah Deny. Perbaikan: handler
  izin kini dipasang langsung di builder setiap webview layanan;
  handler level aplikasi dibiarkan apa adanya (webview UI dsb.),
  webview popup link tidak diubah.
- **Pengaturan Notifikasi per layanan**: di dialog edit layanan
  ada pilihan Izinkan / Ikuti bawaan / Tolak (field `notif` di
  objek layanan; tidak ada field = Izinkan). Frontend
  menyinkronkannya ke Rust lewat command baru `set_service_notif`
  — saat startup untuk semua layanan dan setiap kali dialog edit
  disimpan — dan handler membaca peta kebijakan itu pada setiap
  permintaan, jadi perubahan juga berlaku untuk webview yang
  sudah hidup. WebView2 tidak punya panel site-settings ala
  Chrome, jadi kontrol ini memang harus disediakan Sodium.
- Perilaku notifikasi lain tidak berubah: notifikasi layanan
  tetap tampil sebagai toast Windows dari layanannya sendiri
  (perilaku v0.1.1); yang diperbaiki hanya izinnya, ditambah
  kontrol per layanan ini.

## 10. Catatan v0.8.5 (27 Nov 2026)

- **Tombol notifikasi di bar atas** (usulan Agung): ikon lonceng
  tepat di samping tombol muat ulang, berlaku untuk layanan yang
  sedang aktif — pintu kedua menuju pengaturan Notifikasi per
  layanan dari v0.8.4, tanpa membuka panel Kelola. Ikonnya
  mencerminkan mode efektif layanan aktif: lonceng biasa =
  Izinkan, lonceng redup = Ikuti bawaan, lonceng coret = Tolak;
  tooltip menyebut statusnya dalam kata.
- Klik tombol membuka menu kecil terjangkar di bawahnya berisi
  tiga pilihan radio (Izinkan / Ikuti bawaan / Tolak) dengan
  penanda pada pilihan yang berlaku. Menu ini panel seperti
  panel lain (membukanya menyembunyikan webview layanan) dan
  menutup saat klik di luar, Escape, atau berpindah layanan.
- Memilih mode menulis field `notif` yang sama persis dengan
  dialog edit (mode Izinkan = field dihapus) lalu menyinkronkan
  lewat `pushNotifPolicy` / `set_service_notif` yang sama, jadi
  kedua pintu tidak pernah berbeda isi. Status ikon disegarkan
  pada setiap `render()` — mencakup berpindah layanan, simpan
  dialog edit, hapus/nonaktifkan layanan aktif, impor config,
  dan startup. Bila tidak ada layanan aktif, tombol disembunyikan.
- Murni frontend (`ui/`); sisi Rust tidak berubah sama sekali.

## 11. Catatan v0.8.6 (27 Nov 2026)

- **Poles UI dari audit guidelines pertama** yang memakai dua
  skill adaptasi baru — `sodium_web_guidelines` (dari Vercel,
  tersaring untuk desktop WebView2/JS polos) dan
  `sodium_motion_design` (dari Emil Kowalski). Ke-19 temuan audit
  atas baseline v0.8.5 dibereskan, ditambah 4 perbaikan motion.
  Murni frontend (`ui/`); sisi Rust tidak berubah.
- Aksesibilitas & semantik: toast dan pill unduhan ber-`aria-live`;
  hierarki heading lurus (h1 → h2 judul panel → h3 sub-bagian);
  menu notifikasi ber-role menu/menuitemradio dengan
  `aria-checked` di tempat yang benar; baris quick switcher
  ber-role option dalam listbox dengan `aria-selected` dan
  `aria-activedescendant`; pemisah kelompok dan grip urutan
  Kelola bisa difokuskan — kelompok dibuka lewat Enter/Spasi,
  urutan digeser lewat panah atas/bawah pada grip; pratinjau ikon
  custom bisa dibatalkan lewat keyboard; gambar pratinjau ber-`alt`.
- Formulir: field URL konsisten `type="url"` + `spellcheck="false"`;
  nama/URL kosong kini menampilkan error inline dan memfokuskan
  field pertama (form custom dan dialog edit), bukan berhenti
  diam-diam. Placeholder memakai "…".
- Penjaga data: dialog edit yang kotor (ada perubahan belum
  disimpan) meminta konfirmasi "Buang perubahan?" pada penutupan
  implisit — klik di luar, Escape, berpindah layanan — dan Batal
  pada konfirmasi itu mengembalikan dialog dengan draf utuh.
  Impor konfigurasi kini meminta konfirmasi sebelum mengganti
  seluruh konfigurasi aktif.
- Performa & kerapian: drag Kelola mengukur geometri baris sekali
  di awal seret (pointermove hanya menulis transform/scroll —
  tidak ada lagi layout thrash); perubahan satu badge unread
  memperbarui tile terkait saja, bukan render sidebar penuh;
  area gulir ber-`overscroll-behavior: contain`; angka yang
  berubah (badge, persen zoom, pill unduhan, nilai hue)
  ber-`tabular-nums`.
- Motion: token easing kustom `--ease-out` / `--ease-in-out`
  menggantikan easing bawaan pada gerak masuk-keluar; popover
  notifikasi tumbuh dari tombol lonceng (`scale(0.95)` +
  `transform-origin` di pemicunya), modal masuk dari
  `scale(0.95)`; keluar lebih cepat dari masuk (110ms vs
  160–180ms) lewat keadaan `.closing` sebelum panel disembunyikan;
  pop badge unread memakai transition transform (bisa retarget
  saat angka berubah beruntun), bukan keyframe lagi.

## 12. Catatan v0.8.7 (28 Nov 2026)

Perbaikan bug sesi login terhapus — penyebab asli WhatsApp
keluar-keluar yang ditemukan Agung sendiri: setelah sebuah layanan
di-NONAKTIF-kan beberapa menit lalu diaktifkan lagi, WhatsApp
langsung meminta scan QR, seolah sesinya tidak pernah tersimpan.

- Akar masalahnya satu nama command yang tertukar di `ui/main.js`.
  Tiga jalur UI memanggil `close_service` — command Rust yang
  menutup webview DAN menghapus folder profil layanan
  (`remove_dir_all` + retry latar) — padahal ketiganya wajib
  mempertahankan profil. Command yang benar adalah `close_webview`
  (menutup webview, profil tetap), yang memang dibuat untuk itu dan
  sudah dipakai dengan benar oleh jalur impor config.
- Tiga titik yang diperbaiki (semua kini `close_webview`):
  1. `setServiceDisabled` — menonaktifkan layanan tidak lagi
     menghapus profil; mengaktifkan lagi tidak pernah meminta
     login ulang (komentar di atas fungsi ini sejak awal memang
     menjanjikan itu — sekarang kodenya menepati janjinya).
  2. `deleteService` — menghapus layanan dari daftar tetap
     menyisakan folder profil di disk, jadi menambah lagi layanan
     yang sama memulihkan login, sesuai janji komentarnya.
  3. Simpan dialog edit saat URL berubah — mengganti URL tidak
     lagi membuang sesi login.
- Command Rust `close_service` sekarang tidak dipakai UI sama
  sekali; ia dibiarkan terdaftar di `lib.rs` (tidak ada perubahan
  Rust di rilis ini) untuk berjaga-jaga bila suatu saat memang
  perlu penghapusan profil secara eksplisit.
- Catatan riwayat: bug inilah penjelasan utama saga logout
  WhatsApp sejak 25 Nov — termasuk WA yang di-pin ikut keluar dan
  yang "sudah keluar sejak pertama dibuka" (profilnya sudah
  terhapus pada sesi sebelumnya). Diagnosis parkir off-screen
  (v0.8.2) dan hard-kill saat shutdown (v0.8.3) ternyata BUKAN
  penyebab utamanya; keduanya tetap perbaikan yang sah, tapi obat
  sebenarnya adalah rilis ini.

## 13. Catatan v0.8.8 (28 Nov 2026)

Dua paket: penyempurnaan sistem izin (mikrofon & kamera + tanya
izin di awal) dan petunjuk kelompok kosong di Kelola. Versi
tetap patch: paket pertama menyempurnakan sistem izin per
layanan yang sudah ada sejak v0.8.4 (bukan kemampuan yang sama
sekali baru), dan paket kedua adalah quick win pada panel Kelola
yang sudah ada.

### Paket A — Izin mikrofon & kamera + tanya izin di awal

- Sebelumnya handler `.on_permission_request` di webview layanan
  hanya menjawab notifikasi (dari `notif_policy`); mikrofon dan
  kamera jatuh ke `PermissionResponse::Default`, yang di
  WebView2 praktiknya ditolak diam-diam — panggilan suara/video
  (WhatsApp Call, Meet) tidak pernah bisa mendapat mic/kamera.
- Rust: peta `media_policy` di AppState sejajar `notif_policy`,
  command baru `set_service_media(id, mode)` dengan semantik
  identik `set_service_notif` ("allow"|"default"|"deny", absen =
  allow), dan handler izin kini menjawab
  `PermissionKind::Microphone | PermissionKind::Camera` dari
  peta itu (nama varian terverifikasi dari dokumentasi crate
  tauri 2.12.7, versi yang dikunci Cargo.lock). Handler level
  Builder aplikasi tidak berubah.
- Frontend: field `media` di objek layanan (hanya nilai
  non-bawaan yang disimpan, pola sama seperti `notif`),
  `pushMediaPolicy(s)` dipanggil di semua tempat yang sama
  dengan `pushNotifPolicy(s)` (startup, simpan edit, impor
  config, duplikat), dan select kedua "Mikrofon & kamera" di
  dialog edit di samping select "Notifikasi". Tombol lonceng di
  bar atas tetap khusus notifikasi.
- Dialog tanya izin di awal: field boolean `permAsked` di objek
  layanan. Saat sebuah layanan berhasil dibuka dan belum pernah
  ditanya, satu dialog modal terpusat menanyakan Notifikasi /
  Mikrofon / Kamera (Izinkan/Tolak; mikrofon dan kamera berbagi
  satu kebijakan media, jadi kedua barisnya bergerak bersama),
  dengan nilai awal dari field `notif`/`media` yang sudah ada
  (bawaan Izinkan semua) dan catatan bahwa pilihan bisa diubah
  kapan saja di dialog edit. Cara menutup apa pun — Simpan,
  Escape, klik luar, panel lain mengambil alih — menyimpan
  pilihan yang sedang tampil (openPanel dan closePanels sama-sama
  memanggil `savePermChoices()` lebih dulu), men-set
  `permAsked`, dan dialog tidak pernah muncul lagi untuk layanan
  itu. Layanan lama (pra-0.8.8) semuanya ditanya sekali saat
  pertama dibuka setelah update — disengaja. Duplikat layanan
  tidak mewarisi `permAsked` (ditanya lagi; nilai izin warisannya
  jadi nilai awal dialog).

### Paket B — Petunjuk kelompok kosong di Kelola

- Daftar kelompok persisten: `sodium.groups` (localStorage,
  mirror config.json lewat CFG_KEYS, ikut payload ekspor/impor)
  menyimpan nama kelompok terurut termasuk yang kosong. Saat
  muat, daftar digabung dengan kelompok turunan layanan (urutan
  kemunculan pertama); nama dibandingkan tanpa memedulikan
  kapital. Nama kelompok baru dari dialog edit ikut masuk daftar.
- Render Kelola: kelompok berisi mendapat baris header di depan
  baris pertamanya (seperti pemisah sidebar); kelompok KOSONG
  tampil sebagai header redup berlabel "Kosong" + baris slot
  bergaris putus-putus "Seret layanan ke sini" setinggi kira-kira
  sebaris layanan. Slot adalah target drop yang sah dalam sistem
  seret Kelola yang ada (geometrinya ikut di-cache saat dragstart
  dalam koordinat konten yang sama, pola anti-thrash v0.8.6);
  menjatuhkan layanan di sana men-set kelompok layanan itu tanpa
  mengubah urutannya.
- Tombol "+ Kelompok baru" di bagian bawah daftar Kelola membuka
  prompt modal kecil (satu input + Simpan/Batal); nama yang sama
  dengan kelompok yang ada (abaikan kapital) ditolak dengan teks
  error di prompt.
- Menu konteks (klik kanan / tombol Menu) pada baris header
  kelompok di Kelola berisi item "Hapus kelompok", hanya aktif
  untuk kelompok kosong; menghapus kelompok kosong hanya membuang
  namanya dari daftar. Menu ini popover mengambang di atas panel
  Kelola (ditampilkan manual, bukan lewat openPanel) agar Kelola
  tetap terbuka di bawahnya.
- Sidebar utama tidak berubah: kelompok kosong tidak merender
  pemisah apa pun (render sidebar tetap diturunkan dari layanan).
  Layanan tanpa kelompok tampil persis seperti sebelumnya.

## 14. Catatan v0.9.0 (28 Nov 2026)

Split view: dua layanan tampil berdampingan dalam satu jendela.
Versi minor (bukan patch) karena ini kemampuan yang sama sekali
baru, sesuai aturan versi. Desain dikunci Agung sebelum dibangun:

- Model utama + pendamping: panel kiri adalah layanan utama —
  sidebar, tombol reload, dan lonceng notifikasi mengendalikan
  dia persis seperti sebelumnya; panel kanan adalah pendamping.
  Masuk split lewat tombol toggle di bar atas (ikon kolom,
  menampilkan status aktif) atau menu konteks sidebar "Buka di
  panel kanan". Saat split aktif tapi pendamping belum dipilih,
  wilayah kanan diisi pemilih layanan yang dirender UI; memilih
  satu menjadikannya pendamping. Keluar split memakai tombol
  yang sama; pendamping diparkir, bukan ditutup atau diusir.
- Aturan tukar: mengklik layanan yang sedang jadi pendamping
  (dari sidebar, pintasan, atau ganti cepat — semuanya lewat
  switchTo) menukar posisi kedua panel: pendamping jadi utama
  dan sebaliknya, lewat command split_swap, bukan
  switch_service. Mengklik layanan lain mengganti utama saja.
- Divider geser bebas: rasio tersimpan (sodium.splitRatio +
  sodium.splitCompanion di localStorage, mirror config.json
  lewat CFG_KEYS), bawaan 0,5. Lebar minimum tiap panel ±400px
  piksel logis; rasio di-clamp dinamis dari lebar konten saat
  ini (satu rumus clamp yang sama di Rust dan UI). Klik dua
  kali pada divider mengembalikan 0,5; divider bisa difokus
  (role="separator", aria-valuenow persen rasio) dan digeser
  dengan ArrowLeft/ArrowRight.
- Jebakan drag yang dihindari: webview layanan adalah HWND
  native anak yang menelan event pointer, jadi drag
  pointer-capture di lapisan UI akan putus begitu kursor
  melintasi webview. Seretan dilacak dari sisi Rust: command
  split_drag_start memulai sesi yang me-poll posisi kursor
  global (Window::cursor_position) ±tiap 16ms dan status tombol
  kiri (GetAsyncKeyState lewat FFI, tanpa dependensi baru),
  memancarkan event "split-ratio" untuk strip divider UI, dan
  "split-drag-end" saat tombol lepas agar UI menyimpan rasio.
  Relayout ter-throttle oleh laju poll itu sendiri.
- Gerbang ganda: tombol split hanya tampil bila lebar efektif
  monitor tempat jendela berada ≥1920px (fisik / scaleFactor,
  API monitor Tauri) DAN lebar inner jendela ≥1600px logis.
  Diperiksa saat startup, resize, pindah monitor, dan perubahan
  skala (debounce ±150ms, event "split-gate" ke UI). Bila
  syarat runtuh saat split aktif, split runtuh sendiri dengan
  aman: pendamping diparkir, pilihan pendamping diingat.
- LRU: selama split aktif, utama + pendamping bebas eviction —
  diperlakukan persis seperti pin untuk keperluan eviction
  (tidak dihitung, tidak bisa jadi korban). Membuat pendamping
  boleh melampaui max_alive sebagai kasus khusus. Keluar split
  tidak membunuh apa pun; aturan normal berlanjut pada switch
  berikutnya.
- Satu layout pass terpusat di Rust (layout_services) kini
  menentukan posisi semua webview layanan — dipakai switch,
  split, resize, restore panel (set_services_visible), dan
  popup link — dengan kesadaran services_hidden/link_open agar
  panel UI tidak pernah tertimpa webview yang muncul kembali.
  Popup link menyembunyikan kedua panel selama terbuka.
- Persistensi: rasio + id pendamping tersimpan; mode split
  dipulihkan saat startup hanya bila gerbang lolos saat itu dan
  pendamping tersimpan masih layak. Kasus tepi deterministik:
  pendamping dinonaktifkan/dihapus → slot kanan kosong dan
  pemilih tampil lagi; utama dinonaktifkan/dihapus → split
  runtuh; pendamping yang URL-nya diganti dibuat ulang di panel
  kanan; membuka pendamping pertama kali melewati jalur buka
  yang sama dengan switch biasa (zoom didorong dulu, dialog
  tanya izin v0.8.8 tetap terpicu). Zoom tetap per layanan per
  panel. Tidak ada animasi bounds untuk webview native.

## 15. Catatan v0.9.1 (28 Nov 2026)

Patch penyempurnaan split view dari dua laporan Agung saat
mengetes v0.9.0 di layarnya:

- Pemilih pendamping kompak: tile pemilih sekarang memakai
  ukuran dan gaya tile pemilih katalog persis seperti
  sebelumnya, tetapi baris grid tidak lagi meregang mengikuti
  tinggi panel (align-content: start pada grid pemilih
  split). Di v0.9.0 tile ketarik jadi kartu raksasa kosong
  karena grid mengisi seluruh tinggi wilayah kanan dan
  barisnya stretch; sekarang tile mengumpul di atas dengan
  ukuran tetap, ruang sisa kosong di bawah, dan panel tetap
  scroll internal bila layanan banyak.
- Strip kepala pendamping: panel kanan kini punya strip
  tipis 32px di tepi atasnya (dirender UI) berisi ikon kecil
  + nama pendamping dan dua tombol teks: Ganti dan Tutup.
  Webview pendamping menyusut sebesar strip itu (y +32,
  tinggi -32, lantai tinggi 100px mengikuti clamp layout
  yang ada) lewat konstanta COMPANION_STRIP_H di layout pass
  Rust yang sama; divider dan rasio tidak berubah. Tutup =
  keluar split sepenuhnya, persis tombol split di bar atas.
- Ganti pendamping tanpa menutup: tombol Ganti membuka
  pemilih lagi tepat di wilayah kanan (mode ganti). Selama
  memilih, pendamping lama DIPARKIR (bukan ditutup, profil
  tetap hidup) lewat flag companion_picking di AppState +
  command split_set_picking; pemilih mode ganti punya
  tombol Batal dan Esc yang menampilkan lagi pendamping
  yang sama. Memilih layanan lain menggantinya (yang lama
  disembunyikan, bukan ditutup); memilih layanan yang sama
  = Batal. Flag direset oleh semua jalur yang mengakhiri
  pemilihan: split_set_companion, split_swap, split_enter,
  split_exit, dan runtuhnya gerbang — flag tidak bisa
  menyandera pendamping di luar layar.
- Klik-kanan sidebar "Buka di panel kanan" kini juga
  mengganti pendamping yang sedang terbuka: item tampil
  untuk layanan aktif mana pun yang bukan layanan utama,
  sembunyi bila layanan itu sudah jadi pendamping atau
  gerbang split gagal; handler-nya memang sudah lewat
  setCompanion, jadi panel kanan berganti tanpa menutup
  webview pendamping lama.

## 16. Catatan v0.10.0 (28 Nov 2026) — Jalur B tahap 1

Kemampuan baru: jembatan komunikasi halaman↔Sodium, lalu
fitur media di atasnya. Sampai v0.9.1 suntikan JS Sodium
satu arah (halaman tidak bisa melapor balik) karena Tauri
tidak memberi jalur IPC ke halaman luar.

### Jembatan yang dipilih: WebView2 WebMessage

- Halaman memanggil `window.chrome.webview.postMessage`
  (JSON string); host mendengarkan event CoreWebView2
  `WebMessageReceived`. Controller didapat lewat
  `Webview::with_webview` → `PlatformWebview::controller()`
  (terverifikasi dari source tauri 2.12.7 yang terkunci di
  Cargo.lock), handler dipasang dengan pola yang sama
  persis dengan yang dipakai wry 0.57.3 sendiri untuk IPC
  Tauri (`WebMessageReceivedEventHandler::create` +
  `TryGetWebMessageAsString` + `take_pwstr` dari
  webview2-com 0.39.1). Kedua handler hidup berdampingan —
  event WebView2 memang multi-subscriber — dan parser kita
  mengabaikan semua yang bukan laporan jembatan.
- webview2-com 0.39.1 dan windows 0.62.2 dipromosikan jadi
  dependensi langsung (keduanya sudah ada di Cargo.lock
  sebagai dependensi transitif wry/tauri di versi yang
  sama persis — tidak ada unduhan atau versi baru).
- Ditolak: (a) capability remote Tauri 2 — URL layanan
  Sodium arbitrer dari pengguna, jadi capability harus
  wildcard dan memberi akses invoke ke halaman luar mana
  pun yang pernah dimuat; WebMessage tidak membuka
  permukaan invoke sama sekali. (b) Jembatan localhost
  bertoken — tidak diperlukan karena jalur 1 layak;
  menghindari server pendengar ekstra, distribusi token,
  dan gesekan mixed-content/PNA.
- Keamanan: pesan halaman = input tak tepercaya. Payload
  dibatasi 8 KB sebelum parse; hanya dua bentuk laporan
  yang dikenal (`media`, `notif`, versi 1); semua field
  dicek tipe + dipotong panjangnya; status adalah enum.
  Tidak ada bentuk pesan yang bisa mencapai command, shell,
  atau eval. Arah baliknya: Sodium hanya meng-eval skrip
  kontrol TETAP miliknya (`window.__sodiumMedia` dengan
  angka seek dan selector dari kita) lewat command
  `media_control` yang action-nya whitelist.

### Skrip jembatan bersama (bridge/media.js)

Disuntikkan ke SEMUA webview layanan sebagai initialization
script frame utama (mekanisme yang sama dengan adblock,
terpisah darinya), selalu aktif:

- Deteksi elemen video HTML5 (scan awal + MutationObserver)
  dan Media Session (judul/artist + status dari elemen
  aktif); lapor setiap perubahan berarti (dedupe + throttle
  di skrip, dedupe lagi di Rust) plus polling 2 detik
  sebagai penopang (metadata Media Session tidak punya
  event perubahan).
- Handle stabil `window.__sodiumMedia`: elemen media aktif
  + toggle play/pause, seek relatif, next/prev YouTube.
- Tombol PiP melayang ala Firefox: overlay di pojok video
  saat pointer melayang di atasnya (hit-test berdasarkan
  rect, bukan target event — player seperti YouTube menutup
  elemen videonya dengan lapisan overlay), klik memanggil
  `requestPictureInPicture()` (suntikan aplikasi terhitung
  gestur pengguna; menu klik-kanan WebView2 memang tidak
  punya entri PiP karena itu UI shell browser). Menghormati
  `disablePictureInPicture`, mengabaikan video kecil
  (< 180×100).
- Pencatat notifikasi untuk tahap 2: hook konstruktor
  `Notification` halaman + `ServiceWorkerRegistration.
  showNotification` (panggilan sisi halaman), diteruskan
  lewat jembatan; Rust menyimpan di state in-memory saja
  (maks 200, tanpa UI, tanpa persistensi — panelnya
  v0.11.0). Batasan jujur: notifikasi yang dibangkitkan
  murni di dalam service worker tanpa panggilan sisi
  halaman tidak terlihat dari sini.

### Sisi Rust

- Penerima jembatan per webview layanan dipasang di
  `attach_media_bridge` saat webview dibuat
  (`create_service_webview`); state per layanan
  `media_state` {judul, artist, status playing/paused/none,
  pip} + daftar `page_notifications` in-memory. Perubahan
  dikirim ke UI sebagai event "media-changed"; snapshot
  awal lewat command `media_states`.
- Bebas-LRU untuk media: layanan yang sedang memutar media
  atau memegang PiP masuk set terlindung di `evict_down_to`,
  digabung dengan pola yang sudah ada (pin + pasangan
  split) — bukan mekanisme paralel. Perlindungan lepas
  setelah jeda/akhir lewat recheck debounce ±60 detik
  (pola generation counter yang sama dengan gerbang split),
  jadi jeda singkat tidak mengorbankan player. State media
  dibersihkan saat webview dimusnahkan (eviction/close),
  seperti badge unread.
- Command kontrol: `media_control` (toggle, seek-back,
  seek-fwd, next, prev — next/prev hanya bermakna di
  YouTube) via `webview.eval` ke handle tetap di atas.

### Panel media (UI)

- Tombol baru di bar atas (ikon putar SVG, tanpa emoji)
  dengan titik aksen saat ada yang sedang diputar/PiP;
  panelnya mengikuti pola panel yang ada (bingkai .picker,
  daftar .manageList — max-height + scroll internal, gerbang
  fit berlaku): per layanan yang punya media — judul,
  artist/channel, status — dengan kontrol putar/jeda,
  seek −10/+10 detik, dan prev/next khusus baris YouTube.
  Keadaan kosong: "Tidak ada media yang diputar".

### Batasan yang diketahui

- Event WebMessageReceived hanya terpicu untuk postMessage
  dari dokumen frame utama, dan skrip disuntikkan di frame
  utama: media di dalam iframe lintas-origin (pemutar embed
  di situs lain) tidak terdeteksi di tahap 1. Layanan media
  utama (YouTube, Spotify, dll.) memutar di frame utama
  halamannya sendiri.
- PiP adalah jendela OS yang menempel pada webview
  layanannya: menutup/mengevict webview itu mengakhiri PiP
  (karena itu PiP ikut dilindungi dari eviction selama
  aktif).
- Bukti akhir jembatan (pesan halaman tampil di UI) baru
  terverifikasi setelah Agung mengetes rilis ini di
  perangkatnya.

## 17. Catatan v0.10.1 (28 Nov 2026) — diagnosis & pengerasan jembatan

### Gejala dari tes Agung

v0.10.0 dites Agung: video YouTube sedang diputar, panel
media tetap menampilkan "Tidak ada media yang diputar" —
tidak ada media terdeteksi sama sekali. Bedah kode
sesudahnya: skrip jembatan, parser Rust, dan UI semuanya
benar di atas kertas. Berarti putusnya di salah satu dari
dua mata rantai yang kegagalannya DIAM-DIAM:

- (A) Registrasi handler `attach_media_bridge`: semua
  error ditelan (`let _ =` pada `with_webview` dan
  `add_WebMessageReceived`; `CoreWebView2()` Err → return
  tanpa jejak). Bila closure tak jalan atau registrasi
  gagal, jembatan mati permanen untuk webview itu tanpa
  satu pun petunjuk.
- (B) Interaksi inisialisasi di YouTube: builder memanggil
  `.initialization_script()` dua kali — skrip jembatan,
  lalu adblock. Bila pada versi terkunci panggilan kedua
  MENIMPA yang pertama (bukan append), skrip jembatan
  tidak pernah jalan justru di YouTube, tempat Agung
  mengetes.

### Tiga pengerasan

1. **Liveness jembatan per layanan.** Rust kini menghitung
   KONTAK MENTAH: di dalam closure handler
   WebMessageReceived, penghitung (state `bridge_contacts`:
   jumlah pesan mentah + waktu terakhir, per layanan)
   dinaikkan SEBELUM pesan diekstrak atau diparse — yang
   diukur adalah kontaknya, bukan cuma pesan valid. Skrip
   mengirim laporan `{v:1,t:"hello"}` segera saat mulai
   dan pada DOMContentLoaded; parser menerimanya cukup
   sebagai kontak (media_state tidak berubah, tapi entri
   semasa dipancarkan ulang agar panel yang sedang terbuka
   memperbarui diagnosisnya). `media_states` kini
   menyertakan semua layanan yang punya kontak jembatan
   atau state media, dan tiap entri membawa `bridge: bool`
   (kontak > 0).
2. **Satu panggilan skrip inisialisasi.** Untuk layanan
   YouTube dengan adblock aktif, skrip jembatan + adblock
   digabung menjadi SATU string (jembatan dulu, adblock
   sesudahnya, dipisah newline + `;`) dalam satu panggilan
   `.initialization_script(...)`. Layanan non-YouTube
   tetap jembatan saja. Risiko timpa-menimpa hilang apa
   pun semantik append/replace di versi terkunci.
3. **Pasang ulang handler (asuransi timing).** State
   `bridge_attached` (set label) ditandai HANYA bila
   `add_WebMessageReceived` mengembalikan Ok.
   `switch_service` dan `split_set_companion` memanggil
   `ensure_bridge_attached`: webview yang hidup tapi
   labelnya belum tercatat dipasangi handler lagi (set-nya
   mencegah registrasi ganda). Tanda dibersihkan di
   `clear_media_state` — titik yang sama dengan
   pembersihan state jembatan lain saat webview
   dimusnahkan — bersama catatan kontaknya, supaya panel
   tidak pernah menyebut webview mati "terhubung".

### Cara membaca diagnosis di panel media

Bila tidak ada baris media, panel menampilkan teks kosong
seperti biasa DITAMBAH satu baris ringkas per layanan yang
dikenal: "nama — jembatan terhubung" atau "nama — jembatan
belum terhubung". Bila TIDAK ADA layanan dengan kontak
sama sekali, teks utamanya menjadi "Jembatan media belum
terhubung". Bacanya:

- Semua layanan "belum terhubung" → masalah di sisi
  registrasi handler (tersangka A) atau skrip tidak jalan
  di mana pun.
- YouTube "belum terhubung" tapi layanan lain "terhubung"
  → masalah khusus YouTube (tersangka B, atau halamannya
  menghalangi skrip).
- "Terhubung" tapi media tetap tidak terdeteksi → rantai
  jembatan hidup; yang putus adalah deteksi medianya di
  halaman — bahan diagnosis langkah berikutnya.

v0.10.1 tidak mengklaim jembatan sudah terbukti — buktinya
tetap tes Agung setelah rilis. Yang berubah: putusnya
(bila masih ada) kini TERLIHAT, bukan cuma diam.

## 18. Catatan v0.10.2 (28 Nov 2026) — deteksi media ditulis ulang

### Bukti dari tes v0.10.1

Screenshot panel media dari Agung: YouTube "jembatan
terhubung" (dan Muse.AI 1 juga) — pesan hello sampai ke
Rust, jadi skrip jalan, postMessage jalan, handler jalan.
Layanan lain "belum terhubung" hanya karena belum dibuka
sesi itu (belum ada webview) — normal, bukan bug. Tapi
video YouTube yang sedang diputar tetap tidak pernah
terdeteksi. Kesimpulan tegas: **pipa jembatan sehat; yang
mati adalah mesin pelacak video di halaman.** Sesuai
dugaan baris ketiga panduan diagnosis v0.10.1.

### Dua tersangka, dua-duanya terkonfirmasi di kode

Bedah `bridge/media.js` versi ter-push menemukan:

1. **Satu try/catch berurutan untuk seluruh init.**
   Scan awal → listener DOMContentLoaded → buat
   MutationObserver → `mo.observe(...)` →
   `setInterval(report, 2000)` berada dalam SATU blok try.
   Satu lemparan di tengah (mis. `observe` pada
   `documentElement` yang belum siap saat skrip disuntik
   di document-created) membunuh SEMUA langkah sesudahnya
   — termasuk interval 2 detik, satu-satunya penopang yang
   tidak tergantung event.
2. **Tidak ada penembusan shadow DOM sama sekali.**
   `scanTree` hanya memakai `querySelectorAll("video")`
   (berhenti di batas shadow root) dan observer hanya
   mengawasi dokumen utama. Pemutar YouTube hidup di dalam
   komponen `ytd-player`; elemen `<video>`-nya berada di
   shadow tree komponen itu. Akibatnya video tidak pernah
   masuk Set pelacakan, `pickActive()` selamanya kosong,
   dan snapshot selamanya "none" — walau interval jalan
   dan jembatan sehat. Ini tersangka terkuat: ia
   menjelaskan gejala persis tanpa perlu asumsi kegagalan
   init.

### Perbaikan (semua di `bridge/media.js`; Rust & UI utuh)

1. **Polling-pindai sebagai sumber kebenaran.** Interval
   2 detik kini menjalankan `tick()`: pemindaian DOM segar
   menyeluruh (`freshScan`) SEBELUM `report()`. Set video
   dibangun ulang dari isi halaman saat itu juga — deteksi
   tidak lagi bergantung pada observer/listener yang
   sempat terpasang atau tidak.
2. **Pindaian menembus shadow DOM.** `collectFrom(root,
   out)` berjalan rekursif: tiap elemen yang punya
   `shadowRoot` TERBUKA dipindai juga ke dalamnya (video +
   subtree). Shadow root tertutup memang tidak bisa
   ditembus dan dilewati. Video dari shadow tree
   diperlakukan sama — listener play/pause ditempel
   langsung ke elemennya tetap bekerja.
3. **Isolasi kesalahan per langkah.** Init kini lima
   langkah, masing-masing try/catch SENDIRI: scan awal,
   listener DOMContentLoaded, delegasi event, observer,
   dan interval — interval dipasang dalam bloknya sendiri
   dan tidak bisa gagal karena langkah lain. `tick()`
   menjaga scan dan report secara terpisah, dan
   `report()` menangkap pengecualian `snapshot()` di
   dalam (snapshot yang melempar terdegradasi jadi
   laporan "none", bukan membunuh interval).
4. **Delegasi event fase-capture.** Listener
   `play`/`pause`/`ended` pada document dengan
   `capture=true`: event media tidak bubble, tapi fase
   capture di document tetap melihatnya — dari elemen
   mana pun, termasuk yang lahir belakangan.

Kontrak dengan Rust TIDAK berubah: format laporan dan
hello v0.10.1 persis, dedupe sama, handle
`window.__sodiumMedia`, tombol PiP, dan hook notifikasi
dipertahankan apa adanya. Tidak ada satu baris pun Rust
atau UI yang diubah di rilis ini.

Seperti sebelumnya: v0.10.2 tidak mengklaim deteksi sudah
terbukti — buktinya tetap tes Agung (putar video YouTube,
panel media harus menampilkan judul yang sedang diputar).

## 19. Catatan v0.10.3 (28 Nov 2026) — fitur media dicabut, jembatan dipertahankan

### Keputusan Agung

Tes v0.10.2 membuktikan Jalur B ujung-ke-ujung: video
YouTube GadgetIn yang diputar di panel pendamping split
terdeteksi panel media lengkap dengan kontrolnya — jembatan
bekerja. Tapi tombol PiP melayang tidak muncul di tes itu,
dan Agung kemudian memutuskan: **"lupakan soal kontrol dan
PiP ini, kita hapus aja"** — panel media, kontrol putar,
dan PiP dicabut seluruhnya. Arah panel gaya Zen yang sempat
ditunjukkan Agung dari screenshot Zen Browser ikut gugur
bersama keputusan ini (pekerjaan builder ke arah itu
dihentikan di tengah jalan dan sisa editnya dikembalikan
ke keadaan v0.10.2 sebelum pencabutan dimulai).

### Yang dicabut (termasuk kabelnya)

1. **UI**: tombol media di topbar (`#mediaBtn` + titik
   penanda) dan panel media (`#mediaPanel`) beserta semua
   JS/CSS-nya — termasuk baris diagnosis jembatan v0.10.1
   di dalam panel, listener `media-changed`, dan
   pemanggilan `media_states` saat UI start.
2. **Kontrol**: command `media_control` (keluar juga dari
   `generate_handler!`) dan handle `window.__sodiumMedia`
   di skrip halaman.
3. **PiP**: tombol PiP melayang di skrip (seluruh logika
   overlay/hover/posisi) dan laporan status `pip`.
4. **Deteksi media**: pelacakan video + Media Session +
   laporan `"media"` di skrip; di Rust: `MediaInfo` /
   `MediaStateEntry` / `media_state`, emit
   `media-changed`, command `media_states`,
   `media_protected_labels` + pemakaiannya di
   `evict_down_to` (layanan yang memutar media TIDAK lagi
   bebas usir LRU), `schedule_media_evict_check` + field
   `media_evict_gen`, dan lengan `"media"` di
   `handle_bridge_message`.

### Yang dipertahankan — fondasi v0.11.0

Pencabutan ini bedahnya selektif: yang dibuang adalah
fitur medianya, bukan jembatannya.

- **Jembatan WebView2 WebMessage utuh**:
  `attach_bridge` (nama diganti dari `attach_media_bridge`),
  `bridge_contacts` (liveness kontak mentah),
  `bridge_attached` + `ensure_bridge_attached` (pasang
  ulang saat layanan ditampilkan), parser ketat
  `handle_bridge_message`, dan pembersihan per-webview
  `clear_bridge_state` (pengganti `clear_media_state`).
- **Pencatat notifikasi**: hook `Notification` +
  `ServiceWorkerRegistration.showNotification` di skrip,
  lengan `"notif"` di parser, store `page_notifications`
  in-memory (maks 200) — fondasi panel notifikasi
  v0.11.0, tidak ikut dicabut.
- **Hello** `{v:1,t:"hello"}` di skrip + penerimaannya di
  parser (liveness untuk panel notifikasi nanti).
- Skrip jembatan berganti nama `bridge/media.js` →
  `bridge/bridge.js`; isinya kini tinggal guard,
  host/post/cap, hello, dan hook notifikasi. Suntikan
  gabungan satu panggilan dengan adblock (v0.10.1) tetap.

### Pelajaran yang tetap disimpan

Deteksi v0.10.2 bekerja dan pelajarannya tidak ikut
terhapus bersama fiturnya (detail di seksi 18): elemen
`<video>` YouTube hidup di shadow tree `ytd-player` —
`querySelectorAll` dan MutationObserver dokumen utama
tidak menembusnya; pemindaian harus rekursif ke shadow
root terbuka. Dan init skrip suntikan tidak boleh satu
try/catch berurutan: satu lemparan di tengah membunuh
semua langkah sesudahnya, termasuk polling penopang.
Dua-duanya pengetahuan yang berlaku untuk skrip suntikan
apa pun di Sodium ke depan, termasuk panel notifikasi.

Catatan versi: ini patch (0.10.3) walau isinya pencabutan
— yang berubah adalah penghapusan fitur yang baru berumur
tiga rilis patch dan belum pernah jadi andalan; tidak ada
kemampuan baru, dan fondasi jembatan/notifikasi yang
menjadi isi minor 0.10.0 tetap berdiri.

## 20. Catatan v0.11.0 (28 Nov 2026) — Panel notifikasi terpusat (Jalur B tahap 2)

Tahap 2 Jalur B: semua notifikasi halaman yang tertangkap
hook skrip jembatan kini tampil dalam satu panel, agar
tidak ada yang kelewat di antara banyak layanan.

- **Store persisten**: `page_notifications` (maks 200,
  tertua dibuang) dicerminkan ke `notifications.json` di
  app_data_dir — tulis atomik temp + rename mengikuti pola
  `save_config`, debounce ±400 ms per generasi (pola
  gate_gen), dan dimuat lagi saat startup. Berkas
  hilang/rusak → panel mulai kosong, tanpa panik.
  `notifications_clear` menulis seketika (tidak menunggu
  debounce) agar restart tidak menghidupkan lagi daftar
  yang baru dibersihkan.
- **Command & event baru**: `notifications_list`
  (terbaru-dulu), `notifications_clear`, dan event
  `notif-added` untuk setiap notifikasi baru — lencana
  dan panel yang sedang terbuka hidup tanpa polling.
- **UI**: tombol inbox baru di bar atas (ikon tray,
  sengaja berbeda dari lonceng kebijakan notif layanan
  aktif) dengan lencana jumlah belum-dibaca. "Belum
  dibaca" = entri yang masuk sejak panel terakhir dibuka;
  penandanya `sodium.notifSeenAt`, ikut cermin config.
  Panel mengikuti pola panel yang ada (max-height +
  scroll internal): ikon + nama layanan, judul, isi
  terpotong rapi 2 baris, waktu relatif ("5 mnt lalu",
  tanggal + jam bila sudah lewat sehari). Tombol
  "Bersihkan" di kepala panel lewat konfirmasi yang sama
  dengan aksi destruktif lain (batal mengembalikan ke
  panel).
- **Klik item = pindah layanan**: memakai `switchTo`
  yang sama dengan klik sidebar, termasuk semantik split
  (mengklik layanan pendamping menukar kedua panel);
  panel tertutup lewat jalur yang sama.
- **Cakupan, jujur**: panel hanya memuat notifikasi yang
  tertangkap hook halaman (`Notification` +
  `ServiceWorkerRegistration.showNotification`).
  Notifikasi yang lahir murni di dalam service worker
  tanpa panggilan dari halaman bisa tidak tercatat.
  Toast Windows dari WebView2 tidak berubah sama sekali:
  panel ini catatan tambahan, bukan pengganti.

## 21. Catatan v0.11.1 (28 Nov 2026) — Panel notifikasi jadi laci kanan

Rombak tampilan panel v0.11.0 mengikuti riset UI yang
diminta Agung (`riset-ui-panel-notifikasi-2026-11-28.md`):
paket rekomendasi riset disetujui utuh (9 keputusan D1–D9).
Fungsi dan data tidak berubah — yang berubah kulit dan
geometrinya.

- **Laci kanan, bukan modal tengah**: `#inboxPanel` keluar
  dari kelas `.picker`; kelas baru `.drawer` menempel di
  kanan mulai dari bawah bar atas sampai dasar area konten,
  lebar tetap `min(380px, 100vw − 108px)`. Kepala tetap
  (judul + menu ⋯ + X), daftar scroll internal di bawahnya.
- **Push vs overlay**: state Rust baru `inbox_open` +
  command `set_inbox_open(bool)`. Mode tunggal: layout
  mengecilkan rect layanan aktif sebesar lebar laci
  (`inbox_drawer_width` mencerminkan rumus CSS dari lebar
  inner jendela, jadi resize otomatis mengikuti) — laci
  mendorong layanan, konteks tetap hidup. Split aktif:
  layout memarkir pendamping (jalur parkir yang sama dengan
  mode ganti pendamping), laci tampil sebagai overlay di
  panel kanan tanpa mengubah geometri panel.
- **Semua jalur tutup memulihkan rect**: mesin panel bersama
  yang diarahkan — `openPanel` khusus menangani laci (tidak
  menyembunyikan layanan; panel lain yang mengambil alih
  lebih dulu memulihkan rect), `closePanels` memulihkan
  setelah ketukan keluar. X / Esc / klik di luar / panel
  lain dibuka / klik item (lewat `switchTo`) semua bermuara
  ke sana. UI juga memanggil `set_inbox_open(false)` sekali
  saat start, jadi muat-ulang UI tidak bisa meninggalkan
  flag Rust menyala.
- **Pengelompokan per hari**: header "Hari ini" / "Kemarin"
  / tanggal penuh id-ID; di dalam kelompok terbaru dulu
  (urutan store memang terbaru-di-atas).
- **Titik belum-dibaca per item (snapshot)**: saat laci
  dibuka, himpunan entri yang lebih baru dari watermark
  `sodium.notifSeenAt` ditangkap; entri itu dirender dengan
  titik aksen + latar tint selama sesi buka ini, sementara
  watermark langsung maju (lencana padam seperti
  sebelumnya). Entri yang tiba saat laci terbuka tanpa
  titik. Buka berikutnya: titik hilang.
- **Menu ⋯ di kepala**: "Tandai semua dibaca" (majukan
  watermark + hilangkan titik di tampilan, data tidak
  dihapus) dan "Bersihkan" (tetap lewat `openConfirm`,
  okLabel "Bersihkan"). Menu bukan anggota `allPanels` —
  pola yang sama dengan menu grup Kelola: tampil/sembunyi
  manual di atas panel induknya.
- **Anatomi item**: ikon layanan 28px; baris label = nama
  layanan + waktu relatif di kanan + titik aksen untuk
  belum-dibaca; judul tebal 1 baris ellipsis; isi maks 2
  baris. Item layanan terhapus/nonaktif tetap tidak bisa
  diklik. Keadaan kosong: ikon inbox besar redup + "Belum
  ada notifikasi tercatat" + subteks penjelasan.
- Yang TIDAK berubah: `notifications.json`,
  `notifications_list`/`notifications_clear`, event
  `notif-added`, lencana tombol inbox + cara hitungnya,
  hook jembatan, caveat service worker.

## 22. Catatan v0.12.0 (29 Nov 2026) — Panel Pengaturan Terpadu

Panel Pengaturan satu-satunya sekarang menampung semua
pengelolaan aplikasi, menggabungkan Panel Kelola atas usulan
Agung, mengikuti dokumen rencana
`plan-panel-pengaturan-terpadu-2026-11-29.md` (riset
perbandingan + riset UI Panel Pengaturan 28 Nov, plus seksi 8
= penyesuaian dari review eksternal atas rencana itu).

- **Wadah**: panel dua lajur memakai mesin panel yang ada
  (anggota `allPanels`, kelas `picker`: layanan disembunyikan
  selama terbuka, scrim, ketukan keluar, fokus dikembalikan
  oleh `closePanels`). Lebar `min(720px, 100vw − 32px)`.
  Navigasi seksi kiri (tablist): **Layanan · Umum · Tampilan
  · Adblock · Data & Tentang**; di bawah 640px viewport
  navigasi jadi tab horizontal di atas konten (jendela Sodium
  berukuran minimum 900px, jadi ini jaring pengaman).
  Kepala "Pengaturan" + X; kaki statis "Semua perubahan
  tersimpan otomatis" — semua setelan memang langsung
  tersimpan lewat jalur lama (`CFG_KEYS`, `set_max_alive`,
  `set_adblock_enabled`, ekspor/impor); tidak ada migrasi
  data dan tidak ada kunci penyimpanan yang berubah.
- **Pintu masuk**: ikon gir baru di bawah sidebar (seksi
  terakhir sesi ini; awalnya Umum), tombol Kelola sidebar
  jadi pintasan langsung ke seksi Layanan (tooltip keduanya
  jelas: "Kelola layanan" / "Pengaturan"), pintu adblock di
  menu konteks & dialog edit jadi pintasan ke seksi Adblock
  (dari dialog edit, tombol X panel mengembalikan ke dialog
  edit — meniru tombol Tutup panel adblock lama), tombol
  update bar atas tetap, **Ctrl+,** (pintasan global Rust
  saat jendela fokus, pola yang sama dengan Ctrl+1..9 dan
  Alt+Space; fallback keydown di UI), dan baris aksi
  "Pengaturan" di Quick Switcher.
- **Seksi Layanan** = Panel Kelola dipindah utuh: daftar
  seret per kelompok, petunjuk kelompok kosong, "+ Kelompok
  baru", menu konteks header, tambah layanan — logika seret
  pointer TIDAK ditulis ulang, hanya DOM-nya pindah rumah.
  `openManage()` sekarang membuka panel ini di seksi
  Layanan, jadi semua jalur pulang lama (Batal/Simpan dialog
  edit, dialog konfirmasi, prompt kelompok) bekerja tanpa
  perubahan. Dialog edit layanan tetap dialog terpisah di
  atasnya, isi tidak berubah.
- **Seksi Umum**: Hidup bareng (pindah dari bar atas —
  pemilih bar atas dihapus; teks bantu jujur: menurunkan
  batas langsung menutup layanan yang berlebih) + Zoom
  bawaan eksplisit (select langkah zoom yang menulis
  `sodium.zoom`; semantik: nilai awal untuk layanan tanpa
  zoom sendiri — yang sudah punya zoom per-layanan tidak
  berubah; kontrol zoom bar atas tetap) + kotak "Segera
  hadir" (Mode Senyap, Kunci Aplikasi PIN) sebagai baris
  teks redup TANPA saklar mati.
- **Seksi Tampilan**: Tampilkan nama + Ukuran ikon, pindah
  dari kepala Kelola (elemen & handler yang sama).
- **Seksi Adblock**: saklar global Adblock YouTube + versi
  skrip + terakhir dicek + tombol Periksa update (semua
  pindah dari panel adblock lama, yang dihapus). Teks bantu
  mempertahankan kalimat jujur lama: perubahan berlaku
  untuk layanan YouTube yang dibuka setelah ini; yang
  sedang hidup tidak terpengaruh (skrip & saklar memang
  hanya diterapkan Rust saat webview dibuat).
- **Seksi Data & Tentang**: versi aplikasi, Cek pembaruan
  (alur update yang ada), Ekspor/Impor JSON (pindah dari
  kaki Kelola) + teks bahwa login tidak ikut ter-ekspor +
  baris disclaimer merek dagang sederhana.

### Nasib poin seksi 8 (review eksternal, basis kode v0.4.4) setelah diperiksa ke kode v0.11.1

1. **Pindah layanan saat panel terbuka — SUDAH BERES.**
   Semua jalur (klik sidebar, Ctrl+1..9 dari UI maupun
   pintasan global Rust, Quick Switcher, klik notifikasi,
   mulai kelompok, tukar split) bermuara ke `switchTo()`
   yang menutup semua panel lebih dulu, atau memanggil
   `closePanels()` secara eksplisit. Panel Pengaturan
   mewarisi aturan ini sebagai anggota `allPanels`.
2. **Keterangan evict Hidup bareng — DITAMBAHKAN** sebagai
   teks bantu di seksi Umum (perilaku evict-nya sendiri
   tidak berubah, tanpa dialog konfirmasi).
3. **Hapus elemen lama di langkah yang sama — DILAKUKAN.**
   Pemilih bar atas, panel adblock, kepala/kaki Kelola dan
   panel Kelola dihapus bersama rumah barunya dalam satu
   perubahan; grep id lama (`managePanel`, `adblockPanel`,
   `manageClose`, `adblockClose`, `topAlive`,
   `openAdblockPanel`) nol di seluruh kode, dan cek silang
   id JS↔HTML bersih.
4. **Validasi impor — DIPERBAIKI.** `validateImport()`:
   bentuk snapshot, `rev` numerik bila ada, per layanan id
   `^[a-z0-9-]+$`, nama non-kosong, URL hanya http/https;
   dialog konfirmasi kini menyebut jumlah layanan +
   kelompok; cadangan konfigurasi saat ini disimpan ke
   localStorage `sodium.preImportBackup` sebelum menimpa
   (sengaja bukan CFG_KEYS agar tidak ikut ter-ekspor);
   batas ukuran 16 MB di JS dan di `import_config` Rust.
   Temuan `iconColor` → `innerHTML` **masih ada dan
   DIPERBAIKI di dua lapis**: impor memaksa warna non-hex
   ke nilai aman, dan `iconVisual` kini membersihkan warna
   lewat `safeColor()` sebelum masuk string SVG.
5. **Lapisan dialog — SUDAH BERES by design.** Mesin panel
   hanya menampilkan satu panel pada satu waktu, jadi
   dialog edit/konfirmasi memang selalu lapisan teratas;
   Esc dan klik-luar hanya menyentuh yang terlihat itu.
   Ditambah penjaga eksplisit: klik-luar tidak menutup
   panel selama seret Kelola berlangsung (`mgDrag`).
6. **Zoom bawaan — DIPUTUSKAN & DITULIS** di label/teks
   bantu seksi Umum (lihat di atas).
7. **Saklar adblock — SUDAH TERTULIS JUJUR** sejak panel
   lama (berlaku saat layanan dibuka berikutnya); teks
   yang sama dipertahankan di seksi Adblock.
8. **Jendela sempit — DITAMBAHKAN** (tab horizontal di
   bawah 640px viewport; lihat catatan jaring pengaman).
9. **Aksesibilitas — DITAMBAHKAN untuk panel ini**:
   `role="dialog"` + `aria-modal` + `aria-labelledby`,
   navigasi seksi sebagai tablist (panah/Home/End, aktivasi
   otomatis), jebakan fokus Tab selama panel jadi lapisan
   teratas, fokus kembali ke pemicu lewat `lastFocus` mesin
   panel yang ada.
10. **Ctrl+, + aksi Quick Switcher — DITAMBAHKAN** (lihat
    pintu masuk di atas).
11. **Tooltip dua pintu — SUDAH JELAS**: "Kelola layanan"
    dan "Pengaturan".
12. **Kotak segera hadir tanpa saklar — DILAKUKAN** (baris
    teks redup + pil "Segera hadir").
13. **Daftar uji manual** (untuk Agung sebelum/sesudah
    rilis): tiap kontrol bertahan setelah mulai ulang;
    buka panel lalu Ctrl+N / Ctrl+1..9 / Alt+Space; impor
    berkas rusak & berkas valid; jendela kecil dan 4K;
    pintasan adblock dari layanan YouTube (menu konteks,
    dialog edit, dan kembali lewat X); seret urutan layanan
    di seksi Layanan; Ctrl+, dari layanan maupun dari UI.

Ditahan sesuai rencana: nama seksi "Privasi & Adblock"
(menunggu isi privasi beneran) dan info penyimpanan/reset
di Data & Tentang (reset destruktif, perlu rancangan
sendiri).

## 23. Catatan v0.12.1 (29 Nov 2026) — Ukuran Panel Pengaturan tetap

Umpan balik Agung setelah mengetes v0.12.0 (dengan
screenshot tiap seksi): panel Pengaturan berubah-ubah
ukuran mengikuti isi seksi — seksi Layanan menjulang
tinggi, seksi Tampilan (2 kontrol) jadi pendek — sehingga
posisi panel dan tombol X ikut meloncat tiap ganti seksi.

Perbaikan (murni CSS, `ui/style.css`; tidak ada JS yang
diubah, tidak ada perubahan fungsi):

- `#settingsPanel` kini bertinggi TETAP:
  `height:min(680px,calc(100vh - 56px))`, dengan
  `max-height:none` agar batas `max-height` bawaan
  `.picker` tidak ikut membatasi. Lebar tidak berubah
  (`min(720px,calc(100vw - 32px))`). Panel terpusat di
  area di bawah bar atas, jadi pada jendela terkecil
  tinggi itu menyisakan ±6px di atas dan di bawah panel —
  tidak pernah meluber viewport (gerbang fit tetap
  berlaku).
- Struktur flex yang sudah ada kini bekerja pada tinggi
  yang pasti: kepala panel `flex:none` (ditulis eksplisit
  untuk panel ini), badan `flex:1;min-height:0`, kaki
  ("Semua perubahan tersimpan otomatis") `flex:none` di
  dasar panel. Lajur konten kanan scroll di dalam area
  isi; daftar Layanan tetap scroll internal lewat
  `.manageList`; tombol X tidak lagi berpindah posisi
  antar seksi.
- Seksi pendek (Tampilan, Data & Tentang) menyisakan
  ruang kosong di bawah konten — memang disengaja demi
  ukuran yang stabil, tidak diisi apa pun.
- Mode tab jendela sempit (<640px) mengikuti aturan yang
  sama: tinggi tetap, isi scroll.
- Panel lain (picker, laci notifikasi, dialog) tidak
  disentuh — ukuran mengikuti isi memang normal di sana.

Masih di v0.12.1 (commit kedua, keputusan Agung):
**tombol Kelola di sidebar dihapus.** Sejak v0.12.0 Panel
Layanan sudah menjadi seksi di dalam Panel Pengaturan,
jadi dua tombol sidebar yang membuka panel yang sama
adalah duplikasi. Yang dihapus: elemen `#manageBtn` di
`ui/index.html`, listener kliknya di `ui/main.js`, dan
selektor `#manageBtn` dari `ui/style.css` (grep sesudah
penghapusan: nol referensi). Sidebar bawah kini tinggal
tombol tambah layanan (+) dan ikon gir. Fungsi internal
`openManage()` (membuka Panel Pengaturan di seksi
Layanan) dipertahankan persis — semua jalur yang
memanggilnya (kembali dari dialog edit layanan, prompt
kelompok, konfirmasi, menu konteks, dsb.) tetap
berfungsi. Pintu masuk Panel Pengaturan yang tersisa:
ikon gir di sidebar, Ctrl+, (koma), dan aksi
"Pengaturan" di Quick Switcher.

## 24. Catatan v0.12.2 (29 Nov 2026) — Klik di luar menutup laci notifikasi

Permintaan Agung: menutup laci notifikasi jangan harus
mengklik tombol tutup — klik di luar panel, di mana saja,
otomatis menutupnya. Klik-luar pada wilayah UI (bar atas,
area sambutan) sebenarnya sudah bekerja sejak mesin panel
ada (handler klik dokumen di `ui/main.js`, dengan
pengecualian sidebar yang menjalankan logika ganti
layanannya sendiri). Lubangnya satu: klik pada **halaman
layanan** itu sendiri. Layanan adalah webview native
terpisah yang tetap terlihat di samping laci, jadi
kliknya tidak pernah menjadi event DOM di UI.

Mekanisme (rancangan: riset panel unduhan
`riset-ui-panel-unduhan-2026-11-29.md` §5.4, paket poin
10–11):

- `bridge/bridge.js`: listener `pointerdown` fase capture
  pada window halaman layanan mengirim pesan jembatan
  baru `{v:1, t:"pagepointer"}` lewat saluran WebMessage
  yang sama dengan pesan hello/notif (perilaku keduanya
  tidak berubah). Dijatah di sisi halaman: maksimal satu
  pesan per 500 ms. Halaman tidak pernah diberi tahu
  status laci.
- `handle_bridge_message` (`src-tauri/src/lib.rs`): tipe
  `pagepointer` diterima dalam aturan validasi yang sama
  (payload maks 8 KB, hanya tipe v1 yang dikenal).
  Gerbangnya di Rust: hanya bila flag `inbox_open` di
  AppState sedang `true`, Rust meneruskan event
  `page-pointer` (tanpa payload) ke UI. Bila laci
  tertutup, pesan dibuang di situ — nol emit, nol efek
  samping.
- `ui/main.js`: listener `page-pointer` menutup laci lewat
  `closePanels()` — jalur yang persis sama dengan tombol X
  dan Esc — sehingga geometri layanan dipulihkan oleh
  `set_inbox_open(false)` seperti biasa. Tidak ada
  perubahan teks atau tampilan; klik-luar wilayah UI tidak
  diubah sama sekali.

Cakupan yang disadari (dari riset, sudah diterima Agung):

- Klik di dalam **iframe** halaman (pemutar sematan,
  iklan, pratinjau pihak ketiga) terjadi di dokumen anak
  dan tidak tertangkap listener frame utama — klik semacam
  itu tidak menutup laci. Halaman yang jembatannya gagal
  terpasang juga tidak tertangkap. Jaring pengamannya
  tetap tombol X, Esc, dan klik wilayah UI.
- Klik penutup **ikut mengklik halaman**: pesan jembatan
  bersifat satu arah dan event-nya tidak ditelan, jadi
  klik yang menutup laci sekaligus mendarat di halaman.
  Di mode tunggal laci mendorong layanan; saat laci
  menutup, layanan melebar kembali, sehingga antara
  pointerdown dan pointerup halaman mengalami reflow dan
  target klik bisa bergeser.
- Memulai **seret / seleksi teks** di halaman juga
  menutup laci lebih dulu (pointerdown adalah awal setiap
  seretan); seleksinya sendiri berjalan normal sesudahnya.

Laci unduhan pada Panel Unduhan (v0.13.0) akan mewarisi
perilaku klik-luar ini sejak awal lewat jalur penutup
yang sama (`closePanels`).

## 25. Catatan v0.13.0 (29 Nov 2026) — Mode Senyap global + Jadwal Tenang

Paket Opsi B dari riset UI Mode Senyap
(`riset-ui-mode-senyap-2026-11-29.md`, 9 keputusan):
saklar senyap global yang menenangkan semua layanan
tanpa menghilangkan apa pun.

Mekanisme:

- **Satu-satunya perubahan Rust pada jalur notifikasi**:
  flag `AppState.global_mute` dicek handler izin di
  `create_service_webview` SEBELUM peta `notif_policy` —
  selama senyap efektif, setiap permintaan
  `PermissionKind::Notifications` dijawab `Deny`.
  Kebijakan per layanan tidak pernah ditulis oleh fitur
  ini, jadi senyap berakhir = jawaban lama berlaku lagi
  persis. Handler membaca flag pada setiap permintaan,
  sehingga perubahan juga mencapai webview yang sudah
  hidup — untuk permintaan berikutnya.
- **Model dimiliki UI, dievaluasi UI, didorong ke Rust.**
  Satu nilai JSON di kunci config `sodium.mute` (masuk
  CFG_KEYS, jadi ikut config.json + ekspor/impor):
  `{ manualUntil, manualOn, schedOn, schedStart,
  schedEnd, schedDays, schedCustom }`. UI menghitung
  keadaan efektif (manual aktif ATAU jadwal aktif) dan
  memanggil command baru `set_global_mute(muted)` saat
  start (lewat `resyncMute`, sesudah config.json
  diterapkan), setiap perubahan setelan, dan pada tik
  evaluasi 30 detik — agar batas jadwal dan kedaluwarsa
  durasi tepat waktu. Rust hanya memegang bool-nya.
- **Durasi manual ala Slack**: 30 menit · 1 jam · 2 jam ·
  Sampai besok pagi (07.00, kemunculan 07.00 berikutnya)
  · Sampai dimatikan. Yang berdurasi disimpan sebagai cap
  waktu berakhir (`manualUntil`), jadi selamat dari
  mulai-ulang dan cukup dievaluasi ulang saat boot.
- **Jadwal Tenang**: satu jendela berulang, jam
  mulai–selesai boleh lintas tengah malam (jendela
  diperiksa dari tanggal mulai hari ini dan kemarin;
  selesai <= mulai berarti lewat tengah malam, mulai ==
  selesai dibaca 24 jam penuh), pilihan hari Setiap
  hari / Hari kerja / Akhir pekan / centang hari sendiri
  (hari yang berlaku adalah hari MULAI jendela).
  Mematikan senyap manual tidak membatalkan jadwal yang
  sedang berjalan.
- **Pencatatan tidak disentuh**: jembatan tetap melapor
  dan panel notifikasi tetap mencatat selama senyap —
  tidak ada yang hilang, yang ditahan hanya toast dan
  penanda.
- **Lencana disembunyikan, bukan dihapus**: selama
  senyap efektif, `renderInboxBadge`, `updateBadge` dan
  render tile tidak menggambar lencana; peta unread dan
  watermark tetap berjalan, dan lencana muncul lagi apa
  adanya saat senyap berakhir (ganti keadaan memicu
  render ulang sidebar).

Rumah & akses cepat:

- **Pengaturan → Umum**: baris "Mode Senyap" di kotak
  Segera hadir digantikan setGroup beneran (kotak itu
  kini menyisakan Kunci Aplikasi PIN): baris status yang
  selalu terbaca ("Senyap sampai 21.30" / "Senyap sampai
  dimatikan" / "Jadwal Tenang aktif · 22.00–07.00" /
  "Nonaktif · Jadwal Tenang …"), pemilih durasi +
  Senyapkan / Akhiri sekarang, sub-bagian Jadwal Tenang
  (saklar, jam mulai–selesai, pilihan hari + centang
  hari), dan teks keterangan jujur dari riset. Semua
  langsung tersimpan, tanpa tombol Simpan.
- **Tombol bulan sabit di bar atas** (`#muteBtn`,
  sebelum tombol inbox): membuka `muteMenu` — menu
  durasi yang sama (anggota `allPanels`, pola menu
  lonceng), dengan item "Akhiri sekarang" / "Akhiri
  senyap manual" saat senyap manual aktif. Selama
  senyap efektif tombol menyala aksen dan tooltip-nya
  menyebut keadaan ("Mode Senyap — Senyap sampai
  21.30").
- **Menu tray**: item `CheckMenuItem` "Mode Senyap"
  di antara Buka Sodium dan Keluar. Kliknya diteruskan
  ke UI sebagai event `mute-toggle` (saklar manual
  Sampai-dimatikan); menu tray dibangun ulang oleh
  `set_global_mute` setiap keadaan berbalik
  (`make_tray_menu`), jadi tanda centangnya selalu
  menunjukkan keadaan efektif terakhir.
- Tanpa pengecualian per layanan di versi ini (Opsi C
  riset ditunda).

Batas jujur (tertulis juga di teks keterangan UI):

- **Izin yang sudah terlanjur diberikan tidak bisa
  ditarik.** WebView2 menyimpan status izin per origin
  di folder profil layanan; halaman yang sudah diizinkan
  tidak meminta lagi, dan notifikasi service worker-nya
  memakai izin tersimpan itu. Layanan semacam itu —
  WhatsApp contoh utamanya — bisa tetap memunculkan
  toast selama senyap sampai webview-nya dibuat ulang
  (layanan ditutup/evict lalu dibuka lagi, atau Sodium
  dimulai ulang dengan senyap sudah aktif).
- Toast yang sedang tampil saat senyap dinyalakan tidak
  ditarik kembali.
- Suara di dalam halaman (bunyi chat dari halaman yang
  terbuka, audio/video) adalah audio halaman, bukan
  notifikasi — di luar cakupan; Sodium tidak punya jalur
  mute audio per webview.
- Windows Focus / Do not disturb milik OS adalah
  lapisan terpisah: tidak dibaca, tidak diubah, boleh
  aktif bersamaan.
- Notifikasi service worker murni yang tidak pernah
  melewati API halaman tetap tidak tercatat di panel
  (celah lama sejak v0.10.0) — Mode Senyap tidak
  memperbaikinya dan tidak memperburuknya.
- Perbaikan compile pasca-commit awal v0.13.0: build CI branch gagal E0107 karena tipe kembalian `make_tray_menu` ditulis `tauri::menu::Menu` tanpa generic — diperbaiki menjadi `Menu<tauri::Wry>` (runtime bawaan `AppHandle`), dan panggilan `TrayIcon::set_menu` di `set_global_mute` dibungkus `Some(menu)` sesuai signature tauri 2.12.7 yang menerima `Option<M: ContextMenu>` (cacat kedua ini tertutup error pertama di log CI).

## 26. Catatan v0.14.0 (29 Nov 2026) — Panel Unduhan jadi laci + progres asli

Paket 11 poin dari riset Panel Unduhan
(`riset-ui-panel-unduhan-2026-11-29.md`): panel unduhan
yang sejak lama hanya panel modal riwayat kini menjadi
laci kanan sejajar laci notifikasi, dengan progres
unduhan asli dari WebView2.

Mekanisme:

- **Bentuk**: `#dlPanel` berubah kelas dari `.picker`
  menjadi `.drawer` 380px (dorong di mode tunggal,
  overlay saat split — mesin yang sama dengan laci
  notifikasi). Flag geometri Rust digeneralisasi:
  `inbox_open`/`set_inbox_open` menjadi
  `drawer_open`/`set_drawer_open`, satu flag bersama
  untuk kedua laci (manajer panel `allPanels` tidak
  pernah menampilkan dua panel sekaligus). Gerbang
  pagepointer v0.12.2 membaca flag yang sama, jadi klik
  di halaman layanan kini menutup laci unduhan juga.
  Menu ⋯ di kepala laci berisi "Bersihkan yang selesai".
- **Progres dari pengamat WebView2 hanya-mengamati**
  (`attach_download_observer`, pola `attach_bridge`):
  `with_webview` → `CoreWebView2` → cast
  `ICoreWebView2_4.add_DownloadStarting`, lalu per
  operasi berlangganan `BytesReceivedChanged` +
  `StateChanged`. Callback Tauri memang hanya tahu
  mulai/selesai — persen tidak ada di lapisan itu.
  DISIPLIN MUTLAK: pengamat tidak pernah memanggil
  `SetResultFilePath`/`SetHandled`/`SetCancel` pada
  args — dialog Save As dan jalur akhir tetap milik
  handler Tauri/wry yang ada (urutan antar-pendaftar
  COM tidak dijamin; ikut menulis = balapan). Jalur
  final otoritatif tetap event `download-finished`
  Tauri; pengamat membaca `ResultFilePath` hanya untuk
  label barisnya sendiri. Dipasang di ketiga webview
  yang memasang `on_download`: layanan, popup tautan,
  dan UI — tetapi unduhan webview UI adalah installer
  update (sumber `sodium-update`) yang TIDAK masuk
  laci; alur updater tetap terpisah seperti sebelumnya.
- **Emit dijatah** ±4/detik per unduhan (perubahan
  keadaan selalu diteruskan). Payload
  `download-progress`: `{id, source, name, path,
  received, total, status, can_resume, reason}`.
  `total = -1` (server tanpa Content-Length) → bar tak
  tentu + byte diterima berjalan, tanpa persen karangan.
- **Referensi operasi disimpan** di
  `AppState.dl_ops`: id pengamat (`dl-<n>`) → handle
  `ICoreWebView2DownloadOperation` + sumber + cap
  emit terakhir. Handle hanya disentuh dari thread UI
  (callback WebView2 dan command sinkron Tauri berjalan
  di thread utama yang sama). Entri dibuang saat:
  selesai, dibatalkan pengguna, terputus tanpa bisa
  dilanjutkan, UI memanggil `download_forget`, atau
  webview sumber dihancurkan (`clear_download_state`,
  dipanggil dari eviksi/`close_service`/`close_webview`/
  tutup popup, di samping `clear_bridge_state`).
  Dijeda dan terputus-yang-bisa-dilanjut MENYIMPAN
  entrinya — `Resume` butuh handle yang sama.
- **Batal / Jeda / Lanjut** adalah command tipis
  (`download_cancel`/`download_pause`/`download_resume`)
  yang memanggil `Cancel()`/`Pause()`/`Resume()` pada
  handle tersimpan; pembukuan keadaan selalu lewat
  handler `StateChanged` pengamat. "Dijeda" dikenali
  dari INTERRUPTED + `USER_PAUSED`, "Dibatalkan" dari
  INTERRUPTED + `USER_CANCELED`, Lanjut hanya tampil
  bila `CanResume` true. Alasan putus lain dipetakan ke
  label ringkas Indonesia (jaringan/server/disk/akses/
  keamanan) untuk baris Gagal.
- **Perlindungan eviksi**: layanan yang punya unduhan
  berjalan (entri `dl_ops` bersumber id-nya) dikecualikan
  dari eviksi LRU — tidak dihitung, tidak bisa jadi
  korban — persis perlakuan panel split. Unduhan terikat
  umur webview sumbernya; tanpa ini eviksi akan memutus
  unduhan diam-diam. Save As dipertahankan apa adanya.
- **Buka file**: command baru `open_file` memakai
  `ShellExecuteW` verb "open" (crate `windows` yang
  sudah ada; tanpa dependensi baru), dengan penjagaan
  ala `run_installer` — berkas harus ada, jalur hanya
  datang dari baris laci sendiri. Buka folder tetap
  `reveal_file`. Keberadaan berkas riwayat dicek malas
  dan berkelompok lewat command `files_exist` saat laci
  dirender; baris yang berkasnya hilang tampil redup
  berlabel "Berkas tidak ditemukan", tombol Buka-nya
  hilang, menyisakan Hapus.
- **Isi laci**: kelompok "Sedang berjalan" selalu di
  atas (bar + persen + `diterima dari total · kecepatan`,
  atau bar tak tentu; aksi Jeda/Lanjut/Batal), lalu
  riwayat berkepala hari memakai ulang helper laci
  notifikasi (`inboxDayKey`/`inboxDayLabel`). Gagal dan
  Dibatalkan kini ikut tercatat sebagai baris berstatus
  — kecuali batal di dialog Save As, yang tidak pernah
  punya baris berjalan dan tetap tanpa jejak seperti
  sebelumnya. Persistensi tetap
  `localStorage["sodium.downloads"]` batas 50, format
  diperluas `{name, path, source, time, status, size,
  reason}`; entri lama tanpa status terbaca "Selesai".
  Entri Selesai ditulis oleh jalur `download-finished`
  yang lama (toast + alur installer tidak berubah);
  ukurannya diambil dari hitungan byte final pengamat.
- **Penanda tombol**: `#dlBtn` memakai cincin progres
  agregat (jumlah byte semua unduhan bertotal diketahui)
  selama ada yang berjalan, lencana jumlah bila total
  tidak diketahui, dan titik "baru selesai" yang padam
  saat laci dibuka. `#dlPill` diperkaya persen (satu
  unduhan: nama + persen; banyak: hitungan + persen
  agregat).

Batas jujur:

- **Tidak ada kelanjutan lintas restart aplikasi.**
  Objek operasi unduhan mati bersama proses; yang
  sedang berjalan saat Sodium ditutup hilang, riwayat
  hanya mencatat yang sudah selesai/gagal/dibatalkan
  selama aplikasi hidup.
- **Lanjut bergantung dukungan range server.**
  `Resume()` hanya bekerja bila `CanResume()` true;
  server tanpa dukungan range memaksa mulai dari nol
  (WebView2 yang menangani; byte bisa kembali ke 0) —
  tombolnya disembunyikan bila tidak bisa.
- **Unduhan dari webview yang ditutup paksa tetap
  putus**: menghapus layanan atau menutup popup di
  tengah unduhan mengakhiri unduhannya (perlindungan
  eviksi hanya menahan eviksi LRU, bukan tindakan
  eksplisit pengguna).
- Klik di dalam iframe halaman tetap tidak menutup
  laci (warisan batas pagepointer v0.12.2).
- Progres adalah jalur pengamat baru di atas COM
  tingkat rendah — sekelas jembatan v0.10.0, perlu uji
  unduhan nyata per jenis layanan.

Perbaikan compile (build branch pertama v0.14.0 GAGAL,
E0133): semua metode antarmuka pada binding
webview2-com 0.39 adalah `unsafe fn`, jadi setiap
panggilan COM pengamat wajib di dalam blok `unsafe`
sempit — pola yang sama dengan handler unduhan wry
0.57.3 (di sana konteksnya `unsafe fn`, di sini
per-panggilan). Satu titik lolos saat penulisan
pertama: `args.DownloadOperation()` di handler
`DownloadStarting` pada `attach_download_observer`.
Audit menyeluruh sesudahnya memastikan titik lain
sudah terbungkus semua: `CoreWebView2()`,
`add_DownloadStarting`, `add_BytesReceivedChanged`,
`add_StateChanged`, pembacaan `State` /
`InterruptReason` / `CanResume` / `BytesReceived` /
`TotalBytesToReceive` / `ResultFilePath` (satu blok
di `emit_download_progress`), `Cancel` / `Pause` /
`Resume` pada command unduhan, dan `ShellExecuteW`
pada `open_file`. Versi tetap 0.14.0.

## 27. Catatan v0.14.1 (29 Nov 2026) — Notifikasi ganda diperbaiki

Laporan Agung (dengan tangkapan layar): Panel Notifikasi
mencatat **setiap notifikasi tepat dua kali** — layanan,
judul, isi, dan waktu identik, berdampingan. Terjadi di
dua layanan berbeda (Duoke dan WhatsApp), jadi sifatnya
sistemik.

### Akar masalah: handler jembatan terdaftar dua kali

Bukan di bridge.js dan bukan ulah situs. Urutan
kejadiannya, semua terverifikasi dari kode + source
crate yang terkunci:

1. `attach_bridge` mendaftarkan handler
   `WebMessageReceived` di dalam closure `with_webview`,
   dan (sejak pengerasan v0.10.1) menandai label di
   `bridge_attached` **di dalam closure itu juga**, hanya
   sesudah `add_WebMessageReceived` mengembalikan Ok.
2. `with_webview` pada tauri-runtime-wry 2.12.5 tidak
   menjalankan closure di tempat — ia hanya
   **mengantrekannya** ke event loop
   (`send_user_message(Message::Webview(...))`). Jadi
   sesaat sesudah `create_service_webview` memanggil
   `attach_bridge`, tanda di `bridge_attached` belum ada.
3. `switch_service` (dan jalur pendamping split)
   memanggil `ensure_bridge_attached` **secara sinkron
   tepat sesudah** `create_service_webview` dalam
   pemanggilan command yang sama. Set masih kosong →
   `attach_bridge` dipanggil kedua kalinya → closure
   kedua antre.
4. Kedua closure akhirnya berjalan; masing-masing
   mendaftarkan handler-nya sendiri ke CoreWebView2
   yang sama. `WebMessageReceived` bersifat
   multi-pendaftar, jadi **setiap pesan jembatan
   terkirim tepat dua kali** → setiap notifikasi
   tercatat tepat dua kali, di semua layanan yang dibuat
   lewat jalur tampil. Persis gejala di laporan.

Dua tersangka lain diperiksa dan gugur sebagai akar
utama: (b) skrip inisialisasi WebView2 memang berjalan
juga di sub-frame dan guard `__sodiumBridge` bersifat
per-frame, tapi ganda dari jalur itu mensyaratkan situs
menembak notifikasi yang sama dari dua frame — tidak
menjelaskan semua notifikasi di dua layanan ikut ganda;
(c) dua hook bridge (konstruktor `Notification` dan
`showNotification`) menembak untuk dua panggilan API
yang berbeda, bukan satu kejadian — satu notifikasi
yang terlihat pengguna normalnya lewat tepat satu pintu.

### Perbaikan berlapis

1. **Sumbernya (Rust)** — `attach_bridge` sekarang
   **mengklaim label secara sinkron** di `bridge_attached`
   sebelum closure diantrekan; label yang sudah diklaim
   tidak pernah dipasang dua kali, bagaimana pun urutan
   panggilannya. Klaim **dilepas di dalam closure** bila
   registrasi benar-benar gagal (CoreWebView2 error atau
   `add_WebMessageReceived` error), supaya asuransi
   coba-lagi `ensure_bridge_attached` dari v0.10.1 tetap
   hidup. Registrasi kini tepat-satu-kali.
2. **Sisi bridge** — laporan `notif` kini membawa
   **`tag`** (`options.tag` dari kedua hook; field
   opsional, pesan tetap v1 dan kompatibel mundur), plus
   dedupe singkat di halaman: laporan identik
   (judul+isi+tag) dalam 2 detik dibuang sebelum keluar
   halaman — memangkas gema satu-halaman bila sebuah
   situs memanggil kedua pintu untuk satu kejadian.
3. **Pertahanan utama (Rust)** — semua pencatatan
   melewati `record_notification`:
   - **Tag**: laporan bertag tidak kosong yang tag-nya
     sama dengan entri terakhir bertag itu dari layanan
     yang sama **menggantikan** entri tersebut (isi +
     waktu diperbarui, entri pindah ke posisi terbaru,
     jumlah tidak berubah) — semantik Notification API:
     tag sama = notifikasi yang sama diperbarui.
   - **Identik 5 detik**: laporan yang identik persis
     (layanan + judul + isi) dengan entri yang tercatat
     dalam 5 detik terakhir **dibuang**. Pesan sah yang
     benar-benar berulang di luar jendela itu tercatat
     normal.
   - Laporan yang dibuang tidak mengubah store: tidak
     ada emit `notif-added`, tidak ada penulisan file.
     Penggantian tag tersimpan diam-diam (panel membaca
     ulang daftar saat dibuka; penggantian bukan
     notifikasi baru).
   - `load_notifications` menjalankan dedupe yang sama
     atas isi `notifications.json` saat start, jadi
     daftar lama yang sudah terlanjur ganda **bersih
     sendiri** pada start pertama sesudah update. Field
     `tag` di `PageNotification` memakai
     `#[serde(default)]` supaya store lama tanpa field
     itu tetap terbaca.

Catatan samping (di luar cakupan perbaikan ini):
`attach_download_observer` v0.14.0 memakai pola
tanda-di-dalam-closure yang sama dengan `dl_observed` —
bila gejalanya muncul di progres unduhan (emit dobel),
obatnya pola klaim sinkron yang sama.

## 28. Catatan v0.15.0 (29 Nov 2026) — Kunci Aplikasi PIN (Opsi B: PIN + DPAPI + Windows Hello)

Mengikuti riset `riset-ui-kunci-pin-2026-11-29.md` (paket
Opsi B, 11 butir, di-gas Agung). Baris "Segera hadir" Kunci
Aplikasi PIN di Pengaturan → Umum digantikan kontrol asli.

- **Desain dua blob, tanpa PIN tersimpan, tanpa hash.** Saat
  PIN dibuat, Rust mencetak token acak 32 byte
  (BCryptGenRandom, RNG sistem) lalu mengenkripsinya dengan
  DPAPI (`CryptProtectData`, `CRYPTPROTECT_UI_FORBIDDEN`)
  memakai PIN sebagai *optional entropy*. Yang disimpan
  hanya blob-nya. Blob kedua — token yang sama, DPAPI
  **tanpa** entropy — dibuat saat Windows Hello diaktifkan
  (mengaktifkannya meminta PIN sekali, untuk memulihkan
  token); membuka via Hello = verifikasi sistem berhasil
  DAN blob kedua terdekripsi. Verifikasi PIN adalah
  dekripsi percobaan (`CryptUnprotectData`): integritas
  DPAPI membuat PIN salah gagal, bukan menghasilkan token
  sampah; panjang token (32) ikut diperiksa. Ganti PIN =
  dekripsi dengan PIN lama, enkripsi ulang token yang sama
  dengan PIN baru (blob Hello tetap sah). Mematikan kunci
  selalu meminta PIN saat ini; blob Hello dihancurkan saat
  Hello dinonaktifkan, bukan sekadar ditandai mati.
- **Penyimpanan**: satu kunci top-level `sodium.lock` di
  config.json (`{v, pin, hello, hello_on}`, blob base64 —
  codec base64 kecil ditulis tangan agar tanpa dependensi
  baru), dikelola Rust langsung lewat read-modify-write
  atomik. Kunci ini **tidak masuk CFG_KEYS** (jadi tidak
  pernah terekspor), impor mengabaikannya, dan `save_config`
  menyuntikkannya kembali dari berkas di disk
  (`preserve_lock_key`) karena snapshot UI tidak pernah
  memuatnya — tanpa itu setiap penyimpanan UI akan
  menghapus kredensial. Menghapus kunci `sodium.lock` dari
  config.json dari luar aplikasi adalah jalur reset resmi
  bila PIN lupa dan Hello tidak aktif; sesi login tidak
  hilang (tinggal di folder profil layanan).
- **Windows Hello IKUT di versi ini** (bukan jalur mundur
  butir 11 riset). Semua permukaan API diaudit ke source
  crate terkunci sebelum ditulis: `UserConsentVerifier`
  (windows 0.62.2, `Security/Credentials/UI`) untuk cek
  ketersediaan; prompt lewat interop
  `IUserConsentVerifierInterop::RequestVerificationForWindowAsync`
  (Win32/System/WinRT) dengan HWND jendela utama dari
  Tauri (`Window::hwnd()` — tipe HWND windows 0.62.2 yang
  sama, diverifikasi dari source tauri 2.12.7); hasil
  ditunggu dengan `windows_future::Async::join`. Kedua
  panggilan WinRT berjalan di thread khusus berapartemen
  COM sendiri (`CoInitializeEx` MTA) karena thread command
  Tauri tidak dijamin berapartemen. `windows-future` 0.3.2
  dijadikan dependensi langsung — sudah ada di Cargo.lock
  sebagai dependensi transitif crate `windows`; preseden
  yang sama dengan webview2-com di v0.10.0, tanpa paket
  atau versi baru. Fitur crate `windows` yang ditambah
  (gerbang cfg murni): Win32_Security_Cryptography,
  Win32_System_Com, Win32_System_SystemInformation,
  Win32_System_WinRT, Win32_UI_Input_KeyboardAndMouse,
  Security_Credentials_UI, Win32_Foundation. Baris Hello
  di Umum tampil nonaktif + penjelasan bila perangkat
  belum mengatur Hello — tidak disembunyikan.
- **Gate boot**: `initLockGate()` di UI berjalan sesudah
  model Mode Senyap dimuat dan SEBELUM layanan pin
  dihidupkan/restore sesi. Bila kredensial ada: overlay
  kunci tampil, `set_services_visible(false)`, dan seluruh
  restore sesi (layanan terakhir / pemilih / split)
  ditunda sebagai `deferredRestore` yang berjalan pada
  buka kunci pertama — isi chat tidak pernah dirender di
  balik layar kunci. Layanan pin tetap dihidupkan
  tersembunyi saat terkunci (terparkir; sesi + pencatatan
  notifikasi jalan, toast dibisukan oleh hold di bawah).
- **Pemicu**: (a) startup bila aktif; (b) manual — item
  tray "Kunci Sodium" (hanya aktif bila PIN ada; menu
  dibangun ulang lewat `refresh_tray_menu` setiap mute /
  keadaan kunci berbalik), pintasan `Alt+Shift+L`
  (ditambah ke `focus_shortcuts` + handler plugin),
  tombol "Kunci sekarang" di Umum; (c) auto-lock idle
  sistem-wide: thread Rust memeriksa ±30 detik
  `GetLastInputInfo` (idle seluruh komputer, pola Rambox)
  melawan ambang yang didorong UI (`set_lock_idle`;
  pilihan Nonaktif / 1 / 5 / 15 / 30 / 60 menit, bawaan
  15, tersimpan sebagai `sodium.lockAuto` di CFG_KEYS)
  lalu mengirim event `lock-app`. Ketiga jalur manual
  tiba di UI sebagai event `lock-app` yang sama — UI yang
  memiliki layar kunci, seperti pola `mute-toggle`. Kunci
  saat Windows dikunci/tidur TIDAK ikut versi ini.
- **Selama terkunci**: overlay penuh `#lockScreen` di
  webview UI (bukan `.picker` — tidak ada jalan keluar
  Esc/klik-luar); layanan disembunyikan dari Rust; Mode
  Senyap dipaksa aktif lewat `lockMuteHold` yang di-OR ke
  evaluasi mute (model manual/jadwal tidak disentuh dan
  pulih persis saat buka); `openPanel` menolak semua
  panel (prompt update tertunda sampai buka); event
  pintasan global (shortcut-switch/settings/quick-switch)
  dan fallback keydown UI diabaikan; `closePanels` tidak
  pernah lagi menampilkan layanan selama terkunci. Tutup
  jendela ke tray tetap boleh; membuka lagi tetap layar
  kunci yang sama.
- **Layar kunci**: polos — tile Na + kolom PIN (password,
  maks 6 digit, Enter untuk membuka, terkirim otomatis
  saat digit ke-6 terisi) + tombol Windows Hello bila
  aktif + tautan "Lupa PIN" yang hanya menjelaskan singkat
  (langkah reset lengkap hanya tertulis di bantuan
  Pengaturan). PIN salah: kolom bergoyang + "PIN salah".
  5 kali salah → jeda 30 detik (timer UI, input dimatikan
  selama jeda).
- **Batas jujur** (teksnya dipasang persis di Umum): kunci
  ini gerbang layar, bukan enkripsi — profil layanan di
  %APPDATA% tetap bisa dibaca siapa pun yang punya akses
  berkas; blob DPAPI terikat pengguna Windows + mesin ini
  (tidak berguna disalin ke mesin lain, tetapi bisa dibuka
  proses apa pun yang berjalan sebagai pengguna yang
  sama); layanan tetap hidup di latar selama terkunci.
- **Perbaikan compile** (build branch pertama v0.15.0
  gagal, 3 error, semua di kode Hello): (1) trait
  `windows_future::Async` tidak bisa diimpor — modulnya
  privat di windows-future 0.3 (E0603). Ternyata impornya
  memang tidak perlu: `.join()` pada `IAsyncOperation`
  adalah *inherent method* di crate itu (src/join.rs),
  jadi kedua impor `Async` dihapus, bukan diganti jalur;
  yang tinggal `windows_future::IAsyncOperation` (tipe
  publik lewat `pub use bindings::*`). (2) `HWND` tidak
  `Send` (E0277) sehingga tidak bisa ditangkap closure
  `run_on_com_thread`: nilai handle dikirim sebagai
  `usize` dan `HWND` dibangun ulang di dalam thread COM —
  handle jendela berlaku proses-wide, jadi pola ini aman.
  Audit keluarga yang sama: `windows_future` hanya dipakai
  dua titik itu; pemanggil `run_on_com_thread` hanya dua
  (satu lagi fn-pointer tanpa tangkapan); tidak ada trait
  privat lain dan tidak ada tipe non-Send lain yang
  tertangkap.

## 29. Catatan v0.15.1 (29 Nov 2026) — Seksi Keamanan, bug restore split, lencana angka unduhan

Tiga masukan Agung dari pemakaian v0.15.0. Patch:
penyempurnaan + perbaikan, tanpa kemampuan baru.

- **Kunci Aplikasi pindah ke seksi Keamanan.** Blok
  `lockGroup` utuh (saklar PIN, Ubah PIN, Kunci sekarang,
  auto-lock, baris Windows Hello, formulir PIN, teks
  keterangan jujur, petunjuk lupa PIN) dipindah dari
  Pengaturan → Umum ke seksi baru **Keamanan**, sesudah
  Umum, berikon gembok (perisai sudah milik Adblock).
  Mode Senyap tetap di Umum. Murni pemindahan rumah:
  mekanisme ganti seksi memang generik (nav + panel
  dicocokkan lewat `data-section`), jadi yang berubah
  hanya HTML — nav baru `setTab-keamanan`, panel baru
  `secKeamanan` — plus teks layar kunci yang kini menunjuk
  "Pengaturan → Keamanan". Semua id kontrol tidak berubah
  dan logika kunci tidak disentuh.
- **Bug: split view selalu hidup lagi saat aplikasi
  dibuka.** Akar masalahnya di persistensi UI
  (`ui/main.js`): yang tersimpan hanya `sodium.splitRatio`
  dan `sodium.splitCompanion` — yaitu *pilihan pendamping*,
  bukan *modenya*. `exitSplit()` memang sengaja
  mempertahankan pilihan pendamping (supaya masuk split
  lagi mengembalikan pendamping yang sama), tetapi
  restore boot (`restoreSession`) memanggil
  `enterSplit()` tanpa syarat, dan `enterSplit` menafsirkan
  adanya pendamping tersimpan sebagai "split sedang
  menyala". Akibatnya keadaan "split dimatikan sebelum
  keluar" tidak bisa dibedakan dari "split menyala saat
  keluar" — sekali pendamping pernah dipilih, split selalu
  kembali setiap start. Sisi Rust tidak ikut bersalah:
  `AppState.split_mode`/`companion` murni memori dan mulai
  mati setiap start; satu-satunya sumber restore adalah
  UI. Perbaikan: mode kini disimpan eksplisit sebagai
  `sodium.splitOn` (masuk `CFG_KEYS`, ikut cermin
  config.json), ditulis hanya oleh jalur yang digerakkan
  pengguna — `enterSplit()` menulis "1", `exitSplit()`
  menulis "0" (keduanya lewat `saveSplitPrefs`). Restore
  boot hanya memanggil `enterSplit()` bila bendera itu
  "1". Runtuhnya gerbang split (monitor/jendela mengecil)
  hanya mencerminkan `splitOn` di memori dan TIDAK menulis
  bendera — preferensi pengguna tidak boleh terhapus oleh
  keadaan lingkungan sesaat; gerbang yang gagal saat boot
  juga membiarkan bendera tetap "1" untuk start berikutnya.
  Migrasi: bendera belum ada = split dianggap mati (itulah
  keadaan yang dilaporkan rusak); sekali pengguna masuk/
  keluar split, bendera mulai tercatat.
- **Lencana angka pada tombol unduhan.** Titik "baru
  selesai" (#dlDot, v0.14.0) diganti angka jumlah unduhan
  **Selesai yang belum dilihat**, meniru pola lencana
  inbox: watermark persisten `sodium.dlSeenAt` (masuk
  `CFG_KEYS`) dan angka = entri riwayat berstatus
  `completed` (entri lama tanpa status terbaca completed)
  dengan `time` sesudah watermark. Membuka laci unduhan
  memanggil `markDlSeen()` — watermark maju ke sekarang
  dan angka hilang. Elemennya memakai `#dlCount` yang
  sudah ada (kelas `inboxBadge`, gaya sama persis dengan
  lencana notifikasi): saat unduhan berjalan ia tetap
  menampilkan hitungan berjalan bila total byte tak bisa
  diagregat, dan cincin progres agregat tidak berubah;
  angka belum-dilihat tampil saat tidak ada unduhan
  berjalan (cap "99+"). Watermark yang belum pernah ada
  diinisialisasi ke waktu sekarang pada jalan pertama
  versi ini, supaya riwayat lama tidak membanjiri lencana.
  Entri gagal/dibatalkan tidak ikut dihitung — yang dihitung
  hanya hasil unduhan yang selesai.

## 30. Catatan v0.16.0 (29 Nov 2026) — Quick Switcher jadi command palette (Opsi B)

Quick Switcher (Alt+Space) naik kelas menjadi command
palette penuh di panel yang sama (`#quickPanel`, `.picker`,
`openPanel`/`closePanels` — tidak ada panel baru, tidak
ada pintasan baru, **lib.rs tidak disentuh sama sekali**).
Judul panel menjadi "Perintah & layanan", placeholder
kolom "Ketik untuk mencari layanan atau perintah…".
Seluruh pekerjaan di `ui/main.js` + sedikit
`ui/index.html`/`ui/style.css`. Riset: `riset-ui-quick-
switcher-command-palette-2026-11-29.md`, Opsi B.

- **Pencocokan fuzzy** (`fuzzyMatch`, JS murni tanpa
  dependensi): subsequence case-insensitive berskor —
  persis nama (100000) > prefix (50000) > substring
  bersambung (30000) > hit batas kata (setelah spasi /
  tanda hubung / garis miring, atau pada sambungan
  huruf<->angka; +4000 per hit) > tersebar (diperingkat
  oleh kerapatan run +1200/huruf, dikurangi rentang,
  awalan, dan panjang teks). Huruf yang cocok ditebalkan
  (elemen `<b>`: aksen pada nama, terang pada keterangan
  kelompok). Layanan dicocokkan ke nama dulu, nama
  kelompok sebagai bidang cadangan (penalti datar 20000);
  perintah ke label dulu, kata kunci alias Inggris
  sebagai cadangan (penalti sama) — hit nama/label selalu
  menang atas bidang cadangan. Hasil datar: layanan
  (urut skor) lalu perintah (urut skor), **dibatasi 12
  baris** pada mode pencarian. Mode telusur (query
  kosong) dan enumerasi (`>` tanpa query) tidak dibatasi
  — keduanya daftar yang memang digulir di dalam panel,
  dan gerbang fit panel (max-height + scroll internal)
  tidak berubah.
- **Registri perintah** (`quickCommands()`, dibangun
  ulang tiap render agar label/ketersediaan tidak basi):
  Pengaturan (Ctrl+, ditampilkan di baris); Kunci Sodium
  (Alt+Shift+L; hanya bila PIN terkonfigurasi); Mode
  Senyap nyala/mati — label mengikuti keadaan efektif dan
  aksinya membalik keadaan efektif (`toggleMuteEffective`:
  mematikan mengakhiri senyap manual DAN menonaktifkan
  Jadwal Tenang yang sedang aktif — bisa dinyalakan lagi
  di Pengaturan → Umum; menyalakan = senyap manual sampai
  dimatikan, pola item tray); Buka Notifikasi
  (`openInbox`); Buka Unduhan (`openDownloads` — badan
  penangan tombol unduhan yang difaktorkan keluar, pola
  yang sama seperti `startGroup`); Cek update sekarang
  (`checkUpdate(true)`); Muat ulang layanan aktif (hanya
  bila ada layanan aktif); Tambah layanan… (`openPicker`);
  Ekspor konfigurasi… / Impor konfigurasi…; Mulai
  kelompok [satu baris per kelompok yang punya anggota]
  lewat `startGroup(name)` — logika tombol konfirmasi
  panel kelompok yang difaktorkan keluar, dipakai
  bersama; Buka split view / Keluar dari split view
  (masing-masing hanya saat berlaku); Sembunyikan ke
  tray (`window.close()` dari webview UI — wry
  meneruskannya ke `DestroyWindow`, yang dicegat
  `CloseRequested` Rust dan menjadi sembunyi ke tray,
  persis tombol tutup jendela). Setiap baris perintah
  berikon SVG goresan dan keterangan jenis bergaya
  `qGroup` yang ada ("Perintah" / "Aksi · Kelompok");
  keterangan layanan menjadi "Layanan · <kelompok>" /
  "Layanan". Baris layanan nonaktif tetap membuka menu
  konteksnya (bukan pindah); pil "Aktif" + titik hidup
  seperti sebelumnya.
- **Prefiks `>`** memaksa mode perintah: query sesudah
  `>` hanya mencari perintah; `>` sendirian mengenumerasi
  seluruh registri menurut urutan registri. Tanpa prefiks,
  layanan + perintah dicari bersama.
- **Query kosong**: Pengaturan tetap pertama (kebiasaan
  sejak v0.12.0), lalu "Terakhir dipakai" hingga 5
  layanan — `sodium.lastActive` + `recentUse`, urutan
  pemakaian sesi di memori yang dicatat `switchTo` pada
  kedua titik penulisan `lastActive`-nya (jalur normal
  dan jalur tukar split) — lalu sisa daftar layanan.
  Perintah lain tidak muncul sebelum ada ketikan.
- **Aksi per layanan lewat footer tombol cepat**: saat
  baris layanan terpilih, footer menampilkan
  `P pin · D nonaktifkan · R muat ulang · S pendamping
  split · E kelola` (label P/D mengikuti keadaan:
  lepas pin / aktifkan). P = `togglePin`, D =
  `setServiceDisabled` (jalur menu konteks yang sama,
  palette tidak menutup, daftar dirender ulang dengan
  seleksi tetap pada layanan itu), R = invoke
  `reload_service`, S = jalur "Buka di panel kanan" menu
  konteks verbatim (palette menutup — ia membuka langkah
  berikutnya), E = `openEditDialog` (palette menutup).
  **Keputusan pemicu**: huruf aksi hanya hidup saat
  kolom cari KOSONG. Alasannya: kelima huruf itu juga
  karakter query biasa (P di "WhatsApp", E hampir di
  mana-mana), jadi skema apa pun yang membuat huruf polos
  sekaligus mengetik dan bertindak akan menelan ketikan
  secara tak terduga. Dengan query kosong panel adalah
  daftar telusur — terakhir dipakai dulu, lalu semua
  layanan — sehingga setiap layanan terjangkau panah
  saja dan huruf bisa menjadi perintah; begitu mengetik
  dimulai, huruf kembali menjadi teks dan footer berhenti
  menawarkannya. R hanya ditawarkan untuk layanan aktif:
  `reload_service` di Rust hanya memuat ulang layanan
  aktif dan tidak ada jalur muat ulang per layanan tanpa
  Rust baru. Footer petunjuk selalu terlihat:
  `↑↓ pilih · Enter buka · Esc tutup · > perintah`
  ditambah daftar aksi cepat di kanan saat berlaku.
- **Batas jujur** (sama seperti risetnya): palette tidak
  mencari atau bertindak di dalam halaman layanan (tidak
  ada lompat ke chat/pesan tertentu), bukan launcher
  sistem (tidak ada kalkulator/file/web), dan pintasan
  Ctrl+K TIDAK ditambahkan — Alt+Space tetap satu-satunya
  pintu, karena Ctrl+K akan menaungi pencarian di dalam
  Telegram Web. Saat terkunci palette tetap tidak bisa
  dibuka (gerbang `openPanel` + penjaga `appLocked` pada
  listener `quick-switch`, tidak diubah).

## 31. Catatan v0.16.1 (30 Nov 2026) — Unduhan popup menggantung diperbaiki

Bug nyata dari pemakaian Agung: unduh
`AdenixBrowser-Setup-latest.exe` dari popup tautan
(sumber "Popup link") berhenti di 14%, dan Jeda serta
Batal diklik tanpa efek apa pun — barisnya menggantung
di "Sedang berjalan" selamanya. Audit menemukan rantai
tiga cacat yang saling mengunci:

- **Popup tidak dilindungi.** Perlindungan eviksi
  v0.14.0 hanya memetakan sumber unduhan ke label
  layanan, jadi sumber "link-popup" memang tidak pernah
  mengecualikan apa pun — dan `close_link_popup`
  menghancurkan webview popup tanpa syarat, padahal
  operasi unduhan mati bersama webview-nya (fakta yang
  sama yang membuat layanan pengunduh kebal eviksi).
  Menutup popup sesudah mengunduh — alur yang paling
  wajar — langsung mengyatimkan unduhannya.
- **Handle dibuang diam-diam.** `clear_download_state`
  membuang entri `dl_ops` sumber itu tanpa memberi tahu
  UI. Sesudahnya tidak ada lagi peristiwa terminal yang
  bisa sampai: `emit_download_progress` berhenti di
  pencarian peta yang gagal, jadi baris UI membeku pada
  keadaan terakhir ("downloading", persen dan kecepatan
  terakhir), dan penghitung pill tidak pernah selesai.
- **Perintah memang no-op struktural.** `with_dl_op`
  tidak melakukan apa-apa bila id tidak ditemukan;
  command Jeda/Lanjut/Batal mengembalikan `()` dan
  menelan HRESULT (`let _ =`); tombol UI memanggil
  `invoke(...).catch(() => {})`. Tidak ada satu pun
  jalur umpan balik — kliknya mati secara harfiah.

Hipotesis yang gugur dalam audit: ketidakcocokan id
(id konsisten ujung ke ujung — entrinya yang hilang,
bukan salah alamat), lampiran ganda pengamat (klaim
`dl_observed` sudah sinkron sebelum `with_webview`,
pola perbaikan v0.14.1), dan ketersediaan metode COM
(`Cancel`/`Pause`/`Resume`/`CanResume` semuanya ada di
antarmuka dasar `ICoreWebView2DownloadOperation` pada
webview2-com-sys 0.39.1 terkunci, bindings.rs:13264–
13282, dan sudah bekerja untuk unduhan layanan sejak
v0.14.0).

Perbaikan:

- **Tutup popup ditunda selama unduhannya berjalan**
  (`popup_close_deferred` di AppState): `close_link_popup`
  kini hanya menyembunyikan popup dan memulihkan tata
  letak; penghancuran sungguhan terjadi di
  `settle_popup_close`, dipanggil dari handler
  `StateChanged` pengamat (dan dari jalur gagal
  `download_cancel`) begitu entri "link-popup" terakhir
  meninggalkan `dl_ops`. Membuka tautan baru membatalkan
  penundaan — popup dipakai lagi, unduhan di dalamnya
  tetap hidup (unduhan WebView2 selamat dari navigasi).
  Unduhan yang dijeda menahan popup tetap hidup
  tersembunyi, persis semantik perlindungan layanannya.
- **`clear_download_state` kini bersuara**: setiap entri
  yang dibuang lebih dulu diumumkan sebagai peristiwa
  `download-orphaned` (muatan: id). Berlaku untuk semua
  jalur penghancuran — tutup layanan dan `close_webview`
  kini juga tidak bisa meninggalkan baris zombie bila
  layanan ditutup di tengah unduhan.
- **Command melaporkan hasil**: `with_dl_op` dan
  `download_cancel`/`download_pause`/`download_resume`
  mengembalikan `Result<(), String>` — id tak dikenal
  dan COM yang gagal menjadi Err. `download_cancel`
  yang gagal sekaligus membuang entrinya (handle mati
  tidak boleh terus menjamin unduhan hantu) dan
  menyelesaikan penundaan popup yang menunggu entri itu.
- **UI menutup lingkarannya**: peristiwa
  `download-orphaned` memensiunkan baris berjalan ke
  riwayat sebagai Gagal — "Sumber unduhan ditutup"
  (`retireOrphanedDownload`, penghitung pill ikut
  diselesaikan); Jeda/Lanjut yang gagal memunculkan
  toast; Batal yang gagal memensiunkan barisnya sendiri
  sebagai Dibatalkan — Batal selalu menyingkirkan baris.
  Terakhir, membuka laci menjalankan rekonsiliasi
  `download_live_ids`: baris berjalan yang id-nya tidak
  lagi dipegang Rust dipensiunkan di tempat.

Batas jujur: unduhan tetap terikat umur webview
sumbernya — perbaikan ini membuat ikatan itu tidak bisa
lagi diputus diam-diam dari jalur UI mana pun (popup
ditahan, sisanya diumumkan), bukan memindahkan unduhan
ke pemilik yang abadi. Bila proses Sodium sendiri mati
di tengah unduhan, unduhannya tetap hilang seperti
sebelumnya.

## 32. v0.16.2 — Layout baris unduhan disamakan

Masukan Agung dari pemakaian v0.16.0: baris unduhan yang sedang berjalan tampil lebih jelas daripada baris selesai/riwayat — di baris riwayat nama file kepotong oleh tiga tombol teks (Buka file / Buka folder / Hapus). Perubahan UI saja, tanpa Rust: baris riwayat memakai struktur baris berjalan (`dlRowCol` — nama file selebar baris di atas, meta di bawah, aksi rata kanan). Tombol "Buka file" dihapus; membuka file sekarang dengan mengklik nama file (kelas `dlNameLink`: hover warna aksen + garis bawah halus, `role="button"` + tabindex + Enter/Space — hanya bila berkasnya ada; baris "Berkas tidak ditemukan" tetap teks biasa). "Buka folder" dan "Hapus" menjadi tombol ikon saja (`dlIconBtn` 28×28, ikon folder dan tempat sampah bergaya Feather yang sama dengan panel lain, lengkap `title` + `aria-label`); kondisi tampil dan perilakunya identik dengan tombol teks sebelumnya. Baris unduhan berjalan tidak berubah sama sekali.

## 33. v0.16.3 — Perbaikan lifecycle dari issue #1

Seluruh paket ini berasal dari review kode pengguna di issue GitHub #1 (Rezartupas), yang klaimnya diverifikasi satu per satu ke kode v0.16.2 sebelum diperbaiki. Analisa solusi lengkap: `~/workspace/your_files/analisa-issue-sodium/analisa-solusi-issue-1-2026-11-30.md`. Perbaikan bug saja, tanpa fitur baru (freeze fitur tetap berlaku).

- **Bug kritis — retry hapus profil vs sesi baru**: thread retry `close_service` (5× tiap 2 detik) bisa menghapus folder profil inkarnasi BARU bila layanan yang sama ditambahkan lagi dalam jendela retry (ID berasal dari slug katalog, jadi terpakai ulang). Perbaikan memakai penghitung generasi per ID (`profile_gen`): `create_service_webview` menaikkan generasi ID sebelum membuat foldernya; retry menangkap generasi saat penutupan dan membatalkan diri sebelum tiap percobaan bila generasi sudah berubah ATAU webview-nya hidup lagi. Cek webview saja (usulan pelapor) tidak cukup karena folder dibuat ulang sebelum webview terdaftar — epoch menutup celah itu.
- **Mutex lifecycle**: `switch_service`, `start_service_hidden`, `split_set_companion`, `close_service`, `close_webview` kini memegang satu `lifecycle: Mutex<()>` yang sama. Badan kelimanya sinkron penuh (tanpa `.await`, terverifikasi), helper internal tidak ikut mengunci, dan tidak ada command lifecycle yang memanggil sesamanya — race cek-lalu-buat (dua switch bersamaan ke layanan yang sama → label ganda → error → welcome palsu; dua switch berbeda → hidup sesaat melebihi batas) tertutup.
- **`start_service_hidden` menegakkan batas**: MRU kini `retain` + `insert(0)` seperti switch (sebelumnya `push` — yang terbaru justru korban evict pertama) dan `evict_over_limit` dipanggil sebelum layout. Memulai kelompok besar atau restore pin saat boot tidak lagi membiarkan semua anggotanya hidup sampai switch berikutnya; pengecualian pin/pane split/unduhan di `evict_down_to` tetap berlaku.
- **`download_forget` dihapus**: command ini tidak lagi dipanggil UI sejak rework v0.16.1 (dead IPC) dan badannya tidak menyelesaikan penundaan popup; menghapusnya bukan perubahan perilaku.
- **`close_service` membersihkan sisa state**: entri ID kini juga dihapus dari map `zoom`, `notif_policy`, `media_policy`, `pinned` — layanan yang ditambah ulang mulai dari default yang sama seperti layanan baru (zoom didorong ulang UI tiap switch, jadi tidak ada yang terlantar). `close_webview` (jalur impor) sengaja tidak diubah.
- **Frontend**: `applyConfigFromRust` tidak lagi menimpa config saat load timeout — race 800 ms yang kalah selagi invoke masih berjalan dicoba sekali lagi (2500 ms, promise yang sama), dan bila tetap tak terjawab ia keluar tanpa menerapkan dan tanpa menjadwalkan simpan; penjaga `rev` tidak berubah. Penangkap error `switchTo` kini bernomor urut: welcome hanya tampil bila percobaan yang gagal masih yang terbaru. "Bersihkan yang selesai" di Panel Unduhan kini hanya menghapus entri `completed` (gagal/batal bertahan, sesuai labelnya). Impor konfigurasi memvalidasi `sodium.maxAlive` terhadap himpunan sah (1/2/3/5/0) dan titik kirim `set_max_alive` memakai `parseInt` berjaga NaN.

Ditunda dari issue yang sama: efisiensi thread debounce (`schedule_gate_check`, `schedule_persist_notifications`) — klaimnya benar tapi murni polesan tanpa bug terlihat; dibiarkan untuk patch berikutnya agar paket ini kecil.

## 34. v0.16.4 — Command lifecycle async: menutup deadlock main thread

Lanjutan issue #1, kali ini dari catatan desain di PR #2 (Rezartupas) — yang sesudah diverifikasi ke sumber Tauri 2 ternyata benar. Command sinkron Tauri berjalan di main thread, sedangkan pembuatan webview mem-proxy ke main thread dan memblokir pemanggilnya sampai selesai. Di v0.16.3, `close_service` dan `close_webview` adalah command sinkron yang memegang `lifecycle: Mutex<()>`; bila salah satunya dipanggil tepat saat command async sedang membuat webview sambil memegang kunci yang sama, main thread menunggu kunci sementara pemegang kunci menunggu main thread — deadlock total (aplikasi beku, harus dimatikan paksa). Jendelanya sempit (harus berbarengan dengan momen pembuatan webview) dan tidak pernah teramati di pemakaian, tapi nyata.

Perbaikan: kedua command itu menjadi `async fn` — badan, urutan operasi, dan kunci lifecycle-nya tidak berubah sama sekali. Dengan ini kelima command lifecycle semuanya async: tidak ada lagi penunggu kunci lifecycle yang berjalan di main thread, sementara serialisasi penuh yang ditutup v0.16.3 tetap utuh. Terverifikasi tidak ada pemanggil Rust langsung ke kedua fungsi ini (hanya registrasi invoke_handler dan invoke dari JS), dan kedua badannya tetap tanpa `.await`, jadi guard tidak pernah menyeberangi titik suspensi — pola yang sama dengan tiga command lifecycle async lain yang sudah lolos CI di v0.16.3. Alasan ini juga dicatat di dokumentasi field `AppState.lifecycle` supaya keputusan async-nya tidak "disederhanakan" kembali di masa depan.

## 35. v0.16.5 — Sisa PR #2 diambil: debounce pekerja-tunggal, tes guard, Cargo.lock

Menutup lingkaran issue #1 / PR #2 (Rezartupas). Tiga sisa PR yang belum ada di main diambil sebagai patch (poles internal, bukan fitur — tetap di dalam freeze): (1) `schedule_gate_check` dan `schedule_persist_notifications` kini memakai pola satu pekerja — AtomicBool `gate_check_worker`/`notif_save_worker` menjamin hanya satu thread debounce yang hidup pada satu waktu; event hanya menaikkan penghitung generasi, pekerja menunggu generasi diam dua sampel (150/400 ms) sebelum bekerja, dan flag dikembalikan sebelum pekerjaan dijalankan supaya tidak macet bila pekerjaannya panik. Ini menggantikan pola spawn-thread-per-event (ledakan event move saat jendela diseret antar-monitor; ledakan notifikasi grup). Konsekuensi yang disadari: cek gate efektif ±300 ms dan persist notifikasi ±800 ms sesudah event terakhir. (2) Tes unit `valid_id`/`valid_url` — guard path-traversal folder profil dan guard skema webview — memperluas modul tes yang sudah ada; tesnya baru akan berjalan di CI bila langkah `cargo test` ditambahkan nanti. (3) `src-tauri/Cargo.lock` mulai terlacak (diambil dari PR #2, entri versi root diselaraskan ke 0.16.5; mengunci tauri 2.13.0, sama dengan resolusi build CI terakhir) supaya build bisa direproduksi persis. Perubahan workflow CI dari PR yang sama (npm ci + cache + cargo test) belum diambil — file workflow tidak bisa lewat jalur push API, menyusul lewat web. PR #2 ditutup dengan komentar terima kasih sesudah rilis ini terbit: sebagian besar isinya sudah teratasi lebih dulu oleh v0.16.3/v0.16.4.

## 36. v0.16.6 — ID layanan unik anti-duplikat + penyembuhan config

Perbaikan bug dari laporan pengguna (diteruskan Agung 3 Des 2026): sebuah layanan tidak bisa di-rename sesudah drag reposisi, ditelusuri ke **ID layanan yang duplikat**. Analisa mendalam: `~/workspace/your_files/analisa-issue-sodium/analisa-id-layanan-duplikat-2026-12-03.md`. Patch murni `ui/main.js`, tanpa perubahan Rust (freeze fitur tetap berlaku).

- **Akar bug — penomoran dari nama**: instance katalog ke-2+ menerima ID dari nomor nama terkecil yang bebas (`whatsapp-2` untuk "WhatsApp 2"). Bila "WhatsApp 2" di-rename ke nama lain lalu WhatsApp ditambah lagi, nomor nama itu bebas lagi sehingga ID `whatsapp-2` diterbitkan kedua kalinya. Dua layanan ber-ID sama merusak semua operasi berkunci ID: rename/simpan edit selalu mengenai kembar pertama (`find` by ID), hapus menghapus kedua-duanya (`filter` by ID), klik notifikasi membuka layanan yang salah, dan keduanya berbagi satu folder profil `profiles/<id>` plus satu label webview `service-<id>` — sesi login tercampur, lawan dari janji desain "logins never mix". Pintu masuk lain: impor config memvalidasi format ID tapi tidak memeriksa duplikat, dan ID custom/duplikat yang berbasis `Date.now()` bisa bertabrakan pada milidetik yang sama.
- **Skema ID baru**: satu-satunya pintu pembuatan ID kini `mintServiceId(stem, taken)` — stem terbaca + suffix 6 char base36 dari `crypto.getRandomValues`, di-loop (maks 100×) sampai tidak ada di himpunan ID terlarang dan panjang ≤ 64, jadi selalu lolos `valid_id` Rust (`[a-z0-9-]`, ≤ 64). Instance katalog ke-2+ ber-ID `whatsapp-<acak6>` — **penomoran nama tidak berubah** ("WhatsApp 2/3/…" tetap), yang diganti hanya ID-nya. Layanan custom: `slugPrefix(name)` (slug aman maks 48 char, fallback `layanan` untuk nama tanpa huruf/digit) + suffix acak, menggantikan timestamp. Duplikat layanan: ID sumber (dipotong 55 char) + `-d` + suffix acak, menggantikan `-d<timestamp>`. **Instance pertama katalog tidak berubah sama sekali** — tetap `whatsapp` polos, jadi config dan folder profil pengguna lama utuh; ID sehat yang sudah ada tidak pernah dimigrasi paksa.
- **Penyembuhan (heal) diam-diam**: `healDuplicateIds(list)` berjalan di tiga titik muat — sesudah `store.load()` awal, di `applyConfigFromRust`, dan di `applyImport` sesudah reload — plus di dalam `validateImport` untuk duplikat di dalam berkas impor itu sendiri (diperbaiki, bukan ditolak, sejalan gaya coercion fungsi itu). Kemunculan pertama mempertahankan ID beserta folder profil dan semua kunci turunannya (pin, zoom, mode notif/media, riwayat notifikasi); kemunculan berikutnya menerima ID hasil mint dan **folder profilnya mulai kosong** (login ulang satu kali — folder bersama sengaja tidak disalin, karena menggandakan sesi yang sama hanya boleh lewat fitur Duplikat). Hasil heal langsung disimpan supaya config.json ikut bersih; heal berjalan sebelum webview apa pun dibuat. Tanpa toast/UI baru — instance yang disembuhkan memang sudah rusak, dan tidak ada data sehat yang hilang.
- **Catatan sinkron beta**: fungsi-fungsi ini juga ada di `main.js` branch beta yang sudah divergen (agent) — saat beta menyerap basis ini, port heal + mint-nya, jangan timpa buta (titik awas yang sama seperti fungsi berkas lintas platform di porting Fase 0).

## 37. v0.16.7 — Fokus keyboard command palette: shortcut memindahkan fokus OS ke webview UI

Perbaikan bug dari laporan pengguna di Threads (diteruskan Agung 3 Des 2026): pindah layanan pakai mouse terasa lambat, dan palette Alt+Space "tidak bisa memilih pakai keyboard". Patch JS + Rust kecil, tanpa fitur baru (freeze fitur tetap berlaku).

- **Gejala**: Alt+Space membuka command palette, tapi tombol panah/Enter/huruf aksi tetap masuk ke halaman layanan (mis. kolom chat WhatsApp) — pengguna terpaksa mengklik palette dulu sebelum keyboard bekerja.
- **Akar masalah**: dukungan keyboard palette sebenarnya **sudah lengkap sejak v0.16.0** — handler `keydown` di `quickSearch` memindah `quickSel` dengan ArrowUp/Down, Enter memanggil `activateQuick`, huruf aksi cepat bekerja saat query kosong, dan `openQuickSwitch` memanggil `quickSearch.focus()`. Yang hilang adalah fokus keyboard tingkat OS: handler global shortcut di Rust (plugin `tauri_plugin_global_shortcut`) untuk Alt+Space / Ctrl+, / Alt+Shift+L hanya memanggil `app.emit_to(UI_LABEL, ...)` — event-nya sampai ke halaman UI, tapi kontrol WebView2 layanan yang sedang aktif tetap memegang fokus keyboard, dan `focus()` DOM tidak bisa merebut fokus OS antar-kontrol webview. Pola yang benar sudah ada di arah sebaliknya: `switch_service` memanggil `wv.set_focus()` pada webview layanan tujuan.
- **Perbaikan masuk (Rust)**: ketiga cabang handler itu kini memanggil `app.get_webview(UI_LABEL)` + `wv.set_focus()` **sebelum** `emit_to` — Alt+Space ("quick-switch"), Ctrl+, ("shortcut-settings"), Alt+Shift+L ("lock-app"; fokus UI juga syarat layar kunci menerima ketikan PIN). Cabang `shortcut_index` (Ctrl+1..9) **tidak diubah**: jalur `switchTo` sudah memfokuskan layanan tujuan.
- **Perbaikan pulang (JS + Rust)**: menutup palette tanpa memilih (Escape / klik luar) kini mengembalikan fokus ke layanan aktif lewat command baru `focus_active_service` — membaca label dari `state.active` lalu `set_focus`, no-op sukses bila tidak ada layanan aktif. Di JS, pengembalian ini hanya dikaitkan di dua titik tutup-tanpa-memilih (handler Escape global dan handler klik luar, keduanya dikondisikan `open === quickPanel`) lewat helper `dismissQuickSwitch`, yang juga membatalkan diri bila panel lain mengambil alih selama exit beat. Jalur memilih (Enter → `activateQuick` → `switchTo`, huruf aksi, perintah palette) tidak disentuh: mereka menutup palette sendiri dan switch yang dijalankan memfokuskan layanan tujuan. Panel lain (Pengaturan, Edit, dll.) tidak berubah perilakunya.
- **Catatan sinkron beta**: handler shortcut dan `focus_active_service` ada di `lib.rs` beta yang sudah divergen, dan titik tutup palette ada di `main.js` beta — port ketiga kaitannya saat beta menyerap basis ini, jangan timpa buta.

## 38. Gerbang rilis Beta agent (DIKUNCI 3 Des 2026 — DIGANTIKAN pembekuan total 5 Des, lihat catatan)

- **DITIMPA oleh keputusan Agung 5 Des 2026 06:28 (PEMBEKUAN TOTAL BETA AI)**: prerelease `v0.17.0-beta.1` + tag DIHAPUS dari GitHub, branch `beta` DIHAPUS dari repo publik (PR #5 otomatis Closed oleh GitHub; PR #4 tak disentuh). Arsip lengkap di luar repo: `~/workspace/sodium-beta-archive-2026-12-05/` (bundle branch beta HEAD `b74e170b` + bundle all-refs + installer beta.1). Butir gerbang 1–10 di bawah tetap berlaku BILA Beta dihidupkan lagi — bukan daftar kerja yang masih terbuka, karena tidak ada lagi branch beta yang bisa dirilis.
- **Keputusan Agung (3 Des 19:50)** — riwayat, sudah digantikan keputusan di atas: rilis `v0.17.0-beta.1` (panel Gemini) DIBIARKAN terbit — takedown ditolak karena beta.1 tidak memuat kode agent sama sekali; yang belum layak rilis adalah kode agent di branch `beta`, dan kode itu belum pernah dirilis. Risiko ditahan di gerbang, bukan di takedown.
- **Aturan kunci**: TIDAK ADA rilis Beta berisi agent (installer/prerelease apa pun dari branch `beta`) sebelum SEMUA butir di bawah terverifikasi beres DI KODE oleh Vega. Klaim selesai tanpa bukti baris tidak membuka gerbang.
- **Butir gerbang** (8 syarat asal dari komentar PR #3 2 Des + 2 temuan Tinggi audit 3 Des):
  1. Jalur Telegram menghormati Kunci PIN (`app_locked` dicek poller perintah, bukan hanya poller order).
  2. Tool `write_file` berpagar konfirmasi.
  3. Tool `remember`/`forget_memory`: pagar konfirmasi + provenance + UI lihat/hapus memori.
  4. Emoji keluar dari UI beta.
  5. Cargo.lock branch beta diregenerasi & di-commit.
  6. Keputusan bundle DLL ONNX Runtime + memori semantik default-off untuk rilis pertama.
  7. `detect_csv_delim` mengenal `;`.
  8. Default poller order agent tidak menyala diam-diam (atau dinyatakan eksplisit ke pengguna).
  9. **[B1, audit 3 Des]** Impor config tidak bisa menyetel kunci `sodium.agent.*` / kunci skrip — validasi impor menutup semua kunci, bukan cuma daftar layanan (akar sama dengan temuan main M1).
  10. **[B2, audit 3 Des]** Perbandingan versi updater di kode beta memakai tag lengkap termasuk sufiks prerelease (beta.2 wajib terdeteksi dari beta.1).
- **Bukti status terakhir**: audit penuh 3 Des 2026 (`~/workspace/your_files/analisa-issue-sodium/audit-sodium-2026-12-03.md`) — butir 1–8 belum/sebagian, migrasi DPAPI terpenuhi (di luar daftar ini karena sudah beres sejak revisi keamanan 1 Des).
- **Wilayah**: perbaikan butir 1–8 wilayah Thecaracter (penanggung jawab AI); B1/B2 menunggu keputusan Agung siapa yang mengerjakan. Vega tidak merilis Beta agent atas inisiatif sendiri dalam keadaan apa pun.

## 39. v0.16.8 — Skrip adblock keluar dari impor/ekspor (M1) + poles token/press-hover (A1 langkah 1)

- **Jenis**: patch (perbaikan bug + poles, bukan fitur baru). Freeze fitur main tetap berlaku.
- **M1 (temuan audit 3 Des, Rendah, BENAR)**: `exportConfig` dan `applyImport` menyalin semua 23 kunci `CFG_KEYS`, termasuk `sodium.ytAdblockScript` — skrip yang disuntikkan ke webview YouTube. Berkas impor rekayasa bisa menimpa skrip itu secara senyap. Perbaikan: konstanta `IMPORT_EXPORT_EXCLUDE` berisi `sodium.ytAdblockScript`, dipakai di `exportConfig` (`ui/main.js`) dan `applyImport` — kunci dilewati di kedua arah. Di `applyImport`, melewati kunci berarti skrip lokal tidak disetel DAN tidak dihapus (loop itu menghapus kunci yang tidak dibawa berkas). Kunci tetap di `CFG_KEYS` supaya cermin config.json tetap mencadangkannya; `sodium.ytAdblockInfo` (metadata versi, inert) tidak disentuh; dialog konfirmasi impor tidak diubah.
- **A1 langkah 1 (dokumen visi UI, 5 Des)**: hanya `ui/style.css`. (a) Komentar peran di blok `:root` — permukaan (bg/chrome/panel/raised), state layer (hover = satu langkah naik dari permukaan diam; pressed = satu langkah turun), outline, teks, aksen, bahaya, elevasi, gerak, geometri — nilai token tidak berubah, nol perubahan visual. (b) Sepuluh kontrol yang punya hover tapi tanpa umpan balik tekan kini memakai pola yang sudah ada (`scale(.98)` saat `:active` + transisi transform): `.dlActBtn`, `.dlIconBtn`, `.popItem`, `.qRow`, `.glyphBtn`, `.iconModes button`, `.permSeg button`, `.mgAddGroup`, `.setNavItem`, `.inboxRow.clickable`. (c) `--hover`/`--pressed` diformalkan sebagai satu-satunya semantik overlay — audit menemukan semua warna hover sudah memakai token (tidak ada warna hover duplikat di luar token). Sengaja tidak diubah: tautan teks (`.dlNameLink`, `.lockLink`), kontrol seret (`.mgGrip`, `#splitDivider`), dan kontrol nonaktif. Observasi yang dilaporkan, bukan diubah: `.swatch` dan `.imgRow button` adalah kontrol yang bisa ditekan tanpa hover maupun umpan balik tekan; border dashed `#3a3d46` (di `#addBtn` dan `.mgAddGroup`) adalah satu-satunya warna literal duplikat di luar token — bukan warna hover, dan tidak ditambah token baru untuknya.
- **Versi**: `0.16.8` di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, dan entri paket `sodium` di `src-tauri/Cargo.lock`.
- **Catatan rilis (rencana)**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji. Cabang uji paralel `test/v0.16.8-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini untuk instalasi berdampingan.
- **Verifikasi**: `node --check ui/main.js` lolos; audit `sodium_web_guidelines` + `sodium_motion_design` atas CSS yang disentuh (lihat laporan build v0.16.8). Uji M1 dan cek visual tetap di tangan Agung di laptopnya.

## 40. v0.16.9 — Pemulihan dua perbaikan pagi v0.16.8 + poles siang dipertahankan

- **Jenis**: patch pemulihan (bukan fitur baru). Freeze fitur main tetap berlaku.
- **Insiden (5 Des 2026 siang)**: push `8faa3761` dari tree lokal yang masih 0.16.7 menimpa dua perbaikan pagi di `main` — file `ui/main.js` dan `ui/style.css` ditulis penuh dari tree basi. Yang hilang: kunci seleksi teks UI (`e689eaf11`) dan M1 kuat (`52d04759c`). Rilis publik v0.16.8 pagi (`e603599`, jam 07:35) TIDAK tersentuh — tag dan instalernya sudah terbit dengan kode yang benar. Pelajaran yang dicatat: snapshot push wajib cek HEAD `main` dulu sebelum push apa pun.
- **Yang dipulihkan (persis patch pagi)**:
  - Kunci seleksi teks: blok komentar + `body{-webkit-user-select:none;user-select:none}`, `input,textarea,select,[contenteditable]{-webkit-user-select:text;user-select:text}`, `img,.svcImg{-webkit-user-drag:none}` di `ui/style.css` sesudah `*{box-sizing:border-box}`.
  - M1 kuat: `sodium.ytAdblockScript` keluar dari `CFG_KEYS` lengkap dengan blok komentar M1 di atasnya — skrip tidak ikut impor, ekspor, maupun cermin `config.json`; skrip hidup hanya di localStorage dan diperbarui dari repo oleh `checkYtAdblock()`; switch on/off + metadata Info tetap di `CFG_KEYS`. Komentar sekitar `ADBLOCK_BUNDLED_VERSION` diperbarui, dan `validateImport` membuang kunci skrip dari snapshot (`delete snap.data["sodium.ytAdblockScript"]`).
  - Sisa M1 lemah siang DIHAPUS: konstanta `IMPORT_EXPORT_EXCLUDE` dan kedua pemakaiannya di `exportConfig`/`applyImport` — kunci sudah tidak ada di `CFG_KEYS`, jadi Set itu kode mati; tidak dipertahankan sebagai defense-in-depth.
- **Poles siang dipertahankan**: komentar peran di blok `:root` dan umpan balik tekan `scale(.98)` untuk 10 kontrol (`.dlActBtn`, `.dlIconBtn`, `.popItem`, `.qRow`, `.glyphBtn`, `.iconModes button`, `.permSeg button`, `.mgAddGroup`, `.setNavItem`, `.inboxRow.clickable`).
- **Versi**: naik ke `0.16.9` karena tag `0.16.8` sudah terpakai rilis pagi — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. §39 di atas tetap apa adanya sebagai riwayat; uraian M1 di §39 (versi lemah) digantikan versi kuat di §40 ini.
- **Cabang uji paralel baru**: `test/v0.16.9-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini. Cabang lama `test/v0.16.8-parallel` dibiarkan — sudah basi, jangan dipakai.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; audit `sodium_web_guidelines` + `sodium_motion_design` atas CSS yang disentuh; grep memastikan skrip adblock tidak ada di `CFG_KEYS`, `user-select:none` ada di `body`, `IMPORT_EXPORT_EXCLUDE` sudah tidak ada, dan versi `0.16.9` di keempat file.

## 41. v0.16.10 — Umpan balik tekan sidebar/topbar + swatch/tombol gambar + token border dashed

- **Jenis**: patch poles (bukan fitur baru). Freeze fitur main tetap berlaku.
- **Temuan tes Agung (Dev 0.16.9, 5 Des 2026)**: semua hasil tes oke kecuali umpan balik tekan di sidebar/topbar tidak kelihatan. Akar masalah: aturan `scale(.98)` saat `:active` sudah ada untuk keenam kontrol itu, tapi di tombol kotak 30–48px pengecilan itu kurang dari 1px — mata tidak bisa melihatnya. Di baris lebar (quick switch, inbox, navigasi Pengaturan) 2% yang sama terlihat jelas, makanya kontrol lain terasa oke.
- **Perbaikan tekan sidebar/topbar**: keenam kontrol — `.svc`, `#addBtn`, `#settingsBtn`, `.toolBtn`, `.zoomCtl button`, `.linkBtns button` — kini juga menggelap ke `var(--pressed)` saat `:active`, pola yang sama dengan `.btnGhost:active` yang sudah ada. `scale(.98)` dipertahankan; transisi `background-color` sudah tercakup aturan transisi gabungan.
- **`.swatch` + `.imgRow button` (temuan audit §39, baru dikerjakan sekarang)**: `.swatch` mendapat `:hover` berupa `border-color:var(--muted)` — bukan latar, karena warnanya dipasang sebagai inline style oleh `paintSwatches()` dan inline style mengalahkan aturan `:hover` latar apa pun di stylesheet (aturan latar akan jadi no-op) — plus `scale(.98)` saat `:active` lewat aturan tekan gabungan. `.imgRow button` mendapat `scale(.98)` saat `:active` lewat aturan yang sama; TIDAK ada aturan `:hover` generik untuknya dengan sengaja — dua tombol nyatanya memakai `.btnGhost`/`.btnDanger` yang sudah punya hover sendiri, dan aturan generik akan mengalahkan `.btnDanger:hover` (spesifisitas lebih tinggi) sehingga menghilangkan cucian merah tombol Hapus gambar.
- **Token border dashed**: satu-satunya warna literal duplikat di luar token, `#3a3d46` di border dashed `#addBtn` dan `.mgAddGroup`, kini menjadi token baru `--border-dash:#3a3d46` di `:root` (bagian outline). Nilai warna sama persis — visual tetap identik.
- **Versi**: naik ke `0.16.10` karena Dev 0.16.9 sudah di tangan Agung — build baru harus beda nomor supaya hasil tes tidak tertukar — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.16.10-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, plus satu perbaikan khusus Dev di branch itu saja: teks bantuan di `ui/index.html` yang menyebut jalur `%APPDATA%\id.sodium.desktop` diganti menjadi `%APPDATA%\id.sodium.dev` (di main teks itu benar dan tidak diubah). Cabang lama `test/v0.16.8-parallel` dan `test/v0.16.9-parallel` dibiarkan — penghapusan diurus terpisah.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos (JS tidak diubah); audit `sodium_web_guidelines` + `sodium_motion_design` atas CSS yang disentuh; grep memastikan keenam pemilih punya `:active` latar, `.swatch` dan `.imgRow button` punya umpan balik tekan, tidak ada lagi literal `#3a3d46` di luar definisi token, dan versi `0.16.10` di keempat file.
- **Observasi, bukan diubah**: `#addBtn` belum punya aturan `:hover` (tidak ada di brief batch ini) — satu baris bila diputuskan menyusul.

## 42. v0.16.11 — Grup collapsible di Pengaturan (fix perapian UI)

- **Jenis**: fix perapian UI menurut definisi Agung 5 Des 2026 (UI yang ribet itu masalah; fitur = nambah fungsi). Freeze fitur main tetap berlaku.
- **Koreksi gambaran sebelumnya**: penjelasan awal ("Pengaturan itu satu halaman panjang, 6 seksi kebuka sekaligus") salah — dicek ke kode, panel Pengaturan sebenarnya tab di kiri (`.settingsNav`, 6 tombol `.setNavItem`) + satu seksi tampil sekali (`.setSection`, `role=tabpanel`). Yang dilipat adalah 6 blok `.setGroup` DI DALAM seksi, bukan seksinya.
- **Yang dilipat (6 grup di 3 seksi)**: Umum — Hidup bareng, Zoom bawaan, Mode Senyap; Keamanan — Kunci Aplikasi; Data & Tentang — Pembaruan, Konfigurasi. Layanan, Tampilan, dan Adblock tidak punya grup dan tidak disentuh; navigasi tab tidak diubah.
- **Perilaku**: tiap header grup menjadi `<button type="button" class="setLabel setGroupHead">` sungguhan (`aria-expanded` + `aria-controls` ke `sgBody-<grup>`), isi grup dibungkus `.setGroupBody > .setGroupInner`. Bawaan: semua terbuka. Status lipat disimpan per grup di kunci localStorage baru `sodium.setCollapsed` — di luar `CFG_KEYS` dengan sengaja (status tampilan UI, bukan konfigurasi, supaya tidak ikut impor/ekspor config); diterapkan saat panel dibuka lewat `paintSettings()`. Segitiga CSS dari border (tanpa emoji): menunjuk kanan saat terlipat, bawah saat terbuka (rotasi 90°). Animasi grid-rows 0fr→1fr, 180 ms (`var(--ease-out)`); `prefers-reduced-motion` langsung tanpa animasi. Grup yang terlipat juga `visibility:hidden` (berpindah di akhir transisi) supaya kontrol di dalamnya tidak bisa difokus keyboard atau dibaca assistive tech saat tidak terlihat. Header juga mendapat umpan balik hover/active (`var(--hover)`/`var(--pressed)`) mengikuti pola kontrol lain; margin negatif sengaja tidak dipakai supaya header tidak meluber keluar `.setScroll` dan memunculkan scrollbar horizontal.
- **Tidak ada perubahan Rust**; tidak ada logika pengaturan yang diubah — hanya pembungkus tampilannya.
- **Versi**: naik ke `0.16.11` karena Dev 0.16.10 sudah dibangun/dites — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.16.11-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, plus satu perbaikan khusus Dev di branch itu saja: teks bantuan di `ui/index.html` yang menyebut jalur `%APPDATA%\id.sodium.desktop` diganti menjadi `%APPDATA%\id.sodium.dev` (di main teks itu benar dan tidak diubah). Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; audit `sodium_web_guidelines` + `sodium_motion_design` atas CSS/JS yang disentuh; grep memastikan 6 header berupa `<button>` dengan `aria-expanded`, kunci `sodium.setCollapsed` ada dan tidak ada di `CFG_KEYS`, dan versi `0.16.11` di keempat file. Uji lipat/buka, ingatan status, dan keyboard tetap di tangan Agung di laptopnya.

## 43. v0.16.12 — Akordeon Pengaturan + minimalisme teks + tombol kunci sidebar + pemicu kunci + 9 butir motion (gabungan)

- **Jenis**: fix perapian UI + perbaikan motion (bukan fitur baru). Freeze fitur main tetap berlaku. Dua rencana dilipat jadi satu update atas keputusan Agung 5 Des 21:10: rencana v0.16.12 (`~/workspace/your_files/analisa-issue-sodium/rencana-v0.16.12-2026-12-05.md`) dan rencana temuan audit skill (`rencana-motion/rencana-perbaikan-temuan-audit-2026-12-05.md`, 9 butir, termasuk rencana 001 dlIndet).
- **Akordeon (jawaban Agung poin 1–2)**: grup collapsible 0.16.11 menjadi akordeon PER SEKSI — membuka satu grup menutup grup lain di seksi yang sama (Umum 3, Data 2; Keamanan 1 grup tidak berubah). Bawaan: semua TERTUTUP pada jalan pertama; status diingat per grup di kunci `sodium.setCollapsed` yang sudah ada — semantik penyimpanan berubah dari "entri = terlipat" menjadi "hanya entri `false` eksplisit = terbuka", supaya bawaan tertutup dan ingatan status tetap jalan bersamaan; entri `true` lama (grup yang dilipat di 0.16.11) tetap berarti terlipat. `paintSetGroups()` dan handler klik diperbarui; `aria-expanded` tetap sinkron; animasi grid-rows 180 ms + gate reduced-motion tidak berubah; markup statis keenam grup kini `data-open="false"` + `aria-expanded="false"`.
- **Minimalisme teks (jawaban Agung poin 3=A, 4=A, 5=A)**: DIHAPUS total — teks Hidup bareng (`.setHelp`) dan teks Pembaruan (`.setHelp`). DIPERSINGKAT dengan kalimat baru persis seperti rencana — Zoom bawaan (tinggal kalimat override zoom per layanan), Konfigurasi (tinggal catatan sesi login tidak ikut ekspor), Mode Senyap `.muted` (tinggal catatan WhatsApp), Kunci Aplikasi `.muted` (tinggal peringatan bukan-enkripsi + PIN tidak pernah disimpan; prosedur reset DIHAPUS dari sini, tinggal di teks Lupa PIN), Adblock `.muted` (tinggal tidak-100% + berlaku untuk layanan yang dibuka setelah ini). TETAP tidak disentuh: peringatan turunkan batas, status Mode Senyap (`muteStatus`), catatan Hello (`lockHelloNote`), teks Lupa PIN, merek dagang, footer "Semua perubahan tersimpan otomatis".
- **Tombol kunci sidebar (jawaban Agung poin 7=B)**: tombol 44 px `#lockBtn` di atas `#settingsBtn`, ikon gembok SVG (tanpa emoji), pola visual tombol Pengaturan termasuk `:hover`, `scale(.98)` + latar `var(--pressed)` saat `:active` (masuk ke tiga aturan gabungan). Selalu terlihat (pola sembunyikan-ala-Telegram ditolak). Klik: PIN sudah diatur → `lockApp()`; PIN belum diatur → buka Pengaturan di seksi Keamanan + buka formulir atur PIN (`openLockForm("setup")`). Tooltip dinamis, diperbarui di `paintLockSettings()`: "Kunci aplikasi" bila PIN sudah diatur, "Atur kunci aplikasi" bila belum.
- **Pemicu kunci (jawaban Agung poin 6)**: baris baru "Kunci aktif" di grup Kunci Aplikasi, dua pilihan — "Saat aplikasi dibuka lagi" dan "Setelah tidak aktif". Kunci baru `sodium.lockTrigger` (`"startup"` | `"idle"`, bawaan `"startup"`) di `CFG_KEYS`. `initLockGate()` hanya mengunci saat dibuka bila modenya `"startup"` (perilaku sejak v0.15.0 dipertahankan); `pushLockIdle()` hanya meneruskan menit idle bila modenya `"idle"`, dan meneruskan 0 (mati) bila modenya `"startup"` supaya pengamat idle yang sempat aktif berhenti. CATATAN KEAMANAN: mode "Setelah tidak aktif" berarti aplikasi terbuka TANPA kunci sesudah dimulai ulang, sampai batas idle tercapai — itu konsekuensi pilihan ini, dan alasan bawaan tetap `"startup"`. Tidak ada perubahan Rust (`set_lock_idle` sudah ada).
- **Motion/break (9 butir, dari rencana-motion)**:
  1. `.dlBarFill.indet`: keyframe `dlIndet` dari `margin-left: 0→60%` menjadi `transform: translateX(0)→translateX(150%)` (rencana 001; durasi 1.1 dtk + `ease-in-out` dipertahankan; grep memastikan hanya 2 baris ini memakai `dlIndet`).
  2. Command palette: aturan khusus `#quickPanel:not([hidden]){animation:none}` + `#quickPanel.closing{animation:none}` — `.picker` lain (9 panel) tidak disentuh, keyframe `panelIn`/`pickerOut` tetap ada.
  3. Toast: keyframe `toastIn`/`toastOut` diganti transisi (CSS saja; `showToast` tidak berubah; timeout 100 ms cocok dengan `transition-duration:.1s` pada `.closing`); keyframe dihapus.
  4. Nama layanan panjang: `nm.title = s.name;` (tooltip bawaan browser).
  5. Nama RTL: `nm.dir = "auto";` (blok yang sama dengan butir 4; atribut HTML, bukan CSS).
  6. `.popMenu`: fallback `transform-origin:top center` di aturan dasar. Dicek saat membangun: dlMenu TIDAK menempel ke kanan — ia tidak punya aturan posisi sendiri dan mendarat di posisi statis ujung-kiri `.drawerHead` (berbeda dengan `#inboxMenu` yang eksplisit `right:8px` + `top right`), jadi `top center` yang benar, bukan `top right`. Inline `transformOrigin` JS pada tiga menu lain menang atas fallback ini.
  7. `prefers-reduced-motion`: kill-all (`animation:none!important;transition:none!important`) diganti duration-clamp (`.01ms`, iteration 1) — keadaan akhir tetap tercapai, loop `dlIndet` berhenti bersih. Blok spesifik akordeon dan goyangan PIN dibiarkan.
  8. `.dlBarFill` biasa: `transition:width` → `transform-origin:left;transition:transform`, JS `fill.style.width = pct%` → `fill.style.transform = "scaleX(pct/100)"` (2 tempat). Prioritas terendah; ikut dibangun karena tidak menghambat.
  9. `.lockCard`: tambah `overscroll-behavior:contain` (dampak nil — body `overflow:hidden`; 10 dari 10 permukaan scroll kini patuh).
- **Tidak dibangun (tindak lanjut)**: nama layanan di baris quick palette (`qRow`, belum diuji); fade opacity sungguhan di bawah reduced-motion (butuh konversi tiap entrance keyframe, bukan butir 7).
- **Versi**: naik ke `0.16.12` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.16.12-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, plus satu perbaikan khusus Dev di branch itu saja: teks bantuan di `ui/index.html` yang menyebut jalur `%APPDATA%\\id.sodium.desktop` diganti menjadi `%APPDATA%\\id.sodium.dev` (di main teks itu benar dan tidak diubah). Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; grep memastikan `toastIn`/`toastOut` sudah tidak ada, `margin-left` tidak lagi di `dlIndet`, `fill.style.width` sudah tidak ada, `sodium.lockTrigger` ada di `CFG_KEYS`, 6 grup `data-open="false"`, dan versi `0.16.12` di keempat file. Uji akordeon, teks, tombol kunci, pemicu kunci, dan motion tetap di tangan Agung di laptopnya.

## 44. v0.16.13 — Bahasa visual mockup di panel Pengaturan

- **Jenis**: patch perapian UI (bukan fitur baru). Freeze fitur main tetap berlaku. Dasar: mockup Pengaturan revisi (Gemini 4 Hydrogen, 5 Des 23:24) + analisa penyesuaian (`~/workspace/your_files/analisa-issue-sodium/analisa-penyesuaian-mockup-pengaturan-2026-12-05.md`) + rencana v0.16.13 (`~/workspace/your_files/analisa-issue-sodium/rencana-v0.16.13-2026-12-05.md`).
- **Keputusan terkunci (Agung, 5 Des 23:31, semua ikut rekomendasi Vega)**: K1 checkbox native dipertahankan (saklar kustom mockup tidak dipakai); K2 akordeon independen dipertahankan (satu-terbuka mockup tidak dipakai); K3 satu tombol primer per panel (primer hanya Tambah layanan dan Simpan PIN); K4 nav dengan ikon SVG dipertahankan; K5 blok merek "Sodium / Pengaturan" di sidebar tidak dipakai.
- **Prinsip**: hanya HTML dan CSS panel Pengaturan yang berubah. `ui/main.js` tidak berubah. Semua `id` asli dipertahankan. Token asli dipakai, tanpa token baru. Baris Layanan dan dialog tambah/edit dipertahankan penuh. Dialog edit layanan tidak ikut dirapikan.
- **HTML (`ui/index.html`)**: Tampilan — dua baris `.mgSettings` dibungkus `div.setCard` baru. Adblock — seluruh isi seksi dibungkus `div.setCard`; baris "Versi skrip" dan "Terakhir dicek" menjadi `div.setRow` dengan `span` label + `strong` nilai (`id` tetap `adblockVersion`, `adblockChecked`); tombol Periksa update tetap `btnGhost`. Mode Senyap — `#muteStatus` dari `p.setHelp` menjadi `p.statusPill` (isi dan perilaku tidak berubah). Keamanan — `#lockPinForm` mendapat kelas `pinFormBox` (struktur dalam tidak berubah). Data, Layanan, header, footer, nav: tidak ada perubahan.
- **CSS (`ui/style.css`)**: `.setSection` padding `14px 2px 0 16px` → `20px 8px 0 20px`; `.setSection h3` 15px → 16px (bobot tetap 600); `.setGroupHead` padding `2px 6px` → `10px 12px`, font-size 14px (chevron segitiga dipertahankan); `.setRow` gap 10px → 16px. Aturan baru: `.setCard` (latar `var(--chrome)`, border `var(--border-strong)`, radius 10px, padding 14px 18px 16px, kolom flex gap 14px; pemisah `.mgSetItem + .mgSetItem` dan `.setRow + .setRow` dengan border atas `var(--border)`), `.statusPill` (pil 12px/600, padding 3px 10px, radius 99px, latar `var(--raised)`, border `var(--border-strong)`), `.pinFormBox` (latar `var(--raised)`, border `var(--border-strong)`, radius 10px, padding 12px), `.setSection .mgSetItem{font-size:13px}` (dibatasi ke dalam panel supaya dialog edit tidak ikut berubah).
- **Catatan**: `#lockPinForm` sebelumnya tidak punya aturan di `style.css`, jadi `.pinFormBox` ditambah baru tanpa duplikasi. Aturan `.adblockMeta` lama (baris 412-414, `space-between`) tidak lagi terpakai karena pembungkusnya dihapus mengikuti rencana §3.2 — baris meta kini `div.setRow` (label dan nilai berdampingan, bukan tersebar kiri-kanan seperti mockup dan seperti 0.16.12). Bila Agung mau nilai di kanan seperti mockup, tambahkan satu aturan (mis. `.setCard .setRow{justify-content:space-between}` atau kembalikan pembungkus meta). Angka padding akhir tetap perlu cek visual di HD 1366x768.
- **Perbaikan lanjutan (5 Des, sebelum build Dev)**: baris meta Adblock kini label-kiri/nilai-kanan seperti mockup — aturan baru `.setCard .setRow{justify-content:space-between}` (hanya kena dua baris meta Adblock; di kartu Tampilan tidak ada `.setRow`) — dan 3 baris aturan mati `.adblockMeta` dihapus. Versi tetap 0.16.13, `main.js` dan Rust tidak disentuh.
- **Versi**: naik ke `0.16.13` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.16.13-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan satu-satunya perbedaan judul Dev di `lib.rs` seperti pola 0.16.9-0.16.12. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; grep memastikan `setCard`/`statusPill`/`pinFormBox` ada, `adblockMeta` tidak lagi dipakai di HTML, versi `0.16.13` di keempat file, dan `main.js` tidak berubah. Uji panel (10 butir rencana §6) tetap di tangan Agung di laptopnya.

## 45. v0.16.14 — Saklar ala mockup di panel Pengaturan

- **Jenis**: patch perapian UI (bukan fitur baru). Freeze fitur main tetap berlaku. Dasar: mockup Pengaturan revisi (Gemini 4 Hydrogen, 5 Des 23:24) + rencana v0.16.14 (`~/workspace/your_files/analisa-issue-sodium/rencana-v0.16.14-2026-12-06.md`).
- **Koreksi K1 (Agung, 6 Des 01:02)**: Agung suka UI pakai saklar seperti yang dibuat Gemini, disesuaikan dengan fitur Sodium. Koreksi ini menggantikan K1 dari 5 Des 23:31 (checkbox dipertahankan). Keputusan K2-K5 tetap berlaku: akordeon independen, satu tombol primer, nav berikon, tanpa blok merek.
- **Prinsip**: checkbox native dipertahankan di balik visual saklar, jadi wiring `.checked` di `main.js` tidak berubah dan keyboard (Tab/Spasi) serta aria tetap jalan. Hanya HTML dan CSS panel Pengaturan yang berubah. Token asli dipakai, tanpa token baru.
- **HTML (`ui/index.html`)**: tambah `<span class="switchVisual" aria-hidden="true"></span>` sebagai anak terakhir tiap label saklar — 5 label: `muteSchedOn` (Jadwal Tenang), `lockOnToggle` (Kunci PIN), `lockHelloToggle` (Windows Hello), `showNamesToggle` (Tampilkan nama), `adblockToggle` (Adblock). Perhatian: label Adblock urutannya input dulu lalu teks, jadi visual ditaruh paling akhir (sesudah teks) dan CSS memakai kombinator `~`, bukan `+`. Tidak ada `id` yang berubah.
- **CSS (`ui/style.css`)**: aturan baru dibatasi `.setSection` — input checkbox disembunyikan visual (`position:absolute;width:1px;height:1px;opacity:0`, tetap bisa fokus); `.switchVisual` track 40x22px radius 99px border `var(--border-strong)` latar `var(--raised)`; knob `::after` 16px latar `var(--muted)`; `:checked` track `var(--accent)` + knob `translateX(18px)` latar `var(--on-accent)`; `:focus-visible` outline 2px `var(--accent)` offset 2px; transisi 160ms `var(--ease-out)`. Pemetaan token dari mockup: border `#3a3d46` → `--border-strong`; knob mati `--muted`; knob hidup `--on-accent`.
- **Reduced-motion**: tidak ada aturan tambahan. Clamp global 0.16.12 (`style.css:387`, `*,*::before,*::after{...transition-duration:.01ms!important}`) sudah mencakup transisi `.switchVisual` dan `::after`-nya — diverifikasi sebelum push.
- **Bukan sasaran**: checkbox hari di Jadwal Tenang (`data-mute-day`, label polos bukan `.mgSetItem`, jadi tidak kena aturan saklar — diverifikasi), checkbox di dialog edit layanan, baris Layanan.
- **Versi**: naik ke `0.16.14` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.16.14-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola 0.16.9-0.16.13. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; grep memastikan 5 `switchVisual` di HTML, aturan saklar ada di CSS, versi `0.16.14` di keempat file, dan `main.js` tidak berubah. Uji panel (9 butir rencana §7) tetap di tangan Agung di laptopnya.

## 46. v0.17.0 — Ganti nama dan geser kelompok

- **Jenis**: minor, kemampuan baru. Freeze fitur main DIBUKA Agung untuk item ini saja (keputusan 6 Des 08:46: gas, geser lewat menu, ganti nama berlaku untuk kelompok berisi layanan juga). Dasar: laporan Agung 6 Des 08:39 ("pengaturan group tidak pernah bisa diganti nama groupnya, digeser se groupnya") + analisa `~/workspace/your_files/analisa-issue-sodium/analisa-kelola-kelompok-rename-pindah-2026-12-06.md` + rencana v0.17.0 (`~/workspace/your_files/analisa-issue-sodium/rencana-v0.17.0-2026-12-06.md`).
- **Catatan nomor versi**: prerelease Beta `v0.17.0-beta.1` sudah dihapus beserta tag-nya 5 Des 2026, jadi nomor `0.17.0` bebas dan tidak ada konflik tag. Freeze Beta AI tetap berlaku — ini rilis main, bukan Beta.
- **Nama kelompok selalu kapital (keputusan Agung, 6 Des 08:45)**: helper baru `normalizeGroupName` (trim + gabung spasi berlebih + kapital tiap kata: "kerja" menjadi "Kerja", "KERJA" menjadi "Kerja", "kerja  keras" menjadi "Kerja Keras") dipakai di semua jalur masuk nama — buat baru (`saveGroupName`), ganti nama, dialog edit layanan (`editGroup`), muat (`loadGroups`, sekaligus migrasi nama lama berhuruf kecil di array `groups` dan di field `group` tiap layanan), dan impor (`validateImport`, di layanan dan di daftar kelompok snapshot). Pengecekan duplikat tetap tanpa peduli huruf, kini di atas nilai yang sudah ternormalisasi.
- **Ganti nama (`ui/main.js`, `ui/index.html`)**: tombol baru `groupMenuRename` ("Ganti nama") di menu kelompok, selalu aktif, untuk kelompok kosong maupun berisi. `openGroupNamePrompt` mendapat mode ganti nama (input terisi nama lama, teks terpilih; judul panel "Ganti nama kelompok" bila elemen `h2` ada). `saveGroupName` dipecah dua jalur: ganti nama memvalidasi tidak kosong dan tidak duplikat dengan kelompok lain (nama sendiri bukan duplikat; perubahan hanya kapitalisasi ternormalisasi ke nama yang sama dan tersimpan bersih), lalu mengganti entri di array `groups` di posisi yang sama dan field `group` semua layanan yang memakai nama lama, `saveGroups()` + `store.save(services)` bila ada layanan yang berubah + `openManage()`. Mode direset saat Batal (`groupNameMode = null`) supaya pembuatan baru sesudah batal ganti nama tidak ikut mode ganti nama. Sidebar ikut berubah lewat `render()` yang dipanggil `openManage()`.
- **Geser kelompok (`ui/main.js`, `ui/index.html`)**: tombol baru `groupMenuMoveUp` ("Pindah ke atas") dan `groupMenuMoveDown` ("Pindah ke bawah") di menu kelompok, gaya sama dengan item menu yang ada (`.popItem`, termasuk `[aria-disabled]` — tidak ada perubahan `style.css`). Helper baru `orderedGroupNames()`: kelompok berisi dalam urutan kemunculan pertama di array `services` (ejaan kanonis), lalu kelompok kosong dalam urutan array `groups`. `openGroupMenu` menghitung status nonaktif tiap kali menu dibuka: kelompok berisi bergerak di antara kelompok berisi (kelompok kosong dilewati, karena selalu tampil sesudah baris layanan); kelompok kosong bergerak di antara kelompok kosong dalam array `groups`. `moveGroup(name, dir)`: kelompok berisi pindah sebagai satu blok layanan utuh (layanan yang tersebar dua blok ikut berkumpul di posisi baru; disisipkan sebelum layanan pertama kelompok berisi di atasnya, atau sesudah layanan terakhir kelompok berisi di bawahnya) + `store.save(services)`; kelompok kosong tukar posisi dengan tetangga kosong terdekat di array `groups` + `saveGroups()`; lalu `render()` + `renderManage()`. Layanan yang sedang hidup tidak dipindahkan webview-nya, hanya urutannya — sama seperti geser satu layanan hari ini. Fokus menu: kelompok kosong memfokuskan Ganti nama (item pertama), kelompok berisi memfokuskan menu seperti sebelumnya.
- **Bukan sasaran**: seret header kelompok (ditunda); seret satu layanan, dialog edit layanan (selain normalisasi nama), panel Pengaturan, dan sidebar tidak berubah.
- **Versi**: naik ke `0.17.0` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.17.0-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola 0.16.9-0.16.14. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika murni dengan node (fungsi asli diekstrak dari `main.js`): normalisasi (5 kasus), urutan kelompok, geser blok berisi ke atas/bawah (termasuk blok tersebar yang berkumpul), geser kelompok kosong (termasuk lewati tetangga berisi), dan ganti nama (berisi + kosong + duplikat + hanya kapitalisasi) — semua lolos. Uji di perangkat (13 butir rencana §7) tetap di tangan Agung di laptopnya.
- **Tombol header kelompok (lipatan ke 0.17.0, sesudah umpan balik tes Dev 6 Des 10:04)**: Agung bertanya kenapa ganti nama harus klik kanan dan kenapa tidak pakai tombol edit saja — analisa `~/workspace/your_files/analisa-issue-sodium/analisa-menu-kelompok-klik-kanan-vs-tombol-2026-12-06.md` (menu klik kanan adalah warisan dari saat isinya hanya Hapus kelompok kosong; kini tiga dari empat itemnya adalah aksi sehari-hari). Keputusan Agung: Opsi A, dilipat ke 0.17.0 (temuan dari tes Dev, bukan versi baru). `mgGroupHeader` (`ui/main.js`) mendapat tiga tombol ikon 16px gaya `mgIconButton`/`.mgAct` — pensil (Ganti nama, memanggil `openGroupNamePrompt(name)` mode ganti nama), panah atas/bawah (memanggil `moveGroup(name, ±1)`) — dengan status nonaktif dari helper baru `groupMoveState(name)` (satu perhitungan dipakai menu dan tombol; logika pindah di `openGroupMenu` dirapikan memakai helper ini, tanpa perubahan perilaku). Header berhenti menjadi tombol yang bisa difokuskan (`tabIndex`/`role="button"`/`aria-haspopup`/petunjuk menu dihapus; menjadi `role="group"`, `aria-label` "Kelompok <nama>"); tombol-tombol menjadi tab stop dan Enter/Spasi bekerja seperti tombol lain. Menu klik kanan tetap berisi keempat item dan handler `contextmenu`/ContextMenu/Shift+F10 tetap. Sesudah geser lewat tombol, fokus mengikuti tombol yang sama di header baru (`focusGroupHeadButton`, pola yang sama dengan grip baris). `ui/style.css`: `.mgGroupActs` di ujung kanan header, tombol 24px redup (`opacity:.45`), penuh saat hover/focus-within, selalu penuh pada pointer kasar (`@media (pointer:coarse)`), nonaktif tetap redup; tidak ada token baru. `ui/index.html` tidak berubah. Versi tetap `0.17.0`.
- **Perbaikan audit 8 temuan Tinggi (lipatan ke 0.17.0, 6 Des, sebelum rilis)**: audit `~/workspace/your_files/analisa-issue-sodium/audit-0.17.0-ui-sistem-flow-keamanan-2026-12-06.md` (0 Kritis, 8 Tinggi, 18 Sedang, 27 Rendah) merekomendasikan rilis ditunda sampai 8 Tinggi diperbaiki. Semuanya dilipat ke 0.17.0, tanpa naik versi. (T1) Focus trap pindah dari Pengaturan ke semua panel modal (`class "picker"`): Tab kini berputar di dalam panel teratas mana pun (dialog edit, konfirmasi, prompt nama kelompok); laci inbox/unduhan (`class "drawer"`, bukan modal) dikecualikan. (T2) `openLockForm` memanggil helper baru `openSetGroup("kunci")` (buka grup + tutup saudara seksi + simpan state) sehingga form PIN terlihat saat dibuka lewat tombol kunci sidebar. (T3) Tombol Batal dialog edit memanggil `confirmDiscardEdit` bila `editIsDirty()`, sama seperti Esc/klik luar/ganti layanan. (T4) Pintu Adblock dari dialog edit: `openEditDialog(s, { keepDraft: true })` tidak rebuild draft/form dan tidak mengambil ulang snapshot; helper baru `closeSettingsOrReturn()` dipakai tombol X Pengaturan, Esc, dan klik luar — ketiganya kembali ke dialog edit dengan draft utuh; bila layanan sudah dihapus selama di Pengaturan, draft dibuang. (T5) `applyImport` atomik: snapshot config sebelum tulis (helper baru `snapshotConfigData()`/`restoreConfigSnapshot()`, teruji sendiri), try/catch dengan rollback localStorage + `scheduleConfigSave()` + jalankan ulang reload; reload diekstrak ke `reloadImportedState()`; toast sukses hanya di jalur sukses; `confirmOk` dibungkus try/catch agar selalu kembali ke Kelola dan menampilkan toast bila aksi gagal; tombol baru `restoreBackupBtn` ("Pulihkan cadangan sebelum impor") di grup Konfigurasi seksi Data & Tentang membaca `sodium.preImportBackup` (yang selama ini ditulis tapi tidak pernah dibaca) lewat `readPreImportBackup()` + `paintRestoreBackupBtn()` (disabled + title tanggal bila tidak ada backup), lalu memulihkan lewat `applyImport()` dan kembali ke Pengaturan Data & Tentang. (T6) Validasi URL: helper baru `validateServiceUrl()` (tambah `https://` hanya bila tidak ada skema, `new URL()`, tolak skema non-http(s), tolak host kosong) dan `serviceUrlInUse()` dipakai tambah custom dan simpan edit; URL duplikat bukan error keras (akun kedua sah berbagi URL) melainkan konfirmasi "URL sudah dipakai" dengan `returnTo` ke panel asal; logika tambah/simpan diekstrak ke `addCustomService()`/`saveEditService()`. (T7) `evict_down_to` (`src-tauri/src/lib.rs`): sesudah menutup webview korban, bila label korban sama dengan `state.active`/`state.companion`, slot itu dikosongkan dan event baru `"service-evicted"` (payload id layanan) dikirim ke UI; listener JS membersihkan companion/active (keluar split bila menyala, tampilkan welcome, `scheduleConfigSave()`, `render()`). Tidak ada toolchain Rust lokal — kompilasi diuji CI nanti. (T8) `validateImport` kini memvalidasi `sodium.downloads` (harus array; tiap entri objek dengan `name`/`path` string dan `time` angka; `status` hanya completed/failed/cancelled; `source` hanya id layanan dalam impor, `"sodium-update"`, atau `""`; entri tidak valid DIBUANG, bukan tolak seluruh impor). `Set` baru `sessionDownloadPaths` (in-memory, tidak bertahan restart) diisi handler `download-finished` (sukses) dan `download-progress` (baris cancelled/failed); klik nama file di laci unduhan hanya memanggil `open_file` bila path ada di set, bila tidak tampil toast; `run_installer` hanya jalan bila `installerReady()` benar (installerPath ada di set DAN cocok entri `sodium-downloads` dengan source `"sodium-update"`); `refreshUpdateButtons()` memakai `installerReady()` yang sama, jadi installer sesi sebelumnya menampilkan tombol Unduh, bukan Instal. Pembatasan `run_installer` "hanya file di folder unduhan" TIDAK diterapkan di Rust karena tidak ada folder unduhan kanonis (Save As membiarkan pengguna menyimpan di mana saja; `download_dir` di Rust hanya folder awal dialog) — gate sesi di JS adalah lapis yang menutup lubang untuk kedua perintah; cek nama file di Rust tidak ditambahkan karena rapuh terhadap perubahan nama installer di rilis mendatang. (T8, catatan perilaku) installer dari sesi sebelumnya kini harus diunduh ulang — harga kecil untuk menutup lubang.
- **Verifikasi perbaikan audit**: `node --check ui/main.js` lolos; uji logika murni dengan node (`/tmp/test-audit-01700.js`, fungsi asli diekstrak verbatim dari `main.js`): validasi URL 10 kasus + duplikat 3 kasus, validasi riwayat unduhan impor 8 kasus, snapshot/restore config 4 kasus — 25 lolos, 0 gagal. 18 Sedang + 27 Rendah masuk backlog 0.17.1. Uji di perangkat tetap di tangan Agung di laptopnya (Dev baru dari cabang uji paralel).

## 47. v0.17.1 — Nama kelompok ALL CAPS + duplikat tidak memecah kelompok + pemisah sidebar lebih terlihat (patch)

- **Jenis**: patch, perbaikan atas laporan Agung 6 Des 14:17 (tiga hal soal kelompok sesudah rilis 0.17.0). Bukan kemampuan baru; freeze fitur tidak relevan. Dasar: analisa `~/workspace/your_files/analisa-issue-sodium/analisa-perbaikan-kelompok-0.17.1-2026-12-06.md` + rencana v0.17.1 (`~/workspace/your_files/analisa-issue-sodium/rencana-v0.17.1-2026-12-06.md`). Persetujuan Agung: "Gas perbaikan ini (jadi 0.17.1 Dev)". Pemisah sidebar: opsi A (garis lebih kuat; rekomendasi yang tidak ditolak Agung).
- **Koreksi ALL CAPS (T1, keputusan Agung 6 Des 14:17)**: keputusan 6 Des 08:45 ("semua group wajib kapital") sempat ditulis sebagai Title Case ("kerja" menjadi "Kerja") — salah tafsir Vega. Maksud Agung adalah ALL CAPS: ketik "Muse"/"muse" menjadi "MUSE", berubah langsung saat huruf diketik. `normalizeGroupName` (`ui/main.js:437`) diubah: rapikan spasi, lalu seluruh nama `toUpperCase()` ("kerja" menjadi "KERJA", "kerja keras" menjadi "KERJA KERAS"). Komentar helper diperbarui. Semua jalur masuk ikut otomatis (buat baru, ganti nama, dialog edit, muat + migrasi nama lama di `loadGroups`, impor) karena memakai helper yang sama. Dampak samping yang baik: S13 (Title Case merusak akronim, temuan Sedang audit 6 Des) GUGUR — "IT Support" menjadi "IT SUPPORT", akronim utuh.
- **Kapitalisasi live saat ketik (T2)**: helper baru `upperGroupInput(input)` (nilai menjadi huruf kapital, posisi kursor dijaga via `selectionStart`/`selectionEnd`) dipakai handler `input` di `groupNameInput` (prompt buat baru + ganti nama; digabung dengan handler lama yang menyembunyikan error, bukan diganti) dan handler `input` baru di `editGroup` (field kelompok dialog edit). Hanya dua input nama kelompok ini; input nama layanan (`editName`) tidak berubah.
- **Duplikat tidak memecah kelompok (T3)**: `duplicateService` (`ui/main.js:1609`) memakai `services.push(copy)` sehingga salinan jatuh di ujung daftar dan kelompok yang sama tampil dua kali (blok asli + salinan di ujung dengan header sendiri) — pengguna harus menggeser manual sampai bergabung. Diubah menjadi `services.splice(idx + 1, 0, copy)` dengan `idx` posisi sumber (jatuh ke ujung hanya bila sumber tidak ditemukan, yang tidak terjadi dalam praktik). Salinan muncul tepat di bawah sumber, kelompok tetap satu blok. Sisa fungsi tidak berubah (id baru, nama "X 2", profil kosong, pin/nonaktif tidak diwarisi). Batas: geser manual satu layanan keluar dari bloknya tetap bisa memecah kelompok — itu kendali pengguna, bukan bug; `moveGroup` sudah menggabungkan kembali saat kelompok digeser.
- **Pemisah sidebar (T4, opsi A)**: `.svcSep` (`ui/style.css:324`) dari 24px × 1px warna `var(--border-strong)` (`#2c2e36`) menjadi 40px × 2px warna `var(--border-dash)` (`#3a3d46`). Hover tetap `--accent`. Tidak ada teks tambahan, tidak ada token baru.
- **Versi**: naik ke `0.17.1` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.17.1-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola 0.16.9-0.17.0 (`src-tauri/tauri.conf.json`, `src-tauri/src/lib.rs` judul window, `ui/index.html` jalur `%APPDATA%\id.sodium.dev` di teks bantuan PIN). Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika murni dengan node (fungsi asli diekstrak dari `main.js`): normalisasi ALL CAPS 5 kasus, urutan duplikat 3 kasus, CSS `.svcSep` 3 aturan — semua lolos. Uji di perangkat (8 butir analisa §5) tetap di tangan Agung di laptopnya.

## 48. v0.17.2 — Perbaiki 17 temuan Sedang audit 0.17.0 (patch)

- **Jenis**: patch, perbaikan atas audit 6 Des 2026 (`~/workspace/your_files/analisa-issue-sodium/audit-0.17.0-ui-sistem-flow-keamanan-2026-12-06.md`: 0 Kritis, 8 Tinggi, 18 Sedang, 27 Rendah). 8 Tinggi sudah diperbaiki di 0.17.0; 18 Sedang tadinya masuk backlog 0.17.1, tapi 0.17.1 terpakai untuk perbaikan kelompok (ALL CAPS, duplikat, pemisah sidebar). Persetujuan Agung 6 Des 17:47: "perbaiki semuanya jadi 1 versi update". **S13 sudah beres** (gugur di 0.17.1 karena nama kelompok kini ALL CAPS, akronim utuh) — tidak ada pekerjaan. 27 Rendah tetap parkir, bukan bagian dari versi ini. Dasar: rencana v0.17.2 (`~/workspace/your_files/analisa-issue-sodium/rencana-v0.17.2-2026-12-06.md`).
- **S1 — validasi impor diperluas (`ui/main.js`, `validateImport`)**: `zoomByService` hanya menyimpan entri yang id-nya ada di layanan impor dan nilainya angka dalam `ZOOM_STEPS` (yang lain dibuang; kunci dihapus bila bentuknya bukan objek); `pinned`/`disabled` hanya menyimpan id string yang ada di layanan impor (duplikat dihapus, bentuk liar jadi `[]`); `splitRatio` di luar (0,1) dibuang (jatuh ke 0.5 saat muat); `splitCompanion` yang id-nya tidak ada di layanan impor dibuang. Gaya koersif seperti field warna dan `maxAlive` yang sudah ada: impor selesai, nilai liar tidak lagi mematikan layanan atau menghentikan impor di tengah.
- **S5 — kunci tidak ikut impor (`ui/main.js`, `validateImport`)**: `sodium.lockTrigger` dan `sodium.lockAuto` di dalam snapshot impor ditimpa dengan nilai yang sedang dipakai pengguna (atau dihapus dari snapshot bila pengguna belum mengatur kunci), jadi `applyImport` tidak mengubah kunci yang sudah diatur. Alternatif yang ditolak: hanya menyebut perubahan kunci di dialog konfirmasi — terlalu mudah terlewat.
- **S2 — keluar split kembali ke batas (`src-tauri/src/lib.rs`, `split_exit`)**: sesudah mematikan split mode dan layout, `split_exit` memanggil `evict_over_limit(&app, &state)` seperti `set_max_alive` dan unpin — jumlah webview hidup kembali ke batas "Hidup bareng". Tidak ada panggilan API baru: pola pemanggilan yang sama dengan `set_max_alive`.
- **S3 — geser kelompok berisi ikut tersimpan (`ui/main.js`, `moveGroup`)**: cabang berisi kini, sesudah mengubah urutan `services`, menyelaraskan array `groups` dengan `groups = orderedGroupNames(); saveGroups();` (kelompok kosong mempertahankan urutan relatifnya, karena `orderedGroupNames` menambahkan mereka dalam urutan `groups`). Urutan tidak hilang lagi saat kelompok jadi kosong.
- **S4 — simpan tidak lagi diam saat penyimpanan penuh (`ui/main.js`)**: helper baru `storageSet(key, value)` (try/catch `localStorage.setItem`, toast "Penyimpanan penuh — perubahan tidak tersimpan." yang dibatasi sekali per 10 detik, kembalikan false bila gagal) dipakai `store.save`/`savePinned`/`saveDisabled`, `scheduleConfigSave` (termasuk `sodium.cfgRev`), `saveGroups`, dan `saveDownloads`. Kegagalan `save_config` Rust (dulu ditelan `catch (() => {})`) kini memunculkan toast "Gagal menyimpan config.json — perubahan mungkin hilang." (dibatasi yang sama).
- **S6 — skrip adblock terverifikasi hash (`ui/main.js`, `src-tauri/src/lib.rs`)**: hash SHA-256 skrip yang diharapkan disematkan di kode (`ADBLOCK_EXPECTED_SHA256`, dihitung dari `adblock/youtube.js` v1.1.0: `9af071a83286acdb9dcefa929f7fa6d846a917b2b4a13bd81cd8c568df35cb94`); `checkYtAdblock` menghitung SHA-256 unduhan lewat `crypto.subtle.digest` (helper baru `sha256Hex`) dan menolak bila tidak cocok — sebelum disimpan atau diserahkan ke Rust. Bila `crypto.subtle` tidak tersedia, update ditolak (gagal tertutup). Pesan manual dibedakan: hash salah mendapat toast sendiri. `set_adblock_script` di Rust kini mengembalikan `Result<(), String>` dan menolak skrip di atas 128 KB (lapis kedua; pemanggil JS sudah menangkap error sebagai "Rust lama" dan mengabaikan). **Konsekuensi**: tiap perubahan skrip `adblock/youtube.js` butuh rilis kode baru untuk memperbarui hash yang disematkan — update skrip independen dari rilis aplikasi tidak lagi jalan bila skrip berubah.
- **S7 — installer update terverifikasi hash (`ui/main.js`, `src-tauri/src/lib.rs`)**: fallback "aset pertama" dihapus — hanya aset bernama `*setup.exe` yang diterima. `checkUpdate` mengambil `asset.digest` dari respons API GitHub yang sama (`releases/latest`, field `digest` berisi `sha256:...`) dan menyimpannya sebagai `updateAssetSha256`. Perintah Rust baru `file_sha256` (membaca file, menghitung SHA-256 lewat crate `sha2` yang sudah ada di Cargo.lock sebagai dependensi transitif versi 0.11.2 — dijadikan dependensi langsung dengan pin `=0.11.2`, lock tidak berubah; didaftarkan di `generate_handler!`) dipakai helper baru `verifyInstaller()`: dipanggil sesudah unduhan installer selesai dan sesudah `checkUpdate` bila installer sudah siap; tombol Instal hanya tampil bila `installerReady() && installerVerified`; bila hash tidak didapat/tidak cocok/tidak bisa dihitung, Instal tetap tersembunyi dan `updateNote` di panel update menjelaskan alasannya; klik Instal juga menjaga `installerVerified`. Catatan: hash diambil dari field `digest` API GitHub, bukan dari parse HTML halaman rilis seperti rencana awal — halaman rilis mengembalikan dinding login untuk fetch tanpa autentikasi (terverifikasi via curl), sementara API yang sama sudah dipakai `checkUpdate`; hash-nya sama dan otoritasnya sama (metadata rilis GitHub).
- **S8 — input PIN segaya input lain (`ui/style.css`)**: aturan baru `.pinFormBox input` (padding, radius, border, background, warna — meniru `.mgForm input`) dan `#lockPin` diperluas (border, radius, background, warna; padding/ukuran huruf yang sudah ada dipertahankan). Aturan `.panel` yang mati dihapus (`.panel`, `.panel:not([hidden])`, `@keyframes panelInFlat`, `.panel h2`, `.panel label`, `.panel input`, `.panel button`, `.panel.closing` + `@keyframes panelOut`, serta token `.panel button` di dua daftar transisi); `.panelBtns` dipertahankan karena dipakai.
- **S9 — pil status punya varian aktif (`ui/style.css`, `ui/main.js`)**: `.statusPill.on` baru (`background:var(--accent-dim); color:var(--accent)`); `paintMuteChrome` dan `paintMuteSettings` memasang/mencopot kelas `on` mengikuti `muteEff.on`.
- **S10 — saklar di dialog Edit (`ui/index.html`, `ui/style.css`)**: `editPin` dan `editDisabled` di `.editToggles` mendapat `<span class="switchVisual">` seperti Pengaturan; enam aturan saklar `.setSection` diperluas ke `.editToggles` (kombinasi selector, tanpa duplikasi). Checkbox native tetap di balik visual, wiring `.checked` tidak berubah.
- **S11 — navigasi panah di semua menu (`ui/main.js`)**: satu listener `keydown` terdelegasi untuk `.popMenu` (notif, mute, group): panah atas/bawah bergerak di antara `.popItem` yang aktif, Home/End ke ujung, melewati item nonaktif; helper murni `nextMenuIndex(items, current, dir)` (tanpa item terfokus, bawah mulai dari pertama, atas dari terakhir). Role `menu` dipertahankan.
- **S12 — peringatan kombinasi kunci (`ui/main.js`, `ui/index.html`)**: elemen baru `<p class="setHelp" id="lockTriggerNote">` sesudah pilihan "Kunci aktif"; helper murni `lockNoteText(trigger, minutes)` + `paintLockNote()` dipanggil di kedua handler `change` dan di `paintLockSettings()`: pemicu `idle` + durasi 0 menampilkan peringatan kunci tidak pernah aktif; pemicu `startup` menampilkan catatan durasi tidak berlaku (durasi tetap tersimpan).
- **S14 — menu kelompok memakai `disabled` asli (`ui/main.js`, `ui/style.css`)**: helper murni baru `groupMenuStates(name)` (`canDelete`/`canUp`/`canDown` dari `groupIsEmpty` + `groupMoveState`); `openGroupMenu` memakai `disabled` sungguhan pada Hapus/Naik/Turun (bukan `aria-disabled` palsu) dan handler klik menjaga `.disabled`; fokus menu memakai status yang sama. Aturan CSS `.popItem[aria-disabled="true"]` diganti `.popItem:disabled`.
- **S15 — umpan balik aksi kelompok (`ui/main.js`)**: toast singkat di keempat aksi — buat ("Kelompok \"X\" dibuat."), ganti nama ("Kelompok diganti namanya menjadi \"X\"."), geser ("Kelompok \"X\" dipindahkan."), hapus ("Kelompok \"X\" dihapus."); hapus kelompok (meski kosong) kini memakai dialog konfirmasi `openConfirm` seperti hapus layanan (`fromManage: true`, kembali ke Kelola).
- **S16 — klik ubin katalog bersuara (`ui/main.js`)**: klik ubin menampilkan toast nama layanan hasil tambah (helper murni `catalogAddedName`, mis. "WhatsApp 2 ditambahkan"); panel tetap terbuka supaya tambah banyak tetap bisa.
- **S17 — Ctrl/Cmd+1..9 pada layanan nonaktif (`ui/main.js`)**: handler keyboard kini membuka menu konteks layanan itu (`openCtx(s)`) bila nonaktif, bukan diam — sama seperti palette.
- **S18 — boot restore bersuara (`ui/main.js`)**: `restoreSession` menampilkan pesan di `ramNote` bila layanan terakhir tidak bisa dipulihkan (helper murni `bootRestoreNote`: "Layanan terakhir (nama) nonaktif" atau "Layanan terakhir sudah tidak ada"); `switchTo` sudah membersihkan `ramNote` saat layanan berhasil dibuka.
- **Versi**: naik ke `0.17.2` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.17.2-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola sebelumnya. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika murni dengan node (`/tmp/test-01702.js`, fungsi asli diekstrak verbatim dari `main.js` + cek keberadaan string di Rust/CSS/HTML): S1 (zoom/pinned/disabled/split), S3 (sinkron urutan), S4 (storageSet), S5 (kunci tidak berubah), S6 (hash skrip cocok dengan file repo), S7 (pemilihan aset + digest), S9/S10/S11/S12/S14/S15/S16/S17/S18 (helper murni + keberadaan wiring), plus `node --check` — 18 butir rencana §uji logika. Rust tidak bisa dikompilasi lokal (tidak ada toolchain) — kompilasi diuji CI; panggilan baru diaudit terhadap binding crate sebelum push (skill `tauri_rust_release_builds`): `evict_over_limit` memakai pola yang sama dengan `set_max_alive`, `file_sha256` perintah sinkron tanpa State tanpa unsafe/generic, `set_adblock_script` mengubah return menjadi `Result<(), String>` (didukung perintah sinkron). Uji di perangkat tetap di tangan Agung di laptopnya.
- **Lipatan audit ulang 0.17.2 — 31 temuan baru (S30+S31, S19–S29, R28–R45)**: audit ulang 6 Des 2026 (`audit-0.17.2-ui-sistem-flow-keamanan-2026-12-06.md`: 0 Kritis, 0 Tinggi, 13 Sedang, 18 Rendah) menunda rilis publik; Agung 6 Des 19:25: perbaiki semuanya dalam satu build Dev 0.17.2 (bukan cuma S30+S31). 27 Rendah lama (R1–R27) tetap parkir.
- **S30 — hash installer dihitung ulang saat klik Instal (`ui/main.js`)**: handler Instal kini memanggil `verifyInstaller()` sesaat sebelum `run_installer`; instalasi batal + toast bila hash tidak cocok atau tidak bisa dihitung. Flag lama tetap menampilkan tombol, keputusan akhir dari hash baru.
- **S31 — `reveal_file` dijaga sesi + argumen terpisah (`ui/main.js`, `src-tauri/src/lib.rs`)**: tombol folder riwayat unduhan kini memakai gerbang `sessionDownloadPaths` yang sama seperti `open_file`; Rust meneruskan path sebagai `.arg("/select,").arg(&path)` (pola opener-crate), bukan `format!("/select,\"{path}\"")`.
- **S19–S29 — 11 Sedang lain**: S19 trap memakai helper `trapCandidates` (saring `visibility:hidden`/`display:none` + `offsetParent`); S20 menu Unduhan/Notifikasi memfokus item pertama saat dibuka; S21 Tab di menu mengambang dibungkus di dalam menu atau menutupnya; S22 saklar Hello nonaktif diredupkan (CSS `:disabled ~ .switchVisual`) + catatan "Atur PIN dulu untuk memakai Windows Hello."; S23 `focusGroupHeadButton` mengembalikan bool, pemanggil jatuh ke tombol Ganti nama bila tombol geser nonaktif; S24 Duplikat di dialog edit memakai `confirmDiscardEdit` bila draft kotor; S25 helper baru `switchOrOpenCtx` dipakai keempat jalur (klik sidebar, pintasan JS, palette, pintasan global Rust); S26 tombol Unduh disembunyikan bila rilis tanpa aset setup.exe + `updateReleaseUrl` untuk "Buka di browser"; S27 field baru `config_lock: Mutex<()>` di `AppState` menjaga `save_config` dan `write_lock_store` (satu file tmp); S28 `set_pinned`/`set_max_alive`/`split_exit` diubah jadi `async` + `Result<(), String>` dan mengambil `lifecycle` lock sebelum `evict_over_limit` (pola lima perintah lifecycle v0.16.4 — perintah sinkron berjalan di main thread dan bisa deadlock; saran audit yang hanya menambah lock ke perintah sinkron tidak dipakai karena alasan itu); S29 `validateImport` menolak `sodium.zoom` di luar `ZOOM_STEPS` dan `sodium.iconSize` di luar 40/48/56, `set_service_zoom` di Rust menjepit ke 0.5–2.0.
- **R28–R45 — 18 Rendah baru**: R28 `.statusPill` diberi `display:inline-block` (induknya blok biasa, `align-self` tidak berpengaruh); R29 `.setSection .mgSettings` jadi kolom vertikal (garis `+ .mgSetItem` kini benar memisahkan baris); R30 `aria-pressed` di `paintSwatches`/`paintGlyphGrid`/tombol mode edit; R31 navigasi panah di tiap `.permSeg` (panah memilih + memfokus, mengikuti pola S11); R32 `role="dialog" aria-modal="true" aria-labelledby` di 8 panel (picker, update, quick, group, edit, confirm, perm, groupName) + `aria-expanded` di `muteBtn`/`notifBtn` (direset di `openPanel`/`closePanels`, disetel sesudah buka); R33 menu kelompok selalu memfokus Ganti nama; R34 helper `groupNameIsDirty` + `askDiscardGroupName`, dijaga di Batal/Esc/klik-luar; R35 `backupCurrentConfig` mengembalikan bool, impor dengan cadangan gagal memunculkan toast; R36 toast "Tampilan split tidak tersedia di ukuran jendela ini." di kedua pintu split yang gagal diam; R37 `restoreSession` hanya memanggil `enterSplit()` bila layanan utama pulih, kalau tidak kalimat split ditambah ke `ramNote`; R38 unduhan impor dipotong ke 50 entri, `splitCompanion` ditolak bila nonaktif atau sama dengan `lastActive` impor; R39 `Cargo.lock` kini memuat `sha2` di dependensi paket `sodium` (koreksi klaim S7 "lock tidak berubah") + komentar `Cargo.toml` diperbaiki; R40 `file_sha256` membaca streaming 64 KiB + menolak file di atas 1 GiB; R41 `pushAdblockToRust` memverifikasi hash skrip tersimpan terhadap `ADBLOCK_EXPECTED_SHA256`, bila tidak cocok skrip dihapus + versi direset ke bundled; R42 `lock_setup` menolak bila `read_lock_store` sudah ada kredensial; R43 `validateServiceUrl` menolak userinfo + impor menjalankan validator itu dan hanya menerima `s.img` berupa `data:image/...;base64,` (maks 700 KiB) atau `https://`; R44 `validateImport` membuang `sodium.ytAdblockInfo` bila versi bukan semver / lebih baru dari bundled / `lastCheck` di masa depan; R45 `split_enter` menjepit rasio ke 0.05–0.95 seperti `split_set_ratio`.
- **Verifikasi lipatan**: `node --check ui/main.js` lolos; uji logika `/tmp/test-01702-foldin.js` (67 butir: `versionNewer` verbatim 4 kasus + logika R44 3 kasus + penanda tiap perbaikan S30/S31/S19–S29/R28–R45 di JS/CSS/HTML/Rust/lock + pola lama yang harus hilang) — 67 lolos, 0 gagal. Rust tidak bisa dikompilasi lokal (tidak ada toolchain) — kompilasi diuji CI; audit panggilan Rust terhadap binding crate sebelum push (skill `tauri_rust_release_builds`): `set_pinned`/`set_max_alive`/`split_exit` kini `async` + `Result<(), String>` mengikuti pola lima perintah lifecycle v0.16.4 (tanpa generic/unsafe baru, tanpa pemanggil internal); `config_lock` hanya dipakai `save_config`/`write_lock_store` (tidak ada pemanggil bersarang); `file_sha256` memakai `File::open` + `BufReader` + `read` (std) dan `f64::clamp`/`usize` tanpa API baru; `lock_setup` memakai `read_lock_store` yang sudah ada. Uji di perangkat tetap di tangan Agung di laptopnya.

## 49. v0.17.3 — Sidebar gepeng saat layanan penuh (patch)

- **Jenis**: patch, perbaikan bug laporan Agung 7 Des 2026 (screenshot: 16 layanan, tile paling bawah terjepit dan gepeng). Analisa: `~/workspace/your_files/analisa-issue-sodium/analisa-sidebar-penuh-gepeng-2026-12-07.md`. Dasar: rencana 0.17.3 (`~/workspace/your_files/analisa-issue-sodium/rencana-sidebar-gepeng-0.17.3-2026-12-07.md`). Pilihan Agung: Opsi A + B.
- **Penyebab**: `#services` diniatkan menggelinding (`overflow-y:auto`, `ui/style.css:45`), tapi `.svc` tanpa `flex:none` sehingga flex menyusutkan tile agar muat (bawaan `flex-shrink:1`), bukan menggelindingkan daftar — scrollbar tidak pernah muncul. Lantai `min-height:auto` praktis nol karena isi tile berupa gambar `width:100%;height:100%`. Hitungan layar HD: isi 888px dipaksa ke ruang ±592px, tiap tile kehilangan ±18px (48px jadi ±30px). Pemisah `.svcSep` sudah punya `flex:none`, tapi tile belum.
- **A — tile tetap, daftar menggelinding (`ui/style.css`, `ui/main.js`)**: `flex:none` ditambahkan ke `.svc` (seperti `.svcSep`); `render()` menyimpan `nav.scrollTop` sebelum `nav.innerHTML = ""` dan mengembalikannya sesudah render, sebelum `positionPill` (tanpa ini tiap ganti layanan me-reset scroll ke atas); helper baru `scrollActiveTileIntoView()` (`scrollIntoView({ block: "nearest", behavior: "auto" })` — instan, aman reduced-motion) dipanggil di kedua jalur `switchTo` sesudah `render()` (normal dan split-swap), diikuti `positionPill(true)`; semua jalur ganti layanan (klik sidebar, Ctrl+1..9, palette, grup, boot restore) lewat `switchTo`, jadi tercakup semua.
- **B — petunjuk gulir (`ui/index.html`, `ui/style.css`, `ui/main.js`)**: `<nav id="services">` dibungkus `<div id="servicesWrap">` (`position:relative;flex:1;min-height:0;width:100%`) berisi dua gradasi `#svcFadeTop`/`#svcFadeBottom` (`.svcFade`: `position:absolute;left:0;right:0;height:28px;pointer-events:none` — klik tile tidak tertutup; atas `--chrome` ke transparan, bawah transparan ke `--chrome`); helper baru `updateSvcFades()` (bawah tampil bila `scrollHeight > clientHeight + scrollTop + 1`, atas tampil bila sudah tergulir; selisih 1px ditoleransi) dipanggil saat gulir, saat resize, dan di akhir `render()`.
- **Versi**: naik ke `0.17.3` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.17.3-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola sebelumnya. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika `/tmp/test-01703.js` (29 butir: `flex:none` di `.svc`, wrapper + fade + `pointer-events:none`, `updateSvcFades` verbatim 9 kasus posisi scroll termasuk ikon Besar 56px dan nama tampil 62px di HD, urutan simpan/kembalikan `scrollTop` di `render()`, `scrollIntoView` nearest+auto tanpa smooth, pemanggilan di kedua jalur `switchTo`, simulasi scrollTop bertahan) — 29 lolos, 0 gagal. Rust tidak berubah — tidak ada kompilasi Rust baru yang perlu dibuktikan selain build CI biasa. Uji di perangkat tetap di tangan Agung di laptopnya.

## 50. v0.18.0 — Ctrl+Tab urutan sidebar, Bebaskan RAM, perbaikan layout menciut (minor)

- **Jenis**: minor, tiga item dalam 1x update atas keputusan Agung 8 Des 2026 16:47 WIB. Dasar: rencana 0.18.0 (`~/workspace/your_files/analisa-issue-sodium/rencana-0.18.0-2026-12-08.md`). Sumber riset: riset mingguan 7 Des 2026 bagian 1-2 (Ctrl+Tab, Bebaskan RAM) dan analisa webview menciut 8 Des 2026 bagian 6-7 (layout). Freeze fitur dibuka untuk tiga item ini saja.
- **1 — Ctrl+Tab / Ctrl+Shift+Tab urutan sidebar (`src-tauri/src/lib.rs`, `ui/main.js`)**: keputusan desain mengikat Agung 8 Des: urutan mengikuti urutan layanan di Pengaturan, sesuai sidebar — BUKAN urutan terakhir dipakai (MRU) seperti yang diusulkan riset awal. Ctrl+Tab ke layanan berikutnya, Ctrl+Shift+Tab ke sebelumnya, melingkar (terakhir ke pertama dan sebaliknya). Pintasan global lewat plugin yang sama dengan Ctrl+1..9 (`focus_shortcuts()` + handler `with_handler`: `Code::Tab` dengan `CONTROL` / `CONTROL | SHIFT`, event `shortcut-cycle` +1/-1 ke UI). UI: helper murni `cycleStep(n, cur, dir)` + listener `shortcut-cycle` yang menyaring layanan nonaktif, memakai `switchOrOpenCtx` (layanan belum hidup terbuka seperti klik sidebar). Risiko yang dicatat riset: pintasan global merebut Ctrl+Tab dari halaman layanan yang memakainya sendiri; WhatsApp dan Sheets tidak memakai Ctrl+Tab — tes di perangkat Agung bila ada bentrok.
- **2 — "Bebaskan RAM" sekali ketuk (`src-tauri/src/lib.rs`, `ui/main.js`, `ui/index.html`)**: aksi di menu tray (`tray-free-ram`, diteruskan ke UI sebagai event `free-ram` seperti tray-mute) dan di Pengaturan, seksi Umum (grup baru `ram`, tombol `freeRamBtn`). Command baru `free_ram` (async + lifecycle lock, pola S28): memakai helper baru `destroy_webview` (isi `close_webview` yang difaktorkan, tanpa lock di dalam) untuk tiap webview hidup KECUALI yang aktif, yang di-pin, pasangan split (`split_protected_labels`), dan yang sedang mengunduh (`dl_ops`) — tiga pengecualian terakhir persis set pengecualian mesin evict (`evict_down_to`), jadi kedua jalur tidak bisa meleset; pengecualian aktif adalah satu-satunya tambahan, karena evict boleh mengambil layanan aktif (T7) sementara Bebaskan RAM tidak boleh mengosongkan layar. Mengembalikan jumlah yang ditutup; UI (`freeRam()`) menampilkan toast jujur: "Bebaskan RAM: N layanan ditutup, sesi tetap tersimpan." atau "Tidak ada layanan lain yang hidup." bila nol. Sesi tetap tersimpan (folder profil dipertahankan `destroy_webview`); layanan yang ditutup dibuka lagi dalam 1-3 detik saat dipilih.
- **3 — Perbaikan layout webview menciut (`src-tauri/src/lib.rs`)**: latar: sesudah pindah aplikasi lalu balik, webview layanan sempat tampil 100x100 di (76,44) dan UI hitam, lalu pulih sendiri sesudah jeda. Penyebab: layout diterapkan saat ukuran dalam jendela terbaca kecil, dan tidak ada layout ulang saat fokus kembali. Perbaikan: (a) penjaga ukuran degenerasi — konstanta `MIN_HEALTHY_SIZE` 200 (jendela sehat tidak pernah di bawah minimum 900x600) + `layout_is_degenerate` (minimize, atau lebar < 200, atau tinggi < 200); penjaga dipasang di `layout_services` (mencakup jalur `refresh_split_gate` saat gerbang split berubah) dan di `apply_window_layout` (mencakup webview UI + popup di cabang `Resized`); layout yang dilewati mempertahankan batas terakhir yang sehat. (b) layout ulang saat fokus — helper baru `apply_window_layout` (UI + popup + `layout_services` + `schedule_gate_check`) dipanggil dari cabang `Resized` (menggantikan badan lama) dan dari `Focused(true)` (sesudah mendaftarkan pintasan); layout bersifat idempotent, pemanggilan ekstra murah.
- **Versi**: naik ke `0.18.0` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.18.0-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola sebelumnya. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika `/tmp/test-01800.js` (52 butir: `cycleStep` verbatim 10 kasus termasuk melingkar dua arah dan n=1, penanda tiap perubahan Ctrl+Tab di Rust/JS, penanda tiap perubahan Bebaskan RAM di Rust/JS/HTML/tray, penanda tiap perubahan layout di Rust, versi 0.18.0 di 4 tempat, BLUEPRINT §50) — 52 lolos, 0 gagal. Rust tidak bisa dikompilasi lokal (tidak ada toolchain) — kompilasi diuji CI; audit panggilan Rust terhadap binding crate sebelum push (skill `tauri_rust_release_builds`): `Code::Tab` + `Modifiers::CONTROL | Modifiers::SHIFT` mengikuti pola `Code::KeyL` + `ALT | SHIFT` yang sudah ada; `free_ram` async + lifecycle lock mengikuti pola lima perintah lifecycle v0.16.4, memakai helper dan set yang sudah ada (`destroy_webview`, `split_protected_labels`, `dl_ops`) tanpa API baru; `window.is_minimized()` adalah metode standar `tauri::Window` yang sama keluarganya dengan `inner_size()`/`scale_factor()` yang sudah dipakai; `apply_window_layout` hanya memanggil ulang fungsi yang sudah ada. Uji di perangkat tetap di tangan Agung di laptopnya.

## 51. v0.18.2 — Pengerasan + docs dari audit teman Tahap 1 (patch)

- **Jenis**: patch, pengerasan keamanan + docs, tanpa kemampuan baru. Dasar: rencana 0.18.2 (`~/workspace/your_files/analisa-issue-sodium/rencana-0.18.2-2026-12-12.md`). Sumber: audit teman Tahap 1 (`~/workspace/user/files/Audit_Sodium_Tahap_1.txt`, 12 Des 2026) + jawaban terverifikasi ke kode v0.18.0 (`~/workspace/your_files/analisa-issue-sodium/jawaban-audit-teman-2026-12-12.md`). Perintah Agung: "Gas Paket 1 + 2" (12 Des 2026 21:15 WIB). Basis build: HEAD main `5c02cd28` (v0.18.1, tema Glass) — tree lokal disinkronkan dulu dari 0.18.0 (8 file: README, package.json, Cargo.lock, Cargo.toml, tauri.conf.json, index.html, main.js, style.css; Glass hanya CSS + bump versi, tanpa perubahan Rust).
- **1 — CSP ketat (`src-tauri/tauri.conf.json`, `app.security.csp`)**: dari `null` menjadi `default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: https:; connect-src 'self' https://api.github.com https://raw.githubusercontent.com; font-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'`. Alasan tiap direktif (dicek ke kode, bukan draf rencana mentah): `script-src 'self'` — UI hanya memuat `icons.js` + `main.js` lokal, 0 inline handler/script, 0 `eval`/`new Function`; `style-src 'self'` — 0 blok `<style>`, 0 atribut `style="`, gaya dari JS lewat properti CSSOM (tidak diblokir CSP); `img-src` — favicon disimpan sebagai data URL, TAPI fallback `s.img` (main.js:1660) menyimpan URL remote `https://www.google.com/s2/favicons?...` bila konversi gagal, dan `faviconAsDataUrl` memuat lewat `new Image()` dari google.com, icons.duckduckgo.com, dan `https://<host>/favicon.ico` (host berubah per layanan) — jadi `https:` wajib, bukan hanya `'self' data:` seperti draf awal; `connect-src` — hanya 3 `fetch()` di UI (cek update api.github.com, manifest + skrip adblock raw.githubusercontent.com), jadi host ditulis eksplisit, bukan `https:` umum. **Bukti keamanan terbesar (dicek ke sumber Tauri 2.13.0, bukan asumsi)**: CSP config hanya menempel sebagai header respons saat Tauri menyajikan berkas lokal lewat protokol `tauri://` (`crates/tauri/src/protocol/tauri.rs:182`, `get_asset` di `crates/tauri/src/manager/mod.rs:398-476` hanya memberi header CSP untuk berkas `.html`) — webview layanan memuat `https://` langsung dari internet dan tidak pernah lewat handler itu, jadi CSP ini HANYA mengikat webview UI, layanan (WhatsApp, Gmail, dsb.) sama sekali tidak tersentuh. `withGlobalTauri` tetap `true` (parkir, lihat bawah).
- **2 — Audit innerHTML (`ui/main.js`, 26 hasil grep = 23 situs kode + 3 komentar)**: TIDAK ADA perubahan kode — semua situs terbukti aman. 13 situs hanya mengosongkan (`innerHTML = ""`: 655, 673, 1163, 1439, 1537, 1800, 1875, 1891, 1922, 2638, 3515, 3788, 5385). 2 situs string SVG statis tanpa interpolasi (2663 grip, 3794 ikon tray). 8 situs peta ikon internal dengan kunci tervalidasi: 805 `bellSvg(mode)` (mode enum internal allow/default/deny); 1077/1080 `iconVisual` (kunci `GLYPHS`/`ICON_PATHS` dicek lewat lookup peta, warna lewat `safeColor` regex hex — perbaikan v0.12.0); 1544/1900 pemilih glyph (iterasi `Object.keys(GLYPHS)`, warna literal `currentColor`); 2504 `MG_ICONS` (pemanggil hanya literal "edit"/"chevUp"/"chevDown"/"trash"); 3508 `DL_ICONS` (pemanggil hanya literal "folder"/"trash"); 5361 `quickIcon(c.icon)` (semua ikon perintah adalah konstanta `QUICK_ICONS.*`). Semua teks pengguna (nama layanan, nama grup, nama file unduhan, judul/isi notifikasi, label quick switcher) sudah lewat `textContent`/`createTextNode` (`highlightedText` memakai keduanya) — tidak ada jalur injeksi lewat `innerHTML`. Nilai pertahanannya di sini adalah CSP itu sendiri (butir 1).
- **3 — Peringatan HTTP (`ui/main.js`, `ui/index.html`)**: helper murni baru `isInsecureUrl(raw)` (normalisasi skema seperti `validateServiceUrl`: tanpa skema dihitung `https://`, lalu cek `protocol === "http:"`); elemen baru `<p id="customHttpWarn" class="mgWarn">` sesudah `customErr` di form tambah custom; listener `input` `cUrl` menampilkan/menyembunyikan peringatan inline; handler klik `customAdd` direstruktur: validasi dulu, lalu bila `http://` tampilkan `openConfirm` ("Koneksi tidak aman", okLabel "Tetap tambah") dan hanya simpan sesudah konfirmasi — pemeriksaan duplikat dipindah ke helper `save()` supaya dipakai jalur langsung dan jalur konfirmasi; `addCustomService` menyembunyikan peringatan saat form dibersihkan. `https://` dan layanan katalog tidak berubah; `http://` localhost tetap diizinkan sesudah konfirmasi (dasbor lokal). Dialog edit tidak disentuh (di luar rencana).
- **4 — CI jalankan `cargo test`**: TIDAK dikerjakan di build ini — `build.yml` tidak bisa lewat snapshot push (API menolak file workflow); Vega menambahkan langkahnya lewat web GitHub di branch test sesudah push builder. 3 unit test yang ada (`lib.rs:4395-4432`): `unread_from_titles`, `id_guard_rejects_paths_and_junk`, `url_guard_only_allows_web_schemes`.
- **5 — Docs**: README repo: kalimat "Sodium Windows-first: Windows adalah target utama; Linux dan Mac menyusul lewat jalur porting per fase." ditambahkan sesudah baris "Untuk Windows 10/11 ..."; versi README naik ke 0.18.2. Website (`sodium-website-tree/`, sinkron ikut rilis, TIDAK naik versi dulu): label Windows-first di beranda (`index.astro`, kalimat di bawah badges) + metode ukur RAM di `bandingkan.astro` (langkah skenario + working set sebagai batas atas + spek mesin PC Agung: Intel Core i5-8300H, RAM 15,9 GB, GTX 1050 Ti 4 GB + Intel UHD 630; uji lapangan 12 Des 2026 21:21 WIB, 0.18.1, 165 menit: 6 profil aktif 1.744 MB working set, sodium.exe 13 MB, per profil 231–466 MB, 21 profil tersimpan, data 5,6 GB; sumber `~/workspace/user/files/laporan-review-sodium.md`).
- **Parkir (sesuai vonis 12 Des)**: pecah `lib.rs`/`main.js`; enkripsi data lokal (diputuskan tidak perlu; BitLocker); matikan `withGlobalTauri` (fase 2: 21 pemakaian `window.__TAURI__` di `main.js` harus ganti ke `@tauri-apps/api`, butuh bundler/ESM); code signing SignPath (butuh akun/proyek dari Agung, bukan bagian build ini).
- **Versi**: naik ke `0.18.2` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`.
- **Cabang uji paralel baru**: `test/v0.18.2-parallel` (identitas `id.sodium.dev` / "Sodium Dev") dibuat dari commit ini, dengan perbedaan hanya 3 file identitas Dev seperti pola sebelumnya. Cabang lama dibiarkan.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — keputusan Agung 5 Des: rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` + `ui/icons.js` lolos; uji logika `/tmp/test-01802.js` (72 butir: `isInsecureUrl` verbatim 16 kasus termasuk localhost/IP/huruf besar/spasi/userinfo/skema hilang/ftp/javascript/kosong, penanda CSP 10 butir, penanda peringatan HTTP 9 butir, audit innerHTML 6 butir, versi 0.18.2 di 4 tempat + png tetap 0.18.1, BLUEPRINT §51, README + website termasuk 9 butir spek PC dan angka uji lapangan di `bandingkan.astro`) — 72 lolos, 0 gagal. Rust tidak bisa dikompilasi lokal (tidak ada toolchain) — kompilasi diuji CI; TIDAK ADA perintah Rust baru di paket ini, jadi tidak ada audit binding crate. Uji di perangkat tetap di tangan Agung di laptopnya.

## 52. v0.18.3 — Saring Pengaturan, navigasi bar atas, pemulihan crash (patch, tahap 1 paket 14 Des)

- **Jenis**: patch tahap 1 dari paket yang disetujui Agung 14 Des 2026 (riset mingguan 14 Des + diskusi pin/parkir). Dasar: analisa mendalam `~/workspace/your_files/analisa-issue-sodium/analisa-paket-disetujui-2026-12-14.md` seksi 5-7. Tahap 2 (pin notifikasi + parkir layanan nonaktif) menyusul sebagai 0.19.0. Freeze dibuka hanya untuk lima item paket ini; impor Arc ditolak, daftar tray dan sembunyikan rel tetap dipikirkan, dua sidebar dibatalkan.
- **1 — Saring daftar layanan di Pengaturan (`ui/index.html`, `ui/main.js`, `ui/style.css`)**: kolom saring + hitungan hasil ("7 dari 21 layanan") di atas `manageList`. Helper murni `manageFilterMatch(s, q)`: tidak peka huruf, cocok nama/URL/nama kelompok; cocok nama kelompok menampilkan seluruh anggotanya. Header kelompok hanya untuk kelompok dengan anggota lolos saringan; kelompok kosong dan tombol "+ Kelompok baru" sembunyi selama saringan aktif; hasil kosong satu baris teks jujur. Grip seret dan tombol naik/turun header kelompok nonaktif selama saringan (grip adalah alat urutnya, padanan jujur persetujuan "tombol naik turun nonaktif"), ganti nama kelompok tetap boleh, edit/hapus tetap boleh dan daftar digambar ulang dengan saringan yang sama. Keadaan saringan hidup di kolom input (di luar daftar, fokus tidak hilang), tidak disimpan, tidak masuk config/ekspor, dibersihkan saat Pengaturan benar-benar tutup (`closePanels`; jalur kembali ke dialog edit tidak membersihkan), Escape di kolom membersihkan saringan dulu sebelum menutup Pengaturan.
- **2 — Kembali/maju + salin alamat (`src-tauri/src/lib.rs`, `ui/index.html`, `ui/main.js`, `ui/style.css`)**: dua panah kecil di kiri tombol muat ulang, tombol salin alamat sesudah nama layanan, ketiganya `toolBtn` 30px dengan `disabled` asli. Sumber kebenaran keadaan adalah WebView2: watcher `HistoryChanged` + `SourceChanged` per layanan membaca `CanGoBack`/`CanGoForward`/`Source` dan mengirim event `nav-state` (id, back, fwd, url); UI menyimpan per id di `navState`, menggambar hanya dari layanan aktif (`paintNavButtons` di ekor `render()`), dan meminta keadaan segar lewat `service_nav_state` sesudah pindah layanan (halaman bisa berpindah selama parkir). Perintah `service_go_back`/`service_go_forward` bekerja pada layanan aktif lewat `with_webview`. Salin alamat menyalin URL `nav-state` terakhir, cadangannya `service_current_url` (`Webview::url()`), toast "Alamat tersalin.". Ketiga tombol nonaktif selama popup link terbuka (bilah popup punya salin link sendiri) dan tanpa layanan aktif. Jendela sempit: tombol salin hilang di bawah 1100px, label versi di bawah 1000px, kembali/maju tidak pernah hilang. Mode split: tombol menunjuk layanan utama, bukan companion. Catatan jujur: riwayat WebView2 mencatat navigasi dokumen, bukan pergantian tampilan di dalam aplikasi satu halaman seperti WhatsApp. Alt+Panah dan tombol mouse samping sengaja tidak ditambah.
- **3 — Pemulihan crash webview (`src-tauri/src/lib.rs`, `ui/index.html`, `ui/main.js`, `ui/style.css`)**: watcher `ProcessFailed` per layanan (klaim label persis pola jembatan v0.14.1, dibersihkan `clear_crash_state` di `destroy_webview`/`close_service`), perilaku per jenis mengikuti dokumentasi Microsoft lewat pemetaan murni `crash_action`: renderer mati (1) muat ulang otomatis, proses browser mati (0) buat ulang webview (`recreate_service_webview`: id, URL pembuatan yang diingat di `service_urls`, folder profil sama, slot aktif/companion dan posisi MRU dipulihkan, di bawah kunci lifecycle dari thread terpisah sesudah callback), tidak responsif (2) pilihan Tunggu/Muat ulang dari event kedua (`unresponsive_should_mark`), jenis lain dicatat tanpa UI. Anggaran satu pemulihan otomatis per layanan; crash kedua menandai layanan (`crashed` di AppState), `layout_services` memarkir webview native-nya, UI menampilkan panel pemulihan di pane-nya (area konten penuh, atau panel kanan di bawah strip companion saat split) dan penanda titik di ikon rel. Crash latar yang gagal pulih hanya penanda ikon, tanpa toast (keputusan Agung). Anggaran pulih sesudah hello jembatan + masa tenang 60 detik, atau penuh seketika pada muat ulang manual (`reload_service_id`, membuat ulang bila webview sudah tidak ada, peran aktif/companion dari UI). Panel tidak responsif hilang sendiri bila event berhenti (pengamat 12 detik) atau lewat tombol Tunggu (`service_wait_recovery`). Unduhan yang mati bersama webview tetap lewat jalur `download-orphaned` yang ada. Popup link crash di luar cakupan.
- **Versi**: naik ke `0.18.3` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Identitas Dev di cabang uji: `id.sodium.dev` / "Sodium Dev".
- **Cabang uji paralel**: `test/v0.18.3-parallel` dari main `96333ac5` (v0.18.2). Catatan: `docs/BLUEPRINT.md` lokal memuat seksi 51 yang belum ada di main, jadi berkas ini di cabang uji memuat seksi 51 + 52 sekaligus; berkas kode lain cocok byte-per-byte dengan main sebelum perubahan tahap ini.
- **Catatan rilis**: TIDAK diterbitkan sebagai rilis pada saat push ini — rilis baru dibuat sesudah Agung selesai menguji build Dev.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika `/tmp/test-01803.js` (81 butir: `manageFilterMatch` verbatim 7 kasus, penanda HTML/CSS/JS/Rust ketiga item, tiga tes Rust lama tetap ada, versi 0.18.3 di 4 tempat, identitas Dev, CSP utuh) — 81 lolos, 0 gagal. API Rust baru diaudit terhadap sumber crate terkunci webview2-com/webview2-com-sys 0.39.1 (`add_ProcessFailed`, `add_HistoryChanged`, `add_SourceChanged`, `CanGoBack`, `CanGoForward`, `GoBack`, `GoForward`, `Source`, `ProcessFailedKind` — semua `unsafe fn`, pola handler `::create(Box::new(...))` sama dengan jembatan dan pengamat unduhan; konstanta jenis 0-9 dibaca dari bindings; `BOOL::default()` + `as_bool()` pola yang sudah dipakai produksi; tanpa dependensi atau fitur crate baru; kenaikan Tauri 2.13.1 tidak termasuk). Dua tes unit Rust baru: `crash_kinds_map_to_recovery_actions`, `unresponsive_marks_from_second_event`. Kompilasi dan `cargo test` dibuktikan CI. Uji di perangkat tetap di tangan Agung di laptopnya.

## 53. v0.19.0 — Pin daftar notifikasi, parkir layanan nonaktif (minor, tahap 2 paket 14 Des)

- **Jenis**: minor tahap 2 dari paket yang disetujui Agung 14 Des 2026. Dasar: analisa mendalam `~/workspace/your_files/analisa-issue-sodium/analisa-paket-disetujui-2026-12-14.md` seksi 2-4; enam keputusan analisa disetujui semua sesuai rekomendasi. Build Dev tahap ini memuat tahap 1 (0.18.3) + tahap 2 sekaligus karena uji lapangan tahap 1 belum dilaporkan; urutan rilis tetap 0.18.3 dulu lalu 0.19.0.
- **1 — Pin daftar notifikasi (`ui/index.html`, `ui/main.js`, `ui/style.css`, `src-tauri/src/lib.rs`)**: tombol pin di kepala panel notifikasi; keadaan pin diingat antar sesi lewat kunci config baru `sodium.inboxPinned` (masuk `CFG_KEYS`, ikut mirror `config.json`, ekspor, dan impor; validasi impor hanya menerima nilai persis `"1"`). Mesin panel eksklusif lama dipecah: `allPanels` kini hanya panel modal, dan laci punya mesin keadaan sendiri (`closed` / `inbox` / `inboxPinned` / `downloads` / `downloadsOverPin`) dengan satu corong `paintDrawer` + `syncDrawerStrip` ke flag Rust `set_drawer_open`. Klik tombol pembuka daftar notifikasi (`inboxBtn`) atau tombol X saat ter-pin melepas pin dan menutup panel; tombol pin sendiri melepas pin tanpa menutup (panel jadi laci sementara). Unduhan tetap sementara: membuka unduhan saat ter-pin mengganti isi panel pada lebar yang sama (`min(380px, 100vw - 108px)`, sama seperti laci sekarang) tanpa mengubah ukuran layanan dan tanpa mengulang animasi masuk; klik di luar panel, klik halaman layanan (`page-pointer`), tombol unduhan sekali lagi, atau Escape menutup unduhan dan mengembalikan notifikasi ter-pin; tombol aksi unduhan (jeda/lanjut/batal) tidak menutup panel. Pindah layanan termasuk Ctrl+Tab tidak menutup panel ter-pin; laci sementara tetap tutup saat pindah. Panel modal yang dibuka saat pin menyala menyembunyikan panel ter-pin sementara dan mengembalikannya sesudah modal tutup (unduhan-di-atas-pin meruntuh jadi pin dulu; konfirmasi "Bersihkan semua notifikasi" kembali ke keadaan laci persisnya lewat `drawerReturn`). Kunci aplikasi menyembunyikan panel ter-pin selama terkunci tanpa menghapus keadaan pin. Pin ditangguhkan di bawah lebar jendela 1100px (panel HTML tidak bisa melayang di atas webview layanan native): keadaan pin tetap tersimpan, panel menutup saat sempit dan membuka lagi sendiri saat jendela kembali lebar. Awal sesi panel ter-pin dibuka sesudah config dimuat dan layanan terakhir dipulihkan, tanpa mencuri fokus. Watermark baca dipertahankan: panel terlihat berarti terbaca; pin tertangguh atau tersembunyi modal/kunci tidak menandai notifikasi terbaca, jadi lencana tetap jujur. Perilaku notifikasi layanan tidak disentuh; pin hanya UI panel.
- **Perbaikan laci di mode split (ikut item 1)**: laci terbuka tidak lagi memarkir companion. Lebar konten split dikurangi lebar laci sebelum rasio dihitung dan dijepit (helper murni Rust `split_pane_widths`, dicerminkan `splitMainW()` di UI), jadi kedua panel menyusut berdampingan dengan panel ter-pin dan `MIN_PANE_W` tetap berlaku terhadap lebar yang tersisa. Cermin geometri UI ikut bergerak: divider dan nilai aria-nya, tepi kanan strip companion dan pemilih companion, panel crash kedua peran, seret divider di Rust, dan tombol panah divider. Popup link tetap menyusut selebar laci dalam layout pass yang sama, termasuk saat ter-pin dan saat unduhan-di-atas-pin.
- **2 — Layanan nonaktif diparkir di bawah sidebar (`ui/index.html`, `ui/main.js`, `ui/style.css`)**: definisi parkir hanya layanan berstatus nonaktif (set `sodium.disabled`), bukan belum-hidup dan bukan parkir manual. Rel utama tidak lagi menggambar layanan nonaktif; satu tombol di bawah rel di atas tombol tambah (berlabel jumlah, hanya tampil bila ada layanan parkir) membuka panel grid modal seperti command palette, dikelompokkan mengikuti kelompok layanan, gulir internal. Klik layanan di grid mengaktifkannya lagi dan langsung membukanya, sesi login utuh karena folder profil dipertahankan. Klik kanan membuka menu konteks yang sama seperti di rel untuk edit atau hapus tanpa mengaktifkan; aksi sederhana dari grid kembali ke grid. Escape dan klik luar menutup grid tanpa perubahan. Ikon tidak pindah sendiri saat eviksi LRU dan urutan array `services` tidak diubah demi tampilan. Pemisah kelompok dihitung dari tetangga yang tampil, jadi kelompok yang semua anggotanya parkir tidak meninggalkan pemisah yatim. Ctrl+Tab dan Ctrl+1..9 mengikuti rel utama tanpa layanan parkir (jalur pintasan global Rust dan fallback keyboard UI sama-sama memakai daftar rel). Layanan parkir tidak berpenanda unread dan tidak bertitik pin; mengaktifkan lagi mengembalikan perilaku pin seperti semula. Keadaan kosong ditangani jujur: tombol parkir hilang bila tidak ada layanan nonaktif, dan grid yang isinya habis saat terbuka menampilkan teks kosong yang menjelaskan cara memarkir. Rust tidak berubah untuk definisi parkir ini.
- **Versi**: naik ke `0.19.0` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Identitas Dev di cabang uji tetap `id.sodium.dev` / "Sodium Dev".
- **Cabang uji paralel**: `test/v0.19.0-parallel` dari `test/v0.18.3-parallel` (`68f31858`), memuat tahap 1 + tahap 2. Main tidak disentuh, tidak ada rilis atau tag, README dan website tidak berubah.
- **Verifikasi**: `node --check ui/main.js` + `ui/icons.js` lolos; uji logika `/tmp/test-01900.js` (63 butir: `railServices`/`parkedServices`/`cycleStep` verbatim, cermin geometri split JS terhadap nilai Rust termasuk gerbang 1600px dengan laci 380px, penanda wiring pin/parkir di HTML/CSS/JS/Rust, lima tes Rust lama tetap ada, versi 0.19.0 di 4 tempat, identitas Dev, BLUEPRINT §53) — 63 lolos, 0 gagal. Rust tahap ini hanya geometri layout/seret + helper murni `split_pane_widths` dengan tes unit baru `split_panes_share_width_left_by_drawer`, tanpa API Rust baru, jadi tidak ada audit binding crate; kompilasi dan `cargo test` dibuktikan CI. Uji di perangkat tetap di tangan Agung di laptopnya.

## 54. v0.19.1 — Autolock idle, panel layanan nonaktif, geometri pindah layanan, bar loading (patch)

- **Jenis**: patch empat item yang disetujui Agung 14-15 Des 2026 sesudah analisa mendalam terpisah untuk tiap item (`analisa-0.19.1-autolock-panel-parkir-2026-12-14.md`, `analisa-zoom-switch-layanan-2026-12-15.md`, `analisa-bar-loading-2026-12-15.md`); semua rekomendasi analisa diterima, termasuk keputusan kecil bar loading (popup ikut sekarang, warna gagal tetap aksen, tunda tampil 140 ms, tahan minimal 260 ms, denyut mulai 10 detik, menunggu lama 30 detik di UI, kedaluwarsa 90 detik di Rust). Freeze tetap berlaku di luar empat item ini.
- **1 — Autolock idle (`ui/index.html`, `ui/main.js`)**: akar masalahnya desain v0.16.12 yang membuat pemicu kunci eksklusif. `pushLockIdle()` mendorong `minutes: 0` ke pengawas idle Rust bila mode pemicu bukan `idle`, jadi mode bawaan `startup` mematikan autolock walau durasi diatur, dan pengguna lama kehilangan autolock diam-diam saat update (laporan pengguna Threads 14 Des 2026). Perbaikannya mengembalikan perilaku sebelum v0.16.12: pengawas idle selalu mengikuti durasi `sodium.lockAuto`, sedangkan nilai tersimpan `sodium.lockTrigger` hanya menentukan kunci saat aplikasi dibuka. Watcher Rust, `GetLastInputInfo`, event `lock-app`, dan jalur buka kunci tidak diubah. Label setelan menjadi "Kunci saat aplikasi dibuka" dengan pilihan "Ya" dan "Tidak, cukup autolock" (nilai tersimpan tetap `startup`/`idle`, tanpa migrasi), dan `lockNoteText` menjelaskan kombinasi yang perlu dijelaskan: keduanya aktif, kunci saat dibuka saja, dan peringatan lama untuk tidak-terkunci-saat-dibuka + durasi Nonaktif; kombinasi autolock saja tanpa catatan. Akibat yang diterima sadar: pengguna PIN mode saat-dibuka yang tidak pernah mengatur durasi mendapat autolock bawaan 15 menit; catatan rilis wajib menyebutnya terang-terangan dan cara mematikannya lewat durasi Nonaktif.
- **2 — Panel layanan nonaktif (`ui/index.html`, `ui/main.js`, `ui/style.css`)**: mengikuti mockup minimalis Agung, diadaptasi ke Sodium dengan enam keputusan analisa. Dialog 480px (dibatasi lebar jendela), kepala berisi judul, subjudul "Pilih layanan untuk mengaktifkan dan membukanya. Selama nonaktif, pesan baru tidak dihitung.", dan tombol tutup. Layanan tampil per seksi mengikuti urutan tersimpan apa adanya lewat helper `parkedSections` (kelompok berselang tetap di tempatnya, tidak dikonsolidasikan), judul kelompok huruf besar, judul "LAINNYA" hanya untuk barisan tanpa kelompok di panel campuran, nama kelompok tidak diulang di kartu. Grid tiga kolom, kartu berborder radius 12px, ikon layanan asli 36px tetap grayscale dan kartu redup opacity 0.72 (hover/fokus opacity penuh), nama 13px ellipsis, pil "Aktifkan" beroutline yang terisi kuning aksen `--accent`/`--on-accent` saat hover atau tombol utama fokus, serta tombol titik tiga bersaudara di pojok kanan atas kartu yang memanggil `openCtx(s, true)` persis seperti klik kanan dan tidak mengaktifkan layanan. Warna memakai variabel tema Sodium (Obsidian Na dan Glass), font mengikuti UI Sodium tanpa font baru. Kepala, subjudul, dan kaki tombol Tutup tetap terlihat (kaki dipertahankan walau tidak ada di mockup, jadi sasaran fokus keadaan kosong), area seksi scroll internal, fit jendela minimum 900x600 sampai 4K. Mesin panel, pin, laci, popup, kunci, dan Escape tidak disentuh. Urutan Tab: tutup kepala, per kartu utama lalu titik tiga, terakhir Tutup kaki; aria-label utama "Aktifkan dan buka <nama>", titik tiga "Pilihan lain untuk <nama>".
- **3 — Geometri pindah layanan (`src-tauri/src/lib.rs`)**: masalahnya bukan zoom (zoom per layanan sudah didorong sebelum switch), melainkan bounds: layanan parkir dirender selebar konten penuh lalu menyusut di depan pengguna saat panel ter-pin terbuka, urutan layout mengikuti HashMap, target dipindah sebelum di-resize, layanan lama diperlebar sebelum parkir, dan webview baru dibuat di area layanan. Paket perbaikannya: ukuran parkir sama dengan ukuran final pane utama (`main_pane_size`: mode tunggal dikurangi laci, split mengikuti pane utama; halaman parkir melihat viewport lebih sempit selama laci/split terbuka, diterima Agung, tetap shown off-screen jadi sesi dan notifikasi jalan), layout deterministik lewat helper murni `layout_order` (parkir lama di-resize di luar layar dulu, pane baru masuk final lebih dulu menutupi layanan lama, split swap menyusut sebelum melebar, layanan lama dipindah ke parkir sebelum resize parkir), target dan companion dipasang dengan satu `set_bounds` final (`set_bounds_logical`, juga untuk popup dan UI), dan webview baru dibuat di posisi parkir dengan ukuran final perannya (`InitialRole` Main/Companion/Parked) lalu zoom diterapkan selagi parkir sebelum layout memindahkannya masuk. Berlaku untuk switch, companion, start hidden, dan recreate crash. Tanpa COM atomik, timer, overlay, atau menyembunyikan webview parkir; halaman kosong selama navigasi layanan baru tetap mungkin dan kini ditandai bar loading.
- **4 — Bar loading (`src-tauri/src/lib.rs`, `ui/index.html`, `ui/style.css`, `ui/main.js`)**: garis 3px aksen di tepi bawah bar atas (pane utama), tepi bawah header companion (split), dan tepi bawah link bar (popup), karena bar HTML di atas area layanan native akan tertutup webview. Sumber kebenaran event WebView2 di Rust, bukan bridge dan bukan klik UI: state per layanan (dan `link-popup`) dengan `NavigationId` + penanda incarnation, tahap dari `NavigationStarting`/`ContentLoading`/`DOMContentLoaded` (cast `ICoreWebView2_2`, gagal cast hanya kehilangan tahap DOM)/`NavigationCompleted`, redirect satu NavigationId tidak mengulang bar, event navigasi lama dan webview lama diabaikan, fase tidak mundur. State awal dibuat sebelum `add_child` plus pengaman `on_page_load` builder yang hanya mengangkat/menutup state awal tanpa NavigationId. Unduhan yang tidak menjadi dokumen ditutup lewat korelasi URI + tunggu 700 ms untuk ContentLoading. Kedaluwarsa pengaman 90 detik tanpa event terminal memudar sebagai expired, bukan mengaku selesai; crash menutup bar dan panel crash yang berbicara. UI: target tahap internal 0.18/0.58/0.82 merayap ke 0.42/0.72/0.90, penuh lalu memudar, tanpa persen ditampilkan; tunda tampil 140 ms, tahan minimal 260 ms, denyut opacity mulai 10 detik, gerak dikurangi dihormati. Bar mengikuti layanan (pindah di tengah muat tampil pada fase terakhir), split dua segmen sendiri, dan sembunyi saat modal, kunci, popup (segmen layanan), picker companion, atau panel crash memiliki pane. SPA seperti pindah chat WhatsApp tidak menyalakan bar; `SourceChanged`/`HistoryChanged` tidak dipakai menyalakannya. Handler hanya membaca, tidak pernah `SetCancel`; klaim watcher kini per handler (`watcher_claims`) supaya retry registrasi tidak menggandakan handler yang sudah berhasil.
- **Versi**: naik ke `0.19.1` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Identitas produksi `id.sodium.desktop` / "Sodium" (cabang uji paralel memakai identitas Dev agar bisa berdampingan). Baris Versi terbaru README naik ke 0.19.1; website disinkronkan saat rilis seperti biasa. Agung menguji build Dev di PC-nya dan menyatakan aman 15 Des 2026, lalu memerintahkan rilis.
- **Cabang uji paralel**: `test/v0.19.1-parallel` dari main `26b9db6d` (README hasil uji lapangan). Tree kerja `~/workspace/sodium-batch-01901-dev/` salinan tree produksi v0.19.0, README cocok dengan main. Build Dev untuk cek cepat Agung sebelum rilis; main tidak disentuh dari cabang ini.
- **Verifikasi**: `node --check ui/main.js` + `ui/icons.js` lolos; uji logika `/tmp/test-01901.js` (53 butir: `lockNoteText` empat kombinasi, `parkedSections` urutan tersimpan, penanda panel/pil aksen/grayscale/footer/LAINNYA, segmen dan angka bar loading, penanda geometri dan watcher Rust, versi 0.19.1 di 4 tempat, identitas Dev, README tetap 0.19.0, sepuluh tes Rust) — 53 lolos, 0 gagal. Tes unit Rust naik dari enam menjadi sepuluh: `parked_size_matches_main_pane`, `layout_order_covers_before_parking_outgoing`, `load_state_follows_navigation_id`, `load_state_download_and_expiry`. API Rust baru diaudit terhadap binding terkunci webview2-com-sys 0.39.1 / webview2-com 0.39.1 / Tauri 2.13.0 (tanda tangan `add_*`, handler, argumen, cast `ICoreWebView2_2`, `on_page_load`, `set_bounds`/`Rect`/`Position`/`Size`); tanpa dependensi baru, CSP tidak disentuh. Kompilasi lokal berhenti di dependensi sistem Linux (`gdk-3.0` tidak ada), jadi kompilasi dan `cargo test` dibuktikan CI build Dev. Uji di perangkat tetap di tangan Agung di laptopnya.

## 55. v0.19.2 — Kilasan hitam sesudah modal ditutup (patch)

- **Jenis**: patch perilaku tampilan, tanpa kemampuan baru, freeze tetap berlaku di luar item ini. Dasar: analisa `~/workspace/your_files/analisa-issue-sodium/analisa-kilasan-hitam-modal-2026-12-15.md` dari rekaman layar Agung 15 Des 2026 (panel ter-pin terbuka, area layanan hitam setengah sampai satu detik setiap modal ditutup, bayangan ganda sekali saat membuka Pengaturan). Rekomendasi analisa disetujui Agung 15 Des 2026 18:41 WIB: parkir pane selama modal, layar kunci tetap hide sungguhan, patch tersendiri kecil.
- **Penyebab**: jalur modal tidak tercakup paket geometri 0.19.1. `openPanel` membebaskan strip laci ke Rust dulu (layanan aktif melebar selebar panel selagi terlihat, sumber bayangan ganda), lalu `set_services_visible(false)` meng-hide semua webview layanan termasuk yang parkir. Menutup modal menyempitkan layanan selagi tersembunyi, jadi susun ulang halaman dan lukis ulang frame pertama sesudah show dibayar di depan pengguna, dan frame pertamanya hitam karena tidak ada warna latar bawaan webview. Layanan parkir yang ikut di-hide juga membatalkan trik parkir shown di -32000 yang melindungi sesi WhatsApp dari throttling selama modal dibuka lama.
- **Perbaikan (`src-tauri/src/lib.rs`, `ui/main.js`)**: flag Rust baru `services_parked` dan perintah `set_services_parked` memisahkan modal dari kunci. Selama modal, pane aktif dan companion diparkir ke -32000 tetap shown pada ukuran finalnya sendiri (helper murni `pane_rect_for`, companion tidak di-resize ke ukuran pane utama), layanan latar tidak disentuh sama sekali, dan popup link tetap disembunyikan seperti sebelumnya. Hide tetap menang atas parkir (helper murni `modal_park_active`): kunci aplikasi dan popup link meng-hide seperti dulu, dan mengunci dari bawah modal membersihkan parkir modal di Rust supaya buka kunci memulihkan pane langsung. Di UI, `drawerStripOccupied()` kini pertanyaan geometri murni (penangguhan pin oleh modal tidak membebaskan strip), `drawerVisible()` yang menjawab panel HTML tampil untuk cat dan watermark baca, dan flag strip ke Rust dibekukan selama modal (`modalOpen` di `syncDrawerStrip`): perubahan strip yang disebabkan modal sendiri, misalnya laci sementara yang ditutup modal, disinkronkan saat modal tutup selagi pane masih parkir sehingga resize mendarat di luar layar, baru pane dipindah kembali. Klik luar modal tetap aman karena webview pane di luar layar, backdrop visual tidak berubah, resize jendela selagi modal membuat layout pass memarkir pane pada geometri baru. Tanpa API Rust baru, memakai `set_bounds`/`show`/`hide` yang sudah ada; opsi overlay frame beku, timer tahan tampil, dan warna latar bawaan ditolak sesuai analisa.
- **Versi**: naik ke `0.19.2` — di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Identitas produksi `id.sodium.desktop` / "Sodium" (cabang uji paralel memakai identitas Dev agar bisa berdampingan). Baris Versi terbaru README naik ke 0.19.2; website disinkronkan saat rilis seperti biasa. Agung memerintahkan publish 15 Des 2026 sesudah build Dev hijau dengan 12 tes Rust lolos.
- **Cabang uji paralel**: `test/v0.19.2-parallel` dari main `735ccf2a` (v0.19.1). Tree kerja `~/workspace/sodium-batch-01902-dev/` salinan tree produksi v0.19.1, README cocok dengan main. Build Dev untuk uji lapangan Agung meniru rekaman; main tidak disentuh dari cabang ini.
- **Verifikasi**: `node --check ui/main.js` lolos; uji logika `/tmp/test-01902.js` (38 butir: penanda parkir modal di Rust/JS, jalur kunci tetap hide, pembekuan strip, dua belas tes Rust, versi 0.19.2 di 4 tempat, identitas Dev, README tetap 0.19.1, BLUEPRINT §55). Dua tes unit Rust baru: `modal_park_yields_to_lock_and_popup`, `modal_park_keeps_pane_size`. Tanpa API Rust baru jadi tidak ada audit binding crate; kompilasi dan `cargo test` dibuktikan CI build Dev. Uji di perangkat tetap di tangan Agung di laptopnya.

## 56. v0.19.3 — Paket pertahanan lima butir (patch)

- **Jenis**: patch pertahanan, tanpa kemampuan baru yang terlihat selain dua dialog konfirmasi, freeze tetap berlaku di luar item ini. Dasar: audit teman terhadap v0.19.2 dan analisa lengkap `~/workspace/your_files/analisa-issue-sodium/analisa-lengkap-0.19.3-2026-12-16.md` beserta analisa pertahanan Rust. Semua rekomendasi disetujui Agung 16 Des 2026 14:49 WIB: paket utuh, konfirmasi berkas eksekutabel ya, jeda PIN eskalasi, loopback bebas konfirmasi.
- **Gerbang installer di Rust**: slot `pending_installer` di `AppState`. UI mendaftarkan hash, ukuran, dan versi aset lewat `register_update_installer` saat cek update menemukan aset; Rust memvalidasi bentuknya (hash 64 heksadesimal, ukuran 512 KiB sampai 200 MiB, versi lebih baru dari versi berjalan). Path dicatat Rust sendiri dari handler unduhan bersumber `sodium-update`; unduhan batal mengosongkan path, registrasi bertahan. `run_installer` tidak lagi menerima argumen path: menolak slot kosong atau path belum tercatat, memeriksa ukuran sama persis, menghitung SHA-256 sendiri, membandingkan, baru spawn. `verify_pending_installer` memberi status tampilan panel, flag UI turun jadi cermin. `file_sha256` path bebas pensiun. Sisa risiko ditulis terang: registrasi masih berasal dari UI, jadi serangan naik kelas menjadi rangkaian yang harus melewati dialog Save As native di depan pengguna; penutupan penuh hanya verifikasi Authenticode sesudah SignPath, yang nanti ditambah di titik yang sama. Jendela tukar berkas antara hash dan spawn berukuran milidetik dan diterima.
- **Batas percobaan PIN di Rust**: penghitung gagal beruntun dan `wait_until` `Instant` monotonik di `AppState`. Empat gagal bebas, gagal kelima jeda 30 detik, lalu 60, 120, mentok 300. Selama jeda semua PIN ditolak termasuk yang benar, dan PIN tidak dicek sama sekali. Berhasil lewat PIN atau Windows Hello meng-nol-kan; mengunci lagi tidak; kegagalan Hello tidak menambah dan Hello tetap jalan selama jeda. Penghitung hanya memori proses, restart meng-nol-kan dengan sengaja: persistensi tidak menambah keamanan gerbang layar dan berisiko mengunci pemilik. `lock_verify` kini mengembalikan hasil plus sisa tunggu; UI melukis hitung mundur dari angka Rust.
- **Validasi path unduhan**: catatan path unduhan sesi ini di `AppState`, bentuk kanonik, maks 200 entri, diisi Rust sendiri di handler `Finished` sukses dan observer terminal yang meninggalkan berkas parsial. Sumber `sodium-update` sengaja tidak dicatat supaya installer hanya jalan lewat gerbang installer. `open_file` dan `reveal_file` mengkanonikkan argumen dan mencocokkan persis ke catatan; penolakan ditampilkan sebagai toast menyebut sebab dan jalan pulang File Explorer, menggantikan catch diam. Membuka berkas eksekutabel hasil unduhan meminta konfirmasi sekali di UI.
- **`schemaVersion` ekspor impor**: `schemaVersion: 1` ditambah di samping `rev` pada tiga penulis sampul, ekspor, cadangan pra-impor, dan cermin `save_config`. `rev` adalah penghitung revisi sinkron, bukan versi skema, dipertahankan persis. Impor: tanpa `schemaVersion` diterima sebagai versi 0 supaya semua ekspor lama tetap bisa diimpor, 1 diterima, lebih besar ditolak sebelum dialog konfirmasi dengan pesan versi lebih baru tanpa mengubah apa pun, bukan angka bulat positif ditolak sebagai file rusak. Kerangka migrasi belum dibangun karena isi versi 0 dan 1 identik.
- **Tolak http backend selain loopback**: `valid_url` tetap penjaga skema navigasi dan popup, kini mengurai host memakai `tauri::Url` sehingga userinfo dan tanpa host tertolak. Tiga perintah buka layanan menerima flag `http_ack`; http non-loopback tanpa pengakuan ditolak berawalan `HTTP_ACK_REQUIRED`. Pengakuan disimpan di data layanan sesudah konfirmasi sekali; layanan http lama ditanya sekali sesudah update dan tetap tersimpan bila menolak; `httpAck` dari file impor dibuang. Loopback persis `localhost`, akhiran `.localhost`, 127.0.0.0/8, dan `::1` bebas konfirmasi termasuk di UI. Flag masih berasal dari UI, sama seperti registrasi installer, dan itu dicatat jujur.
- **Versi**: naik ke `0.19.3` di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Cabang uji paralel memakai identitas Dev `id.sodium.dev` / "Sodium Dev"; README cocok dengan main dan baris Versi terbaru tetap 0.19.2 sampai rilis.
- **Cabang uji paralel**: `test/v0.19.3-parallel` dari main `28d6f8fa` (v0.19.2). Tree kerja `~/workspace/sodium-batch-01903-dev/` salinan tree produksi v0.19.2. Main tidak disentuh dari cabang ini.
- **Verifikasi**: `node --check` lolos; uji logika harness pola rilis sebelumnya termasuk sampul schemaVersion dan penggolong loopback; tes unit Rust 12 menjadi 17. Tanpa API crate baru selain `tauri::Url` yang sudah dipakai di file yang sama dan std; tanpa dependensi atau capability baru, CSP tidak disentuh. Kompilasi dan `cargo test` dibuktikan CI build Dev. Uji lapangan gabungan lima kelompok di tangan Agung.

## 57. v0.19.4 — Pencarian panel notifikasi, penyegar label waktu (patch)

- **Jenis**: paket tampilan panel notifikasi, pengecualian freeze yang disetujui Agung 17 Des 2026 16:48 WIB. Dasar: analisa pencarian panel dan analisa kehilangan pencatatan notifikasi 17 Des 2026. Kekhawatiran Agung dicatat sebagai batas keras: jangan mengubah sistem lain. Murni tampilan UI di `ui/index.html`, `ui/main.js`, `ui/style.css`; tanpa Rust, tanpa dependensi, tanpa config baru, tanpa menyentuh pencatatan, toast, badge, atau watermark. Perbaikan pencatatan notifikasi yang hilang adalah pekerjaan terpisah dan tidak ikut paket ini.
- **Pencarian**: baris cari selalu terlihat di bawah kepala panel, di luar daftar yang dibangun ulang render, meniru pola saringan Pengaturan v0.18.3 supaya fokus dan kata selamat selama mengetik. Saring langsung substring tidak peka huruf atas judul, isi, dan nama layanan tampil, lewat helper murni `inboxFilterMatch`. Kepala hari hanya untuk hari yang lolos, hitungan "x dari y" tampil saat saringan aktif, tombol bersihkan mengembalikan fokus ke kolom, Escape dengan kata membersihkan kata dulu tanpa menutup panel dan Escape kedua berjalan seperti biasa. Tanpa sorotan hasil, render tetap `textContent`. Tanpa fokus otomatis dan tanpa pintasan global: panel ter-pin tidak boleh mencuri ketikan dari layanan di sebelahnya. Kata hanya hidup di kolom selama sesi, tidak disimpan; bertahan saat isi tertukar unduhan, tertangguh modal, dan pin dilepas menjadi laci sementara; dibersihkan saat panel ditutup sungguhan, termasuk laci sementara yang berakhir di bawah modal. Keadaan kosong dibedakan: panel memang kosong memakai pesan lama, saringan tanpa hasil menyebut tidak ada yang cocok. Entri baru saat saringan aktif mengikuti saringan; badge dan watermark berjalan persis seperti sebelumnya. Pencarian hanya menjangkau 200 entri tercatat terakhir dan tidak menemukan notifikasi yang tidak pernah tercatat, itu gejala bug pencatatan terpisah.
- **Penyegar label waktu**: label relatif sebelumnya dihitung sekali saat render dan membeku selama panel ter-pin tanpa entri baru, "baru saja" bisa bertahan berjam-jam. Kini tiap label membawa `at_ms`-nya di DOM dan timer 30 detik memperbarui teks label saja saat panel tampil, tanpa membangun ulang daftar, jadi gulir, fokus, dan kata pencarian tidak terganggu. Timer tidak bekerja saat panel tersembunyi.
- **Versi**: naik ke `0.19.4` di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Cabang uji paralel memakai identitas Dev `id.sodium.dev` / "Sodium Dev"; README cocok dengan main dan baris Versi terbaru tetap 0.19.3 sampai rilis.
- **Cabang uji paralel**: `test/v0.19.4-parallel` dari main `56ab69cc` (v0.19.3). Tree kerja `~/workspace/sodium-batch-01904-dev/` salinan tree produksi v0.19.3. Main tidak disentuh dari cabang ini.
- **Verifikasi**: `node --check` lolos; uji logika harness untuk predikat saringan, label relatif, dan kontrak panel; tes unit Rust tetap 17 dan tidak disentuh. Tanpa API Rust baru, CSP tidak disentuh, tanpa emoji UI. Kompilasi dan `cargo test` dibuktikan CI build Dev. Uji lapangan di tangan Agung.

## 58. v0.19.5 — Cermin panel, penjaga mutex, pengamatan native (patch, tahap Dev)

- **Jenis**: paket tiga butir disetujui Agung 17 Des 2026 malam sesudah bukti lapangan Adm dan Rizqi. Dibangun di atas Dev 0.19.4 supaya satu installer berisi pencarian panel dan penyegar label juga. Freeze tetap berlaku di luar tiga butir ini.
- **Penyegaran cermin panel**: hasil `Replaced` penggantian tag kini mengirim event `notif-replaced`, dan UI mengambil ulang `notifications_list` saat panel dibuka dan saat event itu tiba. Kata pencarian dan posisi gulir dipertahankan. Sebelumnya cermin hanya dimuat sekali saat boot, entri hasil penggantian tag tidak terlihat sampai restart, terbukti kasus Adm 17 Des 2026.
- **Penjaga mutex simetris**: mutex Windows bernama `Local\SodiumDataGuard` diklaim di `setup()` sesudah plugin single-instance menangani peluncuran kedua build yang sama, jadi mutex yang sudah terpegang berarti build lain sedang jalan pada folder data yang sama, misalnya lewat junction Dev ke standar. Yang kedua menampilkan kotak pesan native satu tombol OK lalu keluar sebelum jendela dibuat. Kode sama persis di kedua build tanpa cabang Dev, supaya rilis produksi berikutnya ikut membawanya dan aturannya simetris. Handle sengaja dibocorkan, sistem operasi melepasnya saat proses mati termasuk crash. Gagal membuat mutex tidak mengunci aplikasi. Feature windows ditambah `Win32_System_Threading` dan `Win32_UI_WindowsAndMessaging`, gerbang modul crate terkunci yang sama, bukan paket baru. Pengguna produksi biasa tidak melihat perubahan apa pun. Catatan jujur: selama produksi terpasang belum berisi penjaga, Dev tidak bisa mendeteksinya, disiplin satu aplikasi tetap berlaku sampai produksi diperbarui.
- **Pengamatan native tahap pembuktian**: handler `NotificationReceived` WebView2 didaftarkan di closure `attach_bridge` yang sama, cast `ICoreWebView2_24` dari binding `webview2-com` 0.39 terkunci, tanpa dependensi baru. Event tidak pernah ditandai handled, toast dan klik asli tidak berubah sama sekali. Entri native dicatat berdampingan melewati dedup dengan sengaja dan ditandai `source: "native"`, entri hook `source: "hook"`, tanda kecilnya tampil di panel. Dobel dan yang hanya tertangkap satu sumber jadi terlihat selama masa pembuktian. Hook tidak dimatikan dan native belum jadi sumber utama. Cakupan notifikasi persisten service worker adalah yang dibuktikan di lapangan, kasus Rizqi dan Gmail. Store lama tanpa field source terbaca sebagai hook, dan versi lama mengabaikan field baru itu.
- **Versi**: naik ke `0.19.5` di `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, entri paket `sodium` di `src-tauri/Cargo.lock`, dan `package.json`. Cabang uji paralel memakai identitas Dev `id.sodium.dev` / "Sodium Dev"; README cocok dengan main dan baris Versi terbaru tetap 0.19.3 sampai rilis.
- **Cabang uji paralel**: `test/v0.19.5-parallel` dari `test/v0.19.4-parallel` commit `a4f57d30`. Tree kerja `~/workspace/sodium-batch-01905-dev/`. Main tidak disentuh dari cabang ini.
- **Verifikasi**: `node --check` lolos; tiga tes unit Rust baru untuk keputusan penjaga, pencatatan native melewati dedup dan batas 200, dan store lama terbaca hook, total 20. Audit binding sebelum menulis: `add_NotificationReceived` di `ICoreWebView2_24`, `Notification()` di args, `Title` `Body` `Tag` PWSTR di `ICoreWebView2Notification`, `CreateMutexW` dan `MessageBoxW` di crate windows 0.62 terkunci. Uji lapangan di tangan Agung, termasuk mutex dua arah sesudah produksi berisi penjaga dan membaca tanda sumber di panel.

## 59. v0.19.6 — Native sumber tunggal pencatatan notifikasi (patch, rilis)

- **Jenis**: penutup tahap pembuktian 0.19.5, disetujui Agung 18 Des 2026. Bukti lapangan: Gmail dan WhatsApp dobel native plus hook, entri Mama Lope native saja. Native menangkap semua, hook hanya sebagian.
- **Native sumber tunggal**: handler `NotificationReceived` kini mencatat lewat `record_notification` yang sama, dedup identik dan penggantian tag berlaku normal, event `notif-added` dan `notif-replaced` mengikuti hasilnya, batas 200 tetap. Event tetap tidak pernah ditandai handled, toast dan klik tidak berubah.
- **Hook berhenti mencatat**: laporan `notif` dari jembatan halaman diabaikan di jalur pencatatan panel. Skrip jembatan dan laporan lain, hello dan pagepointer, tetap jalan seperti sebelumnya.
- **Tanda sumber dicabut**: label native dan hook tidak lagi tampil di panel, CSS-nya dihapus. Field `source` di store dipertahankan apa adanya, entri lama tetap terbaca, tanpa migrasi destruktif.
- **Tetap utuh**: pencarian panel dan penyegar label 0.19.4, penyegaran cermin dan penjaga mutex 0.19.5.
- **Versi**: naik ke `0.19.6` di empat tempat. Rilis produksi 19 Des 2026 sesudah uji lapangan Dev lolos realtime, identitas produksi `id.sodium.desktop` / "Sodium", README Versi terbaru 0.19.6. Satu rilis berisi paket 0.19.4 sampai 0.19.6: pencarian panel, penyegar label, penyegaran cermin, pencatatan native sumber tunggal, penjaga mutex simetris.
- **Cabang uji paralel**: `test/v0.19.6-parallel` dari `test/v0.19.5-parallel` commit `051db9ef`, perbaikan dedup tag `72ec7997`. Tree produksi `~/workspace/sodium-batch-01906/`.

## 60. v0.19.7 — Izin kamera popup panggilan (patch, rilis)

- **Jenis**: perbaikan lubang izin popup, disetujui Agung 19 Des 2026 sesudah pesan situs "Couldn't switch camera device" di panggilan video. Dasar analisa `~/workspace/your_files/analisa-issue-sodium/analisa-video-call-kamera-2026-12-19.md`. Freeze tetap berlaku di luar item ini.
- **Handler izin popup**: builder popup kini memasang `on_permission_request` yang sama bentuknya dengan webview layanan. Mikrofon dan kamera dijawab dari kebijakan media layanan asal popup, dicatat di `popup_source` dan diperbarui tiap `open_link_popup`, jadi popup yang dipakai ulang layanan lain tidak mewarisi kebijakan lama. Layanan Tolak tetap ditolak, Ikuti bawaan tetap bawaan, tanpa entri tetap izinkan seperti historisnya. Asal tidak dikenal tidak mengizinkan apa pun, jatuh ke bawaan WebView2. Jenis izin lain tetap bawaan, notifikasi di popup tetap tidak dicatat dan tidak dijawab. Bukan izinkan otomatis semua, konfirmasi per layanan yang ada tetap berlaku.
- **Keterlihatan pilihan**: baris Mikrofon dan kamera di dialog edit layanan kini berkotak sendiri dengan keterangan kegunaannya buat panggilan suara dan video termasuk jendela panggilannya, tidak lagi tenggelam di antara saklar lain. Indikator kamera atau mikrofon aktif tidak dibuat: tidak ada sinyal andal di kode yang ada buat mengetahuinya, dan sinyal karangan lebih buruk daripada tidak ada.
- **Versi**: naik ke `0.19.7` di empat tempat. Rilis produksi 19 Des 2026 atas perintah Agung sesudah Dev 0.19.7, identitas produksi `id.sodium.desktop` / "Sodium", README Versi terbaru 0.19.7 dan butir izin mikrofon/kamera menyebut jendela panggilan.
- **Cabang uji paralel**: `test/v0.19.7-parallel` dari main `5ddea8ae` (v0.19.6), commit `5acd7883`. Tree produksi `~/workspace/sodium-batch-01907/` dari tree Dev, identitas dikembalikan ke produksi termasuk jalur folder data di bantuan PIN.
- **Verifikasi**: `node --check` lolos; satu tes unit Rust baru untuk keputusan kebijakan media dan asal popup, total 21. Tanpa API crate baru, `on_permission_request` dan `PermissionKind` yang sama seperti webview layanan. Build Dev run #314 hijau semua job termasuk Linux dan macOS, setup Dev dikirim 19 Des 2026, Agung memerintahkan publish hari yang sama.

## 61. v0.19.8 — Penjaga unduhan macet (patch, rilis)

- **Latar**: 20 Des 2026 Agung melaporkan dua unduhan penuh 100 persen tetapi statusnya tetap Sedang berjalan, berkas di File Explorer utuh dan bisa dibuka. Analisa di `~/workspace/your_files/analisa-issue-sodium/analisa-bug-unduhan-selesai-masih-berjalan-2026-12-20.md`: operasi WebView2 macet di IN_PROGRESS sesudah semua byte tertulis, `StateChanged` Completed tidak pernah menyala, cocok laporan terbuka WebView2Feedback issue 5857 dengan komponen yang sama. Agung menyetujui perbaikan penjaga di Dev hari yang sama. Freeze tetap berlaku di luar item ini.
- **Penjaga Rust**: progres byte penuh dengan total diketahui dan state IN_PROGRESS mempersenjatai penjaga, pemeriksaan ulang di thread utama pada 5 dan 15 detik. Syarat selesai: state masih IN_PROGRESS, byte tidak berubah sejak mempersenjatai, ukuran berkas di disk sama persis dengan total. Terpenuhi, Rust menyelesaikan satu kali lewat event yang ada: `download-progress` completed, catat berkas ke daftar sesi gerbang buka berkas atau pending installer, `download-finished` sukses, entri `dl_ops` dihapus sehingga perlindungan eviksi lepas, penutupan popup tertunda diselesaikan. Mengambil entri keluar dari `dl_ops` adalah kunci idempoten, sinyal asli yang terlambat tidak menyelesaikan dua kali, dan UI menolak `download-finished` kedua untuk path yang sama dalam lima menit supaya riwayat tidak dobel.
- **Jeda aman, batas jujur**: jeda di 100 persen berstate INTERRUPTED USER_PAUSED, penjaga hanya bekerja di IN_PROGRESS dan batal begitu state berubah. Total tidak diketahui berarti penjaga tidak bisa bekerja, tidak ada bukti byte penuh.
- **Lubang langganan**: hasil `add_BytesReceivedChanged` dan `add_StateChanged` kini diperiksa, kegagalan dicatat dan thread pengamat memolling operasi tiap 5 detik sampai sejam di thread utama, termasuk menyelesaikan COMPLETED dan unduhan macet penuh yang stabil. Handler state yang gagal membaca state juga menjadwalkan pengamat yang sama, tidak lagi keluar diam-diam.
- **Chip dari himpunan**: chip unduhan atas diturunkan dari baris berstatus downloading di `runningDownloads`, penghitung `activeDownloads` terpisah dicabut, jadi chip tidak bisa lagi berdiri di atas baris yang sudah selesai. Pencocokan path baris berjalan tidak peka huruf besar kecil.
- **Versi**: naik ke `0.19.8` di empat tempat. Rilis produksi 20 Des 2026 atas perintah Agung sesudah Dev 0.19.8, identitas produksi `id.sodium.desktop` / "Sodium", README Versi terbaru 0.19.8 dan butir unduhan menyebut penjaga unduhan macet.
- **Cabang uji paralel**: `test/v0.19.8-parallel` dari main `93faf66f` (v0.19.7), commit `1985af92`. Tree produksi `~/workspace/sodium-batch-01908/` dari tree Dev, identitas dikembalikan ke produksi termasuk jalur folder data di bantuan PIN.
- **Verifikasi**: `node --check` dan `cargo check` target Windows dengan tes lolos lokal, satu tes unit Rust baru untuk keputusan penjaga, total 22. Tanpa API crate baru, binding yang dipakai `State`, `BytesReceived`, `TotalBytesToReceive`, `ResultFilePath`, `InterruptReason`, `CanResume` yang sama seperti pengamat yang ada, dan `run_on_main_thread` Tauri supaya pemeriksaan COM tetap di thread STA. Build Dev run #317 hijau semua job termasuk Linux dan macOS, setup Dev dikirim 20 Des 2026, Agung memerintahkan publish hari yang sama.

## 62. v0.19.9 — Logo baru spiral (patch, rilis)

- **Latar**: logo lama tile kuning "Na" diganti logo spiral obat nyamuk pilihan Agung 21 Des 2026, disetujui dipasang 22 Des 2026 sebagai pengecualian freeze khusus logo. Spiral 1,65 putaran, garis meruncing, titik kuning di ujung luar, tile gelap penuh tanpa margin untuk ikon aplikasi. Filosofi: satu garis untuk semua layanan, satu titik kuning untuk yang sedang hidup. Gulungan adalah layanan lain yang ditidurkan di dalam untuk menghemat RAM, titik kuning satu layanan yang hidup sekaligus satu elektron terluar sodium. Warna gelap #14161A, putih hangat #F7F3E8, kuning #F5C518.
- **Ikon build**: workflow CI masih menggambar ikon Na lama setiap build dan file workflow hanya bisa diubah lewat web UI GitHub, jadi `scripts/pasang-ikon.js` berjalan sebagai beforeBuildCommand dan menimpa `src-tauri/icons` dengan logo baru sebelum bundling, tanpa dependensi. Varian Dev terdeteksi dari productName dan memakai titik cincin. Bila workflow diperbarui Agung lewat web UI untuk memakai logo baru langsung, script ini boleh dihapus.
- **UI**: tile Na di layar sambutan dan layar kunci diganti SVG spiral versi margin.
- **Versi**: naik ke `0.19.9` di empat tempat, README Versi terbaru 0.19.9 dan paragraf logo baru.

## 63. v0.19.10 — Paket polish UI/UX dan ikon Sangat kecil (patch, tahap Dev)

- **Latar**: diskusi tim Vega, Zonya, Mika, Aurum 23 Des 2026, dokumen analisa UI/UX Sodium bersama tim. Agung memilih paket polish aman freeze, lalu menambah ukuran ikon Sangat kecil atas masukan pengguna yang merasa Kecil masih kurang kecil. Freeze tetap berlaku di luar delapan item ini.
- **Penanda keadaan sidebar**: layanan tidur ikonnya redup, layanan hidup tidak aktif titik kuning kecil kanan bawah, aktif tetap pill kuning, belum dibaca tetap badge merah, pin tetap titik kiri atas. Data hanya dari jawaban terakhir `alive_services`, dipanggil sesudah pindah layanan, Bebaskan RAM, dan event evicted, crashed, recovered. Tooltip dan aria-label menyebut sedang hidup atau tidur. Badge tetap penuh terbaca di ikon tidur.
- **Pengaturan**: tanda Tersimpan sesaat di kaki Pengaturan menyambung janji `save_config`, kegagalan tetap toast. Penjelasan satu baris ditambah untuk Tampilan, Keamanan, dan Jadwal Tenang. Teks tampil Adblock menjadi Pemblokir iklan di tab, judul, sakelar, menu konteks, dialog edit, dan toast; id elemen, id seksi, dan kunci config tidak disentuh.
- **Kontras dan target klik**: token faint naik dari #6e727c ke #838995, minimal 4,5 banding 1 di panel dan raised. Badge dari #e5484d ke #d63a40, putih di atasnya 4,63 banding 1. Tombol alat 30 ke 36 piksel, aksi Kelola 28 ke 36, zoom tinggi 28 ke 32. Tidak memaksakan 40 ke semua kontrol.
- **Notifikasi**: keadaan kosong saringan punya tombol Bersihkan pencarian.
- **Ikon Sangat kecil**: pilihan 32 piksel di samping 40, 48, 56, bawaan tetap Sedang 48. Rel sidebar menyusut 76 ke 60 piksel khusus mode ini, variabel CSS --rail menggantikan angka 76 di tata letak UI dan geometri split, load bar, crash panel di JS. Rust menerima lebar rel lewat perintah baru `set_sidebar_width`, hanya menerima 60 atau 76, dan batas webview layanan, popup, serta seret split mengikuti lebar itu. Ini satu-satunya perubahan Rust paket ini, tanpa API crate baru. Daftar ukuran sah validasi impor ditambah 32.
- **Versi**: naik ke 0.19.10 di empat tempat. Tahap Dev identitas `id.sodium.dev` / Sodium Dev, label Dev di judul jendela, tooltip tray, dan tampilan versi. README dan website tidak disinkronkan sampai rilis disetujui.
- **Cabang uji paralel**: `test/v0.19.10-parallel` dari main `8c1d5fd5` (v0.19.9). Main tidak disentuh dari cabang ini.
- **Gabungan audit tim dan hotkey custom (25 Des 2026)**: Agung menguji Dev 0.19.10 berjalan baik, menahan publish, lalu menyetujui paket audit repo tim yang semula direncanakan sebagai 0.19.11 digabung ke 0.19.10 yang sama, plus pintasan ganti cepat custom karena Alt+Space di PC-nya direbut aplikasi lain. Versi tetap 0.19.10, Dev dibangun ulang untuk uji lagi, publish tetap menunggu kata Agung. Isi gabungan: konfirmasi menurunkan Hidup bareng dan Bebaskan RAM hanya bila ada layanan lain yang hidup dan akan tertutup; baris notifikasi bisa dibuka keyboard; label sidebar menyebut belum dibaca dan status aktif; pemisah kelompok area klik dan fokus lebih besar dengan tooltip nama kelompok; pesan galat role alert dan kaitan aria ke kolom; progres unduhan progressbar dengan persen dan label buka file; grup Pengaturan pertama terbuka; peringatan Jadwal Tenang hari kosong dan keterangan 24 jam; kalimat sesi login di konfirmasi hapus layanan; istilah dan sapaan disamakan; nama layanan sidebar 10,5 piksel; layar sambutan bisa digulir sendiri. Pintasan ganti cepat: Pengaturan Umum menampilkan kombinasi sekarang, bawaan Alt+Space, Ubah lalu tekan kombinasi wajib Ctrl, Alt, atau Shift, bentrok pintasan Sodium lain ditolak, pendaftaran yang gagal karena aplikasi lain dilaporkan dan kombinasi lama tetap berlaku, ada Kembalikan ke Alt+Space dan matikan pintasan, petunjuk layar sambutan mengikuti kombinasi, tersimpan di config sodium.quickShortcut dengan validasi impor. Rust menyimpan kombinasi di AppState, parse_quick_shortcut menolak kombinasi cadangan Sodium, set_quick_shortcut mendaftarkan ulang lewat pola register dan unregister plugin yang sama dan mengembalikan kombinasi lama bila pendaftaran baru gagal, handler membandingkan kombinasi tersimpan. Tidak masuk: pencarian pengaturan, pengelompokan ulang Pengaturan, responsivitas jendela sempit penuh, Glass dan forced-colors, pulihkan fokus sesudah render, token radius menyeluruh.

## 64. v0.20.0 — Tiga tingkat tema, sidebar dua mode, pencarian Pengaturan (minor, tahap Dev)

- **Keputusan**: Agung 25 Des 2026 melewati publish publik 0.19.10, langsung Dev 0.20.0 dari fondasi Dev 0.19.10 gabungan. Publish publik berikutnya 0.20.0 sesudah uji lapangan lancar dan persetujuan terpisah. Main, README, website tidak disentuh tahap Dev.
- **Tema**: Basic Obsidian Gelap bawaan dan Obsidian Terang, Medium Graphite bentuk Melayang, High Glass bentuk Berlapis. Graphite Tenang tidak dipakai. Nilai config `obsidian`, `obsidian-light`, `graphite`, `glass`; Glass lama bermigrasi ke Glass Berlapis, catatan di Tampilan memberi jalan kembali Obsidian Gelap satu klik. Token bentuk sama semua tema: radius, margin melayang, lebar rail, tinggi topbar; warna permukaan saja beda. Blur Glass hanya panel kecil, bukan sidebar dan topbar. Obsidian Terang memakai teks aksen dan cincin fokus gelap khusus, kuning hanya isian dengan teks gelap. Kontras teks normal target minimal 4,5 banding 1, elemen UI besar minimal 3 banding 1.
- **Sidebar**: Ringkas ikon plus tooltip dan label aksesibel, Lengkap ikon plus nama samping, kelompok kepala kecil lengket, badge kanan lebar tetap. Nama bawah dihapus. Migrasi Tampilkan nama aktif ke Lengkap, mati ke Ringkas, tersimpan `sodium.sidebarMode` dan ikut config. Lengkap menyusut efektif ke Ringkas di jendela sempit dengan hysteresis masuk 1120 keluar 1040 dan selalu Ringkas saat split; pilihan tersimpan tidak ditimpa. Lebar rail 60, 76, atau 184 dikirim ke Rust `set_sidebar_width`, bounds webview dan drawer mengikuti.
- **Pencarian Pengaturan**: indeks sinonim statis lokal `SETTINGS_INDEX` di `ui/main.js`, wajib ditambah tiap pengaturan baru. Contoh tidur, RAM, hemat ke Hidup bareng dan Bebaskan RAM; kunci, PIN, sidik jari ke Keamanan; senyap, jangan ganggu, jadwal ke Mode Senyap dan Jadwal Tenang; iklan, blokir; nama, ikon, tema, terang, gelap ke Tampilan; cadangan, ekspor, impor, pulihkan ke Data. Hasil diumumkan sopan, Esc membersihkan dan fokus kembali kolom, klik hasil melompat seksi, membuka grup, menyorot baris dengan garis dan latar, fokus ke kontrol. Kosong menyebut kata dan menawarkan bersihkan. Query bertahan selama sesi panel tutup buka.
- **Jendela kecil dan fokus**: panel dibatasi lebar area isi sesudah rail, welcome bisa digulir, topbar menyembunyikan zoom dan alat sekunder sebelum nama aktif, margin melayang menyusut jendela kecil atau pendek. Fokus dipulihkan ke elemen setara sesudah render sidebar, Kelola, unduhan, notifikasi; render latar tidak mencuri fokus. Ganti tema fokus tetap pemilih tema, ganti mode fokus tetap tombol mode.
- **Tidak masuk**: pengelompokan ulang Pengaturan, satu tempat per layanan, impor Ferdium, monitor RAM, hibernasi otomatis.
- **Versi dan cabang**: 0.20.0 empat tempat, identitas Dev `id.sodium.dev` / Sodium Dev, label Dev semua tempat, cabang uji `test/v0.20.0-parallel`.

## 65. v0.20.1 — Polish sidebar dan tema, mode Lengkap dibuang (patch, tahap Dev)

- **Keputusan**: uji lapangan Dev 0.20.0 oleh Agung 25 Des 2026, riset tim Zonya, Mika, Aurum, plan `plan-update-sodium-tim-2026-12-25.md`, gas Agung hari yang sama. Panel kanan tidak masuk Dev ini, menyusul sesudah bukti data notifikasi dan peristiwa unduhan WebView2. Main, README, website tidak disentuh, tidak publish.
- **Sidebar ikon saja**: mode Lengkap dibuang, nama samping kepotong dan tampilannya dinilai jelek. Nama layanan di tooltip dan label aksesibel lengkap dengan belum dibaca, aktif, hidup atau tidur, crash. Pemisah kelompok garis dengan tooltip kelompok. Pengguna Lengkap dan Tampilkan nama lama dipindah sekali, kunci `sodium.sidebarMode` dan `sodium.showNames` dihapus dari penyimpanan dan CFG_KEYS, catatan sekali di Pengaturan Tampilan. Impor konfigurasi lama yang membawa kunci itu diabaikan, bukan ditolak.
- **Ikon tanpa frame**: Graphite dan Glass layanan nonaktif, tambah, parkir, kunci, pengaturan diam transparan, frame muncul hover dan selalu muncul fokus keyboard, target klik tidak mengecil. Tombol tambah pengecualian garis putus dengan plus lebih besar. Layanan aktif tanpa frame kuning dan tanpa titik kuning, cukup garis kuning di samping ikon yang sudah ada. Logo gambar dapat alas kontras tipis supaya logo gelap tidak tenggelam.
- **Tema dipertegas**: Graphite matte pekat chrome #17191e garis tegas tanpa gradasi. Glass alpha chrome 0,76, gradasi kuning dan biru tepat di belakang sidebar dan bilah atas, garis putih 0,28, sorotan atas inset putih 18 persen, permukaan teks panel lebih pekat. Blur sidebar dan bilah atas tidak ditambah. Fallback `prefers-reduced-transparency` mematikan gradasi dan memekatkan permukaan. Kontras titik terburuk dihitung lokal: teks paling redup Glass 5,25 banding 1 di gradasi kuning, 6,32 di biru, di atas syarat 4,5.
- **Versi minimalist**: pil Cek pembaruan dan label versi digabung satu teks redup Dev 0.20.1 bisa diklik, hover garis bawah, fokus cincin terlihat, tooltip klik untuk cek pembaruan, titik kuning dan pengumuman pembaca layar bila versi baru, keadaan memeriksa dan sudah terbaru diumumkan sopan.
- **Scrollbar melayang**: scrollbar bawaan daftar layanan disembunyikan, thumb kustom tipis melayang kanan rel muncul hover, scroll, dan fokus di sidebar, hilang sesudah jeda, bisa diseret dengan pointer capture, target seret 12 piksel. Ikon tetap simetris. Cadangan gutter simetris belum dipakai.
- **Versi dan cabang**: 0.20.1 empat tempat, patch karena polish dan pembuangan mode, bukan kemampuan baru. Identitas Dev `id.sodium.dev` / Sodium Dev, cabang uji `test/v0.20.1-parallel` dari `test/v0.20.0-parallel`. Tanpa perubahan Rust, tanpa API crate baru.

## 66. v0.21.0 — Chrome tanpa frame, Glass liquid, sidebar kanan (minor, tahap Dev)

- **Keputusan**: review Agung Dev 0.20.1 25 Des 2026, analisa Zonya, Aurum, Mika, rencana `rencana-dev-sodium-0.21.0-2026-12-25.md`, gas Agung hari yang sama. Lingkup terkunci tiga hal, tidak ada tambahan. Main, README, website tidak disentuh, tidak publish.
- **Chrome tanpa frame**: satu aturan Graphite dan Glass, zoom satu kelompok pil minus persen plus rapat persen klik kembali 100 persen, tambah layanan plus polos lingkaran hover tanpa garis putus, alat bilah atas transparan hover latar membulat fokus cincin jelas, pil unduhan teks kuning tanpa pil. Obsidian tidak diubah.
- **Jarak rapat**: sidebar dan daftar layanan gap 8 ke 4 piksel target tetap 48, bilah atas kelompok 16 ke 8 kiri 8 ke 4 zoom 4 ke 2 label persen 54 ke 44 angka tabular, alat target minimal 36 tetap.
- **Glass liquid diam**: alpha chrome 0,68, sorotan tepi atas inset putih 35 persen, bayangan dalam bawah, garis tepi putih gradasi, kilau diagonal lembut, gradasi belakang chrome diperkuat, radius sidebar 22 bilah atas 18, bayangan luar biru gelap. Tanpa blur sidebar dan bilah atas, tanpa animasi, tanpa kilau mouse. Kontras dihitung latar gradasi aplikasi paling terang: teks 13,1 muted 8,18 faint 6,87 banding 1. Fallback `prefers-reduced-transparency` permukaan pekat tanpa gradasi, `prefers-reduced-motion` animasi panel mati.
- **Sidebar kanan**: panel notifikasi dan unduhan yang ada menjadi panel geser melayang dari kanan bawaan tertutup, lebar 360 piksel, margin tepi, sudut membulat, bayangan, tombol bilah atas dengan badge tetap. Strip kanan tetap diambil dari layanan karena panel HTML tidak bisa menimpa webview native, jadi layanan menyusut selebar panel. Escape menutup termasuk pin, fokus keyboard kembali tombol pembuka. Isi lain tidak masuk versi pertama.
- **Versi dan cabang**: 0.21.0 empat tempat, minor karena sidebar kanan kemampuan baru. Identitas Dev `id.sodium.dev` / Sodium Dev, cabang uji `test/v0.21.0-parallel` dari `test/v0.20.1-parallel`. Perubahan Rust hanya angka lebar drawer 380 ke 360 mengikuti CSS, tanpa API crate baru.

## 67. v0.21.1 — Panel kanan Glass liquid dan garis frame utuh (patch, tahap Dev)

- **Keputusan**: review Agung Dev 0.21.0 25 Des 2026, analisa Zonya, Aurum, Mika, gas Agung hari yang sama. Koreksi Agung: bukan header kepotong, frame panel garisnya terlihat tidak lengkap. Dua butir saja, main, README, website tidak disentuh, tidak publish.
- **Glass panel kanan**: alpha panel 0,80, sorotan inset tepi atas dan kiri, bayangan dalam bawah, kilau diagonal tepi, radius 22, gradasi latar kanan belakang panel diperkuat. Kartu notifikasi dan unduhan lebih pekat tenang, sorotan di tepi bukan melintasi teks. Kontras titik paling terang dihitung lokal tumpukan gradasi terburuk: panel teks 9,36 muted 5,85 faint 4,91, kartu faint 4,60 banding 1. Fallback `prefers-reduced-transparency` permukaan pekat.
- **Garis frame utuh**: garis gradasi panel digambar lapisan border-box, utuh semua sisi termasuk atas dan sudut tidak putus. Header padding atas 14 samping 16 tinggi minimal 48, tombol pin, menu, tutup target 38, cincin fokus di dalam panel utuh.
- **Versi dan cabang**: 0.21.1 empat tempat, patch polish. Identitas Dev `id.sodium.dev` / Sodium Dev, cabang uji `test/v0.21.1-parallel` dari `test/v0.21.0-parallel`. Tanpa perubahan Rust.
- **Material-glass tim**: bevel berlapis inset sorotan atas dan kiri terang, bayangan bawah dan kanan gelap, lapisan kedua lembut, hairline 1 piksel putih transparan di dalam terpisah garis luar, specular rim gradasi terang sudut kiri atas pudar tengah terang lemah kanan bawah utuh semua sisi. Token panel dan chrome terpisah, panel besar pola Frosted lebih pekat, chrome ramping lebih jernih, saturate backdrop panel kecil 1,3, tint sedikit berwarna. Refraksi, dispersi, SVG, blur besar, animasi kilau ditolak.

## 68. v0.21.2 — Rounded frame panel Graphite dan Glass terpotong (patch, tahap Dev)

- **Keputusan**: laporan Agung 25 Des 2026 sesudah uji Dev 0.21.1, rounded frame panel tema Glass dan Graphite masih terpotong. Patch CSS saja, main, README, website tidak disentuh, tidak publish.
- **Sebab**: strip kanan Rust `drawer_width` 360 piksel, panel CSS lebar 360 plus `right: var(--float-gap)` 10 piksel total 370, sisi kiri panel 10 piksel tertutup webview native sehingga sudut membulat kiri terpotong. Sidebar dan topbar geometri aman.
- **Fix**: drawer Graphite dan Glass lebar `calc(min(360px, calc(100vw - var(--rail-w) - 32px)) - var(--float-gap) * 2)`, panel 340 jarak kiri kanan 10 simetris di dalam strip 360, jendela kecil float-gap 5 panel menyesuaikan simetris. Obsidian dan Obsidian Terang tetap lebar 360 right 0 radius 0. Animasi drawerIn translateX 14 ke 6 dan drawerOut 10 ke 6 supaya sudut tidak masuk wilayah layanan saat bergerak, kurangi gerakan tetap mati. Bayangan luar panel Graphite dan Glass digeser kanan sebaran dikecilkan `--shadow:6px 10px 16px` supaya tidak terpotong strip di tepi kiri. Isi menyusut 20 piksel, header dan baris perlu cek nama panjang dan badge. Tanpa perubahan Rust, tanpa ubah isi Glass lain.
- **Versi dan cabang**: 0.21.2 empat tempat, patch bug. Identitas Dev `id.sodium.dev` / Sodium Dev, cabang uji `test/v0.21.2-parallel` dari `test/v0.21.1-parallel`.

## 69. v0.22.0 — Import custom theme satu aktif, galeri website (minor, tahap Dev)

- **Keputusan**: Agung 25 Des 2026 gas import custom theme, lalu mengoreksi galeri tidak di aplikasi, galeri di website Sodium, aplikasi cukup mengarahkan user ke website supaya tema baru tidak perlu rombak build. Satu tema custom aktif dipilih Agung, impor baru menggantikan sesudah pratinjau disetujui. Main publik v0.19.9, README, website live tidak disentuh tahap Dev, tidak publish.
- **Format**: file `.sodium-theme.json` maksimal 64 KB, `schemaVersion: 1`, nama maksimal 60, penulis maksimal 60, `baseTheme` salah satu obsidian, obsidian-light, graphite, glass. Token warna daftar izin bg, chrome, panel, raised, hover, pressed, border, borderStrong, borderDash, text, text2, muted, faint, accent, accentDim, accentText, focusRing, dangerBg, dangerBgHover, dangerText, opsional accentHover, accentPress, onAccent, badge. Radius 0 sampai 28, blur 0 sampai 24, permukaan blur alpha minimal 0,55, bayangan hanya objek terstruktur x y blur color rentang aman. Kunci tidak dikenal, `__proto__`, constructor, url, expression, titik koma, kurawal ditolak dan dilaporkan. Geometri rail, topbar, float-gap, panel, ikon tidak dibuka.
- **Penerapan**: token setProperty satu per satu di atas baseTheme, tidak menyisipkan stylesheet. Aksen hover, press, teks di atas aksen diturunkan bila token opsional kosong. Blur custom hanya drawer, picker, menu, toast. Mode kontras tinggi Windows mematikan blur custom dan menang.
- **Alur**: Pengaturan Tampilan tombol Lihat galeri tema membuka alamat tetap https://aindranto.github.io/sodium-website/tema/ di browser bawaan, label tautan luar, alamat tidak bisa diubah file atau config. Impor tema validasi, pratinjau sementara, nama bisa diganti, peringatan kontras pasangan teks permukaan muted faint badge fokus danger, blokir hanya teks utama sama latar, fokus tidak terlihat, danger tidak beda. Pakai dan Simpan menggantikan satu aktif, Batal kembali persis tema sebelumnya. Nama aktif tampil, ekspor tema aktif, hapus kembali base, kembali Obsidian Gelap satu klik. Pilihan tema bawaan tetap, tema custom tampil sebagai pilihan Custom nama tema.
- **Penyimpanan**: `sodium.customTheme` masuk CFG_KEYS, ikut config mirror dan ekspor, `sodium.theme` bernilai custom saat aktif. Impor config keseluruhan memvalidasi tema dengan validator sama, tema tidak sah dibuang, tema custom tanpa tema sah jatuh bawaan. Data rusak saat mulai jatuh base atau Obsidian, bukan kosong. Rust hanya dialog file tema pola rfd lama, impor cap 64 KB, ekspor nama file disanitasi basename.
- **Contoh**: Kopi Susu basis Graphite, Laut Dalam basis Glass, Kertas basis Obsidian Terang lolos validator aplikasi tanpa peringatan kontras sesudah faint Kertas digelapkan ke #6b5d45. File jahat kunci asing, url, CSS break, proto, geometri, radius, blur alpha, skema baru, token hilang, teks sama latar, fokus hilang, danger sama ditolak harness lokal.
- **Website**: halaman /tema/ disiapkan di tree website lokal dari remote live v0.19.9, kartu pratinjau sidebar topbar panel badge dari token, filter terang gelap, unduh JSON tiga tema, petunjuk tiga langkah, versi minimum rilis berikutnya yang memuat impor tema, belum deploy live menunggu keputusan publish.
- **Versi dan cabang**: 0.22.0 empat tempat, minor kemampuan baru. Identitas Dev `id.sodium.dev` / Sodium Dev, cabang uji `test/v0.22.0-parallel` dari `test/v0.21.2-parallel`.
- **Rilis produksi v0.22.0 (25 Des 2026)**: Agung gas publish sesudah Dev 0.22.0 terkirim. Rilis publik ini gabungan isi Dev 0.19.10 sampai 0.22.0, publish 0.19.10, 0.20.x, dan 0.21.x dilewati. Tree produksi `~/workspace/sodium-batch-02200/` dari tree Dev 0.22.0, identitas dikembalikan produksi `id.sodium.desktop` / Sodium, label versi Sodium v0.22.0 tanpa Dev, jalur folder data bantuan PIN `id.sodium.desktop`, ikon spiral produksi titik penuh dari `scripts/pasang-ikon.js` karena productName tanpa Dev. README Versi terbaru 0.22.0 dengan butir tiga tingkat tema, tema custom galeri website, panel kanan melayang, pencarian Pengaturan. Website galeri /tema/ deploy bersama rilis ini, keterangan versi minimum tersedia mulai v0.22.0.

## 70. v0.23.0 — Dwibahasa Indonesia dan Inggris (minor, tahap Dev)

- **Keputusan**: Agung 25 Des 2026 gas Sodium Dev 0.23.0 dwibahasa Indonesia Inggris plus website minimal dwibahasa disiapkan. Fondasi produksi v0.22.0 main `ac042d5`. Tahap Dev, main aplikasi, README produksi, website live tidak disentuh, tidak publish. Cabang uji aplikasi `test/v0.23.0-parallel`, cabang website `test/dwibahasa`, keduanya belum merge dan belum deploy.
- **Kamus**: tanpa framework, satu berkas per bahasa `ui/lang/id.js` dan `ui/lang/en.js`, kunci semantik sama, Indonesia sumber. Teks statis HTML memakai `data-i18n` dan varian atributnya. Teks dinamis memakai `t("kunci", {nama})` placeholder bernama, jamak Inggris `.one`/`.other` dipilih `Intl.PluralRules`. Kunci Inggris hilang jatuh Indonesia, tidak tampil kosong atau nama kunci. String dinamis lama yang masih ditulis Indonesia oleh `main.js` diterjemahkan lapisan runtime `ui/i18n.js`: peta persis dari kamus plus pola berparameter, teks asli disimpan supaya ganti bahasa bolak-balik memulihkan Indonesia persis. Nama layanan, nama kelompok, nama tema custom, isi notifikasi, nama berkas unduhan, dan isi webview tidak diterjemahkan.
- **Pilihan dan migrasi**: Pengaturan Umum grup Bahasa, pilihan Ikut sistem, Bahasa Indonesia, English. Ganti langsung tanpa restart, panel dan fokus dipertahankan, `document.documentElement.lang` mengikuti. `sodium.language` bernilai `auto`, `id`, atau `en`, masuk `CFG_KEYS`, ikut mirror config, ekspor, dan impor tervalidasi. Config lama yang sudah punya data tetapi belum punya bahasa dimigrasi Indonesia eksplisit. Pengguna baru tanpa config Ikut sistem: sistem Inggris menjadi English, sistem lain Indonesia. Nilai rusak jatuh Indonesia, impor tidak gagal karena bahasa. Tanggal, jam, dan angka memakai locale Intl aktif (`id-ID` atau `en-GB`), Jadwal Tenang tetap 24 jam di dua bahasa.
- **Cakupan chrome**: sidebar, bilah atas, tooltip, Pengaturan enam seksi, panel notifikasi dan unduhan, dialog, welcome, layar kunci, toast, label aria, galat, tema custom, Jadwal Tenang, Pemblokir, dan hotkey mengikuti bahasa aktif. Pencarian Pengaturan mengindeks sinonim dua bahasa sekaligus, jadi tidur dan sleep, senyap dan quiet, kunci dan lock ketemu apa pun bahasa aktif. Glosarium terkunci: Hidup bareng menjadi Keep awake, Bebaskan RAM menjadi Free up RAM, Mode Senyap menjadi Quiet mode, Jadwal Tenang menjadi Quiet schedule, Pemblokir menjadi Ad blocker. Obsidian, Graphite, dan Glass tetap.
- **Rust**: frontend mengirim bahasa aktif ke command `set_app_language`, tray menu dibangun ulang saat bahasa ganti. Label tray, judul dan filter dialog file, prompt Windows Hello, sebab unduhan terputus, dan pesan galat sistem yang dikenal mengikuti bahasa aktif. Pesan penjaga folder data dibaca dari `sodium.language` tersimpan sebelum UI hidup; hanya `en` eksplisit yang menjadi Inggris, `auto` memakai Indonesia sampai UI mendorong bahasa aktif. Catatan rilis dari server dan galat sistem operasi diteruskan apa adanya.
- **Uji lokal**: `scripts/cek-bahasa.js` gagal bila kunci, placeholder, atau jamak id/en tidak sepasang, kunci `data-i18n` dan `t()` hilang, glosarium berubah, atau string Indonesia hardcoded belum tercakup kamus/pola dan belum ditinjau sebagai pengecualian. Script yang sama mencetak laporan pseudo-localization Inggris diperpanjang 40 persen: teks terpanjang, label pendek yang jauh lebih panjang, rasio panjang en/id. `node --check` semua JS dan harness logika migrasi, jamak, pola, dan nama yang tidak diterjemahkan lolos lokal. Uji lapangan Windows belum dilakukan, tidak diklaim lolos.
- **Website minimal**: halaman unduhan dan galeri tema disiapkan dwibahasa di cabang `test/dwibahasa` dengan halaman Inggris sejajar `/en/download/` dan `/en/tema/` plus pemilih bahasa. Judul, tombol, syarat, dan petunjuk impor tema dua bahasa. Build lokal lolos, belum deploy, README Inggris belum dibuat, website penuh menyusul.
- **Versi dan identitas**: 0.23.0 empat tempat, minor karena dwibahasa kemampuan baru. Identitas Dev `id.sodium.dev` / Sodium Dev, label Dev di judul jendela, tray, welcome, Pengaturan, dan jalur folder data bantuan PIN. Installer NSIS/MSI dwibahasa dan screenshot website Inggris menyusul terpisah.

## 71. Rel kanan ramping tetap (Dev 0.23.1)

- Pilihan Agung 25 Des 2026: rel kanan tetap selalu terlihat lebar 52, ikon saja notifikasi dan unduhan, badge tetap, tombol bilah atas dipindah ke rel tanpa dobel.
- Klik ikon membuka panel di kiri rel, klik sama menutup, klik lain ganti panel, Escape menutup fokus kembali ikon rel. Aturan lama persis, klik di luar panel termasuk layanan dan area rel kosong menutup panel sementara, unduhan di atas pin kembali ke notifikasi pin, notifikasi dipin tetap terbuka.
- Geometri layanan selalu menyusut 52. Panel terbuka menambah strip 360 di kiri rel, Graphite Glass panel 340 jarak float-gap simetris sudut utuh, Obsidian nempel rel radius 0. Split, welcome, link bar, popup, crash panel mengurangi rel kanan.
- Aktif garis aksen sisi kiri ikon tanpa frame Graphite Glass, hover fokus frame. Tema custom rel memakai token chrome dan blur custom. Tooltip aria dwibahasa, kamus 698 kunci sepasang.

- **Rilis produksi v0.23.1 (25 Des 2026)**: Agung gas publish sesudah Dev 0.23.1 terkirim. Gabungan dwibahasa 0.23.0 dan rel kanan 0.23.1, publish 0.23.0 terpisah dilewati. Tree produksi `~/workspace/sodium-batch-02301/` dari tree Dev, identitas produksi `id.sodium.desktop` / Sodium, label Sodium v0.23.1 tanpa Dev, jalur folder data bantuan PIN `id.sodium.desktop`. README Versi terbaru 0.23.1. Website unduhan dan galeri dwibahasa deploy bersama rilis ini.

## 72. DNS aman dan adblock full (Dev 0.24.0, DICABUT, lihat seksi terakhir)

- **Persetujuan dan fondasi**: Agung gas satu paket full sesudah publish dwibahasa, adblock bawaan nyala. Fondasi main v0.23.1 commit `3677ffe379e883a4b08bb197667d7da12069cfba`, tree Dev `sodium-batch-02400-dev`, versi 0.24.0, identitas `id.sodium.dev` / Sodium Dev. Main tidak disentuh, tidak publish, workflow tidak diedit. Cabang uji `test/v0.24.0-parallel`, PR draft hanya CI.
- **DNS**: Pengaturan > Umum > Jaringan, Sistem bawaan atau Cloudflare 1.1.1.1, tanpa custom DNS. `sodium.dnsMode` masuk CFG_KEYS, mirror, ekspor, dan impor tervalidasi; nilai rusak jatuh Sistem. Rust membaca config sebelum webview pertama. Mode Sistem tidak memasang argumen custom supaya default wry tetap persis. Mode Cloudflare memasang argumen lengkap termasuk default wry dan `--enable-features=DnsOverHttps:Fallback/true/Templates/https%3A%2F%2Fcloudflare-dns.com%2Fdns-query` ke UI, layanan, dan popup. Ganti pilihan wajib restart, UI membandingkan pilihan tersimpan dengan mode aktif Rust, ada tombol kembali ke Sistem, restart sekarang, dan uji resolver `https://one.one.one.one/help` di popup Sodium. Penjelasan dwibahasa menyebut Cloudflare dapat melihat domain, bukan VPN, intranet dan captive portal dapat gagal, fallback sistem. Flag Chromium ini belum terbukti dihormati WebView2; jangan klaim resolver berubah sebelum uji Windows menunjukkan DoH aktif, termasuk profil lama, profil kedua, popup, fallback, dan capture port 53.
- **Adblock full**: bawaan nyala, satu engine Brave adblock-rust 0.14.0 MPL-2.0 bersama semua layanan. Snapshot EasyList 202612251402, EasyPrivacy 202612251402, ABPindo 202612251254, dan resource Brave commit `c69c8156e8eaa3bdf66545127e3c1915fe7dd7a9` dibundel offline. Layanan dan popup baru mulai `about:blank`, handler `WebResourceRequested` dipasang sebelum navigasi URL asli, memakai filter source-kinds semua sumber bila runtime mendukung supaya service worker, shared worker, dan iframe beda origin ikut tertangkap, dengan fallback filter dokumen lama. Fetch dan EventSource dipetakan ke `xmlhttprequest` sesuai string yang dikenali engine. EasyList dan EasyPrivacy boleh scriptlet trusted, ABPindo permission nol. Network block, redirect resource, removeparam rewrite, CSP, cosmetic hide, procedural, generic class/id, dan scriptlet document-start berjalan dari engine yang sama. Scriptlet hanya resource resmi terpini hash. FrameCreated dan frame WebMessageReceived menangani cosmetic iframe. Semua error handler fail-open.
- **Kontrol**: toggle global, jeda 15 menit dan lanjutkan, pengecualian per layanan dari menu klik kanan dan dialog edit, laporkan rusak tanpa path/query/cookie/isi halaman, status mesin, sumber dan versi daftar, statistik sesi, update manual dan cek harian, rollback. Skrip YouTube lama tetap ekstra di bawah global dan mati bila global mati atau layanan dikecualikan untuk webview baru. Perubahan jaringan live; cosmetic/scriptlet yang sudah jalan perlu muat ulang layanan untuk hasil penuh.
- **Update dan cache**: UI fetch HTTPS EasyList, EasyPrivacy, ABPindo dengan timeout, batas ukuran, dan SHA-256. Rust validasi ulang ukuran, header, judul, versi digit, baris, dan checksum, membangun engine baru sebelum file lama disentuh, mencadangkan `.bak`, menulis daftar, engine terkompilasi, dan metadata atomik per file, metadata terakhir, lalu menukar engine. Gagal fetch, validasi, build, atau tulis meninggalkan daftar dan engine lama tetap jalan. Cache di folder data `adblock/`, bukan profil layanan. Daftar filter tidak masuk CFG_KEYS, ekspor, atau impor.
- **Config**: `sodium.adblock`, `sodium.adblockPausedUntil`, dan `sodium.adblockInfo` masuk CFG_KEYS. Pengecualian layanan disimpan field `adblock: "off"` pada objek layanan sehingga ikut mirror, ekspor, dan impor. Impor menormalisasi DNS, global, pause, info, dan field per layanan; DNS impor tidak aktif tanpa restart.
- **Dwibahasa dan pencarian**: kamus naik menjadi 760 kunci id/en paritas. Sinonim pencarian mencakup DNS, resolver, Cloudflare, DoH, jaringan, network, privasi, privacy, iklan, ads, blokir, blocker, tracker, pelacak, pengecualian, exception, jeda, pause, daftar, filter, dan update.
- **Lisensi**: atribusi di aplikasi, README, dan `adblock/LICENSES.md`. EasyList dan EasyPrivacy oleh The EasyList authors, ABPindo oleh The ABPindo authors, daftar dual licence GPLv3 atau lebih baru dan CC BY-SA 3.0 atau lebih baru. Resource Brave turunan uBlock Origin adalah gerbang lisensi sebelum publish produksi; Dev ini bukan keputusan lisensi final.
- **Belum terbukti**: resolver WebView2, race document-start di Windows, perilaku layanan nyata, RAM, start dingin, dan CPU lawan baseline. Installer dan engine bytes/build ms diukur dari artefak dan status aplikasi; angka RAM Windows tidak dikarang.


## 73. Patch WhatsApp blank (Dev 0.24.1)
- Laporan Agung WhatsApp blank hitam Dev 0.24.0. Dokumen utama tidak pernah diblokir kosong. Domain inti katalog dilindungi network cosmetic scriptlet kecuali jalur iklan jelas, WhatsApp whatsapp.com dan whatsapp.net aman. Fixture WhatsApp dokumen script websocket media wam lolos, iklan fixture tetap blokir.


## Cabut adblock penuh dan log startup berkas (Dev 0.24.1, 28 Des 2026)

- Keputusan Agung: balik tanpa adblock penuh, UI Dev dipertahankan, skrip ekstra YouTube lama `adblock/youtube.js` dan `adblock/manifest.json` dipertahankan seperti v0.23.1. DNS dan Cloudflare tetap tidak ada, resolver mengikuti sistem.
- Dicabut: engine Brave adblock-rust, crate `adblock`, `privacy.rs`, daftar EasyList EasyPrivacy ABPindo, brave-resources, bridge cosmetic, watcher jaringan, injeksi scriptlet dan cosmetic, warm startup, perintah invoke adblock penuh, Pengaturan adblock penuh, pengecualian per layanan, jeda, lapor rusak, CSP easylist, kunci bahasa adblock penuh.
- Antre layanan langsung muat satu-satu dengan status Menunggu, Memuat, Siap, Gagal. Tidak ada tunggu engine, tidak ada tombol Matikan adblock.
- Config lama: kunci `sodium.adblock`, `sodium.adblockPausedUntil`, `sodium.adblockInfo`, dan field pengecualian layanan diabaikan saat baca dan impor. Tidak error, tidak dihapus paksa dari berkas pengguna, tidak ditulis lagi.
- Log startup berkas `startup.log` di folder data aplikasi, append, flush tiap baris, rotasi di atas 256 KB menjadi `startup.log.old`. Isi hanya nama tahap dan durasi: data guard, geometri, window, shortcut, notifikasi, sebelum dan sesudah add_child UI, tray, setup, render pertama UI, heartbeat stale. Tanpa isi config, PIN, token, atau cookie.
- Seksi 72 dan patch adblock sesudahnya adalah catatan sejarah, bukan janji fitur. README tidak lagi menjanjikan adblock penuh atau Cloudflare.
