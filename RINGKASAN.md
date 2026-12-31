# Snapshot Sodium Dev 0.27.18

Cabang `test/base-v0.19.9-dev`. Basis Dev 0.27.17 commit `1df59c13996cda5b0e5331e8a40897a696adc5ad`. Main `744619fd6f8e566e57ede56c84bb95df4611b6f4` v0.25.0 tidak disentuh. Tidak publish, tidak merge, tidak tag, tidak rilis, website tidak diubah. Pengecekan hanya Floria. Panel rata tanpa grup dari 0.27.8 tetap.

Identitas Dev: productName Sodium Dev, identifier `id.sodium.dev`, versi 0.27.18 di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan paket sodium di `src-tauri/Cargo.lock`. README dan website tidak diubah pada Dev ini.

Keputusan Agung 30 Des 2026 yang diteruskan: history semua notifikasi, grup per chat, isi hanya sesudah enkripsi DPAPI di Windows (metadata saja non-Windows), batas awal 500 total dan 100 per layanan dan 7 hari, diganti 500 total, 250 per layanan, 14 hari, Senyap metadata saja, cari dan filter, Gmail apa adanya bukan inbox, klik membuka layanan saja cukup Dev pertama. Ekspor pengaturan tanpa history.

## Dev 0.27.18 tema custom tersimpan sesudah restart

Laporan lapangan Agung 31 Des 2026: tema Tahun Baru bagus, tetapi close full lalu buka lagi kembali Obsidian Dark. Akar terbukti: sanitizeThemeSvg menambah aria-hidden=true dan focusable=false di root svg, tetapi allowlist atribut tidak memuatnya, jadi validator menolak simpanan dan ekspornya sendiri saat startup dan tema custom jatuh ke Obsidian. Patch: dua atribut itu diterima hanya di root svg dengan nilai persis aman, ditulis ulang kanonis di akhir root tanpa duplikat, ditolak di elemen anak dan nilai lain. Simpanan dan ekspor 0.27.17 terbaca lagi tanpa migrasi atau impor ulang. applyConfigFromRust dan reloadImportedState kini memuat ulang themeEffects dari sodium.newYearEffects seperti themeStickers. Schema 1, schema 2 tanpa dan dengan stiker, schema 3 tanpa stiker dan lengkap idempoten dua restart pada harness validator asli. Paket berbahaya aria anak, nilai salah, script, event, href, id, class, style tetap ditolak.

## Dev 0.27.17 tema Tahun Baru B plus C

Keputusan Agung 31 Des 2026 gas B plus C ambient ledakan. Schema tema 3: paket hanya menyatakan effects preset new-year, density calm atau festive, zones topbar sidebar rail panel-header, countdown settings atau none, validasi allowlist ketat, kunci asing dan berbahaya ditolak, schema 1 dan 2 lama tetap bisa diimpor, effects pada schema di bawah 3 ditolak. Paket Tengah Malam diperbarui di luar repo menjadi schema 3 versi 2.0.0, palet lebih hidup, stiker SVG statis padat kembang api confetti bintang balon jam, sanitizer lama tetap menolak script URL event. Ambient maksimal 48 partikel DOM hanya chrome topbar sidebar rel kanan header panel, tidak di atas webview atau chat, pointer-events none, aria-hidden, animasi transform dan opacity saja. Countdown Pengaturan dwibahasa menuju 1 Januari lokal berikutnya, 1 Januari tampil ucapan tahun berjalan. Ledakan 31 Des 23.59.50 sampai 1 Jan 00.00.10 maksimal 90 partikel total 20 detik, tombol pratinjau ledakan di Pengaturan. Saklar Efek Tahun Baru hanya tampil saat tema effects aktif, partikel berhenti saat efek atau stiker mati, window hidden, atau terkunci, reduced motion membuat partikel diam. Tema custom lain tidak tertimpa.

## Dev 0.27.16 filter funnel B

Keputusan Agung 31 Des 2026 gas B funnel indikator. Select filter 104px diganti tombol funnel 36x36 di kiri search, search dapat +68px di panel 280/340/360. Menu dropdown Semua, Belum dibaca, Hari ini, Kemarin dengan centang aktif. Filter bukan Semua: funnel aksen plus titik indikator. Tooltip dan aria dinamis dwibahasa menyebut nilai aktif. Keyboard panah, Home, End, Enter, Space, Escape dan Tab menutup dengan fokus kembali ke tombol funnel, klik luar menutup. Pilihan memanggil inboxReloadSnapshot yang sama, pagination dan search 500 tidak berubah. Menu tanpa hitungan per filter supaya Senyap dan PIN tidak bocor.

## Dev 0.27.15 perbaikan resize pojok kiri atas

