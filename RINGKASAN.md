# Snapshot Sodium Dev 0.27.6

Cabang `test/base-v0.19.9-dev`. Basis Dev 0.27.4 commit `75e80f40859c060ca1f3f426925ef1aef54805ad`, HEAD cabang live dicek sebelum patch dan sama dengan basis itu. Main `744619fd6f8e566e57ede56c84bb95df4611b6f4` v0.25.0 tidak disentuh. Tidak publish, tidak merge, tidak tag, tidak rilis, website tidak diubah. Installer ditahan sampai audit ulang tim dan gerbang Floria.

Identitas Dev: productName Sodium Dev, identifier `id.sodium.dev`, versi 0.27.6 di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan paket sodium di `src-tauri/Cargo.lock`. README cabang menyebut Sodium Dev 0.27.6.

Keputusan Agung 30 Des 2026 yang diteruskan: history semua notifikasi, grup per chat, isi hanya sesudah enkripsi DPAPI di Windows (metadata saja non-Windows), batas 500 total dan 100 per layanan dan 7 hari, Senyap metadata saja, cari dan filter, Gmail apa adanya bukan inbox, klik membuka layanan saja cukup Dev pertama. Ekspor pengaturan tanpa history.

## Perbaikan Dev 0.27.6

Tes cap store besar diperbaiki: entri ketiga duplikat teknis kini 7 detik sesudah yang pertama, bukan timestamp masa depan yang di-clamp ke now lalu ikut jendela dedup 5 detik. Cap 500 total dan 100 per layanan tidak berubah. CI Windows 0.27.5 gagal tes ini 1 lawan 2, Linux dan macOS sukses.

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

1. Cold open Sodium Dev 0.27.6, panel notifikasi, grup per chat tampil semua, cari dan filter jalan.
2. Unlock gagal sinkron lalu kunci lagi, lalu unlock cepat lagi: panel dan isi notifikasi mengikuti keadaan layar terakhir, tidak kosong fail-closed.
3. Bersihkan saat panel terbuka: history lama tidak muncul lagi sesudah refresh.
4. Hapus entri, hapus grup, tandai semua dibaca: restart tidak menghidupkan yang sudah dihapus.
5. Mode Senyap beruntun jumlah bertambah isi tidak tampil, Gmail apa adanya, bahasa Indonesia dan Inggris panel, banner, dan toast.

Installer setup Dev diserahkan hanya sesudah audit ulang dan gerbang Floria. Publish hanya sesudah vonis lapangan Agung, cek issue GitHub open, dan persetujuan publish terpisah.
