# Sodium

**Semua aplikasi chat dan layanan web kamu, dalam satu jendela yang ringan.**

Suka ide Ferdium, tapi capek sama RAM-nya? Sodium adalah pembangunan ulang ide itu dari nol: WhatsApp, Telegram, email, marketplace, sampai AI Studio tinggal dalam satu aplikasi Windows yang kecil — installernya cuma sekitar 2 MB — dan pemakaian RAM-nya dijaga tetap rendah dengan satu aturan sederhana: **kamu yang menentukan berapa layanan boleh hidup bersamaan.**

### [⬇ Unduh versi terbaru](https://github.com/aindranto/Sodium/releases/latest)
Versi terbaru: **0.23.1** — lihat [catatan rilis](https://github.com/aindranto/Sodium/releases/latest).
Website resmi: https://aindranto.github.io/sodium-website/

Logo baru sejak 0.19.9: spiral obat nyamuk dengan titik kuning di ujung luar. Satu garis untuk semua layanan, satu titik kuning untuk yang sedang hidup. Gulungannya adalah layanan lain yang ditidurkan di dalam untuk menghemat RAM, titik kuningnya satu layanan yang hidup sekaligus satu elektron terluar sodium.

Untuk Windows 10/11 (memakai WebView2 yang sudah terpasang di Windows). Sodium Windows-first: Windows adalah target utama; Linux dan Mac menyusul lewat jalur porting per fase.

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
- **Panel Notifikasi terpusat**: notifikasi dari semua layanan terkumpul dalam satu laci; klik satu notifikasi untuk pindah ke layanannya. Riwayatnya tersimpan walau aplikasi ditutup.
- **Pin panel notifikasi**: sematkan panelnya supaya tetap terbuka sambil pindah-pindah layanan, misalnya memantau notifikasi order sambil bekerja. Membuka unduhan menukar isi panel untuk sementara, klik di luar mengembalikan daftar notifikasi.
- Notifikasi Windows tetap muncul seperti biasa, sama seperti di browser.
- **Mode Senyap + Jadwal Tenang**: bisukan semua notifikasi untuk 30 menit, 2 jam, semalaman, atau terjadwal tiap malam — panel tetap mencatat semuanya untuk dibaca nanti.
- Izin notifikasi serta mikrofon/kamera diatur **per layanan**, termasuk jendela panggilan yang dibuka layanan itu: panggilan suara dan video, juga ganti kamera di tengah panggilan, mengikuti kebijakan layanan asalnya. Layanan yang kamu setel Tolak tetap tidak dapat kamera.

### Unduhan yang kelihatan progresnya
- **Panel unduhan berbentuk laci** dengan bar progres dan persen asli, ukuran, dan kecepatan unduh.
- **Jeda, Lanjut, dan Batal** per unduhan; **Buka file** atau **Buka folder** langsung dari panel.
- Layanan yang sedang mengunduh tidak ditutup otomatis sampai unduhannya selesai.
- Unduhan yang sudah penuh tetapi statusnya macet di Sedang berjalan diselesaikan sendiri oleh penjaga unduhan: byte dan ukuran berkas di disk diperiksa ulang, lalu barisnya pindah ke selesai tanpa perlu menekan Batal.

### Kerja cepat
- **Split view**: dua layanan berdampingan dalam satu jendela (untuk layar lebar).
- **Quick Switcher** — tekan **Alt+Space**, ketik nama layanan, Enter. Atau pindah langsung dengan **Ctrl+1..9**, atau ke layanan sebelum/berikutnya sesuai urutan sidebar dengan **Ctrl+Tab** / **Ctrl+Shift+Tab**.
- **Tombol kembali, maju, dan salin alamat** di bar atas, seperti browser biasa, untuk layanan yang halamannya berpindah-pindah seperti marketplace. Keadaan tombolnya mengikuti riwayat halaman yang sebenarnya.
- Tarik & letakkan file langsung ke halaman layanan, sama seperti di browser.
- Sodium bersembunyi di system tray saat jendela ditutup — layanan dan notifikasi tetap berjalan.

### Kalau layanan berhenti
- **Pemulihan crash**: bila proses sebuah layanan berhenti, Sodium memulihkannya otomatis satu kali dan menampilkan panel pemulihan bila terulang, bukan layar kosong tanpa penjelasan. Sesi login tetap tersimpan karena folder profil layanannya tidak berubah.

### Rapi, dan bisa diatur sesukamu
- **Panel Pengaturan terpadu** (gir di bawah sidebar, atau **Ctrl+,**): layanan, kelompok, tampilan, adblock, sampai ekspor/impor — semua dalam satu panel. Grup Pengaturan bisa dilipat (bawaan tertutup, statusnya diingat), pengaturannya memakai saklar, dan daftar layanannya bisa disaring menurut nama, alamat, atau kelompok.
- **Tiga tingkat tema**: Basic Obsidian Gelap dan Obsidian Terang, Medium Graphite, High Glass dengan permukaan berlapis — pilih di Pengaturan > Tampilan. Sidebar cukup ikon dengan tooltip, penanda layanan aktif garis kuning di samping ikon.
- **Dua bahasa**: Bahasa Indonesia dan English, ganti langsung tanpa restart di Pengaturan > Umum > Bahasa. Pengguna lama tetap Bahasa Indonesia, pengguna baru mengikuti bahasa sistem.
- **Rel kanan tetap**: ikon notifikasi dan unduhan selalu terlihat di rel ramping kanan, klik untuk membuka panelnya, klik di luar panel untuk menutup, notifikasi bisa dipin tetap terbuka.
- **Tema custom**: impor satu tema aktif dari file `.sodium-theme.json` di Pengaturan > Tampilan, dengan pratinjau sebelum dipakai dan peringatan kontras. Galeri tema siap unduh ada di [website Sodium](https://aindranto.github.io/sodium-website/tema/), tema baru di galeri tidak perlu menunggu rilis aplikasi.
- **Panel kanan melayang**: notifikasi dan unduhan tampil sebagai panel geser dari kanan, bawaan tertutup, bisa di-pin tetap terbuka.
- **Pencarian Pengaturan**: ketik kata seperti tidur, RAM, PIN, atau tema, lalu lompat langsung ke pengaturan yang dicari. Pintasan ganti cepat juga bisa diganti dari Alt+Space bila bentrok dengan aplikasi lain.
- **Kunci aplikasi** dengan PIN dan Windows Hello — tombol gembok di sidebar, dan pilihan kapan kunci aktif (saat aplikasi dibuka lagi atau setelah tidak aktif).
- Ikon layanan memakai logo brand asli atau glyph bersih **tanpa emoji**, dan bisa kamu atur sendiri: unggah gambar, pilih warna tile, sampai geser **slider hue** untuk mewarnai ulang ikon.
- **Zoom per layanan** 50%–200%, tersimpan permanen.
- **DNS aman pilihan**: Pengaturan > Umum > Jaringan menyediakan Sistem sebagai bawaan atau Cloudflare 1.1.1.1. Pilihan Cloudflare meminta WebView2 memakai DNS over HTTPS dengan cadangan DNS sistem dan wajib restart Sodium. Cloudflare dapat melihat nama domain yang ditanyakan, ini bukan VPN, dan situs internal kantor atau login Wi-Fi publik dapat gagal. Tombol Uji resolver membuka halaman pemeriksaan Cloudflare di popup Sodium. Dukungan flag ini di WebView2 masih harus dibuktikan di Windows sebelum diklaim aktif.
- **Pemblokir iklan bawaan nyala, bukan full**: satu mesin Brave adblock-rust untuk semua layanan memakai EasyList, EasyPrivacy, dan ABPindo. Dokumen utama tidak pernah diblokir, 29 domain layanan inti dan 10 host CDN selalu lolos agar layanan utama tidak rusak, jadi iklan dari domain itu sendiri dapat tetap tampil. Blokir jaringan, sembunyi elemen, scriptlet, dan resource pengganti berjalan dari snapshot offline, dengan pengecualian per layanan, jeda global, laporan rusak, pembaruan daftar HTTPS tervalidasi checksum, cache atomik, dan rollback ke daftar baik sebelumnya. Skrip lama khusus YouTube tetap sebagai tambahan. Atribusi dan lisensi ada di Pengaturan > Pemblokir iklan dan `adblock/LICENSES.md`.
- **Ekspor & impor konfigurasi** dalam satu file JSON untuk pindah PC (sesi login tidak ikut berpindah — di PC baru cukup login ulang per layanan). Impor yang gagal tidak merusak konfigurasi yang ada, dan cadangan sebelum impor bisa dipulihkan dari Data & Tentang.
- **Update dari dalam aplikasi**: Sodium memeriksa versi baru secara berkala dan bisa mengunduh serta memasang installernya sendiri, tanpa membuka browser.

## Tampilan

![Layar sambutan Sodium](docs/screenshots/welcome.png)
*Layar sambutan — tiga kartu fitur utama.*

![Pemilih layanan](docs/screenshots/picker.png)
*Pemilih layanan — layanan populer sekali klik, plus custom URL.*

![Split view](docs/screenshots/split-view.png)
*Split view — dua layanan berdampingan dalam satu jendela.*

![Pengaturan layanan](docs/screenshots/settings-layanan.png)
*Pengaturan → Layanan — semua layanan terdaftar, tersusun per kelompok, lengkap dengan status pin dan nonaktif.*

![Panel unduhan](docs/screenshots/downloads-drawer.png)
*Panel Unduhan — riwayat unduhan berkepala hari, dengan tombol Buka file dan Buka folder.*

![Pengaturan keamanan](docs/screenshots/settings-keamanan.png)
*Pengaturan → Keamanan — kunci aplikasi dengan PIN dan Windows Hello, dengan penjelasan batasnya yang jujur.*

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
