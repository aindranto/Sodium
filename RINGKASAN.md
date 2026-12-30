# Snapshot Sodium Dev 0.27.2

Cabang `test/base-v0.19.9-dev`. Basis Dev 0.27.1 commit `4a37d0d69b10f03155700b7d933515a93ceed604` (history notifikasi Dev 0.27.0 commit `c01fe52c272b954572f83658b4db3e3fb6c0fe01`, patch 0.27.1 `8bf5c6721158834730835356838ba27242212b6e` dan `4a37d0d`). Commit snapshot 0.27.2 dicatat di laporan penyerahan, karena berkas ini ikut di dalam snapshot itu. Main tidak disentuh. Tidak publish, tidak merge, tidak tag, tidak rilis, website tidak diubah. Installer ditahan sampai audit ulang tim dan gerbang Floria.

Identitas Dev: productName Sodium Dev, identifier `id.sodium.dev`, versi 0.27.2 di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan paket sodium di `src-tauri/Cargo.lock`. README cabang menyebut Sodium Dev 0.27.2.

Keputusan Agung 30 Des 2026 yang diteruskan: history semua notifikasi, grup per chat, isi hanya sesudah enkripsi DPAPI di Windows (metadata saja non-Windows), batas 500 total dan 100 per layanan dan 7 hari, Senyap metadata saja, cari dan filter, Gmail apa adanya bukan inbox, klik membuka layanan saja cukup Dev pertama. Ekspor pengaturan tanpa history.

## Perbaikan Dev 0.27.2

1. Hapus grup hanya ID terkonfirmasi. Dialog menangkap daftar ID grup saat dibuka, Rust `notifications_delete_group` hanya menghapus ID itu di layanan dan grup yang sama. Entri baru yang datang saat dialog terbuka tidak ikut terhapus, jumlah dialog tidak pernah menutupi lebih dari yang ditampilkan.
2. Banner blocked menyebut plaintext. Alasan blocked disimpan Rust dan diteruskan ke UI. Plaintext tertinggal dan plaintext rusak punya kalimat dwibahasa sendiri yang menyebut `notifications.json` dan `notifications.json.bak` serta pilihan pemulihan: Bersihkan di menu panel, atau tutup Sodium lalu hapus atau periksa berkas manual di folder data. Banner blocked selalu menampilkan baris pilihan pemulihan.
3. Unlock menunggu Rust. `unlockApp` meng-await `set_app_locked` false dengan retry singkat sebelum refresh inbox, jadi panel tidak tampak kosong karena Rust masih menganggap terkunci.
4. Pending guard aksi panel. Hapus entri, hapus grup, hapus dari peek, tandai semua dibaca, dan Bersihkan berjalan satu per satu; klik ganda tidak mengirim perintah dua kali. Klik baris saat aksi berjalan diabaikan.
5. Buka semua dan Tutup semua mengikuti state pencarian. Saat mencari, keduanya bekerja pada grup hasil pencarian; mengetik tidak lagi mereset grup yang ditutup pengguna selama pencarian. `aria-expanded` Buka semua mengikuti state yang sedang tampil.
6. Aria-label baris notifikasi menjadi Buka layanan nama layanan dwibahasa (`pattern.openService`), sesuai aksi klik baris. Tombol Baca tetap jalur peek.
7. P2 Aurum. Panjang `service_id` maks 64, `id` maks 200, `source` maks 32 dibatasi di normalisasi, selain judul isi tag yang sudah dibatasi. Timestamp masa depan di-clamp ke sekarang di prune dan load, jadi tidak mengalahkan retensi 7 hari selamanya. Load store yang gagal bisa retry sesi yang sama pada buka panel berikutnya, load diserialkan kunci khusus dan tanda selesai hanya sesudah sukses. Plaintext rusak jatuh ke `.bak`, `.bak` saja bermigrasi, keduanya rusak menjadi blocked plaintext-rusak dengan jalur pemulihan jujur di banner.

## Hasil uji yang sudah jalan di VM

- `node --check ui/main.js` lolos.
- `node scripts/check-t-shadow.js` lolos, tidak ada shadow `t`.
- Harness paritas kamus ID dan EN 925 kunci, placeholder sepasang, kunci banner plaintext ada dwibahasa.
- Harness logika: pemetaan alasan blocked ke banner, pending guard klik ganda hanya jalan sekali, ID terkonfirmasi menyisakan entri baru, ketikan tidak reset grup tertutup, Buka/Tutup semua state pencarian, aria Buka layanan, unlock await.
- Tes Rust sintetis baru ditulis: hapus grup per ID terkonfirmasi menyisakan entri baru, timestamp masa depan ter-clamp lalu kedaluwarsa sesudah 7 hari, batas panjang service_id id source. Cargo tidak tersedia di VM ini, tes Rust pertama kali jalan di CI. Jangan klaim tes Rust lolos sebelum log CI hijau dibaca.
- Render visual, klik nyata, DPAPI Windows, migrasi berkas asli, cold open profil nyata belum terbukti dari VM.

## Butir uji lapangan Agung

1. Cold open Sodium Dev 0.27.2, panel notifikasi, grup per chat tampil semua, cari dan filter jalan.
2. Buka dialog Hapus grup, kirim notifikasi baru ke grup sama selagi dialog terbuka, konfirmasi: entri baru tetap ada, yang terkonfirmasi hilang.
3. Cari, tutup satu grup hasil, lanjut mengetik: grup tetap tertutup. Buka semua dan Tutup semua saat mencari bekerja pada hasil pencarian.
4. Klik ganda cepat Hapus, Tandai semua dibaca, Bersihkan: tidak ada aksi dobel atau toast aneh.
5. Kunci aplikasi, notifikasi masuk, unlock: panel pinned langsung berisi history, tidak kosong sesaat.
6. Keyboard Tab ke baris notifikasi, label pembaca layar Buka layanan, Enter membuka layanan.
7. Mode Senyap beruntun jumlah bertambah isi tidak tampil, Gmail apa adanya, restart history tetap, bahasa Indonesia dan Inggris panel dan banner.

Installer setup Dev diserahkan hanya sesudah audit ulang dan gerbang Floria. Publish hanya sesudah vonis lapangan Agung, cek issue GitHub open, dan persetujuan publish terpisah.
