# Lufria Desktop Remote

Aplikasi **Remote Desktop Host Windows 100% Rust** dalam **1 file `.exe` portable tunggal** (`LufriaRemoteHost.exe`) — tanpa dependency WebView2, tanpa `.dll` tambahan, dan sudah menanam `cloudflared` di dalamnya.

## Fitur Utama

- **Single Portable `.exe`:** GUI Native Win32 (resizable + System Tray), Axum Web Portal, dan `cloudflared` tertanam langsung di dalam 1 binary.
- **2 Jalur Akses Sekaligus:**
  - **Web Browser Remote (`/remote`):** Streaming protokol `LFT1` (persistent GDI `DIBSection`, dirty-tile delta 128×128 px, parallel multi-core JPEG encoding via `rayon` + `jpeg-encoder`, `<canvas>` + `createImageBitmap`, kursor overlay, dan kontrol mouse/keyboard penuh).
  - **Windows RDP Native (`:3389`):** 1-klik aktifkan Windows RDP + aturan Firewall (`3389` & `8787`), serta generator file `.rdp` siap klik.
- **Deteksi Otomatis Jaringan:** Menampilkan alamat akses untuk **IP Private LAN (jaringan sama)**, **Tailscale VPN (`100.64.0.0/10`)**, dan **Domain / Cloudflare Tunnel**.
- **Manajemen User & Keamanan:** Multi-user dengan password Argon2id, daftar perangkat yang sedang aktif (bisa di-Kick), Audit Log lengkap, rate-limiter anti brute-force, Startup Windows otomatis, dan Anti-Sleep.

## Cara Pakai Cepat (Windows)

1. Unduh **`LufriaRemoteHost.exe`** dari halaman [Releases](https://github.com/Enricko/desktop-remote/releases).
2. Klik kanan → **Run as administrator** (sekali saja saat pertama kali untuk mengaktifkan Windows RDP & Firewall).
3. Klik **"Aktifkan Windows RDP"** di dalam aplikasi agar port RDP `3389` dan Web Remote `8787` diizinkan di Windows Firewall.
4. Buka Web Dashboard di `http://127.0.0.1:8787` (atau lewat IP LAN / Tailscale / Cloudflare Tunnel yang tampil di aplikasi).
   - Login default: **`admin`** / **`admin123`** *(segera ganti password di menu Users)*.

## Build dari Source (Real PC Windows)

Pastikan [Rust (`rustup`)](https://rustup.rs) sudah terpasang di Windows:

```powershell
git clone https://github.com/Enricko/desktop-remote.git
cd desktop-remote
cargo build --release -p lufria-desktop
```

Hasil single `.exe` akan berada di:
```text
target\release\LufriaRemoteHost.exe
```

## Struktur Workspace

- `crates/core` — Konfigurasi, SQLite + Argon2id, Audit Log, deteksi IP LAN & Tailscale, tunnel manager (`cloudflared` embedded), dan engine capture `LFT1` + input injection Win32.
- `crates/server` — Web Portal Axum, WebSocket remote (`/ws/rdp`), QR code preview, dan generator file `.rdp`.
- `crates/desktop` — Aplikasi Desktop Native Win32 (`LufriaRemoteHost.exe`) dengan System Tray & layout responsif.

## Rencana Pengembangan di Real PC

- Menambahkan **DXGI Desktop Duplication API** + **WebRTC / H.264 Hardware Encoding (NVENC / AMF / QuickSync)** untuk streaming 60 FPS ultra-low-latency di GPU asli.
- Integrasi clipboard sync dua arah dan transfer file lewat Web Remote.
