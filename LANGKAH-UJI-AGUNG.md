# Langkah Uji Kru Uji Dev untuk Agung

Alat uji, bukan aplikasi final. Login sendiri di tiap panel.

## Perbaikan 0.1.2, sesudah uji kedua 15 Desember 2026 malam

Uji 0.1.1 membuktikan kirim ke kru-1 dan kru-2 lolos berulang dan estafet satu langkah selesai ujung ke ujung. Tetapi hasil member yang tertarik hanya 147 karakter, sepotong paragraf pembuka, padahal tugasnya meminta naskah lengkap. Koordinator sendiri menilai tanda selesai belum terpenuhi karena hasil yang diterimanya tidak lengkap. Penyebabnya: penarik cadangan memilih satu blok teks, bukan wadah pesan utuh.

Di 0.1.2 penarik balasan berjangkar pada tombol copy response terakhir, yang hanya ada pada pesan asisten, lalu naik ke wadah tertinggi yang masih memuat tepat satu pesan. Berhenti sebelum wadah yang ikut memuat pesan sebelumnya, kolom ketik, atau panel samping. Hasil tarikan kini menyebut keyakinan dan panjangnya, dan bila diduga terpotong atau sama persis dengan tarikan sebelum kirim, estafet berhenti dan melapor, bukan diam-diam menganggapnya utuh. Status selesai kini dibedakan dari siap: chat yang sudah ada penanda pesannya dan tidak ada penanda bekerja tampil selesai, chat kosong tampil siap.

Langkah uji ulang 0.1.2:

1. Pasang Kru Uji Dev 0.1.2 di atas yang lama, tanpa mencopot. Identifier dan folder data sama, login kedua panel harus tetap. Bila diminta login lagi, berhenti dan catat.
2. Panel samping tertutup, termasuk panel daftar tugas.
3. Ulangi estafet dengan tugas contoh yang sama seperti uji kedua. Periksa hasil member di catatan dan di kotak hasil: apakah kini naskah utuh, bandingkan dengan tampilan panel kru-2. Catat keyakinan dan panjang karakter yang tertulis di log.
4. Periksa status sesudah selesai: harus tampil selesai, bukan siap.
5. Ekspor catatan. Bila hasil masih terpotong atau log menyebut dugaan terpotong, klik Diagnostik di panel itu, ekspor lagi, dan kirim kedua berkasnya ke Vega supaya penanda asli ditentukan dari data struktur DOM.

## Perbaikan 0.1.1, sesudah uji pertama 15 Desember 2026 malam

Pada uji pertama, pesan "test" ke kru-2 masuk kolom ketik tetapi tidak terkirim. Yang terbuka malah panel tugas "Kirim ulang 60 order format baru", karena aplikasi salah memilih tombol: kata kirim pada kartu tugas itu dikira tombol kirim, padahal tombol kirim asli adalah ikon panah atas biru di kanan kolom ketik.

Di 0.1.1 pemilihan tombol kirim dibatasi hanya di lingkungan kolom ketik. Kartu dan baris daftar berteks panjang ditolak, dan bila tidak ada kandidat yang meyakinkan aplikasi tidak mengklik apa pun dan melapor tombol-kirim-tidak-yakin beserta diagnostik kandidat di sekitar kolom.

Info tambahan dari Agung sesudah laporan pertama: panel daftar tugas "Today" tadi dalam keadaan terbuka, dan sesudah panel itu ditutup pesan "test" bisa terkirim. Belum jelas apakah Agung menekan tombol kirim sendiri atau aplikasi yang mengirimnya sesudah panel ditutup, jadi info ini tidak dihitung sebagai butir 2 lolos. Pelajarannya: panel samping yang terbuka bisa ikut mengganggu pemilihan tombol, jadi uji ulang butir 2 dimulai dengan panel samping tertutup.

Langkah sebelum uji ulang:

1. Tutup panel tugas yang terlanjur terbuka di kru-2, lewat tombol silang di kanan atas panel itu. Pastikan juga panel daftar tugas "Today" dan panel samping lain dalam keadaan tertutup sebelum uji ulang dimulai.
2. Draft "test" di kolom ketik kru-2 boleh dihapus, boleh dibiarkan. Bila dibiarkan, isi pesan uji berikutnya akan menggantikannya.
3. Pasang Kru Uji Dev 0.1.1 di atas yang lama, tanpa mencopot yang lama. Identifier dan folder datanya sama, jadi profil dan login kedua panel harus tetap ada. Bila sesudah memasang panel meminta login lagi, berhenti dan catat, jangan login ulang dulu.
4. Ulangi butir 2 saja dulu: kirim pesan uji ke kru-2, lalu ke kru-1. Perhatikan apakah pesan benar-benar terkirim dan catatan menyebut pesan terbukti muncul.
5. Bila catatan menyebut tombol-kirim-tidak-yakin, klik Diagnostik pada panel itu, ekspor catatan, dan kirim berkasnya ke Vega. Jangan menekan kirim manual dulu sebelum catatannya tersimpan, supaya keadaan kolomnya tidak berubah.