Laporan lapangan Agung 31 Des 2026: resize pojok kiri atas tidak bisa, pojok lain bisa. Akar: div handle resize diletakkan sesudah tag script di ui/index.html, jadi main.js berjalan sebelum handle ter-parse dan querySelectorAll .winResize kosong, listener pointerdown tidak pernah terpasang. Pojok lain terasa bisa dari hit-test native tepi frameless, NW tertutup handle mati di atas area brand. Patch minimal: delapan div handle dipindah sebelum script, geometri dan Rust tidak berubah. NW 16x16 z-index 95 di atas brand z-index 12, sisa brand sesudah 16px tetap drag.

## Dev 0.27.14 resize handle varian B

Keputusan Agung 31 Des 2026 gas resize B sesudah ikon. Handle tak terlihat pojok kiri atas, kiri bawah, kanan bawah 16x16 px logis, tepi atas kiri kanan 8px, tepi bawah hanya segmen sidebar dan rel kanan karena tengah tertutup webview layanan native. Pojok kanan atas tanpa handle supaya close aman, tepi atas berhenti sebelum caption 138px, tepi kanan mulai di bawah caption 44px. Kursor diagonal dan tepi sesuai arah, pointerdown tombol kiri memanggil command Rust window_resize_start, arah NorthEast ditolak Rust, maximized dan fullscreen ditolak dan handle disembunyikan saat maximized, touch-action none. Drag resize diserahkan ke OS, ukuran minimum dan snap tetap milik OS. tauri-runtime 2.13.0 dinamai langsung di Cargo.toml untuk tipe ResizeDirection, sudah ada di Cargo.lock sebagai transitif tauri, bukan paket baru.

## Dev 0.27.13 ikon aksi notifikasi

Keputusan Agung 31 Des 2026 varian A kanan bawah. Pil teks Read dan Delete diganti ikon mata dan tempat sampah 32x32, SVG 17px. Read membuka peek isi, tooltip dan aria ID Baca isi notifikasi, EN Read notification text. Delete tooltip dan aria ID Hapus notifikasi ini, EN Delete this notification, merah saat hover dan fokus. Senyap hanya trash tetap kanan. Fokus peek kembali ke tombol mata asal.

## Dev 0.27.12 filter kiri search

Laporan lapangan Agung 31 Des 2026 dari screenshot Dev 0.27.11: filter pindah di samping kiri search. Urutan DOM panel sekarang filter, kolom search, tombol bersihkan dekat search, jadi urutan tab filter lalu search lalu bersihkan. Lebar total sama, filter kompak 104px, search fleksibel min-width 0, susunan sama panel 280/340/360, dwibahasa, pagination dan search 500 tidak berubah.

Uji VM: harness render sempit urutan DOM dan lebar 280/340/360, node --check, check-t-shadow, paritas kamus. Render visual klik nyata cold open belum terbukti VM. Audit hanya Floria estafet sesudah CI artefak.

## Dev 0.27.11 pagination panel notifikasi

Sesuai analisa dan mitigasi risiko 31 Des 2026, gas Agung. Info riwayat hilang dari panel (detail dan kejujuran Gmail tetap README, kunci bahasa dibersihkan). Filter sebaris sebelah search, hitungan hasil di kaki panel. Pagination 100 per halaman maks 5 dari potret beku selama panel terbuka; notifikasi baru hanya penanda kecil, klik menyegarkan ke halaman 1, halaman tidak bergeser dobel atau terlewat. Spinner CSS plus teks Memuat dwibahasa hanya kerja nyata, hasil lama redup, gagal muat pesan jujur hasil lama tetap. Search debounce 300ms memuat ulang seluruh 500 tersimpan, saring seluruhnya sebelum pagination, hasil mulai halaman 1, hitungan hasil dari total dan halaman. Filter sama memuat ulang. PIN terkunci daftar hitungan kontrol kosong nol petunjuk kata search dibersihkan. Senyap search hanya nama layanan. Keyboard aria-current halaman, aria-live loading, fokus tombol halaman aktif. Panel 280/340/360 susunan sama filter kompak 104px.

Uji VM: node --check, check-t-shadow OK, paritas kamus 930/930, harness sintetis 500 halaman 1-5 tanpa dobel, search entri 499 ketemu, filter sebelum pagination, hapus halaman terakhir clamp, potret tidak bergeser notifikasi baru. Render visual klik nyata cold open RAM belum terbukti VM, vonis lapangan Agung penentu. Audit hanya Floria estafet sesudah CI artefak.

## Perbaikan Dev 0.27.10

