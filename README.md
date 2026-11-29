# Desktop Remote

Kendalikan PC Windows dari HP, laptop, atau browser mana pun. Cukup **1 file `DesktopRemote.exe`** — tanpa instalasi, tanpa WebView2, tanpa `.dll` tambahan.

## Fitur

- **Remote lewat browser** — buka alamat PC, login, dan layar langsung tampil. Mouse, keyboard, layar sentuh (HP/tablet), pintasan keyboard (Alt+Tab, Task Manager, Win, dll.), dan mode layar penuh.
- **Lancar di PC spek rendah & internet tidak stabil**
  - Capture layar lewat GPU (DXGI Desktop Duplication), otomatis pindah ke GDI jika GPU tidak tersedia.
  - Kualitas & resolusi menyesuaikan kecepatan internet secara otomatis (mode *Otomatis*, *Hemat data*, *Seimbang*, *Tajam*).
  - Hanya bagian layar yang berubah yang dikirim; frame penuh di-encode paralel di semua core CPU.
  - Kontrol aliran berbasis ACK: frame lama tidak menumpuk, jeda tidak makin lama saat internet lambat.
  - Sambung ulang otomatis saat koneksi putus.
- **Suara PC** ikut terdengar di browser (video, musik, game).
- **Chat & panggilan suara dua arah** — antara aplikasi PC dan browser, dengan notifikasi pesan/panggilan masuk. Suara lewat koneksi remote yang sama (jalan juga lewat Cloudflare Tunnel).
- **Port web bisa diatur** di Pengaturan (default 8787).
- **Remote Desktop Windows (RDP)** — aktifkan RDP & firewall dalam 1 klik dan unduh file `.rdp` siap pakai.
- **Akses dari mana saja** — jaringan lokal (LAN), Tailscale VPN, domain publik, atau Cloudflare Tunnel (`cloudflared` sudah tertanam di dalam `.exe`). Cloudflare Tunnel cukup dipasang dengan tombol **Login dengan Cloudflare**, tanpa menyalin token.
- **Selalu layar penuh** — saat internet lambat, ketajaman turun seperti YouTube (1080p → 720p → 480p), tetapi layar tidak mengecil.
- **Aman** — multi-akun dengan password Argon2id, daftar perangkat yang sedang terhubung (bisa diputus), riwayat aktivitas, dan pembatas percobaan login.
- **Aplikasi desktop sederhana** — tombol Mulai/Hentikan Remote, berjalan di System Tray, opsi jalan otomatis saat Windows menyala, cegah PC tidur, dan **update otomatis** dari GitHub Releases.

## Cara Pakai

1. Unduh **`DesktopRemote.exe`** dari halaman [Releases](https://github.com/Enricko/desktop-remote/releases) lalu jalankan.
2. Klik **▶ Mulai Remote** (aktif otomatis secara default).
3. Di HP / laptop lain, buka alamat yang tampil di aplikasi (misalnya `http://192.168.1.10:8787`), lalu login.
   - Login pertama: **`admin`** / **`admin123`** — segera ganti lewat menu ☰ → *Pengaturan & pengguna*.
4. Setelah login, layar PC langsung tampil. Halaman **Pengaturan** (`/dashboard`) bersifat opsional untuk mengatur jaringan, akun, dan melihat riwayat.

> Untuk mengaktifkan Remote Desktop Windows (RDP) & aturan firewall, jalankan aplikasi sebagai Administrator sekali lalu klik **Aktifkan RDP**.

### Tips koneksi lambat

Buka menu **Kualitas** di toolbar atas:
- **Otomatis** (disarankan) — menyesuaikan sendiri.
- **Hemat data** — untuk internet lambat / kuota terbatas.
- Turunkan FPS ke **15** jika internet sangat terbatas.

## Build dari Source

Butuh [Rust](https://rustup.rs) di Windows:

```powershell
git clone https://github.com/Enricko/desktop-remote.git
cd desktop-remote
cargo build --release -p desktop-remote
```

Hasilnya: `target\release\DesktopRemote.exe`

Ukur performa capture & encode di PC Anda:

```powershell
cargo run --release -p desktop-remote-core --example bench_capture
```

## Rilis Versi Baru

1. Naikkan `version` di `Cargo.toml`.
2. Tulis perubahannya di [`CHANGELOG.md`](CHANGELOG.md) dengan judul `## v0.x.y`, berisi bagian `### Indonesia` dan `### English`.
   (`cargo test` dan workflow rilis akan gagal jika bagian versi ini belum ada.)
3. Commit, lalu push tag:

```powershell
git tag v0.x.y
git push origin v0.x.y
```

GitHub Actions akan mem-build `DesktopRemote.exe` dan membuat Release berisi **"Apa yang baru"** dari `CHANGELOG.md` plus **panduan cara pakai ID/EN** (`.github/RELEASE_GUIDE.md`).
Aplikasi yang sudah terpasang akan mendeteksi versi baru, dan setelah update menampilkan daftar perubahannya.

## Struktur Proyek

- `crates/core` — konfigurasi, database SQLite + Argon2id, riwayat aktivitas, deteksi jaringan, Cloudflare Tunnel, capture layar (DXGI/GDI) & input mouse/keyboard.
- `crates/server` — web server Axum, halaman remote/login/pengaturan, streaming WebSocket adaptif (`/ws/rdp`), generator file `.rdp`.
- `crates/desktop` — aplikasi Windows native (`DesktopRemote.exe`) dengan System Tray & update otomatis.

## Data & Log

- Data: `%LOCALAPPDATA%\DesktopRemote\data`
- Log: `%LOCALAPPDATA%\DesktopRemote\data\logs\desktop-remote.log`

## Rencana

- Encoding video H.264 (NVENC / AMF / QuickSync) agar tetap mulus di internet lambat.
- Sinkronisasi clipboard dua arah & transfer file.

## Lisensi pihak ketiga

- RNNoise (Xiph.Org, BSD-3-Clause), versi WebAssembly dari [@jitsi/rnnoise-wasm](https://github.com/jitsi/rnnoise-wasm) (Apache-2.0) — lihat `crates/server/assets/rnnoise-LICENSE.txt`.
