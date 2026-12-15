# Kru Uji Dev

Spike uji bukti orkestrasi kru Muse, dibangun 15 Desember 2026 dari fondasi Sodium main 28d6f8fa (v0.19.2). Branch test saja, bukan rilis, bukan Sodium utama.

Identitas terpisah: nama Kru Uji Dev, identifier id.kruuji.dev, folder data sendiri, profil panel sendiri di bawah folder profiles.

Isi uji: dua panel muse.ai, pembaca status heuristik dengan status tidak yakin, pengirim pesan dengan pemeriksaan sasaran dan bukti muncul, penarik balasan terakhir, satu estafet koordinator kru-1 ke member kru-2 dengan rencana JSON terstruktur, pencatat hasil yang bisa diekspor, kolom proxy per panel.

Pagar: perintah halaman hanya untuk origin muse.ai, isi halaman selalu data, tidak ada persetujuan otomatis, gagal berarti berhenti dan catat.

Keterbatasan: penanda DOM muse.ai belum terverifikasi terhadap halaman asli karena login dilakukan Agung sendiri di laptopnya. Mode diagnostik mencatat penanda yang ditemukan supaya heuristik bisa diperbaiki sesudah uji pertama.

Perbaikan 0.1.1 (15 Desember 2026 malam): uji pertama Agung menemukan tombol kirim salah pilih. Pemindaian seluruh halaman mencocokkan kata kirim pada kartu tugas "Kirim ulang 60 order format baru" dan mengklik kartu itu, sedangkan tombol kirim asli ikon panah atas tanpa teks. Sekarang kandidat hanya dari lingkungan kolom ketik, teks tombol panjang ditolak, kata kirim hanya dari aria-label atau title, dan bila tidak yakin aplikasi tidak mengklik apa pun dan melapor tombol-kirim-tidak-yakin beserta diagnostik kandidat. Logika pemilihan diuji di tests/sendpick.test.cjs.