Temuan uji berikutnya: Tarik balasan terakhir kosong di kru-1 maupun kru-2. Jumlah pesan terbaca 0 dan penanda tidak ada, jadi penanda pesan yang ditebak aplikasi tidak cocok dengan halaman Muse asli. Tampilan yang menyebut balasan selesai padahal tidak ada yang ditemukan juga salah, dan sudah diperbaiki di 0.1.1: keadaan itu sekarang tampil sebagai tidak ditemukan, tidak yakin. Diagnostik di 0.1.1 ditambah struktur DOM tanpa isi teks, supaya penanda pesan bisa ditentukan dari ekspor Agung, bukan tebakan.

Temuan ketiga: estafet dicoba dengan tugas contoh "buat plan dracin baru". Perintah koordinator berhasil terkirim ke kru-1 oleh aplikasi saat panel samping tertutup, dan koordinator membalas JSON valid persis bentuk yang diminta, peran dan tugas member jelas. Estafet macet sesudah itu karena penarik balasan tidak menemukan blok pesan, jadi kotak rencana tetap kosong. Satu sampel JSON yang valid belum membuktikan koordinator selalu patuh format. Status siap saat chat sudah berisi pesan juga masih salah, dan baru bisa dibedakan dengan benar sesudah penanda pesan ketemu.

Urutan uji ulang sesudah memasang 0.1.1:

1. Panel samping tertutup, termasuk panel daftar tugas "Today".
2. Butir 2, kirim pesan uji ke kru-2 lalu kru-1.
3. Klik Diagnostik di kedua panel, ekspor catatan, kirim berkasnya ke Vega. Ini sebelum menilai butir 3, karena penanda pesan ditentukan dari berkas itu.
4. Butir 3, tarik balasan terakhir di kedua panel. Catat keyakinan yang tampil: penanda, cadangan-rendah, atau tidak ditemukan.
5. Baru estafet diulang, tugas contoh yang sama boleh dipakai lagi.

## Persiapan

1. Pasang atau jalankan exe Kru Uji Dev.
2. Klik Mulai panel pada kru-1 dan kru-2. Proxy kosongkan dulu.
3. Login akun pertama di panel kiri, akun kedua di panel kanan.
4. Tunggu status kedua panel menjadi siap atau selesai. Bila status tidak yakin, klik Diagnostik pada panel itu dan simpan catatannya lewat Ekspor catatan.

## Butir 1, status

1. Amati status sebelum login, sesudah login, saat balasan berjalan, dan sesudah selesai.
2. Ulangi dengan pesan pendek dan pesan yang balasannya panjang.
3. Bila kartu approval muncul, pastikan status berubah menjadi butuh approval dan estafet berhenti. Tangani sendiri di panel.
4. Catat lolos atau gagal di bagian Catatan hasil uji.

## Butir 2, kirim pesan

1. Pilih panel tujuan, tulis pesan uji aman, klik Kirim lewat aplikasi.
2. Pastikan pesan muncul di akun dan chat yang benar, dan catatan menyebut pesan terbukti muncul.
3. Ulangi bergantian ke panel lain.
4. Catat hasilnya.

## Butir 3, tarik balasan

1. Sesudah balasan selesai, klik Tarik dari panel yang bersangkutan.
2. Bandingkan teks hasil tarikan dengan yang tampil, termasuk daftar dan blok kode bila ada.
3. Catat hasilnya.

## Butir 4, estafet

1. Pastikan kedua panel berstatus siap atau selesai. Buka chat baru di kedua panel bila ingin konteks bersih.
2. Tulis tugas contoh kecil dan aman.
3. Klik Mulai estafet. Koordinator kru-1 membagi tugas, aplikasi memeriksa rencana, member kru-2 bekerja, koordinator merangkum bila kotak rangkuman dicentang.
4. Tombol Berhenti selalu ada di kanan atas kolom kendali.
5. Periksa rencana, hasil, dan catatan. Ekspor catatan sesudah selesai.
6. Catat hasilnya.

## Butir 5, RAM

Spike ini hanya dua panel, jadi angka 3, 5, dan 10 panel belum bisa diambil dari alat ini. Catat pemakaian RAM Kru Uji Dev dari Task Manager saat dua panel diam dan saat keduanya bekerja, tulis angkanya di catatan butir 5.

## Butir 6, proxy

1. Nyalakan WARP mode local proxy.
2. Tutup satu panel, isi proxy socks5://127.0.0.1:40000, mulai lagi panel itu.
3. Pastikan login dan sesi normal.
4. Matikan WARP, lalu muat ulang panel lewat tombol Ke muse.ai. Panel harus gagal memuat dan melapor, bukan lanjut diam-diam. Catat apa yang terlihat persisnya.
5. Catat hasilnya.

## Sesudah uji

Klik Ekspor catatan. Berkas tersimpan di folder Unduhan. Kirim berkas itu ke Vega untuk laporan hasil uji.
