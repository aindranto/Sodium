# Snapshot Sodium Dev 0.27.1

Cabang `test/base-v0.19.9-dev`. Basis history Dev 0.27.0 commit `c01fe52c272b954572f83658b4db3e3fb6c0fe01`, patch pertama 0.27.1 commit `8bf5c6721158834730835356838ba27242212b6e`. Commit snapshot final dicatat di laporan penyerahan dan manifest zip dari Vega, karena berkas ini ikut di dalam snapshot itu. Main tidak disentuh. Tidak publish, tidak merge, tidak tag, tidak rilis, website tidak diubah. Installer ditahan sampai audit ulang tim dan gerbang Floria.

Identitas Dev: productName Sodium Dev, identifier `id.sodium.dev`, versi 0.27.1 di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan paket sodium di `src-tauri/Cargo.lock`. README cabang menyebut Sodium Dev 0.27.1.

## History notifikasi Dev 0.27.0 yang diteruskan

Keputusan Agung 30 Des 2026: history semua notifikasi, grup per chat, isi hanya sesudah enkripsi, batas 500 total dan 100 per layanan dan 7 hari, Senyap metadata saja, cari dan filter masuk, Gmail apa adanya, enkripsi Dev pertama, klik membuka layanan saja cukup untuk Dev pertama.

Panel mengelompokkan per chat atau pengirim, header nama layanan jumlah belum dibaca waktu terbaru, buka tutup grup, Buka semua dan Tutup semua, filter Belum dibaca Semua Hari ini Kemarin, cari nama layanan nama chat isi yang boleh disimpan. Tag hanya kunci grup, pesan baru tag sama tetap masuk. Gmail menampilkan notifikasi yang dikirim Gmail, bukan seluruh inbox. Riwayat terenkripsi DPAPI CurrentUser di Windows, metadata saja di non-Windows, Senyap dan terkunci tidak menyimpan judul isi tag nama grup. Ekspor pengaturan tanpa history.

## Perbaikan Dev 0.27.1

1. Dialog Hapus grup jujur jumlah. Judul dan isi memakai jumlah grup sebenarnya, termasuk entri tersembunyi oleh pencarian atau filter, dengan kalimat khusus dwibahasa bila ada yang tersembunyi. Tidak menghapus lebih dari yang dikonfirmasi.
2. Gagal simpan dan hapus terlihat. Kegagalan `remove_file` plaintext sesudah migrasi, kegagalan clear, dan kegagalan `write_atomic` persist biasa menjadi store blocked, log stage tanpa isi, event UI, banner dan toast dwibahasa. Clear yang gagal tidak mengosongkan UI seolah bersih. Panel blocked tetap bisa memakai Bersihkan dengan konfirmasi khusus riwayat rusak, termasuk daftar kosong.
3. Persist tidak menimpa history lama. Boot terkunci atau panel belum dibuka, notif live antre di memori dan persist digerbang sampai store selesai dimuat dan digabung. Sesudah unlock panel pinned dan store di-refresh. Gagal baca store menjadi blocked dan persist tetap tertahan.
4. Migrasi plaintext aman. Load menemukan `notifications.dpapi`, dekripsi dibuktikan dulu, baru `notifications.json` dan `.bak` dibersihkan. Hapus gagal berarti blocked. Verifikasi migrasi membandingkan isi hasil dekripsi, bukan hanya jumlah.
5. Store besar tidak hang kuadratik. Load menormalkan, menyaring umur, mengurutkan sekali, dedup lewat hash map, lalu prune batas total 500 dan per layanan 100. Senyap beruntun di dalam 5 detik semua dihitung, tidak gabung hilang.
6. Aksi panel gagal jujur. Hapus entri, hapus grup, tandai dibaca, tandai semua dibaca, bersihkan, dan persist yang gagal menampilkan toast dan refresh dari store. UI tidak dikosongkan bila invoke gagal.
7. Akses keyboard dan aria. Baris notifikasi bisa difokus, role button, Enter dan Space membuka layanan, label Baca notifikasi dari nama layanan. Aria-label filter benar, Buka semua membawa `aria-expanded` dan `aria-controls`, pencarian mengontrol daftar, grup saat pencarian bisa ditutup dan aria-expanded mengikuti tampilan. Grup Senyap dibedakan nama layanan, jumlah Senyap, dan waktu terbaru. Render ulang menjaga fokus dan posisi scroll sebisa mungkin.

## Hasil uji yang sudah jalan di VM

- `node --check ui/main.js` lolos.
- `node scripts/check-t-shadow.js` lolos, tidak ada shadow `t`.
- Paritas kamus ID dan EN sama jumlah kunci dan placeholder. Angka final dicatat di laporan penyerahan sesudah uji ulang.
- Harness dialog dua grup jumlah grup beda dari total panel, judul dan isi ID dan EN memakai jumlah grup. Harness tambahan jalur pencarian dan filter memakai jumlah total grup termasuk tersembunyi.
- Tes Rust sintetis ditulis untuk Senyap beruntun, gabung saved dengan live antre boot terkunci, store besar 20000 entri kena batas, duplikat teknis, dan `remove_history_file` berkas hilang berkas ada dan direktori penghalang. Cargo tidak tersedia di VM ini, jadi tes Rust pertama kali jalan di CI. Jangan klaim tes Rust lolos sebelum CI hijau dibaca lognya.
- Render visual aplikasi berjalan, klik nyata, DPAPI Windows, migrasi berkas asli, dan cold open profil nyata belum terbukti dari VM.

## Butir uji lapangan Agung

1. Cold open Sodium Dev 0.27.1, panel notifikasi, WhatsApp satu chat beberapa pesan tampil semua dalam grup, grup lain terpisah.
2. Cari atau filter sampai sebagian grup tersembunyi, Hapus grup ini, angka konfirmasi sama jumlah sebenarnya termasuk tersembunyi.
3. Gmail beberapa notifikasi tampil apa adanya, tidak diklaim inbox lengkap.
4. Mode Senyap beberapa notifikasi beruntun, jumlah Senyap bertambah, isi tidak tampil.
5. Kunci aplikasi, notifikasi masuk, unlock, history lama tetap ada dan notif saat terkunci tampil metadata saja.
6. Panel pinned sesudah unlock refresh isinya.
7. Keyboard Tab ke baris notifikasi, Enter dan Space membuka layanan, fokus dan scroll tidak lompat sesudah render ulang.
8. Hapus entri, hapus grup, tandai dibaca, Bersihkan, restart Sodium, hasil tetap.
9. Bahasa Indonesia dan Inggris panel, dialog hapus grup, filter, banner gagal bila muncul.

Installer setup Dev diserahkan hanya sesudah audit ulang dan gerbang Floria. Publish hanya sesudah vonis lapangan Agung, cek issue GitHub open, dan persetujuan publish terpisah.
