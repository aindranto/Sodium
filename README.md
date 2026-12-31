# Sodium

**Semua aplikasi chat dan layanan web kamu, dalam satu jendela yang ringan.**

Suka ide Ferdium, tapi capek sama RAM-nya? Sodium adalah pembangunan ulang ide itu dari nol: WhatsApp, Telegram, email, marketplace, sampai AI Studio tinggal dalam satu aplikasi Windows yang kecil — installernya cuma sekitar 2 MB — dan pemakaian RAM-nya dijaga tetap rendah dengan satu aturan sederhana: **kamu yang menentukan berapa layanan boleh hidup bersamaan.**

### [⬇ Unduh versi terbaru](https://github.com/aindranto/Sodium/releases/latest)
Versi terbaru: **0.28.0** — lihat [catatan rilis](https://github.com/aindranto/Sodium/releases/latest). Yang baru: history notifikasi panel rata tanpa grup, 14 hari, maks 500 total dan 250 per layanan, terenkripsi DPAPI di Windows, Senyap metadata saja, pagination 100 per halaman maks 5 halaman, search memeriksa seluruh 500 tersimpan, filter ikon funnel di kiri kolom search, aksi notifikasi ikon mata dan tempat sampah kanan bawah, command palette Perintah lalu Aktif lalu Nonaktif urut sidebar, loading awal, resize handle pojok dan tepi. Klik entri history membuka layanan pemiliknya, bukan chat tepat. Gmail menampilkan notifikasi yang dikirim Gmail, bukan seluruh inbox. Tema add-on **Midnight New Year** schema 3 tersedia di [galeri tema website](https://aindranto.github.io/sodium-website/tema/), dengan ambient bintang dan confetti di chrome Sodium, countdown di Pengaturan, dan ledakan tengah malam. Tema galeri lain bernama Milk Coffee, Deep Sea, dan Paper.
Website resmi: https://aindranto.github.io/sodium-website/

Logo baru sejak 0.19.9: spiral obat nyamuk dengan titik kuning di ujung luar. Satu garis untuk semua layanan, satu titik kuning untuk yang sedang hidup. Gulungannya adalah layanan lain yang ditidurkan di dalam untuk menghemat RAM, titik kuningnya satu layanan yang hidup sekaligus satu elektron terluar sodium.

Untuk Windows 10/11 (memakai WebView2 yang sudah terpasang di Windows). Sodium Windows-first: Windows adalah target utama. Linux dan macOS belum dirilis resmi.

## Kenapa bisa ringan?

Aplikasi sejenis yang berbasis Electron menggendong Chromium-nya sendiri: ratusan MB hanya untuk cangkangnya, ditambah RAM untuk setiap layanan yang terbuka. Sodium berbeda di dua hal:

- **Dibangun dengan Tauri 2 + WebView2 bawaan Windows.** Tidak ada Chromium yang dibundel, makanya installernya cuma ±2 MB dan cangkang aplikasinya hanya memakai puluhan MB RAM.
- **"Hidup bareng" — batas layanan aktif yang kamu atur sendiri** (1 / 2 / 3 / 5 / ∞, bawaan 1). Layanan di luar batas ditutup *beneran*, bukan disembunyikan. Daftarkan 15 layanan pun, RAM yang terpakai sebatas jumlah yang kamu izinkan hidup. Layanan yang ditutup dibuka lagi dalam 1–3 detik dengan sesi login tetap utuh, dan layanan favorit bisa di-**pin** supaya selalu hidup. Bila RAM sudah menumpuk, satu ketukan **Bebaskan RAM** (menu tray atau Pengaturan > Umum) menutup semua layanan kecuali yang aktif, yang di-pin, yang sedang mengunduh, dan pasangan split.

Hasil ukur di mesin yang sama (WhatsApp + Google AI Studio aktif): **Ferdium 1.022 MB vs Sodium ±860 MB** — dan selisihnya membesar seiring banyaknya layanan yang kamu daftarkan, karena di Sodium layanan yang tidak aktif tidak makan RAM sama sekali.

Uji lapangan 12 Desember 2026 pada Sodium 0.18.1 di PC Intel Core i5-8300H, RAM 15,9 GB, grafis NVIDIA GTX 1050 Ti 4 GB dan Intel UHD 630 mencatat enam profil aktif bersamaan total 1.744 MB working set, sedangkan proses sodium.exe sendiri 13 MB. Penjumlahan working set menghitung memori bersama di tiap proses, jadi total itu batas atas; batas Hidup Bareng bawaan 1 membuat pemakaian harian jauh di bawah angka enam profil tersebut.

## Fitur

### Semua layananmu, satu tempat
- **Katalog 31 layanan populer** — tambahkan dengan sekali klik, atau pakai **custom URL** untuk layanan apa pun.
- **Multi-akun**: duplikat layanan yang sama untuk masuk dengan akun kedua, ketiga, dan seterusnya. Duplikat disisipkan tepat di bawah layanan sumbernya, jadi kelompok tidak terpecah.
- **Kelompok layanan** (mis. "KERJA" dan "PRIBADI") dengan garis pemisah yang jelas di sidebar — dan satu kelompok bisa dihidupkan sekaligus. Nama kelompok bisa diganti dan kelompok bisa digeser seblok, lewat tombol pensil dan panah di header kelompok atau menu klik kanan; nama selalu tampil seluruhnya kapital, huruf dikapitalkan langsung saat diketik, dan nama kelompok lama berubah jadi kapital saat aplikasi dibuka.
- **Layanan nonaktif diparkir**: layanan yang dinonaktifkan tidak memenuhi sidebar, mereka berkumpul di tombol parkir di bawah sidebar. Klik tombolnya, pilih dari grid, layanan aktif lagi dan langsung terbuka dengan sesi login utuh.

### Notifikasi tidak ada yang kelewat
- **Panel Notifikasi terpusat**: history rata tanpa grup, urut terbaru, maks 500 total dan 250 per layanan selama 14 hari. Isi terenkripsi DPAPI di Windows. Pagination 100 per halaman maks 5 halaman, search memeriksa seluruh 500 tersimpan, filter funnel di kiri search, ikon mata membaca isi tersimpan, ikon tempat sampah menghapus satu entri. Klik entri membuka layanan pemiliknya, bukan chat tepat. Gmail apa adanya dari notifikasi Gmail, bukan seluruh inbox.
- **Pin panel notifikasi**: sematkan panelnya supaya tetap terbuka sambil pindah-pindah layanan, misalnya memantau notifikasi order sambil bekerja. Membuka unduhan menukar isi panel untuk sementara, klik di luar mengembalikan daftar notifikasi.
- Notifikasi Windows tetap muncul seperti biasa, sama seperti di browser.
- **Mode Senyap + Jadwal Tenang**: bisukan semua notifikasi untuk 30 menit, 2 jam, semalaman, atau terjadwal tiap malam. Saat Senyap, history hanya menyimpan metadata layanan, chat, waktu, dan jumlah, tanpa isi atau cuplikan.
- Izin notifikasi serta mikrofon/kamera diatur **per layanan**, termasuk jendela panggilan yang dibuka layanan itu: panggilan suara dan video, juga ganti kamera di tengah panggilan, mengikuti kebijakan layanan asalnya. Layanan yang kamu setel Tolak tetap tidak dapat kamera.

### Unduhan yang kelihatan progresnya
- **Panel unduhan berbentuk laci** dengan bar progres dan persen asli, ukuran, dan kecepatan unduh.
- **Jeda, Lanjut, dan Batal** per unduhan; **Buka file** atau **Buka folder** langsung dari panel.
- Layanan yang sedang mengunduh tidak ditutup otomatis sampai unduhannya selesai.
- Unduhan yang sudah penuh tetapi statusnya macet di Sedang berjalan diselesaikan sendiri oleh penjaga unduhan: byte dan ukuran berkas di disk diperiksa ulang, lalu barisnya pindah ke selesai tanpa perlu menekan Batal.

### Kerja cepat
- **Split view**: dua layanan berdampingan dalam satu jendela (untuk layar lebar).
- **Command palette** — tekan **Alt+Space**, ketik nama layanan atau perintah, Enter. Kosong menampilkan Perintah di atas, Aktif urut sidebar, pemisah Nonaktif, lalu Nonaktif urut sidebar. Awalan `>` hanya perintah. Pindah langsung juga bisa dengan **Ctrl+1..9** atau **Ctrl+Tab** / **Ctrl+Shift+Tab**.
- **Tombol kembali, maju, dan salin alamat** di topbar, seperti browser biasa, untuk layanan yang halamannya berpindah-pindah seperti marketplace. Keadaan tombolnya mengikuti riwayat halaman yang sebenarnya.
- Tarik & letakkan file langsung ke halaman layanan, sama seperti di browser.
- Sodium bersembunyi di system tray saat jendela ditutup — layanan dan notifikasi tetap berjalan.
- **Resize handles** tak terlihat di pojok kiri atas, kiri bawah, kanan bawah, dan tepi atas, kiri, kanan, supaya window frameless lebih mudah diubah ukurannya. Pojok kanan atas tetap aman untuk tombol tutup.

### Kalau layanan berhenti
- **Pemulihan crash**: bila proses sebuah layanan berhenti, Sodium memulihkannya otomatis satu kali dan menampilkan panel pemulihan bila terulang, bukan layar kosong tanpa penjelasan. Sesi login tetap tersimpan karena folder profil layanannya tidak berubah.

### Rapi, dan bisa diatur sesukamu
- **Panel Pengaturan terpadu** (gir di bawah sidebar, atau **Ctrl+,**): layanan, kelompok, tampilan, skrip YouTube, sampai ekspor/impor — semua dalam satu panel. Grup Pengaturan bisa dilipat (bawaan tertutup, statusnya diingat), pengaturannya memakai saklar, dan daftar layanannya bisa disaring menurut nama, alamat, atau kelompok.
- **Tema Obsidian rata**: Gelap atau Terang, plus tema custom yang bisa diimpor di Pengaturan > Tampilan. Galeri website menyediakan Milk Coffee, Deep Sea, Paper, dan Midnight New Year. Midnight New Year butuh Sodium v0.28.0, schema 3, ambient hanya di chrome Sodium, countdown Pengaturan, ledakan 20 detik tengah malam, saklar efek, dan gerakan berhenti atau diam saat reduced motion.
- **Kunci aplikasi** dengan PIN dan Windows Hello — tombol gembok di sidebar, dan pilihan kapan kunci aktif (saat aplikasi dibuka lagi atau setelah tidak aktif).
- Ikon layanan memakai logo brand asli atau glyph bersih **tanpa emoji**, dan bisa kamu atur sendiri: unggah gambar, pilih warna tile, sampai geser **slider hue** untuk mewarnai ulang ikon.
- **Zoom per layanan** 50%–200%, tersimpan permanen.
- **Skrip YouTube** untuk menyembunyikan dan melewati iklan di layanan YouTube. Ini skrip khusus YouTube, bukan pemblokir iklan umum.
- **Ekspor & impor konfigurasi** dalam satu file JSON untuk pindah PC (sesi login tidak ikut berpindah — di PC baru cukup login ulang per layanan). Impor yang gagal tidak merusak konfigurasi yang ada, dan cadangan sebelum impor bisa dipulihkan dari Data & Tentang.
- **Update dari dalam aplikasi**: Sodium memeriksa versi baru secara berkala dan bisa mengunduh serta memasang installernya sendiri, tanpa membuka browser.

## Tampilan

![Sodium v0.28.0 layar sambutan dan panel history notifikasi tema Midnight New Year / Sodium v0.28.0 welcome screen and notification history panel with the Midnight New Year theme](docs/screenshots/sodium-0.28.0-welcome-notifications.svg)
*Layar sambutan Sodium v0.28.0 dengan panel history notifikasi dan tema Midnight New Year. / Sodium v0.28.0 welcome screen with the notification history panel and Midnight New Year theme.*

![Sodium v0.28.0 WhatsApp split view dan panel history notifikasi tema Midnight New Year / Sodium v0.28.0 WhatsApp split view and notification history panel with the Midnight New Year theme](docs/screenshots/sodium-0.28.0-split-notifications.svg)
*Split view dan history notifikasi Sodium v0.28.0, pagination halaman terlihat di kaki panel. / Sodium v0.28.0 split view and notification history, with page pagination in the panel footer.*

![Sodium v0.28.0 Pengaturan Keamanan kunci PIN / Sodium v0.28.0 Security settings and PIN app lock](docs/screenshots/sodium-0.28.0-settings-security.svg)
*Pengaturan Keamanan Sodium v0.28.0, kunci aplikasi dengan PIN dan penjelasan batasnya. / Sodium v0.28.0 Security settings, PIN app lock with an honest explanation of its limits.*

![Sodium v0.28.0 pemilih layanan tema Midnight New Year / Sodium v0.28.0 service picker with the Midnight New Year theme](docs/screenshots/sodium-0.28.0-choose-service.svg)
*Pemilih layanan Sodium v0.28.0, katalog sekali klik plus custom URL. / Sodium v0.28.0 service picker, one-click catalog plus custom URL.*

![Sodium v0.28.0 layanan nonaktif tema Midnight New Year / Sodium v0.28.0 inactive services with the Midnight New Year theme](docs/screenshots/sodium-0.28.0-inactive-services.svg)
*Layanan nonaktif Sodium v0.28.0 diparkir di grid dan bisa diaktifkan lagi. / Sodium v0.28.0 inactive services are parked in a grid and can be activated again.*

## Cara pasang

1. Unduh `Sodium_..._x64-setup.exe` dari [halaman Releases](https://github.com/aindranto/Sodium/releases/latest).
2. Jalankan installernya. Karena Sodium belum ditandatangani secara digital, Windows SmartScreen mungkin muncul — klik **More info → Run anyway**.
3. Pilih layanan pertamamu dari katalog. Selesai — layanan berikutnya tinggal tambah lewat tombol "+".

## Privasi

Semua data dan sesi login tersimpan **lokal di PC kamu** (folder profil per layanan di `%APPDATA%`). Sodium tidak punya server, tidak butuh akun, dan tidak mengirim datamu ke mana pun.

## Pengembangan

Persyaratan: [Rust](https://www.rust-lang.org/tools/install), Node 20+, dan runtime WebView2 (sudah terpasang di Windows 11).

```bash
npm install
npm run dev     # mode pengembangan
npm run build   # hasil installer di src-tauri/target/release/bundle
```

Rancangan lengkap dan alasan di balik keputusan desainnya ada di [docs/BLUEPRINT.md](docs/BLUEPRINT.md).

## Lisensi

MIT. Sodium adalah reimplementasi *clean-room* yang terinspirasi konsep [Ferdium](https://github.com/ferdium/ferdium-app) (Apache-2.0), bukan fork dari kodenya — terima kasih kepada komunitas Ferdium atas idenya.

Asal nama: Ferdium memakai nama unsur kimia, jadi versi ringannya adalah **Sodium** — unsur sungguhan (`Na`), salah satu logam paling ringan. **So**dium, untuk **So**cial.
