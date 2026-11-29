---

## 🇮🇩 Cara menggunakan

**1. Unduh & jalankan**
- Unduh **`DesktopRemote.exe`** di bagian *Assets* di bawah, simpan di folder mana saja, lalu buka.
- Jika muncul peringatan *Windows melindungi PC Anda*, klik **Info selengkapnya → Tetap jalankan**.

**2. Nyalakan remote**
- Klik **▶ Mulai Remote** (secara default sudah aktif otomatis saat aplikasi dibuka).
- Jika Windows Firewall bertanya, klik **Izinkan akses**.

**3. Buka dari perangkat lain**
- Di HP / laptop lain yang **satu WiFi**, buka alamat di bagian *WiFi / jaringan sama* (contoh `http://192.168.1.10:8787`).
- Login pertama: **`admin` / `admin123`** → segera ganti password di tab **Pengguna**.
- Setelah login, layar PC langsung tampil. Gunakan toolbar di atas untuk kualitas, keyboard, layar penuh, dan menu.

**4. Akses dari luar rumah / kantor** (pilih salah satu)
- **Tailscale (paling mudah):** pasang Tailscale di PC ini dan di HP, login dengan akun yang sama, lalu buka alamat *Tailscale VPN*.
- **Cloudflare Tunnel:** di tab **Pengaturan → Akses dari luar jaringan**, pilih Cloudflare Tunnel, boleh kosongkan Alamat domain (otomatis `remote.domainanda.com`) atau isi nama sendiri, lalu klik **Login dengan Cloudflare** dan pilih domain Anda di browser. Tunnel dibuat otomatis. Butuh domain yang sudah terdaftar di Cloudflare.

**5. Chat & panggilan suara**
- Di browser: klik **💬 Chat** di toolbar untuk mengirim pesan, atau **Telepon** untuk menelepon PC.
- Di PC: buka tab **Chat** untuk membalas, klik **Angkat / Tolak** saat ada panggilan, atau **📞 Panggil Suara** untuk menelepon pengguna di browser.
- Panggilan suara dari browser butuh alamat HTTPS (misalnya Cloudflare Tunnel). Pakai headset agar tidak bergema.
- **Isolasi suara** aktif otomatis saat panggilan (hanya suara bicara yang terkirim). Tombol **Isolasi** untuk mematikannya, misalnya saat ingin memperdengarkan musik.

**Tips**
- Port web bisa diganti di **Pengaturan → Umum → Port web** (default 8787).
- Beri akun **Hanya lihat** untuk orang yang cukup menonton layar (misalnya untuk presentasi atau pemantauan). Hak akses diubah admin di Dashboard Web → Pengguna.
- Suara PC ikut terdengar di browser; tombol 🔊 **Suara** di toolbar untuk membisukan. Di HP, ketuk layar sekali dulu.
- Perlu mengontrol jendela Administrator (Rename PC, regedit, dll.)? Centang **Jalankan sebagai Administrator** di Pengaturan → Umum. Agar konfirmasi UAC tidak muncul sama sekali, centang juga **Selalu izinkan Administrator** (keamanan PC berkurang).
- Internet lambat? Buka **Kualitas → Hemat data**, atau turunkan FPS ke 15.
- Di HP: ketuk = klik, geser dua jari = scroll, ketuk dua jari = klik kanan.
- Klik **Sembunyikan ke Tray** agar aplikasi tetap berjalan di latar belakang.
- Update berikutnya akan terdeteksi otomatis di aplikasi (**Perbarui Sekarang**).

---

## 🇬🇧 How to use

**1. Download & run**
- Download **`DesktopRemote.exe`** from the *Assets* section below, put it in any folder, and open it.
- If you see *Windows protected your PC*, click **More info → Run anyway**.

**2. Turn on remote access**
- Click **▶ Mulai Remote** (Start Remote — it starts automatically by default).
- If Windows Firewall asks, click **Allow access**.

**3. Connect from another device**
- On a phone / laptop on the **same Wi-Fi**, open the address shown under *WiFi / jaringan sama* (e.g. `http://192.168.1.10:8787`).
- First login: **`admin` / `admin123`** → change the password right away in the **Pengguna** (Users) tab.
- After logging in, the PC screen appears immediately. Use the toolbar at the top for quality, keyboard, full screen, and the menu.

**4. Access from outside your home / office** (pick one)
- **Tailscale (easiest):** install Tailscale on this PC and on your phone, sign in with the same account, then open the *Tailscale VPN* address.
- **Cloudflare Tunnel:** in **Pengaturan (Settings) → Akses dari luar jaringan**, choose Cloudflare Tunnel, leave the address empty (defaults to `remote.yourdomain.com`) or type your own, click **Login dengan Cloudflare** and pick your domain in the browser. The tunnel is created automatically. Requires a domain already added to Cloudflare.

**5. Chat & voice calls**
- In the browser: click **💬 Chat** in the toolbar to send messages, or **Telepon** (Call) to call the PC.
- On the PC: open the **Chat** tab to reply, click **Angkat / Tolak** (Answer / Decline) for incoming calls, or **📞 Panggil Suara** to call the browser user.
- Voice calls from the browser need an HTTPS address (e.g. Cloudflare Tunnel). Use a headset to avoid echo.
- **Voice isolation** is on by default during calls (only speech is sent). Use the **Isolasi** button to turn it off, e.g. to share music.

**Tips**
- The web port can be changed in **Pengaturan → Umum → Port web** (Settings → General, default 8787).
- Give **Hanya lihat** (view only) accounts to people who only need to watch the screen (e.g. presentations or monitoring). Admins change access levels in Web Dashboard → Users.
- PC sound plays in the browser; use the 🔊 **Suara** toolbar button to mute. On phones, tap the screen once first.
- Need to control Administrator windows (Rename PC, regedit, etc.)? Tick **Jalankan sebagai Administrator** (Run as Administrator) in Settings → General. To skip UAC prompts entirely, also tick **Selalu izinkan Administrator** (Always allow Administrator; lowers PC security).
- Slow internet? Open **Kualitas → Hemat data** (Quality → Data saver), or lower FPS to 15.
- On phones: tap = click, two-finger drag = scroll, two-finger tap = right click.
- Click **Sembunyikan ke Tray** (Hide to tray) to keep the app running in the background.
- Future updates are detected automatically inside the app (**Perbarui Sekarang** / Update now).
