# Changelog

Format tiap versi: `## vX.Y.Z`, lalu `### Indonesia` dan `### English`.
Bagian versi yang sedang dirilis otomatis masuk ke catatan GitHub Release dan
ditampilkan di aplikasi setelah update.

## v0.5.0

### Indonesia
- **Chat dua arah:** tab **Chat** baru di aplikasi PC dan tombol 💬 **Chat** di layar remote browser. Ada notifikasi pesan baru di kedua sisi.
- **Panggilan suara dua arah:** tombol **📞 Panggil Suara** di aplikasi PC dan **Telepon** di browser. Panggilan bisa diangkat atau ditolak dari sisi mana pun. Suara berjalan lewat koneksi remote yang sama, jadi tetap jalan lewat Cloudflare Tunnel.
- **Isolasi suara** (seperti di Discord): peredam bising berbasis AI (RNNoise) meredam kipas, ketikan keyboard, dan suara kendaraan tanpa memotong ucapan yang pelan. Bisa dimatikan lewat tombol **Isolasi** saat panggilan. Suara jernih (16 kHz, 16-bit); pemutar menyesuaikan buffer dengan kondisi jaringan dan memudar halus saat koneksi tersendat, jadi tidak ada bunyi klik atau kresek.
- Panggilan suara dari browser butuh alamat HTTPS (misalnya Cloudflare Tunnel). Gunakan headset agar suara tidak bergema.
- **Port web bisa diatur:** Pengaturan → Umum → **Port web**. Remote dan tunnel otomatis dijalankan ulang dengan port baru.
- **Tampilan lebih rapi:** semua tombol di aplikasi PC kini seragam (utama, sekunder, bahaya) dengan penanda fokus keyboard; tab Pengaturan dan Pengguna ditata ulang dalam kolom yang sejajar; tombol tema jadi ikon kecil; daftar perangkat terhubung diringkas per akun. Di web, ikon emoji diganti ikon SVG, daftar sesi menampilkan "Chrome · Windows" alih-alih teks browser mentah, dan daftar akun di Dashboard lebih ringkas.
- **Hak akses per pengguna:** **Kontrol penuh** (mouse & keyboard), **Hanya lihat** (hanya menonton layar; server menolak semua input), atau **Admin**. Bisa dipilih saat membuat akun di aplikasi PC maupun Dashboard Web, dan diubah admin kapan saja di Dashboard Web. Perubahan langsung berlaku ke sesi yang sedang terhubung.
- **Tab Pengguna terkunci dari remote:** siapa pun yang sedang meremote, termasuk admin, tidak bisa menambah, mengubah, atau menghapus pengguna lewat aplikasi PC. Pengguna hanya bisa diubah langsung di PC host (mouse/keyboard fisik) atau oleh admin di Dashboard Web. Percobaan yang ditolak dicatat di riwayat aktivitas.
- **Daftar pengguna di aplikasi PC:** lihat semua akun beserta hak akses, status, dan waktu login terakhir. Pilih akun untuk mengubah hak akses, mengaktifkan/menonaktifkan, mengganti password, atau menghapusnya. Admin terakhir tidak bisa dinonaktifkan atau dihapus.
- **Suara PC terdengar di browser**: video, musik, game, dan suara notifikasi dari PC ikut diputar di layar remote (stereo, ±32 KB/detik). Tombol 🔊 **Suara** di toolbar untuk membisukan. Di HP, ketuk layar sekali agar browser mengizinkan suara. Suara PC dijeda otomatis selama panggilan suara agar tidak bergema.
- **Selalu izinkan Administrator** (Pengaturan → Umum): konfirmasi UAC disetujui otomatis, jadi program yang butuh hak Administrator bisa dibuka dari jauh tanpa harus ke PC. Mematikannya mengembalikan setelan UAC semula.
- **Jalankan sebagai Administrator** (Pengaturan → Umum): jendela Administrator seperti Rename PC, regedit, atau Task Manager kini bisa dikontrol dari jauh. Jika "Jalankan saat Windows menyala" aktif, aplikasi otomatis berjalan sebagai Administrator tanpa konfirmasi UAC setiap login.
- Layar remote kini memberi tahu jika gambar/kontrol dikunci Windows (konfirmasi UAC, layar kunci, atau jendela Administrator), jadi tidak terlihat seperti macet.

### English
- **Two-way chat:** new **Chat** tab in the PC app and a 💬 **Chat** button on the browser remote screen, with new-message notifications on both sides.
- **Two-way voice calls:** **📞 Panggil Suara** (Voice call) in the PC app and **Telepon** (Call) in the browser. Calls can be answered or declined from either side. Audio uses the same remote connection, so it also works over Cloudflare Tunnel.
- **Voice isolation** (like Discord): AI noise suppression (RNNoise) removes fans, keyboard clicks, and traffic without chopping quiet speech. Toggle it with the **Isolasi** button during a call. Clear audio (16 kHz, 16-bit); the player adapts its buffer to the network and fades smoothly when the connection stutters, so there are no clicks or crackles.
- Voice calls from the browser need an HTTPS address (e.g. Cloudflare Tunnel). Use a headset to avoid echo.
- **Custom web port:** Settings → General → **Port web**. Remote access and the tunnel restart automatically on the new port.
- **Cleaner look:** all buttons in the PC app now share one style (primary, secondary, danger) with a keyboard focus ring; the Settings and Users tabs are laid out in aligned columns; the theme toggle is a small icon; connected devices are summarised per account. On the web, emoji icons were replaced with SVG icons, sessions show "Chrome · Windows" instead of raw browser strings, and the Dashboard account list is more compact.
- **Per-user access levels:** **Kontrol penuh** (full control, mouse & keyboard), **Hanya lihat** (view only; the server rejects all input), or **Admin**. Choose it when creating an account in the PC app or the Web Dashboard; admins can change it anytime in the Web Dashboard. Changes apply immediately to active sessions.
- **Users tab locked from remote:** anyone controlling the PC remotely, including admins, cannot add, edit, or delete users through the PC app. Users can only be changed directly at the host PC (physical mouse/keyboard) or by an admin in the Web Dashboard. Denied attempts are recorded in the activity log.
- **User list in the PC app:** see every account with its access level, status, and last login. Select an account to change its access level, enable/disable it, change its password, or delete it. The last admin cannot be disabled or deleted.
- **PC sound in the browser**: video, music, games, and notification sounds from the PC now play on the remote screen (stereo, ~32 KB/s). Use the 🔊 **Suara** toolbar button to mute. On phones, tap the screen once so the browser allows sound. PC sound pauses automatically during voice calls to avoid echo.
- **Always allow Administrator** (Settings → General): UAC prompts are approved automatically, so programs that need Administrator rights can be opened remotely without going to the PC. Turning it off restores the previous UAC setting.
- **Run as Administrator** (Settings → General): Administrator windows such as Rename PC, regedit, or Task Manager can now be controlled remotely. With "start with Windows" enabled, the app starts as Administrator without a UAC prompt at each login.
- The remote screen now tells you when Windows locks the picture/controls (UAC prompt, lock screen, or an Administrator window), so it no longer looks frozen.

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
