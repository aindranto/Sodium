# Snapshot Sodium Dev 0.27.3

Cabang `test/base-v0.19.9-dev`. Basis Dev 0.27.2 commit `3d8ed0c1fcdea6079cf4522ae88d516d4b6901f0`, HEAD cabang live dicek sebelum patch dan sama dengan basis itu. Main `744619fd6f8e566e57ede56c84bb95df4611b6f4` v0.25.0 tidak disentuh. Tidak publish, tidak merge, tidak tag, tidak rilis, website tidak diubah. Installer ditahan sampai audit ulang tim dan gerbang Floria.

Identitas Dev: productName Sodium Dev, identifier `id.sodium.dev`, versi 0.27.3 di `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml`, dan paket sodium di `src-tauri/Cargo.lock`. README cabang menyebut Sodium Dev 0.27.3.

Keputusan Agung 30 Des 2026 yang diteruskan: history semua notifikasi, grup per chat, isi hanya sesudah enkripsi DPAPI di Windows (metadata saja non-Windows), batas 500 total dan 100 per layanan dan 7 hari, Senyap metadata saja, cari dan filter, Gmail apa adanya bukan inbox, klik membuka layanan saja cukup Dev pertama. Ekspor pengaturan tanpa history.

## Perbaikan Dev 0.27.3

1. Encrypted gagal baca atau dekripsi: Rust memeriksa `notifications.json` dan `notifications.json.bak` di sampingnya. Bila plaintext ada, banner dwibahasa menyebut plaintext itu dan pilihan pemulihan. Plaintext tidak dihapus otomatis dalam keadaan itu, supaya satu-satunya salinan terbaca tidak hilang.
2. Hasil persist kembali ke perintah hapus, tandai, dan Bersihkan. `persist_notifications` mengembalikan hasil. Hapus dan tandai berjalan lewat satu jalur mutasi: persist dulu, sukses hanya sesudah tersimpan, gagal persist mutasi di-rollback (entri live yang datang di tengah tetap selamat) dan perintah error. Bersihkan sukses hanya sesudah riwayat kosong ter-persist atau store pulih. UI menampilkan toast spesifik gagal simpan per aksi, bukan gagal umum.
3. Clear serial dengan load dan persist. Clear memegang kunci load yang sama dengan retry load, menaikkan generasi load, dan memegang kunci persist selama penghapusan berkas plus persist kosong. Hasil load lama dari sebelum Clear dibuang lewat cek generasi, history tidak hidup lagi sesudah Clear (P1 Aurum). Refresh panel menggabungkan entri live yang datang selama refresh berjalan, tidak ditimpa snapshot lama.
4. Unlock gagal tiga kali: `set_app_locked` false gagal tiga percobaan menampilkan pesan jujur dwibahasa, refresh inbox yang akan tampak kosong dilewati, lalu sinkronisasi dan refresh dicoba lagi otomatis di latar.
5. Fokus dan scroll pulih di keadaan blocked dan kosong. Render blocked dan kosong memanggil pemulihan fokus dan scroll yang sama dengan render normal; baris fokus yang hilang mendarat di kotak cari, posisi scroll dipertahankan.
6. Buka semua dan Tutup semua mengikuti grup yang tampil. Keduanya hanya bekerja pada grup hasil cari dan filter saat ini, dan `aria-expanded` kedua tombol dihitung dari grup tampil itu saja.

## Hasil uji yang sudah jalan di VM

- `node --check ui/main.js` lolos.
- `node scripts/check-t-shadow.js` lolos, tidak ada shadow `t`.
- Harness Node: paritas kamus ID dan EN 930 kunci, placeholder sepasang, kunci banner plaintext di samping encrypted dan toast spesifik ada dwibahasa, pemetaan alasan blocked, grup tampil cari dan filter, aria Buka dan Tutup semua dari grup tampil, gabung entri live saat refresh, generasi Clear membuang hasil load lama.
- Tes Rust sintetis baru ditulis: generasi Clear membuang hasil retry load lama dan gabungan normal tetap jalan, kunci serial Clear lawan load. Cargo tidak tersedia di VM ini, tes Rust pertama kali jalan di CI. Jangan klaim tes Rust lolos sebelum log CI hijau dibaca.
- Render visual, klik nyata, DPAPI Windows, migrasi berkas asli, cold open profil nyata belum terbukti dari VM.

## Butir uji lapangan Agung

1. Cold open Sodium Dev 0.27.3, panel notifikasi, grup per chat tampil semua, cari dan filter jalan.
2. Cari atau filter, Buka semua dan Tutup semua hanya mengubah grup yang tampil, grup tersembunyi tidak ikut berubah.
3. Hapus entri, hapus grup, tandai semua dibaca, Bersihkan: sukses hanya sesudah tersimpan, restart tidak menghidupkan yang sudah dihapus.
4. Bersihkan lalu buka panel berulang: history lama tidak muncul lagi.
5. Kunci aplikasi, notifikasi masuk, unlock: panel langsung berisi history gabungan lama dan live.
6. Mode Senyap beruntun jumlah bertambah isi tidak tampil, Gmail apa adanya, bahasa Indonesia dan Inggris panel, banner, dan toast.

Installer setup Dev diserahkan hanya sesudah audit ulang dan gerbang Floria. Publish hanya sesudah vonis lapangan Agung, cek issue GitHub open, dan persetujuan publish terpisah.
