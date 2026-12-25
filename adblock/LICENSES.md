# Sumber dan lisensi DNS dan adblock

Dokumen ini mencatat komponen pihak ketiga yang dipakai fitur DNS aman dan pemblokir iklan Sodium Dev 0.24.0. Sodium sendiri berlisensi MIT. Komponen di bawah tetap tunduk pada lisensinya masing-masing.

## Mesin pemblokir

- Brave `adblock-rust` versi 0.14.0, commit `c69c8156e8eaa3bdf66545127e3c1915fe7dd7a9`.
- Lisensi: Mozilla Public License 2.0 (MPL-2.0).
- Sumber: https://github.com/brave/adblock-rust
- Sodium memakai crate sebagai library. Tidak ada browser, proses, atau antarmuka Brave yang dibundel.

## Daftar filter bawaan

Snapshot berikut dibundel tanpa perubahan untuk pemakaian offline. Pembaruan berkala mengunduh daftar baru lewat HTTPS, memvalidasi ukuran, judul, versi, dan SHA-256, lalu menyimpan cache daftar baik terakhir.

| Daftar | Versi snapshot | Ukuran | SHA-256 |
| --- | ---: | ---: | --- |
| EasyList | 202612251402 | 2.230.989 byte | `73a4f2069b90859eaf95cdd750386062a29eda1a192b6adcfd6d52aa5ebfc171` |
| EasyPrivacy | 202612251402 | 1.459.317 byte | `081714206f32495c2fd37cd01bd141ee3d45d6f835edc70f5215f57e643203a0` |
| ABPindo | 202612251254 | 320.873 byte | `bdb2615c7de08e84d546f4889cb0f05bd41c73b1f65443b3f5341e73bbdfdfad` |

- EasyList dan EasyPrivacy oleh The EasyList authors (https://easylist.to/).
- ABPindo oleh The ABPindo authors.
- Ketiga daftar berlisensi ganda GNU General Public License versi 3 atau lebih baru dan Creative Commons Attribution-ShareAlike 3.0 atau lebih baru.
- Sumber EasyList: https://easylist.to/easylist/easylist.txt
- Sumber EasyPrivacy: https://easylist.to/easylist/easyprivacy.txt
- Sumber ABPindo: https://raw.githubusercontent.com/ABPindo/indonesianadblockrules/master/subscriptions/abpindo.txt

## Resource scriptlet dan pengganti

- Berkas `adblock/brave-resources.json`, 1.025.642 byte, 216 resource.
- SHA-256: `3c4f944e8a312f8fac8966532700658161e08245c6aa2eaa55f346cb94c595ce`.
- Sumber: `data/brave/brave-resources.json` pada Brave `adblock-rust` commit `c69c8156e8eaa3bdf66545127e3c1915fe7dd7a9`.
- Resource ini turunan resource redirect dan scriptlet uBlock Origin, dengan tambahan Brave. Scriptlet hanya dijalankan dari bundle resmi terpini ini, bukan kode bebas dari teks daftar filter.
- Brave `adblock-resources` berlisensi MPL-2.0. Resource kompatibel uBlock Origin diperlakukan sebagai GPLv3 untuk keputusan rilis.

## Gerbang sebelum rilis produksi

Dev 0.24.0 membawa atribusi di aplikasi, README, dan dokumen ini. Sebelum fitur ini diterbitkan sebagai rilis produksi, kewajiban lisensi gabungan daftar filter dan resource scriptlet harus diputuskan secara eksplisit, termasuk apakah tawaran source dan pemberitahuan lisensi installer sudah cukup. Jangan menganggap Dev ini sebagai keputusan lisensi final.

## DNS

- Pilihan Sistem adalah bawaan.
- Pilihan Cloudflare 1.1.1.1 meminta WebView2 memakai DNS over HTTPS Cloudflare dengan fallback DNS sistem.
- Cloudflare dapat melihat nama domain yang ditanyakan. DNS aman bukan VPN.
- Dukungan flag Chromium ini di WebView2 belum terbukti sampai halaman uji resolver menunjukkan DNS over HTTPS aktif di Windows.