Laporan lapangan Agung: loading overlay awal tidak muncul sama sekali di Dev 0.27.9. Sebab dari kode: overlay tidak punya minimum tampil, dan sejak 0.27.7 restore selesai cepat karena load history ditunda sampai overlay selesai dan jalan spawn_blocking, jadi finishBootLoading jalan sebelum frame pertama sempat terlihat. Patch: minimum tampil 900ms sejak overlay ditampilkan, tahap generik dwibahasa tetap, batas lunak 4 detik dan keras 8 detik tetap, timeout keras dan layar kunci melewati minimum (PIN menang). History tetap spawn_blocking dan ditunda sesudah overlay, jalur startup tidak ditambah kerja blokir.

## Perbaikan Dev 0.27.9

Tes store besar diperbaiki dari batas lama 100 menjadi 250 per layanan. Audit sisa batas lama 100 per layanan dan 7 hari bersih di kode, bahasa, dan README.

Panel notifikasi rata tanpa grup, urut terbaru, pemisah hari sekali. Batas 500 total, 250 per layanan, 14 hari, enkripsi DPAPI tetap. Expand, Collapse, Delete group hilang.

## Perbaikan Dev 0.27.7

Laporan lapangan Dev 0.27.6: Not Responding saat awal buka, harus tutup paksa. Audit kode tidak menemukan deadlock kunci. Yang terbukti: load history dijadwalkan sebelum restore layanan aktif dan kerja blokirnya (baca berkas, DPAPI, migrasi dan persist dengan sync_data, di bawah mutex std) jalan di worker async; perintah hapus, tandai, dan bersihkan sinkron sehingga persist DPAPI jalan di thread utama. Patch: notifications_list, clear, delete, dan mark jalan lewat spawn_blocking; load history ditunda sampai overlay loading selesai dan tidak jalan saat terkunci.

## Warisan Dev 0.27.5

1. Sinkron kunci serial dan bergenerasi di Rust. Semua `set_app_locked` UI lewat antrean serial `lockSyncQueue` dengan generasi kunci, Rust menyimpan generasi terbaru yang diterapkan dan menolak panggilan generasi lebih lama. Retry unlock lama tidak bisa membuka Rust sesudah relock, dan koreksi relock lama tidak bisa mengunci Rust sesudah unlock baru.
2. Relock menunggu pengakuan Rust. Kunci aplikasi dan gerbang boot mencoba tiga kali, bila gagal pesan jujur dwibahasa `lock.syncFailed` tampil di layar kunci dan percobaan latar berlanjut sampai Rust mengakui atau siklus kunci berganti. Layar kunci dan shell inert tidak menunggu sinkron ini.
3. Kelanjutan unlock memeriksa generasi sesudah setiap await penting (sinkron awal, restore tertunda, strip drawer, refresh inbox) sebelum drawer, refresh, dan fokus, jadi relock di tengah kelanjutan tidak tertimpa.

Perbaikan Dev 0.27.4 tetap: retry unlock batal sesudah relock, plaintext diperiksa pada semua gagal baca encrypted, refresh generasi Clear. Perbaikan Dev 0.27.3 tetap: Clear serial generasi load, persist jujur dengan rollback, banner plaintext saat dekripsi gagal, unlock menunggu Rust, fokus scroll blocked dan kosong, Buka Tutup semua grup tampil.

## Hasil uji yang sudah jalan di VM

- `node --check ui/main.js` lolos.
- `node scripts/check-t-shadow.js` lolos, tidak ada shadow `t`.
- Harness Node: paritas kamus ID dan EN, paritas 931 kunci, antrean serial dan gerbang generasi Rust menolak retry lama sesudah relock dan koreksi lama sesudah unlock baru.
- Cargo tidak tersedia di VM ini, tes Rust dan compile pertama kali jalan di CI. Jangan klaim tes Rust lolos sebelum log CI hijau dibaca.
- Render visual, klik nyata, DPAPI Windows, migrasi berkas asli, cold open profil nyata belum terbukti dari VM.

## Butir uji lapangan Agung

1. Cold open Sodium Dev 0.27.10: loading overlay tampil, lalu hilang, tanpa Not Responding. Panel notifikasi rata tampil semua, cari dan filter jalan.
2. Unlock gagal sinkron lalu kunci lagi, lalu unlock cepat lagi: panel dan isi notifikasi mengikuti keadaan layar terakhir, tidak kosong fail-closed.
3. Bersihkan saat panel terbuka: history lama tidak muncul lagi sesudah refresh.
4. Hapus entri, hapus grup, tandai semua dibaca: restart tidak menghidupkan yang sudah dihapus.
5. Mode Senyap beruntun jumlah bertambah isi tidak tampil, Gmail apa adanya, bahasa Indonesia dan Inggris panel, banner, dan toast.

Installer setup Dev diserahkan hanya sesudah CI dan gerbang Floria. Publish hanya sesudah vonis lapangan Agung, cek issue GitHub open, dan persetujuan publish terpisah.
