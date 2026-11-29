# Changelog

Format tiap versi: `## vX.Y.Z`, lalu `### Indonesia` dan `### English`.
Bagian versi yang sedang dirilis otomatis masuk ke catatan GitHub Release dan
ditampilkan di aplikasi setelah update.

## v0.4.0

### Indonesia
- **Login dengan Cloudflare:** Cloudflare Tunnel kini bisa dipasang cukup dengan login di browser. Klik "Login dengan Cloudflare", pilih domain, lalu tunnel dibuat & tersambung otomatis di alamat remote.domainanda.com (default). Tidak perlu lagi menyalin token.
- Nama alamat bisa diganti kapan saja (misalnya pc.domainanda.com): ubah kolom Alamat domain lalu klik Simpan. Hanya 1 alamat yang aktif; alamat lama otomatis dihapus, tanpa login ulang.
- Proses tunnel ikut berhenti saat aplikasi ditutup, tidak tertinggal berjalan sendiri.
- Alamat yang sudah dipakai (misalnya website) tidak akan pernah ditimpa. Ada peringatan bila memakai domain utama.
- Layar remote selalu tampil penuh. Saat internet lambat, ketajaman turun seperti video YouTube (1080p → 720p → 480p) dan gambar sedikit buram, tetapi layarnya tidak lagi mengecil.
- Panel Statistik menampilkan kualitas saat ini (misalnya 720p).

### English
- **Sign in with Cloudflare:** Cloudflare Tunnel can now be set up just by signing in from your browser. Click "Login dengan Cloudflare", pick your domain, and the tunnel is created and connected automatically at remote.yourdomain.com (default). No more copying tokens.
- You can rename the address any time (e.g. pc.yourdomain.com): edit the address field and click Save. Only one address is active; the old one is removed automatically, no need to sign in again.
- The tunnel process now stops together with the app instead of being left running.
- Addresses already in use (e.g. a website) are never overwritten. You get a warning when using a root domain.
- The remote screen now always fills the window. On a slow connection the sharpness drops like a YouTube video (1080p → 720p → 480p) and the picture gets slightly blurry, but the screen no longer shrinks.
- The Stats panel shows the current quality (e.g. 720p).

## v0.3.1

### Indonesia
- Mode gelap & terang di aplikasi desktop (tombol di kanan atas), otomatis mengikuti pengaturan Windows.
- Mode gelap & terang di website: halaman login, layar remote (menu ☰), dan Pengaturan.
- Setelah update, aplikasi menampilkan daftar perubahan seperti ini.

### English
- Dark & light mode in the desktop app (button at the top right), follows the Windows setting by default.
- Dark & light mode on the website: login page, remote screen (☰ menu), and Settings.
- After updating, the app now shows a list of what changed, like this one.

## v0.3.0

### Indonesia
- Nama baru: Desktop Remote. Tampilan aplikasi desktop dirombak agar lebih mudah dipahami.
- Tombol Mulai / Hentikan Remote dan cek update otomatis dari GitHub.
- Streaming jauh lebih lancar: capture lewat GPU, kualitas & resolusi menyesuaikan internet, sambung ulang otomatis.
- Website: setelah login langsung ke layar remote; Dashboard menjadi halaman Pengaturan opsional.
- Kontrol sentuh di HP, keyboard layar, dan tombol pintasan (Alt+Tab, Task Manager, dll.).

### English
- New name: Desktop Remote. Redesigned, easier-to-understand desktop app.
- Start / Stop Remote button and automatic update check from GitHub.
- Much smoother streaming: GPU capture, quality & resolution adapt to your connection, automatic reconnect.
- Website: after login you go straight to the remote screen; the Dashboard is now an optional Settings page.
- Touch controls on phones, on-screen keyboard, and shortcut buttons (Alt+Tab, Task Manager, etc.).
