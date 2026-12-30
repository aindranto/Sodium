# Snapshot Sodium Dev 0.27.4

Cabang `test/base-v0.19.9-dev`. Basis Dev 0.27.3 commit `4d7b5e4f610ff86914f0d92e86987d090290c448`, HEAD cabang live dicek sebelum patch dan sama dengan basis itu. Main `744619fd6f8e566e57ede56c84bb95df4611b6f4` v0.25.0 tidak disentuh. Tidak publish, tidak merge, tidak tag, tidak rilis, website tidak diubah. Installer ditahan sampai audit ulang tim dan gerbang Floria.

Identitas Dev: productName Sodium Dev, identifier `id.sodium.dev`, versi 0.27.4 di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan paket sodium di `src-tauri/Cargo.lock`. README cabang menyebut Sodium Dev 0.27.4.

Keputusan Agung 30 Des 2026 yang diteruskan: history semua notifikasi, grup per chat, isi hanya sesudah enkripsi DPAPI di Windows (metadata saja non-Windows), batas 500 total dan 100 per layanan dan 7 hari, Senyap metadata saja, cari dan filter, Gmail apa adanya bukan inbox, klik membuka layanan saja cukup Dev pertama. Ekspor pengaturan tanpa history.

## Perbaikan Dev 0.27.4

1. Retry unlock latar batal bila kunci dipasang lagi. Setiap kunci dan unlock menaikkan generasi kunci `lockGen`. Percobaan awal dan retry latar `set_app_locked` false memeriksa generasi dan keadaan terkunci sebelum memanggil, dan sesudah panggilan selesai. Bila pengguna mengunci lagi saat retry berjalan, retry dibatalkan dan Rust dikembalikan terkunci supaya sama dengan layar. Notifikasi terkunci tidak bisa terbaca isi karena retry lama.
2. Semua gagal baca dan dekripsi store terenkripsi memeriksa plaintext di sampingnya. Gagal baca (izin, ukuran melewati batas, bukan berkas biasa), berkas kosong, dan gagal dekripsi sekarang satu jalur `encrypted_store_unreadable`: bila `notifications.json` atau `notifications.json.bak` ada, banner dwibahasa plaintext tampil dengan pilihan pemulihan. Plaintext tidak dihapus otomatis dalam keadaan itu. Jalur metadata non-Windows memakai cek yang sama.
3. Refresh UI punya generasi Clear. Refresh yang mulai sebelum Bersihkan tidak bisa melukis snapshot lamanya sesudah Clear, jawaban sukses maupun error lama dibuang. Refresh lama yang selesai sesudah refresh baru juga dibuang, dan buffer entri live hanya dimiliki refresh terbaru. Muat awal tertunda memakai cek generasi yang sama.

Perbaikan Dev 0.27.3 tetap: Clear serial generasi load, persist jujur dengan rollback, banner plaintext saat dekripsi gagal, unlock menunggu Rust, fokus scroll blocked dan kosong, Buka Tutup semua grup tampil.

## Hasil uji yang sudah jalan di VM

- `node --check ui/main.js` lolos.
- `node scripts/check-t-shadow.js` lolos, tidak ada shadow `t`.
- Harness Node: paritas kamus ID dan EN, generasi kunci membatalkan retry unlock sesudah relock, generasi Clear membuang jawaban refresh lama, jalur gagal baca encrypted memeriksa plaintext.
- Cargo tidak tersedia di VM ini, tes Rust dan compile pertama kali jalan di CI. Jangan klaim tes Rust lolos sebelum log CI hijau dibaca.
- Render visual, klik nyata, DPAPI Windows, migrasi berkas asli, cold open profil nyata belum terbukti dari VM.

## Butir uji lapangan Agung

1. Cold open Sodium Dev 0.27.4, panel notifikasi, grup per chat tampil semua, cari dan filter jalan.
2. Unlock gagal sinkron lalu kunci lagi: panel tetap terkunci, isi notifikasi tidak tampil.
3. Bersihkan saat panel terbuka: history lama tidak muncul lagi sesudah refresh.
4. Hapus entri, hapus grup, tandai semua dibaca: restart tidak menghidupkan yang sudah dihapus.
5. Mode Senyap beruntun jumlah bertambah isi tidak tampil, Gmail apa adanya, bahasa Indonesia dan Inggris panel, banner, dan toast.

Installer setup Dev diserahkan hanya sesudah audit ulang dan gerbang Floria. Publish hanya sesudah vonis lapangan Agung, cek issue GitHub open, dan persetujuan publish terpisah.
