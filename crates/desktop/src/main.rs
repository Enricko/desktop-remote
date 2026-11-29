#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use desktop_remote_core::CoreState;
use tracing_subscriber::EnvFilter;

pub const APP_NAME: &str = "Desktop Remote";

#[cfg(target_os = "windows")]
mod update;

#[cfg(target_os = "windows")]
mod win_gui {
    use super::APP_NAME;
    use crate::update::{self, UpdateInfo, CURRENT_VERSION};
    use desktop_remote_core::{
        access,
        config::NetworkMode,
        platform::{self, HostDiagnostics},
        chat::{CallState, ChatMessage, HubEvent},
        preview, tunnel, CoreState,
    };
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;
    use tokio::runtime::Handle;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BeginPaint, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint,
        FillRect, GetDC, GetDeviceCaps, GetStockObject, RedrawWindow, ReleaseDC, RoundRect,
        SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, DEFAULT_CHARSET,
        DEFAULT_GUI_FONT, DEFAULT_PITCH, DT_CENTER, DT_SINGLELINE, DT_VCENTER, FW_BOLD, FW_NORMAL,
        FW_SEMIBOLD, HBRUSH, HDC, LOGPIXELSX, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID,
        RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, SetBkColor, TRANSPARENT,
    };
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    use windows_sys::Win32::UI::Controls::{
        SetWindowTheme, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW,
        LVM_DELETEALLITEMS, LVM_GETHEADER, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETBKCOLOR,
        LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMSTATE, LVM_SETITEMW, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
        LVNI_SELECTED, LVN_ITEMCHANGED, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_NOSORTHEADER, LVS_REPORT,
        LVS_SHOWSELALWAYS, LVS_SINGLESEL, NMHDR, CDDS_ITEMPREPAINT, CDDS_PREPAINT,
        CDRF_NOTIFYITEMDRAW, NMCUSTOMDRAW, NM_CUSTOMDRAW,
    };
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows_sys::Win32::UI::Controls::{ODS_FOCUS, ODS_NOFOCUSRECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, SetWindowsHookExW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSLLHOOKSTRUCT,
        WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_NOTIFY,
        WM_RBUTTONDOWN, WM_SYSKEYDOWN, WS_BORDER,
    };
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::UI::Controls::{
        DRAWITEMSTRUCT, EM_REPLACESEL, EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL, ODS_DISABLED, ODS_SELECTED,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW, GetSystemMetrics,
        GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW, KillTimer, LoadCursorW, LoadIconW,
        LoadImageW, MessageBoxW, MoveWindow, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW,
        SetForegroundWindow, SetTimer, SetWindowTextW, ShowWindow, TrackPopupMenu,
        TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_OWNERDRAW,
        CBN_SELCHANGE, CBS_DROPDOWNLIST, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT,
        ES_AUTOHSCROLL, ES_PASSWORD, IDC_ARROW, IDI_APPLICATION, IDYES, IMAGE_ICON,
        LR_DEFAULTCOLOR, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING, MB_OK,
        MB_YESNO, MF_SEPARATOR, MF_STRING, MINMAXINFO, MSG, SM_CXSMICON, SM_CYFULLSCREEN,
        SM_CYSMICON, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP,
        WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_SETTINGCHANGE,
        GetClassNameW, GetWindowLongW, SetClassLongPtrW, GCLP_HBRBACKGROUND, GWL_STYLE, WM_DESTROY, WM_DRAWITEM,
        WM_GETMINMAXINFO, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_PAINT, WM_RBUTTONUP, WM_SETFONT,
        WM_SIZE, WM_TIMER, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE,
        WS_OVERLAPPEDWINDOW, WS_TABSTOP, WS_VSCROLL, ES_MULTILINE, ES_READONLY, ES_AUTOVSCROLL, ES_NUMBER,
        IsWindowVisible, MB_ICONASTERISK,
    };
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;

    // ───────────────────────── Konstanta ─────────────────────────

    const WINDOW_CLASS: &str = "DesktopRemoteWindow";
    const WM_TRAYICON: u32 = WM_APP + 1;
    const TIMER_REFRESH: usize = 1;
    const TIMER_COPY_RESET: usize = 2;
    const TIMER_UPDATE: usize = 3;
    const TIMER_UPDATE_FIRST: usize = 4;
    const TIMER_WHATS_NEW: usize = 5;
    /// Cek update berkala tiap 6 jam
    const UPDATE_INTERVAL_MS: u32 = 6 * 60 * 60 * 1000;

    // Pesan dari thread latar (cek/unduh update) ke jendela utama
    const WM_UPDATE_RESULT: u32 = WM_APP + 2;
    const WM_UPDATE_PROGRESS: u32 = WM_APP + 3;
    const WM_UPDATE_DONE: u32 = WM_APP + 4;
    const WM_CF_PROGRESS: u32 = WM_APP + 5;
    const WM_CF_DONE: u32 = WM_APP + 6;
    /// Pesan chat / perubahan panggilan dari hub (thread latar)
    const WM_HUB: u32 = WM_APP + 7;
    const TIMER_RING: usize = 6;

    // Ukuran dalam satuan "logis" (96 DPI) — otomatis diskalakan sesuai DPI layar
    const MIN_W: i32 = 760;
    const MIN_H: i32 = 770;
    const START_W: i32 = 840;
    const START_H: i32 = 790;

    const SS_NOPREFIX: u32 = 0x0080;
    const SS_CENTERIMAGE: u32 = 0x0200;
    const SS_ENDELLIPSIS: u32 = 0x4000;

    const TAB_HOME: usize = 0;
    const TAB_SETTINGS: usize = 1;
    const TAB_USERS: usize = 2;
    const TAB_CHAT: usize = 3;

    // ID kontrol
    const ID_NAV_HOME: usize = 1001;
    const ID_NAV_SETTINGS: usize = 1002;
    const ID_NAV_USERS: usize = 1003;
    const ID_NAV_CHAT: usize = 1004;
    const ID_BTN_CHAT_SEND: usize = 1050;
    const ID_BTN_CALL: usize = 1051;
    const ID_BTN_CALL_ACCEPT: usize = 1052;
    const ID_BTN_CALL_REJECT: usize = 1053;
    const ID_BTN_CALL_END: usize = 1054;
    const ID_BTN_OPEN_WEB: usize = 1010;
    const ID_BTN_TRAY: usize = 1011;
    const ID_BTN_SERVICE: usize = 1012;
    const ID_BTN_CHECK_UPDATE: usize = 1013;
    const ID_BTN_DO_UPDATE: usize = 1014;
    const ID_BTN_ENABLE_RDP: usize = 1020;
    const ID_BTN_COPY_LAN: usize = 1021;
    const ID_BTN_COPY_TS: usize = 1022;
    const ID_BTN_COPY_PUB: usize = 1023;
    const ID_BTN_EXPORT_RDP: usize = 1024;
    const ID_CMB_MODE: usize = 1030;
    const ID_BTN_TUNNEL_START: usize = 1031;
    const ID_BTN_TUNNEL_STOP: usize = 1032;
    const ID_BTN_CF_LOGIN: usize = 1034;
    const ID_BTN_SAVE: usize = 1033;
    const ID_BTN_THEME: usize = 1015;
    const ID_BTN_ADD_USER: usize = 1040;
    const ID_BTN_CHANGE_PW: usize = 1041;
    const ID_CMB_ROLE: usize = 1042;
    const ID_LV_USERS: usize = 1043;
    const ID_CMB_UROLE: usize = 1044;
    const ID_BTN_UROLE_SAVE: usize = 1045;
    const ID_BTN_UTOGGLE: usize = 1046;
    const ID_BTN_UDELETE: usize = 1047;

    const ID_TRAY_SHOW: usize = 2001;
    const ID_TRAY_WEB: usize = 2002;
    const ID_TRAY_QUIT: usize = 2003;
    const ID_TRAY_TOGGLE: usize = 2004;

    const MODE_LOCAL: usize = 0;
    const MODE_CLOUDFLARE: usize = 1;
    const MODE_DOMAIN: usize = 2;

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    // Palet warna (terang & gelap)
    struct Palette {
        bg: u32,
        card: u32,
        border: u32,
        field: u32,
        text: u32,
        muted: u32,
        accent: u32,
        accent_dark: u32,
        nav_pressed: u32,
        disabled: u32,
        green: u32,
        green_dark: u32,
        amber: u32,
        red: u32,
        red_dark: u32,
    }

    const LIGHT: Palette = Palette {
        bg: rgb(243, 244, 246),
        card: rgb(255, 255, 255),
        border: rgb(226, 232, 240),
        field: rgb(248, 250, 252),
        text: rgb(17, 24, 39),
        muted: rgb(100, 116, 139),
        accent: rgb(37, 99, 235),
        accent_dark: rgb(29, 78, 216),
        nav_pressed: rgb(229, 231, 235),
        disabled: rgb(203, 213, 225),
        green: rgb(22, 163, 74),
        green_dark: rgb(21, 128, 61),
        amber: rgb(217, 119, 6),
        red: rgb(220, 38, 38),
        red_dark: rgb(185, 28, 28),
    };

    const DARK: Palette = Palette {
        bg: rgb(15, 23, 42),
        card: rgb(30, 41, 59),
        border: rgb(51, 65, 85),
        field: rgb(15, 23, 42),
        text: rgb(241, 245, 249),
        muted: rgb(148, 163, 184),
        accent: rgb(59, 130, 246),
        accent_dark: rgb(37, 99, 235),
        nav_pressed: rgb(51, 65, 85),
        disabled: rgb(71, 85, 105),
        green: rgb(22, 163, 74),
        green_dark: rgb(21, 128, 61),
        amber: rgb(245, 158, 11),
        red: rgb(220, 38, 38),
        red_dark: rgb(185, 28, 28),
    };

    static DARK_ON: AtomicBool = AtomicBool::new(false);

    // Chat & panggilan suara
    static HUB_INBOX: Mutex<Vec<HubEvent>> = Mutex::new(Vec::new());
    static CHAT_UNREAD: AtomicUsize = AtomicUsize::new(0);
    /// 0 = tidak ada, 1 = client memanggil, 2 = host memanggil, 3 = sedang berlangsung
    static CALL_UI: AtomicUsize = AtomicUsize::new(0);

    // "Login dengan Cloudflare" (berjalan di thread terpisah)
    static CF_BUSY: AtomicBool = AtomicBool::new(false);
    static CF_URL: Mutex<String> = Mutex::new(String::new());
    static CF_MSG: Mutex<String> = Mutex::new(String::new());
    /// Hasil: Ok((token, hostname)) atau Err(pesan)
    static CF_RESULT: Mutex<Option<Result<tunnel::LoginResult, String>>> = Mutex::new(None);
    const CF_HELP: &str = "Kosong = remote.<domain Anda>. Ganti nama: ubah kolom di atas, lalu Simpan.";
    static BR_BG: AtomicIsize = AtomicIsize::new(0);
    static BR_CARD: AtomicIsize = AtomicIsize::new(0);
    static BR_FIELD: AtomicIsize = AtomicIsize::new(0);

    fn pal() -> &'static Palette {
        if DARK_ON.load(Ordering::Relaxed) { &DARK } else { &LIGHT }
    }

    fn br_bg() -> isize {
        BR_BG.load(Ordering::Relaxed)
    }
    fn br_card() -> isize {
        BR_CARD.load(Ordering::Relaxed)
    }
    fn br_field() -> isize {
        BR_FIELD.load(Ordering::Relaxed)
    }

    /// Buat ulang brush latar sesuai palet aktif
    fn make_brushes() {
        let p = pal();
        for (slot, color) in [(&BR_BG, p.bg), (&BR_CARD, p.card), (&BR_FIELD, p.field)] {
            let new = unsafe { CreateSolidBrush(color) } as isize;
            let old = slot.swap(new, Ordering::Relaxed);
            if old != 0 {
                unsafe {
                    DeleteObject(old as _);
                }
            }
        }
    }

    // ───────────────────────── State global UI ─────────────────────────

    static DPI: AtomicI32 = AtomicI32::new(96);
    static TAB: AtomicUsize = AtomicUsize::new(TAB_HOME);
    static MODE: AtomicUsize = AtomicUsize::new(MODE_LOCAL);
    static RDP_OK: AtomicBool = AtomicBool::new(false);
    static DEFAULT_PW: AtomicBool = AtomicBool::new(false);
    static TRAY_HINT_SHOWN: AtomicBool = AtomicBool::new(false);
    static REFRESH_TICK: AtomicU32 = AtomicU32::new(0);
    /// Layanan remote (server web + tunnel) sedang berjalan
    static SERVICE_ON: AtomicBool = AtomicBool::new(false);
    static SERVER_TASK: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::new(None);
    /// Ada versi baru di GitHub
    static UPDATE_AVAIL: AtomicBool = AtomicBool::new(false);
    static UPDATE_BUSY: AtomicBool = AtomicBool::new(false);
    static UPDATE_NOTIFIED: AtomicBool = AtomicBool::new(false);
    static UPDATE_INFO: Mutex<Option<UpdateInfo>> = Mutex::new(None);
    static UPDATE_ERR: Mutex<String> = Mutex::new(String::new());
    static FOOTER_MSG: Mutex<String> = Mutex::new(String::new());

    /// Skala dari satuan logis (96 DPI) ke piksel fisik
    fn sc(v: i32) -> i32 {
        v * DPI.load(Ordering::Relaxed) / 96
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        /// Teks / tombol di latar abu-abu (header, footer)
        OnGray,
        /// Teks redup di latar abu-abu
        MutedGray,
        /// Teks normal di dalam kartu putih
        Card,
        /// Teks redup di dalam kartu putih
        CardMuted,
        /// Teks status berwarna (hijau/kuning) di kartu
        Value,
        /// Teks status berwarna di latar abu-abu
        ValueGray,
        /// Kolom teks read-only (alamat yang bisa disalin)
        Field,
        /// Kontrol biasa (tombol, checkbox, input) di dalam kartu
        Ctrl,
        /// Kotak riwayat chat (read-only, latar seperti kolom input)
        Log,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Cond {
        Always,
        /// Hanya tampil di mode Cloudflare Tunnel
        Cloudflare,
        /// Tampil di mode Cloudflare atau Domain sendiri
        NotLocal,
        /// Hanya tampil jika Windows RDP belum aktif
        RdpOff,
        /// Hanya tampil jika ada update
        UpdateAvail,
        /// Hanya tampil jika tidak ada update
        NoUpdate,
        /// Tidak ada panggilan
        CallIdle,
        /// Ada panggilan masuk dari browser
        CallIn,
        /// Host sedang memanggil / panggilan berlangsung
        CallBusy,
    }

    struct Entry {
        h: isize,
        kind: Kind,
        /// None = tampil di semua tab
        tab: Option<usize>,
        cond: Cond,
    }

    struct Ui {
        // Global
        lbl_title: isize,
        lbl_sub: isize,
        btn_open_web: isize,
        btn_theme: isize,
        nav: [isize; 4],
        lbl_footer: isize,
        btn_tray: isize,
        btn_check_update: isize,
        btn_do_update: isize,
        // Beranda — kartu status
        lbl_state: isize,
        btn_service: isize,
        lbl_web_k: isize,
        lbl_web_v: isize,
        lbl_rdp_k: isize,
        lbl_rdp_v: isize,
        btn_enable_rdp: isize,
        lbl_net_k: isize,
        lbl_net_v: isize,
        lbl_sess_k: isize,
        lbl_sess_v: isize,
        // Beranda — kartu cara menghubungkan
        lbl_conn_title: isize,
        lbl_conn_hint: isize,
        lbl_lan_k: isize,
        edt_lan: isize,
        btn_copy_lan: isize,
        lbl_ts_k: isize,
        edt_ts: isize,
        btn_copy_ts: isize,
        lbl_pub_k: isize,
        edt_pub: isize,
        btn_copy_pub: isize,
        lbl_rdpaddr_k: isize,
        edt_rdpaddr: isize,
        btn_export_rdp: isize,
        lbl_login: isize,
        // Pengaturan — umum
        lbl_gen_title: isize,
        lbl_device_k: isize,
        edt_device: isize,
        lbl_port_k: isize,
        edt_port: isize,
        chk_autostart: isize,
        chk_antisleep: isize,
        chk_service_launch: isize,
        chk_admin: isize,
        chk_uac: isize,
        lbl_start_k: isize,
        lbl_power_k: isize,
        lbl_adm_k: isize,
        lbl_admin_hint: isize,
        // Pengaturan — akses
        lbl_acc_title: isize,
        lbl_mode_k: isize,
        cmb_mode: isize,
        lbl_mode_hint: isize,
        lbl_cf_k: isize,
        btn_cf_login: isize,
        lbl_token_k: isize,
        edt_token: isize,
        btn_tunnel_start: isize,
        btn_tunnel_stop: isize,
        lbl_token_help: isize,
        lbl_domain_k: isize,
        edt_domain: isize,
        lbl_rdphost_k: isize,
        edt_rdphost: isize,
        btn_save: isize,
        // Pengguna
        lbl_add_title: isize,
        lbl_add_hint: isize,
        lbl_nu_k: isize,
        edt_nu: isize,
        lbl_np_k: isize,
        edt_np: isize,
        lbl_role_k: isize,
        cmb_role: isize,
        lv_users: isize,
        lbl_urole_k: isize,
        cmb_urole: isize,
        btn_urole_save: isize,
        btn_utoggle: isize,
        btn_udelete: isize,
        btn_add_user: isize,
        lbl_pw_title: isize,
        lbl_pw_hint: isize,
        lbl_pw1_k: isize,
        edt_pw1: isize,
        lbl_pw2_k: isize,
        edt_pw2: isize,
        btn_change_pw: isize,
        lbl_users_note: isize,
        // Chat
        lbl_chat_title: isize,
        lbl_call_status: isize,
        btn_call: isize,
        btn_call_accept: isize,
        btn_call_reject: isize,
        btn_call_end: isize,
        edt_chat_log: isize,
        edt_chat_in: isize,
        btn_chat_send: isize,
        lbl_chat_note: isize,
    }

    struct AppContext {
        state: Arc<CoreState>,
        rt: Handle,
        cached_diag: Mutex<HostDiagnostics>,
        ui: Ui,
        reg: Vec<Entry>,
        /// (kotak, is_field): kartu putih atau kotak kolom alamat
        cards: Mutex<Vec<(RECT, bool)>>,
        value_colors: Mutex<Vec<(isize, u32)>>,
        font_btn: isize,
        icon_small: isize,
    }

    static CTX: OnceLock<AppContext> = OnceLock::new();

    // ───────────────────────── Helper Win32 ─────────────────────────

    pub fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn show_error_box(title: &str, body: &str) {
        let t = wide(title);
        let b = wide(body);
        unsafe {
            MessageBoxW(null_mut(), b.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
        }
    }

    /// Jika aplikasi sudah berjalan (misal di System Tray), munculkan jendelanya & return true
    pub fn focus_existing_instance() -> bool {
        let cls = wide(WINDOW_CLASS);
        unsafe {
            let existing = FindWindowW(cls.as_ptr(), null());
            if !existing.is_null() {
                ShowWindow(existing, SW_RESTORE);
                SetForegroundWindow(existing);
                return true;
            }
        }
        false
    }

    fn get_text(h: isize) -> String {
        unsafe {
            let hwnd = h as HWND;
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }

    /// Ubah teks kontrol hanya jika berbeda (mencegah kedip saat refresh berkala)
    fn set_text(h: isize, text: &str) {
        if get_text(h) == text {
            return;
        }
        let w = wide(text);
        unsafe {
            SetWindowTextW(h as HWND, w.as_ptr());
            // tombol owner-drawn tidak selalu menggambar ulang sendiri saat teksnya berubah
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(h as HWND, null(), 0);
        }
    }

    /// Tombol bergaya sekunder / bahaya (lihat draw_button)
    static SECONDARY_BTNS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
    static DANGER_BTNS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

    /// Campur dua warna COLORREF (t = 0..1 menuju `b`)
    fn mix(a: u32, b: u32, t: f32) -> u32 {
        let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
        let m = |s: u32| ((ch(a, s) + (ch(b, s) - ch(a, s)) * t).round() as u32 & 0xFF) << s;
        m(0) | m(8) | m(16)
    }

    fn enable(h: isize, on: bool) {
        unsafe {
            EnableWindow(h as HWND, if on { 1 } else { 0 });
        }
    }

    fn is_checked(h: isize) -> bool {
        unsafe { SendMessageW(h as HWND, BM_GETCHECK, 0, 0) == 1 }
    }

    /// Pindahkan kontrol (koordinat logis, otomatis diskalakan)
    fn mv(h: isize, x: i32, y: i32, w: i32, hh: i32) {
        unsafe {
            MoveWindow(h as HWND, sc(x), sc(y), sc(w).max(4), sc(hh).max(4), 0);
        }
    }

    fn msg_box(hwnd: HWND, title: &str, body: &str) {
        msg_box_icon(hwnd, title, body, MB_ICONINFORMATION);
    }

    fn msg_box_icon(hwnd: HWND, title: &str, body: &str, icon: u32) {
        let t = wide(title);
        let b = wide(body);
        unsafe {
            MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), MB_OK | icon);
        }
    }

    // ───────────────────────── Hak akses pengguna ─────────────────────────

    /// Tab Pengguna hanya boleh diubah langsung di PC ini (atau admin lewat Dashboard Web).
    /// Klik yang datang dari remote oleh akun non-admin ditolak.
    fn deny_remote_user_change(hwnd: HWND) -> bool {
        // Klik/ketikan terakhir dibuat program (SendInput dari remote), bukan mouse/keyboard fisik
        if !LAST_INPUT_INJECTED.load(Ordering::Relaxed) {
            return false;
        }
        let Some(who) = access::active_remote_actor() else { return false };
        if let Some(ctx) = CTX.get() {
            let _ = ctx.state.db.add_audit(&who, "user_change_denied", "remote", "Mencoba mengubah pengguna dari aplikasi PC lewat remote");
        }
        msg_box_icon(
            hwnd,
            "Tidak Diizinkan dari Remote",
            &format!(
                "Perubahan ini dilakukan dari remote (akun '{who}'), jadi tab Pengguna tidak bisa diubah \
                 — berlaku juga untuk admin.\n\n\
                 Pengguna hanya bisa ditambah atau diubah:\n\
                 • langsung di PC ini, atau\n\
                 • oleh admin lewat Dashboard Web."
            ),
            MB_ICONWARNING,
        );
        true
    }

    /// Pilihan hak akses di combobox (urutan = indeks)
    const ROLE_OPTIONS: [(&str, &str); 3] =
        [("user", "Kontrol penuh"), ("viewer", "Hanya lihat"), ("admin", "Admin")];

    fn combo_role(cmb: isize) -> &'static str {
        let i = unsafe { SendMessageW(cmb as HWND, CB_GETCURSEL, 0, 0) };
        ROLE_OPTIONS.get(i.max(0) as usize).map(|r| r.0).unwrap_or("user")
    }

    fn host_audit(action: &str, detail: &str) {
        if let Some(ctx) = CTX.get() {
            let _ = ctx.state.db.add_audit("pc-host", action, "127.0.0.1", detail);
        }
    }

    static USER_ROWS: Mutex<Vec<desktop_remote_core::db::UserRecord>> = Mutex::new(Vec::new());
    /// true jika klik mouse / tombol keyboard terakhir berasal dari SendInput (remote), bukan perangkat fisik
    static LAST_INPUT_INJECTED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn ll_mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && matches!(wparam as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP) {
            let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            LAST_INPUT_INJECTED.store(info.flags & LLMHF_INJECTED != 0, Ordering::Relaxed);
        }
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    unsafe extern "system" fn ll_key_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
            LAST_INPUT_INJECTED.store(info.flags & LLKHF_INJECTED != 0, Ordering::Relaxed);
        }
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    fn install_input_hooks() {
        unsafe {
            let hinst = GetModuleHandleW(null());
            SetWindowsHookExW(WH_MOUSE_LL, Some(ll_mouse_proc), hinst, 0);
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_key_proc), hinst, 0);
        }
    }

    fn selected_user() -> Option<desktop_remote_core::db::UserRecord> {
        let ctx = CTX.get()?;
        let i = unsafe {
            SendMessageW(ctx.ui.lv_users as HWND, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as LPARAM)
        };
        if i < 0 {
            return None;
        }
        USER_ROWS.lock().ok()?.get(i as usize).cloned()
    }

    fn lv_set(lv: isize, row: i32, col: i32, text: &str, insert: bool) {
        let w = wide(text);
        let mut it: LVITEMW = unsafe { std::mem::zeroed() };
        it.mask = LVIF_TEXT;
        it.iItem = row;
        it.iSubItem = col;
        it.pszText = w.as_ptr() as *mut u16;
        let msg = if insert { LVM_INSERTITEMW } else { LVM_SETITEMW };
        unsafe { SendMessageW(lv as HWND, msg, 0, &it as *const _ as LPARAM) };
    }

    /// Muat ulang daftar pengguna dari database; `select` = username yang dipilih setelahnya
    fn refresh_user_list(select: Option<&str>) {
        let Some(ctx) = CTX.get() else { return };
        let lv = ctx.ui.lv_users;
        let prev = select.map(str::to_string).or_else(|| selected_user().map(|u| u.username));
        let users = ctx.state.db.list_users().unwrap_or_default();
        unsafe { SendMessageW(lv as HWND, LVM_DELETEALLITEMS, 0, 0) };
        let mut sel = 0usize;
        for (i, u) in users.iter().enumerate() {
            let r = i as i32;
            lv_set(lv, r, 0, &u.username, true);
            lv_set(lv, r, 1, access::role_label(&u.role), false);
            lv_set(lv, r, 2, if u.enabled { "Aktif" } else { "Nonaktif" }, false);
            let last = u
                .last_login_at
                .as_deref()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .map(|t| t.with_timezone(&chrono::Local).format("%d %b %Y %H:%M").to_string())
                .unwrap_or_else(|| "Belum pernah".into());
            lv_set(lv, r, 3, &last, false);
            if prev.as_deref() == Some(u.username.as_str()) {
                sel = i;
            }
        }
        if let Ok(mut rows) = USER_ROWS.lock() {
            *rows = users;
        }
        let mut it: LVITEMW = unsafe { std::mem::zeroed() };
        it.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        it.state = LVIS_SELECTED | LVIS_FOCUSED;
        unsafe { SendMessageW(lv as HWND, LVM_SETITEMSTATE, sel, &it as *const _ as LPARAM) };
        update_user_actions();
    }

    /// Sesuaikan combobox hak akses & tombol aktif/nonaktif dengan akun yang dipilih
    fn update_user_actions() {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        let Some(sel) = selected_user() else { return };
        let idx = ROLE_OPTIONS.iter().position(|r| r.0 == sel.role).unwrap_or(0);
        unsafe { SendMessageW(u.cmb_urole as HWND, CB_SETCURSEL, idx, 0) };
        set_text(u.btn_utoggle, if sel.enabled { "Nonaktifkan" } else { "Aktifkan" });
    }

    /// Subclass ListView: warnai teks judul kolom sesuai tema (header bawaan tetap gelap di mode gelap)
    unsafe extern "system" fn lv_subclass(
        h: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        _data: usize,
    ) -> LRESULT {
        if msg == WM_NOTIFY {
            let nm = unsafe { &*(lparam as *const NMHDR) };
            if nm.code == NM_CUSTOMDRAW && nm.hwndFrom == unsafe { SendMessageW(h, LVM_GETHEADER, 0, 0) } as HWND {
                let cd = unsafe { &*(lparam as *const NMCUSTOMDRAW) };
                if cd.dwDrawStage == CDDS_PREPAINT {
                    return CDRF_NOTIFYITEMDRAW as LRESULT;
                }
                if cd.dwDrawStage == CDDS_ITEMPREPAINT {
                    unsafe { SetTextColor(cd.hdc, pal().text) };
                    return 0; // CDRF_DODEFAULT
                }
            }
        }
        unsafe { DefSubclassProc(h, msg, wparam, lparam) }
    }

    /// Warna daftar pengguna mengikuti tema
    fn theme_user_list(dark: bool) {
        let Some(ctx) = CTX.get() else { return };
        let lv = ctx.ui.lv_users as HWND;
        let p = pal();
        unsafe {
            SendMessageW(lv, LVM_SETBKCOLOR, 0, p.field as LPARAM);
            SendMessageW(lv, LVM_SETTEXTBKCOLOR, 0, p.field as LPARAM);
            SendMessageW(lv, LVM_SETTEXTCOLOR, 0, p.text as LPARAM);
            // #133 AllowDarkModeForWindow: tanpa ini teks judul kolom tetap gelap di mode gelap
            let lib = wide("uxtheme.dll");
            let m = LoadLibraryW(lib.as_ptr());
            let allow = if m.is_null() { None } else { GetProcAddress(m, 133usize as *const u8) };
            let allow_dark = |h: HWND| {
                if let Some(f) = allow {
                    let f: extern "system" fn(HWND, i32) -> i32 = std::mem::transmute(f);
                    f(h, dark as i32);
                }
            };
            allow_dark(lv);
            let theme = wide(if dark { "DarkMode_Explorer" } else { "Explorer" });
            SetWindowTheme(lv, theme.as_ptr(), null());
            let header = SendMessageW(lv, LVM_GETHEADER, 0, 0) as HWND;
            if !header.is_null() {
                allow_dark(header);
                let ht = wide(if dark { "DarkMode_ItemsView" } else { "ItemsView" });
                SetWindowTheme(header, ht.as_ptr(), null());
                SendMessageW(header, 0x031A /* WM_THEMECHANGED */, 0, 0);
            }
        }
    }

    // ───────────────────────── Administrator ─────────────────────────

    /// Startup Windows: jika berjalan sebagai Administrator pakai Task Scheduler (tanpa UAC saat login),
    /// selain itu pakai Registry Run seperti biasa.
    fn apply_autostart(cfg: &desktop_remote_core::config::AppConfig) -> String {
        let admin_task = cfg.auto_start && cfg.run_as_admin && platform::is_elevated();
        if admin_task {
            let _ = platform::apply_windows_autostart(false);
            match platform::apply_admin_autostart(true) {
                Ok(()) => "\nAutostart Windows diaktifkan (sebagai Administrator, tanpa konfirmasi UAC).".into(),
                Err(e) => format!("\n{e}"),
            }
        } else {
            let _ = platform::apply_admin_autostart(false);
            match platform::apply_windows_autostart(cfg.auto_start) {
                Ok(m) => format!("\n{m}"),
                Err(e) => format!("\n{e}"),
            }
        }
    }

    /// Minta Windows membuka aplikasi ini sebagai Administrator. true = berhasil (UAC disetujui).
    pub fn launch_elevated(extra_args: &str) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let verb = wide("runas");
        let file = wide(&exe.to_string_lossy());
        let args = wide(&format!("--elevated {extra_args}"));
        let r = unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), file.as_ptr(), args.as_ptr(), null(), SW_SHOW) };
        r as isize > 32
    }

    fn relaunch_as_admin(hwnd: HWND) {
        let was_on = service_on();
        if !launch_elevated(if was_on { "--start-service" } else { "" }) {
            msg_box_icon(
                hwnd,
                "Tetap Berjalan Biasa",
                "Konfirmasi Administrator dibatalkan. Aplikasi tetap berjalan tanpa hak Administrator;\n\
                 akan dicoba lagi saat aplikasi dibuka berikutnya.",
                MB_ICONWARNING,
            );
            return;
        }
        stop_service(hwnd);
        remove_tray_icon(hwnd);
        unsafe {
            DestroyWindow(hwnd);
        }
    }

    /// "Selalu izinkan Administrator": ubah setelan UAC Windows (konfirmasi otomatis disetujui)
    fn apply_uac_toggle(hwnd: HWND, chk: isize, cfg: &mut desktop_remote_core::config::AppConfig) -> String {
        let want = is_checked(chk);
        let current = platform::uac_consent_value();
        if want == (current == Some(0)) {
            return String::new();
        }
        let set_box = |on: bool| unsafe {
            SendMessageW(chk as HWND, BM_SETCHECK, on as usize, 0);
        };
        if want {
            if !confirm(
                hwnd,
                "Selalu Izinkan Administrator?",
                "Windows tidak akan lagi menampilkan konfirmasi UAC (\"Do you want to allow this app…\") — \
                 semua program yang meminta hak Administrator langsung diizinkan.\n\n\
                 Ini memudahkan remote, tapi mengurangi keamanan PC: program berbahaya juga tidak akan ditanya.\n\n\
                 Windows meminta konfirmasi sekali untuk mengubah setelan ini. Lanjutkan?",
            ) {
                set_box(false);
                return String::new();
            }
            cfg.uac_restore = current.filter(|v| *v != 0).unwrap_or(5);
        }
        let value = if want { 0 } else { cfg.uac_restore };
        match platform::set_uac_consent(value) {
            Ok(()) if want => "\nKonfirmasi Administrator (UAC) kini disetujui otomatis.".into(),
            Ok(()) => "\nKonfirmasi Administrator (UAC) dinyalakan kembali.".into(),
            Err(e) => {
                set_box(!want);
                format!("\n{e}")
            }
        }
    }

    // ───────────────────────── Port web ─────────────────────────

    /// Terapkan port baru: jalankan ulang layanan bila sedang aktif. Kembali ke port lama jika gagal.
    fn apply_port_change(hwnd: HWND, old_bind: &str, port: u16) -> String {
        let Some(ctx) = CTX.get() else { return String::new() };
        let cfg = ctx.state.get_config();
        let mut msg = format!("\n\nPort web sekarang {port}.");
        if service_on() {
            stop_service(hwnd);
            if let Err(e) = start_service(hwnd) {
                let mut back = ctx.state.get_config();
                back.bind_addr = old_bind.to_string();
                let _ = ctx.state.update_config(back);
                set_text(ctx.ui.edt_port, &web_port(old_bind));
                let _ = start_service(hwnd);
                msg_box_icon(hwnd, "Port Tidak Bisa Dipakai", &format!("{e}\n\nPort dikembalikan ke {}.", web_port(old_bind)), MB_ICONERROR);
                return String::new();
            }
            msg.push_str(" Remote sudah dijalankan ulang dengan port baru.");
        }
        if cfg.network_mode == NetworkMode::CloudflareTunnel && !cfg.cloudflare_login && !cfg.cloudflare_token.is_empty() {
            msg.push_str(&format!(
                "\n\nAnda memakai token tunnel manual: ubah juga Service URL tunnel di dashboard Cloudflare menjadi http://localhost:{port}."
            ));
        }
        refresh_status(hwnd, true);
        msg
    }

    // ───────────────────────── Chat & panggilan suara ─────────────────────────

    /// Dengarkan hub chat di latar, teruskan ke jendela lewat WM_HUB
    fn start_hub_listener(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        for m in ctx.state.chat.history() {
            append_chat_line(&m);
        }
        let state = Arc::clone(&ctx.state);
        let hw = hwnd as isize;
        ctx.rt.spawn(async move {
            let mut rx = state.chat.subscribe();
            loop {
                match rx.recv().await {
                    Ok(HubEvent::Audio { .. }) => continue,
                    Ok(ev) => {
                        if let Ok(mut q) = HUB_INBOX.lock() {
                            q.push(ev);
                        }
                        unsafe {
                            PostMessageW(hw as HWND, WM_HUB, 0, 0);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
    }

    fn append_chat_line(m: &ChatMessage) {
        let Some(ctx) = CTX.get() else { return };
        let time = chrono::DateTime::from_timestamp(m.ts, 0)
            .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default();
        let who = if m.from_host { format!("Anda ({})", m.name) } else { m.name.clone() };
        let text = m.text.replace("\r\n", "\n").replace('\n', "\r\n    ");
        let h = ctx.ui.edt_chat_log as HWND;
        let len = unsafe { GetWindowTextLengthW(h) };
        let line = format!("{}[{time}] {who}:\r\n    {text}", if len > 0 { "\r\n\r\n" } else { "" });
        let w = wide(&line);
        unsafe {
            SendMessageW(h, EM_SETSEL, len as WPARAM, len as LPARAM);
            SendMessageW(h, EM_REPLACESEL, 0, w.as_ptr() as LPARAM);
        }
    }

    fn update_chat_nav() {
        let Some(ctx) = CTX.get() else { return };
        let n = CHAT_UNREAD.load(Ordering::Relaxed);
        let label = if n > 0 { format!("Chat ({n})") } else { "Chat".to_string() };
        set_text(ctx.ui.nav[3], &label);
        unsafe {
            RedrawWindow(ctx.ui.nav[3] as HWND, null(), null_mut(), RDW_INVALIDATE);
        }
    }

    fn update_call_status() {
        let Some(ctx) = CTX.get() else { return };
        let peer = ctx.state.chat.call_peer();
        let text = match CALL_UI.load(Ordering::Relaxed) {
            1 => format!("📞  {peer} memanggil Anda — klik Angkat untuk bicara."),
            2 => "Memanggil pengguna di browser... (jendela panggilan terbuka)".to_string(),
            3 => "🔴  Panggilan suara sedang berlangsung (lihat jendela panggilan).".to_string(),
            _ if service_on() => "Tidak ada panggilan. Pakai headset agar suara tidak bergema.".to_string(),
            _ => "Remote sedang mati — chat & panggilan aktif setelah \"Mulai Remote\".".to_string(),
        };
        set_text(ctx.ui.lbl_call_status, &text);
    }

    fn on_hub_events(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        let events: Vec<HubEvent> = HUB_INBOX.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        let visible = unsafe { IsWindowVisible(hwnd) } != 0;
        for ev in events {
            match ev {
                HubEvent::Chat(m) => {
                    append_chat_line(&m);
                    if !m.from_host && (!visible || TAB.load(Ordering::Relaxed) != TAB_CHAT) {
                        CHAT_UNREAD.fetch_add(1, Ordering::Relaxed);
                        update_chat_nav();
                        let preview: String = m.text.chars().take(120).collect();
                        tray_balloon(hwnd, &format!("Pesan dari {}", m.name), &preview);
                    }
                }
                HubEvent::Call { from_host, action, name, state } => {
                    let prev = CALL_UI.load(Ordering::Relaxed);
                    let next = match state {
                        CallState::Idle => 0,
                        CallState::RingingFromClient => 1,
                        CallState::RingingFromHost => 2,
                        CallState::Active => 3,
                    };
                    CALL_UI.store(next, Ordering::Relaxed);
                    if action == "ring" && !from_host {
                        // Panggilan masuk: munculkan aplikasi di tab Chat & bunyikan nada
                        show_window(hwnd);
                        switch_tab(hwnd, TAB_CHAT);
                        tray_balloon(hwnd, "Panggilan suara masuk", &format!("{name} memanggil dari browser."));
                        unsafe {
                            MessageBeep(MB_ICONASTERISK);
                            SetTimer(hwnd, TIMER_RING, 2000, None);
                        }
                    }
                    if next == 0 && prev == 1 && action == "end" && !from_host {
                        tray_balloon(hwnd, "Panggilan tak terjawab", &format!("Dari {name}."));
                    }
                    let _ = ctx;
                }
                HubEvent::Audio { .. } => {}
            }
        }
        update_call_status();
        apply_visibility();
        layout_controls(hwnd);
    }

    fn chat_send() {
        let Some(ctx) = CTX.get() else { return };
        let text = get_text(ctx.ui.edt_chat_in);
        if text.trim().is_empty() {
            return;
        }
        let name = ctx.state.get_config().device_name;
        if ctx.state.chat.post(true, &name, &text).is_some() {
            set_text(ctx.ui.edt_chat_in, "");
        }
    }

    /// Jendela panggilan suara di PC host: halaman lokal yang dibuka di Edge/Chrome mode aplikasi
    /// (profil terpisah, mikrofon diizinkan otomatis, tanpa tab & address bar).
    fn open_call_window(hwnd: HWND, auto: &str) {
        let Some(ctx) = CTX.get() else { return };
        if !service_on() {
            msg_box_icon(hwnd, "Remote Sedang Mati", "Klik \"Mulai Remote\" di tab Beranda terlebih dahulu.", MB_ICONWARNING);
            return;
        }
        let port = web_port(&ctx.state.get_config().bind_addr);
        let url = format!("http://127.0.0.1:{port}/host/call?k={}&auto={auto}", ctx.state.chat.host_key());
        let profile = ctx.state.data_dir.join("call-browser");
        let candidates = [
            ("ProgramFiles(x86)", "Microsoft\\Edge\\Application\\msedge.exe"),
            ("ProgramFiles", "Microsoft\\Edge\\Application\\msedge.exe"),
            ("ProgramFiles", "Google\\Chrome\\Application\\chrome.exe"),
            ("ProgramFiles(x86)", "Google\\Chrome\\Application\\chrome.exe"),
            ("LOCALAPPDATA", "Google\\Chrome\\Application\\chrome.exe"),
        ];
        let browser = candidates.iter().find_map(|(env, rel)| {
            let p = std::path::PathBuf::from(std::env::var_os(env)?).join(rel);
            p.exists().then_some(p)
        });
        let launched = browser.is_some_and(|exe| {
            std::process::Command::new(exe)
                .arg(format!("--user-data-dir={}", profile.display()))
                .arg(format!("--app={url}"))
                .args([
                    "--window-size=400,560",
                    "--autoplay-policy=no-user-gesture-required",
                    "--use-fake-ui-for-media-stream",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-features=Translate",
                ])
                .spawn()
                .is_ok()
        });
        if !launched {
            // Tanpa Edge/Chrome: buka di browser bawaan (perlu klik izinkan mikrofon)
            open_url(&url);
        }
    }

    // ───────────────────────── Login dengan Cloudflare ─────────────────────────

    fn cf_login_start(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        if CF_BUSY.load(Ordering::Relaxed) {
            // Sedang menunggu login: buka lagi halaman login jika browser tertutup
            let url = CF_URL.lock().map(|u| u.clone()).unwrap_or_default();
            if !url.is_empty() {
                open_url(&url);
            }
            return;
        }
        if !service_on() {
            msg_box_icon(hwnd, "Remote Sedang Mati", "Klik \"Mulai Remote\" di tab Beranda terlebih dahulu.", MB_ICONWARNING);
            return;
        }
        // Kosong = otomatis "remote.<domain yang dipilih saat login>"
        let raw = get_text(u.edt_domain).trim().to_string();
        let host = match if raw.is_empty() { Ok(String::new()) } else { tunnel::normalize_hostname(&raw) } {
            Ok(h) => h,
            Err(_) => {
                msg_box_icon(
                    hwnd,
                    "Alamat Domain Tidak Valid",
                    "Tulis alamat yang ingin dipakai di kolom \"Alamat domain\". Namanya bebas, misalnya:\n\n    \
                     pc.domainanda.com\n    kantor.domainanda.com\n    rumah-budi.domainanda.com\n\n\
                     Bagian belakangnya (domainanda.com) harus domain yang sudah terdaftar di akun Cloudflare Anda.\n\
                     Bagian depannya terserah Anda dan akan dibuat otomatis.",
                    MB_ICONWARNING,
                );
                return;
            }
        };
        let name = tunnel::tunnel_name_for(&ctx.state.get_config().device_name);
        let data_dir = ctx.state.data_dir.clone();
        CF_BUSY.store(true, Ordering::Relaxed);
        if let Ok(mut url) = CF_URL.lock() {
            url.clear();
        }
        set_text(u.btn_cf_login, "Menunggu login...");
        set_text(u.lbl_token_help, "Menyiapkan...");
        let hw = hwnd as isize;
        std::thread::spawn(move || {
            let report = |msg: String| {
                if let Ok(mut m) = CF_MSG.lock() {
                    *m = msg;
                }
                unsafe {
                    PostMessageW(hw as HWND, WM_CF_PROGRESS, 0, 0);
                }
            };
            let res = tunnel::login_and_create_tunnel(&data_dir, &host, &name, &|p| match p {
                tunnel::LoginProgress::WaitingBrowser(url) => {
                    if let Ok(mut u) = CF_URL.lock() {
                        *u = url;
                    }
                    report(
                        "Silakan login di browser yang terbuka, pilih domain Anda, lalu klik Authorize. \
                         (Browser tidak muncul? Klik tombol \"Menunggu login...\" untuk membukanya lagi.)"
                            .into(),
                    );
                }
                tunnel::LoginProgress::Step(s) => report(s),
            });
            if let Ok(mut r) = CF_RESULT.lock() {
                *r = Some(res.map_err(|e| format!("{e:#}")));
            }
            unsafe {
                PostMessageW(hw as HWND, WM_CF_DONE, 0, 0);
            }
        });
    }

    fn cf_login_done(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        CF_BUSY.store(false, Ordering::Relaxed);
        set_text(u.btn_cf_login, "Login dengan Cloudflare");
        let Some(res) = CF_RESULT.lock().ok().and_then(|mut r| r.take()) else { return };
        match res {
            Ok(tunnel::LoginResult { token, hostname: host, note }) => {
                set_text(u.edt_domain, &host);
                let mut cfg = ctx.state.get_config();
                cfg.cloudflare_token = token.clone();
                cfg.cloudflare_login = true;
                cfg.cloudflare_route = host.clone();
                cfg.public_domain = host.clone();
                cfg.network_mode = NetworkMode::CloudflareTunnel;
                cfg.use_https = true;
                if let Err(e) = ctx.state.update_config(cfg.clone()) {
                    msg_box_icon(hwnd, "Gagal Menyimpan", &format!("{e:#}"), MB_ICONERROR);
                    return;
                }
                set_text(u.edt_token, &token);
                set_text(u.lbl_token_help, &format!("✓  Terhubung ke akun Cloudflare. Alamat: https://{host}"));
                let _ = ctx.state.db.add_audit("desktop-host", "cloudflare_login", "127.0.0.1", &format!("Tunnel dibuat untuk {host}"));
                let started = ctx.rt.block_on(ctx.state.tunnel.start_from_config(&cfg));
                refresh_status(hwnd, false);
                match started {
                    Ok(_) => msg_box(
                        hwnd,
                        "Cloudflare Tunnel Siap",
                        &format!(
                            "PC ini sekarang bisa diakses dari internet di:\n\n    https://{host}\n\n\
                             Alamat baru biasanya butuh 1–2 menit sampai bisa dibuka. Jika masih \"tidak \
                             ditemukan\", tunggu sebentar: DNS internet Anda kadang masih mengingat \
                             hasil lama.{}",
                            note.map(|n| format!("\n\n{n}")).unwrap_or_default()
                        ),
                    ),
                    Err(e) => msg_box_icon(hwnd, "Tunnel Gagal Dijalankan", &format!("{e:#}"), MB_ICONERROR),
                }
            }
            Err(e) => {
                set_text(u.lbl_token_help, CF_HELP);
                let again = confirm(
                    hwnd,
                    "Login Cloudflare Gagal",
                    &format!("{e}\n\nHapus login Cloudflare yang tersimpan agar percobaan berikutnya bisa memakai akun / domain lain?"),
                );
                if again {
                    tunnel::forget_cloudflare_login(&ctx.state.data_dir);
                }
            }
        }
    }

    /// Dialog "Yang baru" setelah aplikasi diperbarui (isi dari CHANGELOG.md)
    fn show_whats_new(hwnd: HWND) {
        show_window(hwnd);
        let items = update::release_notes(CURRENT_VERSION).unwrap_or_default();
        let mut body = format!("{APP_NAME} sudah diperbarui ke v{CURRENT_VERSION}.\n\n");
        if !items.is_empty() {
            body.push_str("Yang baru:\n");
            for it in &items {
                body.push_str(&format!("  •  {it}\n"));
            }
            body.push('\n');
        }
        body.push_str("Buka catatan rilis & panduan lengkap di GitHub?");
        if confirm_info(hwnd, &format!("Yang baru di v{CURRENT_VERSION}"), &body) {
            open_url(&update::release_page(CURRENT_VERSION));
        }
    }

    fn confirm_info(hwnd: HWND, title: &str, body: &str) -> bool {
        let t = wide(title);
        let b = wide(body);
        unsafe { MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), MB_YESNO | MB_ICONINFORMATION) == IDYES }
    }

    fn confirm(hwnd: HWND, title: &str, body: &str) -> bool {
        let t = wide(title);
        let b = wide(body);
        unsafe { MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES }
    }

    fn open_url(url: &str) {
        let op = wide("open");
        let target = wide(url);
        unsafe {
            ShellExecuteW(null_mut(), op.as_ptr(), target.as_ptr(), null(), null(), SW_SHOW);
        }
    }

    fn copy_to_clipboard(hwnd: HWND, text: &str) -> bool {
        const CF_UNICODETEXT: u32 = 13;
        let data: Vec<u16> = wide(text);
        unsafe {
            if OpenClipboard(hwnd) == 0 {
                return false;
            }
            EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2);
            let mut ok = false;
            if !hmem.is_null() {
                let p = GlobalLock(hmem) as *mut u16;
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                    GlobalUnlock(hmem);
                    ok = !SetClipboardData(CF_UNICODETEXT, hmem).is_null();
                }
            }
            CloseClipboard();
            ok
        }
    }

    fn make_font(size: i32, weight: i32, face: &str) -> *mut core::ffi::c_void {
        let name = wide(face);
        unsafe {
            let f = CreateFontW(
                -sc(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                0,
                CLEARTYPE_QUALITY as u32,
                DEFAULT_PITCH as u32,
                name.as_ptr(),
            );
            if f.is_null() {
                GetStockObject(DEFAULT_GUI_FONT)
            } else {
                f
            }
        }
    }

    type Font = *mut core::ffi::c_void;

    /// Pembuat kontrol yang sekaligus mencatat tab, kondisi tampil & jenis warnanya
    struct Builder {
        parent: HWND,
        reg: Vec<Entry>,
    }

    impl Builder {
        #[allow(clippy::too_many_arguments)]
        fn add(
            &mut self,
            tab: Option<usize>,
            cond: Cond,
            kind: Kind,
            ex_style: u32,
            class: &str,
            text: &str,
            style: u32,
            id: usize,
            font: Font,
        ) -> isize {
            let cls = wide(class);
            let txt = wide(text);
            unsafe {
                let hwnd = CreateWindowExW(
                    ex_style,
                    cls.as_ptr(),
                    txt.as_ptr(),
                    WS_CHILD | style,
                    0,
                    0,
                    100,
                    24,
                    self.parent,
                    id as _,
                    GetModuleHandleW(null()),
                    null(),
                );
                SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
                self.reg.push(Entry {
                    h: hwnd as isize,
                    kind,
                    tab,
                    cond,
                });
                hwnd as isize
            }
        }

        /// Label satu baris (rata tengah vertikal, terpotong "..." jika kepanjangan)
        fn label(&mut self, tab: Option<usize>, cond: Cond, kind: Kind, text: &str, font: Font) -> isize {
            self.add(tab, cond, kind, 0, "STATIC", text, SS_NOPREFIX | SS_CENTERIMAGE | SS_ENDELLIPSIS, 0, font)
        }

        /// Label multi-baris (wrap otomatis)
        fn para(&mut self, tab: Option<usize>, cond: Cond, kind: Kind, text: &str, font: Font) -> isize {
            self.add(tab, cond, kind, 0, "STATIC", text, SS_NOPREFIX, 0, font)
        }

        /// Tombol sekunder (garis tepi halus, teks biasa) — digambar sendiri agar seragam dengan tema
        fn button(&mut self, tab: Option<usize>, cond: Cond, kind: Kind, text: &str, id: usize, font: Font) -> isize {
            let h = self.add(tab, cond, kind, 0, "BUTTON", text, BS_OWNERDRAW as u32 | WS_TABSTOP, id, font);
            if let Ok(mut v) = SECONDARY_BTNS.lock() {
                v.push(h);
            }
            h
        }

        /// Tombol yang digambar sendiri (navigasi tab & tombol utama biru)
        fn owner_button(&mut self, tab: Option<usize>, cond: Cond, kind: Kind, text: &str, id: usize, font: Font) -> isize {
            self.add(tab, cond, kind, 0, "BUTTON", text, BS_OWNERDRAW as u32 | WS_TABSTOP, id, font)
        }

        #[allow(clippy::too_many_arguments)]
        fn edit(&mut self, tab: Option<usize>, cond: Cond, text: &str, extra: u32, cue: &str, font: Font) -> isize {
            let h = self.add(
                tab,
                cond,
                Kind::Ctrl,
                WS_EX_CLIENTEDGE,
                "EDIT",
                text,
                WS_TABSTOP | ES_AUTOHSCROLL as u32 | extra,
                0,
                font,
            );
            if !cue.is_empty() {
                let c = wide(cue);
                unsafe {
                    SendMessageW(h as HWND, EM_SETCUEBANNER, 1, c.as_ptr() as LPARAM);
                }
            }
            h
        }

        /// Kolom tampilan alamat (kotaknya digambar parent, isi disalin lewat tombol "Salin")
        fn field(&mut self, tab: Option<usize>, font: Font) -> isize {
            self.add(
                tab,
                Cond::Always,
                Kind::Field,
                0,
                "STATIC",
                "",
                SS_NOPREFIX | SS_CENTERIMAGE | SS_ENDELLIPSIS,
                0,
                font,
            )
        }

        fn checkbox(&mut self, tab: Option<usize>, text: &str, checked: bool, font: Font) -> isize {
            let h = self.add(tab, Cond::Always, Kind::Ctrl, 0, "BUTTON", text, BS_AUTOCHECKBOX as u32 | WS_TABSTOP, 0, font);
            unsafe {
                SendMessageW(h as HWND, BM_SETCHECK, if checked { 1 } else { 0 }, 0);
            }
            h
        }
    }

    // ───────────────────────── Tampilan & tata letak ─────────────────────────

    fn cond_ok(c: Cond) -> bool {
        let mode = MODE.load(Ordering::Relaxed);
        match c {
            Cond::Always => true,
            Cond::Cloudflare => mode == MODE_CLOUDFLARE,
            Cond::NotLocal => mode != MODE_LOCAL,
            Cond::RdpOff => !RDP_OK.load(Ordering::Relaxed),
            Cond::UpdateAvail => UPDATE_AVAIL.load(Ordering::Relaxed),
            Cond::NoUpdate => !UPDATE_AVAIL.load(Ordering::Relaxed),
            Cond::CallIdle => CALL_UI.load(Ordering::Relaxed) == 0,
            Cond::CallIn => CALL_UI.load(Ordering::Relaxed) == 1,
            Cond::CallBusy => matches!(CALL_UI.load(Ordering::Relaxed), 2 | 3),
        }
    }

    fn apply_visibility() {
        let Some(ctx) = CTX.get() else { return };
        let tab = TAB.load(Ordering::Relaxed);
        for e in &ctx.reg {
            let vis = e.tab.map_or(true, |t| t == tab) && cond_ok(e.cond);
            unsafe {
                ShowWindow(e.h as HWND, if vis { SW_SHOW } else { SW_HIDE });
            }
        }
    }

    fn mode_hint(mode: usize) -> &'static str {
        match mode {
            MODE_CLOUDFLARE => {
                "Akses dari internet tanpa membuka port router. Gratis, butuh akun & domain di Cloudflare."
            }
            MODE_DOMAIN => {
                "Untuk pengguna lanjutan yang sudah punya domain + reverse proxy HTTPS yang mengarah ke PC ini."
            }
            _ => {
                "Paling mudah & aman. Bisa diakses dari perangkat di WiFi/jaringan yang sama, atau dari mana saja lewat Tailscale VPN."
            }
        }
    }

    fn layout_controls(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetClientRect(hwnd, &mut rc);
        }
        let dpi = DPI.load(Ordering::Relaxed).max(96);
        // Ukuran area dalam satuan logis
        let cw = ((rc.right - rc.left) * 96 / dpi).max(MIN_W - 20);
        let ch = ((rc.bottom - rc.top) * 96 / dpi).max(560);

        let pad = 20;
        let full_w = cw - pad * 2;
        let mut cards: Vec<(RECT, bool)> = Vec::new();
        let rect = |x: i32, y: i32, w: i32, h: i32| RECT {
            left: sc(x),
            top: sc(y),
            right: sc(x + w),
            bottom: sc(y + h),
        };
        let mut fields: Vec<(RECT, bool)> = Vec::new();
        let mut card = |x: i32, y: i32, w: i32, h: i32| cards.push((rect(x, y, w, h), false));

        // ── Header ──
        let web_w = 190;
        let theme_w = 40;
        let head_w = full_w - web_w - theme_w - 24;
        mv(u.lbl_title, pad, 14, head_w, 32);
        mv(u.lbl_sub, pad, 46, head_w, 20);
        mv(u.btn_theme, pad + full_w - web_w - 8 - theme_w, 22, theme_w, 36);
        mv(u.btn_open_web, pad + full_w - web_w, 22, web_w, 36);

        // ── Navigasi tab ──
        let nav_y = 80;
        let nav_w = 130;
        for (i, h) in u.nav.iter().enumerate() {
            mv(*h, pad + i as i32 * (nav_w + 6), nav_y, nav_w, 34);
        }
        let top = nav_y + 34 + 14;

        // ── Footer ──
        let tray_w = 190;
        let upd_w = 190;
        let fy = ch - 48;
        mv(u.lbl_footer, pad, fy + 6, full_w - tray_w - upd_w - 24, 22);
        let upd_x = pad + full_w - tray_w - 10 - upd_w;
        mv(u.btn_check_update, upd_x, fy, upd_w, 34);
        mv(u.btn_do_update, upd_x, fy, upd_w, 34);
        mv(u.btn_tray, pad + full_w - tray_w, fy, tray_w, 34);

        // Ukuran di dalam kartu
        let ip = 18;
        let ix = pad + ip;
        let iw = full_w - ip * 2;
        let key_w = 170;

        match TAB.load(Ordering::Relaxed) {
            TAB_HOME => {
                // Kartu 1: Status
                let y0 = top;
                let mut y = y0 + 16;
                let svc_w = 190;
                mv(u.lbl_state, ix, y + 4, iw - svc_w - 12, 28);
                mv(u.btn_service, ix + iw - svc_w, y, svc_w, 38);
                y += 46;
                let val_x = ix + key_w;
                let val_w = iw - key_w;
                let rdp_btn_w = 150;
                let rdp_off = !RDP_OK.load(Ordering::Relaxed);
                for (k, v) in [
                    (u.lbl_web_k, u.lbl_web_v),
                    (u.lbl_rdp_k, u.lbl_rdp_v),
                    (u.lbl_net_k, u.lbl_net_v),
                    (u.lbl_sess_k, u.lbl_sess_v),
                ] {
                    mv(k, ix, y, key_w, 26);
                    let is_rdp = v == u.lbl_rdp_v;
                    let w = if is_rdp && rdp_off { val_w - rdp_btn_w - 10 } else { val_w };
                    mv(v, val_x, y, w, 26);
                    if is_rdp {
                        mv(u.btn_enable_rdp, ix + iw - rdp_btn_w, y - 2, rdp_btn_w, 30);
                    }
                    y += 30;
                }
                let h1 = y - y0 + 8;
                card(pad, y0, full_w, h1);

                // Kartu 2: Cara menghubungkan
                let y0 = y0 + h1 + 12;
                let mut y = y0 + 14;
                mv(u.lbl_conn_title, ix, y, iw, 24);
                y += 26;
                mv(u.lbl_conn_hint, ix, y, iw, 20);
                y += 28;
                let btn_w = 130;
                let fx = ix + key_w;
                let fw = iw - key_w - btn_w - 10;
                for (k, f, b) in [
                    (u.lbl_lan_k, u.edt_lan, u.btn_copy_lan),
                    (u.lbl_ts_k, u.edt_ts, u.btn_copy_ts),
                    (u.lbl_pub_k, u.edt_pub, u.btn_copy_pub),
                    (u.lbl_rdpaddr_k, u.edt_rdpaddr, u.btn_export_rdp),
                ] {
                    mv(k, ix, y, key_w, 28);
                    // Kotak kolom digambar parent; teks di dalamnya diberi padding
                    fields.push((rect(fx, y, fw, 28), true));
                    mv(f, fx + 9, y + 1, fw - 18, 26);
                    mv(b, ix + iw - btn_w, y - 1, btn_w, 30);
                    y += 36;
                }
                y += 2;
                mv(u.lbl_login, ix, y, iw, 24);
                y += 24;
                card(pad, y0, full_w, y - y0 + 14);
            }
            TAB_SETTINGS => {
                // Kartu 1: Umum
                let y0 = top;
                let mut y = y0 + 14;
                mv(u.lbl_gen_title, ix, y, iw, 24);
                y += 32;
                let fx = ix + key_w;
                let fw = iw - key_w;
                mv(u.lbl_device_k, ix, y, key_w, 28);
                let port_w = 90;
                let port_k = 72;
                mv(u.edt_device, fx, y, fw - port_w - port_k - 12, 28);
                mv(u.lbl_port_k, fx + fw - port_w - port_k, y, port_k, 28);
                mv(u.edt_port, fx + fw - port_w, y, port_w, 28);
                y += 40;
                let half = (fw - 12) / 2;
                let c2 = fx + half + 12;
                mv(u.lbl_start_k, ix, y, key_w, 24);
                mv(u.chk_autostart, fx, y, half, 24);
                mv(u.chk_service_launch, c2, y, half, 24);
                y += 30;
                mv(u.lbl_power_k, ix, y, key_w, 24);
                mv(u.chk_antisleep, fx, y, fw, 24);
                y += 30;
                mv(u.lbl_adm_k, ix, y, key_w, 24);
                mv(u.chk_admin, fx, y, half, 24);
                mv(u.chk_uac, c2, y, half, 24);
                y += 26;
                mv(u.lbl_admin_hint, fx, y, fw, 20);
                y += 20;
                let h1 = y - y0 + 16;
                card(pad, y0, full_w, h1);

                // Kartu 2: Akses dari luar jaringan
                let y0 = y0 + h1 + 12;
                let mut y = y0 + 14;
                mv(u.lbl_acc_title, ix, y, iw, 24);
                y += 32;
                mv(u.lbl_mode_k, ix, y, key_w, 28);
                mv(u.cmb_mode, fx, y, fw, 300);
                y += 34;
                let mode = MODE.load(Ordering::Relaxed);
                // Petunjuk mode Cloudflare cukup 1 baris (kartunya sudah berisi banyak kolom)
                let hint_h = if mode == MODE_CLOUDFLARE { 20 } else { 38 };
                mv(u.lbl_mode_hint, fx, y, fw, hint_h);
                y += hint_h + 6;
                if mode != MODE_LOCAL {
                    mv(u.lbl_domain_k, ix, y, key_w, 28);
                    mv(u.edt_domain, fx, y, fw, 28);
                    y += 38;
                }
                if mode == MODE_CLOUDFLARE {
                    // Login (utama) di kiri, Hubungkan/Putuskan (sekunder) rata kanan
                    let bw = 110;
                    mv(u.lbl_cf_k, ix, y, key_w, 28);
                    mv(u.btn_cf_login, fx, y - 1, 230, 30);
                    mv(u.btn_tunnel_start, fx + fw - bw * 2 - 8, y - 1, bw, 30);
                    mv(u.btn_tunnel_stop, fx + fw - bw, y - 1, bw, 30);
                    y += 36;
                    mv(u.lbl_token_help, fx, y, fw, 20);
                    y += 26;
                    mv(u.lbl_token_k, ix, y, key_w, 28);
                    mv(u.edt_token, fx, y, fw, 28);
                    y += 38;
                }
                mv(u.lbl_rdphost_k, ix, y, key_w, 28);
                mv(u.edt_rdphost, fx, y, fw, 28);
                y += 28;
                let h2 = y - y0 + 16;
                card(pad, y0, full_w, h2);

                let save_w = 200;
                mv(u.btn_save, pad + full_w - save_w, y0 + h2 + 12, save_w, 38);
            }
            TAB_USERS => {
                let btn_w = 170;
                let col = (iw - 16) / 2;
                let c2 = ix + col + 16;
                let k_w = 120;

                // Kartu 1: Tambah pengguna
                let y0 = top;
                let mut y = y0 + 14;
                mv(u.lbl_add_title, ix, y, iw, 24);
                y += 26;
                mv(u.lbl_add_hint, ix, y, iw, 20);
                y += 30;
                mv(u.lbl_nu_k, ix, y, k_w, 28);
                mv(u.edt_nu, ix + k_w, y, col - k_w, 28);
                mv(u.lbl_np_k, c2, y, 90, 28);
                mv(u.edt_np, c2 + 90, y, col - 90, 28);
                y += 38;
                mv(u.lbl_role_k, ix, y, k_w, 28);
                mv(u.cmb_role, ix + k_w, y, col - k_w, 200);
                mv(u.btn_add_user, ix + iw - btn_w, y - 1, btn_w, 30);
                y += 28;
                let h1 = y - y0 + 16;
                card(pad, y0, full_w, h1);

                // Kartu 2: Daftar pengguna (pilih → ubah hak akses / status / password / hapus)
                let y0 = y0 + h1 + 12;
                let mut y = y0 + 14;
                mv(u.lbl_pw_title, ix, y, iw, 24);
                y += 26;
                mv(u.lbl_pw_hint, ix, y, iw, 20);
                y += 28;
                let lv_h = (fy - 14 - 16 - 28 - 10 - 28 - 12 - y).max(90);
                mv(u.lv_users, ix, y, iw, lv_h);
                // kolom terakhir mengisi sisa lebar tabel
                unsafe { SendMessageW(u.lv_users as HWND, 0x101E /* LVM_SETCOLUMNWIDTH */, 3, -2isize as LPARAM) };
                y += lv_h + 12;
                mv(u.lbl_urole_k, ix, y, k_w, 28);
                mv(u.cmb_urole, ix + k_w, y, col - k_w, 200);
                let del_w = 90;
                let tog_w = 116;
                let save_w = col - del_w - tog_w - 16;
                mv(u.btn_urole_save, c2, y - 1, save_w, 30);
                mv(u.btn_utoggle, c2 + save_w + 8, y - 1, tog_w, 30);
                mv(u.btn_udelete, ix + iw - del_w, y - 1, del_w, 30);
                y += 38;
                mv(u.lbl_pw1_k, ix, y, k_w, 28);
                mv(u.edt_pw1, ix + k_w, y, col - k_w, 28);
                mv(u.lbl_pw2_k, 0, 0, 0, 0);
                mv(u.edt_pw2, c2, y, col - btn_w - 8, 28);
                mv(u.btn_change_pw, ix + iw - btn_w, y - 1, btn_w, 30);
                y += 28;
                let h2 = y - y0 + 16;
                card(pad, y0, full_w, h2);

                let _ = h2;
                mv(u.lbl_users_note, 0, 0, 0, 0);
            }
            TAB_CHAT => {
                let y0 = top;
                let bottom = fy - 14;
                let mut y = y0 + 14;
                let bw = 120;
                mv(u.lbl_chat_title, ix, y, iw - bw * 2 - 20, 26);
                mv(u.btn_call, ix + iw - bw - 20, y - 2, bw + 20, 32);
                mv(u.btn_call_accept, ix + iw - bw * 2 - 8, y - 2, bw, 32);
                mv(u.btn_call_reject, ix + iw - bw, y - 2, bw, 32);
                mv(u.btn_call_end, ix + iw - bw, y - 2, bw, 32);
                y += 30;
                mv(u.lbl_call_status, ix, y, iw, 20);
                y += 28;
                let note_h = 20;
                let in_h = 30;
                let log_h = (bottom - 16 - note_h - 8 - in_h - 10 - y).max(80);
                mv(u.edt_chat_log, ix, y, iw, log_h);
                y += log_h + 10;
                let sw = 110;
                mv(u.edt_chat_in, ix, y, iw - sw - 10, in_h);
                mv(u.btn_chat_send, ix + iw - sw, y - 1, sw, in_h + 2);
                y += in_h + 8;
                mv(u.lbl_chat_note, ix, y, iw, note_h);
                y += note_h;
                card(pad, y0, full_w, y - y0 + 14);
            }
            _ => {}
        }

        cards.extend(fields);
        if let Ok(mut c) = ctx.cards.lock() {
            *c = cards;
        }
        unsafe {
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
        }
    }

    fn switch_tab(hwnd: HWND, tab: usize) {
        TAB.store(tab, Ordering::Relaxed);
        if tab == TAB_USERS {
            refresh_user_list(None);
        }
        if tab == TAB_CHAT {
            CHAT_UNREAD.store(0, Ordering::Relaxed);
            update_chat_nav();
        }
        apply_visibility();
        layout_controls(hwnd);
    }

    // ───────────────────────── Tema terang / gelap ─────────────────────────

    fn theme_label() -> &'static str {
        if DARK_ON.load(Ordering::Relaxed) { "☀" } else { "☾" }
    }

    /// Apakah Windows memakai mode gelap untuk aplikasi
    fn system_dark() -> bool {
        let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let val = wide("AppsUseLightTheme");
        let mut data: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                val.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                &mut data as *mut u32 as *mut c_void,
                &mut size,
            )
        };
        rc == 0 && data == 0
    }

    fn want_dark(pref: &str) -> bool {
        match pref {
            "dark" => true,
            "light" => false,
            _ => system_dark(),
        }
    }

    fn wide_eq(p: *const u16, s: &str) -> bool {
        let mut i = 0usize;
        for c in s.encode_utf16() {
            if unsafe { *p.add(i) } != c {
                return false;
            }
            i += 1;
        }
        unsafe { *p.add(i) == 0 }
    }

    /// Menu konteks (tray) ikut gelap/terang — API tak terdokumentasi uxtheme (Windows 10 1903+)
    fn set_app_dark_mode(dark: bool) {
        unsafe {
            let lib = wide("uxtheme.dll");
            let m = LoadLibraryW(lib.as_ptr());
            if m.is_null() {
                return;
            }
            // #135 SetPreferredAppMode(mode): 2 = ForceDark, 3 = ForceLight
            if let Some(f) = GetProcAddress(m, 135usize as *const u8) {
                let f: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                f(if dark { 2 } else { 3 });
            }
            // #136 FlushMenuThemes
            if let Some(f) = GetProcAddress(m, 136usize as *const u8) {
                let f: extern "system" fn() = std::mem::transmute(f);
                f();
            }
        }
    }

    /// Terapkan tema ke seluruh jendela: warna, title bar, dan kontrol bawaan Windows
    fn apply_theme(hwnd: HWND, dark: bool) {
        let Some(ctx) = CTX.get() else { return };
        DARK_ON.store(dark, Ordering::Relaxed);
        set_app_dark_mode(dark);
        make_brushes();
        unsafe {
            SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, br_bg());
            let flag: i32 = dark as i32;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                &flag as *const i32 as *const c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let explorer = wide(if dark { "DarkMode_Explorer" } else { "Explorer" });
            let cfd = wide("DarkMode_CFD");
            let empty = wide("");
            for e in &ctx.reg {
                let h = e.h as HWND;
                let mut cls = [0u16; 32];
                let n = GetClassNameW(h, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
                let cls = String::from_utf16_lossy(&cls[..n]).to_ascii_uppercase();
                let style = GetWindowLongW(h, GWL_STYLE) as u32;
                match cls.as_str() {
                    "BUTTON" if style & 0xF == BS_OWNERDRAW as u32 => {}
                    "BUTTON" if style & 0xF == BS_AUTOCHECKBOX as u32 => {
                        // Checkbox bertema selalu memakai teks hitam -> pakai gaya klasik saat gelap
                        if dark {
                            SetWindowTheme(h, empty.as_ptr(), empty.as_ptr());
                        } else {
                            SetWindowTheme(h, null(), null());
                        }
                    }
                    "BUTTON" => {
                        SetWindowTheme(h, explorer.as_ptr(), null());
                    }
                    "EDIT" | "COMBOBOX" => {
                        if dark {
                            SetWindowTheme(h, cfd.as_ptr(), null());
                        } else {
                            SetWindowTheme(h, null(), null());
                        }
                    }
                    _ => {}
                }
            }
        }
        set_text(ctx.ui.btn_theme, theme_label());
        theme_user_list(dark);
        refresh_status(hwnd, false);
        update_footer();
        unsafe {
            RedrawWindow(hwnd, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
        }
    }

    fn paint(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let pen = CreatePen(PS_SOLID, 1, pal().border);
            let old_pen = SelectObject(hdc, pen);
            let old_br = SelectObject(hdc, br_card() as _);
            if let Ok(cards) = ctx.cards.lock() {
                for (c, is_field) in cards.iter() {
                    let r = if *is_field { sc(8) } else { sc(12) };
                    SelectObject(hdc, if *is_field { br_field() } else { br_card() } as _);
                    RoundRect(hdc, c.left, c.top, c.right, c.bottom, r, r);
                }
            }
            // Garis pemisah di bawah navigasi tab
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let line_br = CreateSolidBrush(pal().border);
            let line = RECT {
                left: sc(20),
                top: sc(120),
                right: rc.right - sc(20),
                bottom: sc(120) + 1,
            };
            FillRect(hdc, &line, line_br);
            DeleteObject(line_br);
            SelectObject(hdc, old_br);
            SelectObject(hdc, old_pen);
            DeleteObject(pen);
            EndPaint(hwnd, &ps);
        }
    }

    /// Menggambar tombol custom (navigasi tab & tombol utama berwarna biru)
    fn draw_button(dis: &DRAWITEMSTRUCT) {
        let Some(ctx) = CTX.get() else { return };
        let h = dis.hwndItem as isize;
        let pressed = dis.itemState & ODS_SELECTED != 0;
        let disabled = dis.itemState & ODS_DISABLED != 0;
        let focused = dis.itemState & ODS_FOCUS != 0 && dis.itemState & ODS_NOFOCUSRECT == 0;
        let white = rgb(255, 255, 255);
        let on = SERVICE_ON.load(Ordering::Relaxed);
        let on_card = ctx.reg.iter().any(|e| e.h == h && e.kind != Kind::OnGray);
        let under = if on_card { pal().card } else { pal().bg };
        let is_secondary = h == ctx.ui.btn_theme
            || h == ctx.ui.btn_open_web
            || SECONDARY_BTNS.lock().map(|v| v.contains(&h)).unwrap_or(false);
        let is_danger = DANGER_BTNS.lock().map(|v| v.contains(&h)).unwrap_or(false);
        // (isi, warna garis tepi, warna teks)
        let (fill, edge, text) = match ctx.ui.nav.iter().position(|n| *n == h) {
            Some(i) if i == TAB.load(Ordering::Relaxed) => (Some(pal().accent), pal().accent, white),
            Some(_) => (if pressed { Some(pal().nav_pressed) } else { None }, under, pal().text),
            None if disabled && (is_secondary || is_danger) => {
                (Some(under), mix(under, pal().text, 0.12), pal().muted)
            }
            None if disabled => (Some(pal().disabled), pal().disabled, white),
            None if is_danger => {
                let f = mix(under, pal().red, if pressed { 0.28 } else { 0.14 });
                // teks merah dicerahkan di mode gelap agar kontrasnya cukup
                let t = if DARK_ON.load(Ordering::Relaxed) { mix(pal().red, white, 0.5) } else { pal().red };
                (Some(f), mix(under, pal().red, 0.55), t)
            }
            None if is_secondary => {
                let f = mix(under, pal().text, if pressed { 0.16 } else { 0.07 });
                (Some(f), mix(under, pal().text, 0.2), pal().text)
            }
            None if h == ctx.ui.btn_call_accept => {
                let c = if pressed { pal().green_dark } else { pal().green };
                (Some(c), c, white)
            }
            None if h == ctx.ui.btn_call_reject || h == ctx.ui.btn_call_end => {
                let c = if pressed { pal().red_dark } else { pal().red };
                (Some(c), c, white)
            }
            // Tombol Mulai (hijau) / Hentikan (merah)
            None if h == ctx.ui.btn_service => {
                let c = match (on, pressed) {
                    (true, false) => pal().red,
                    (true, true) => pal().red_dark,
                    (false, false) => pal().green,
                    (false, true) => pal().green_dark,
                };
                (Some(c), c, white)
            }
            None => {
                let c = if pressed { pal().accent_dark } else { pal().accent };
                (Some(c), c, white)
            }
        };
        // Fokus keyboard: garis tepi biru agar terlihat tombol mana yang aktif
        let edge = if focused { pal().accent } else { edge };
        unsafe {
            let hdc = dis.hDC;
            let mut rc = dis.rcItem;
            FillRect(hdc, &rc, if on_card { br_card() } else { br_bg() } as HBRUSH);
            if let Some(c) = fill.or(focused.then_some(under)) {
                let br = CreateSolidBrush(c);
                let pen = CreatePen(PS_SOLID, if focused { sc(2) } else { 1 }, edge);
                let ob = SelectObject(hdc, br);
                let op = SelectObject(hdc, pen);
                let r = sc(8);
                RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, r, r);
                SelectObject(hdc, ob);
                SelectObject(hdc, op);
                DeleteObject(br);
                DeleteObject(pen);
            }
            if h == ctx.ui.btn_theme {
                draw_theme_icon(hdc, &rc, text, fill.unwrap_or(under));
                return;
            }
            let label = wide(&get_text(h));
            // Tombol sekunder memakai huruf biasa (tidak tebal) agar tidak "berteriak"
            let font = if is_secondary || is_danger {
                SendMessageW(h as HWND, 0x0031 /* WM_GETFONT */, 0, 0) as isize
            } else {
                ctx.font_btn as isize
            };
            let of = SelectObject(hdc, font as _);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, text);
            DrawTextW(hdc, label.as_ptr(), -1, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            SelectObject(hdc, of);
        }
    }

    /// Ikon matahari (beralih ke terang) / bulan (beralih ke gelap) untuk tombol tema
    unsafe fn draw_theme_icon(hdc: HDC, rc: &RECT, color: u32, bg: u32) {
        use windows_sys::Win32::Graphics::Gdi::{Ellipse, LineTo, MoveToEx};
        let cx = (rc.left + rc.right) / 2;
        let cy = (rc.top + rc.bottom) / 2;
        unsafe {
            let pen = CreatePen(PS_SOLID, sc(2).max(2), color);
            let br = CreateSolidBrush(color);
            let op = SelectObject(hdc, pen);
            let ob = SelectObject(hdc, br);
            if DARK_ON.load(Ordering::Relaxed) {
                let r = sc(4);
                Ellipse(hdc, cx - r, cy - r, cx + r + 1, cy + r + 1);
                for k in 0..8 {
                    let a = k as f32 * std::f32::consts::FRAC_PI_4;
                    let (sx, sy) = (a.cos(), a.sin());
                    let (r1, r2) = (sc(7) as f32, sc(9) as f32);
                    MoveToEx(hdc, cx + (sx * r1) as i32, cy + (sy * r1) as i32, null_mut());
                    LineTo(hdc, cx + (sx * r2) as i32, cy + (sy * r2) as i32);
                }
            } else {
                let r = sc(8);
                Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
                // potong dengan lingkaran warna latar -> bulan sabit
                let bpen = CreatePen(PS_SOLID, 1, bg);
                let bbr = CreateSolidBrush(bg);
                SelectObject(hdc, bpen);
                SelectObject(hdc, bbr);
                let (dx, dy) = (sc(5), -sc(4));
                Ellipse(hdc, cx - r + dx, cy - r + dy, cx + r + dx, cy + r + dy);
                SelectObject(hdc, pen);
                SelectObject(hdc, br);
                DeleteObject(bpen);
                DeleteObject(bbr);
            }
            SelectObject(hdc, op);
            SelectObject(hdc, ob);
            DeleteObject(pen);
            DeleteObject(br);
        }
    }

    fn value_color(ctx: &AppContext, ctrl: isize) -> Option<u32> {
        ctx.value_colors
            .lock()
            .ok()
            .and_then(|v| v.iter().find(|(h, _)| *h == ctrl).map(|(_, c)| *c))
    }

    fn ctl_color(hdc: HDC, ctrl: isize) -> Option<LRESULT> {
        let ctx = CTX.get()?;
        let e = ctx.reg.iter().find(|e| e.h == ctrl)?;
        unsafe {
            match e.kind {
                Kind::Log => {
                    SetTextColor(hdc, pal().text);
                    SetBkColor(hdc, pal().field);
                    Some(br_field() as LRESULT)
                }
                Kind::Field => {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetTextColor(hdc, pal().text);
                    Some(br_field() as LRESULT)
                }
                Kind::OnGray | Kind::MutedGray | Kind::ValueGray => {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    let color = match e.kind {
                        Kind::OnGray => pal().text,
                        Kind::ValueGray => value_color(ctx, ctrl).unwrap_or(pal().muted),
                        _ => pal().muted,
                    };
                    SetTextColor(hdc, color);
                    Some(br_bg() as LRESULT)
                }
                Kind::Card | Kind::CardMuted | Kind::Ctrl | Kind::Value => {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    let color = match e.kind {
                        Kind::CardMuted => pal().muted,
                        Kind::Value => value_color(ctx, ctrl).unwrap_or(pal().text),
                        _ => pal().text,
                    };
                    SetTextColor(hdc, color);
                    Some(br_card() as LRESULT)
                }
            }
        }
    }

    // ───────────────────────── Data & status ─────────────────────────

    fn mode_from_cfg(m: &NetworkMode) -> usize {
        match m {
            NetworkMode::PrivateVpn => MODE_LOCAL,
            NetworkMode::CloudflareTunnel => MODE_CLOUDFLARE,
            NetworkMode::PublicDomain => MODE_DOMAIN,
        }
    }

    fn web_port(bind_addr: &str) -> String {
        bind_addr.rsplit(':').next().unwrap_or("8787").to_string()
    }

    fn refresh_status(hwnd: HWND, rescan_network: bool) {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        let cfg = ctx.state.get_config();
        let diag = if rescan_network {
            let fresh = platform::collect_diagnostics(cfg.rdp_port);
            if let Ok(mut g) = ctx.cached_diag.lock() {
                *g = fresh.clone();
            }
            fresh
        } else {
            ctx.cached_diag
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| platform::collect_diagnostics(cfg.rdp_port))
        };

        // Cek password bawaan sesekali saja (verifikasi Argon2 cukup berat)
        let tick = REFRESH_TICK.fetch_add(1, Ordering::Relaxed);
        if rescan_network || tick % 8 == 0 {
            DEFAULT_PW.store(ctx.state.db.admin_uses_default_password(), Ordering::Relaxed);
        }

        let tunnel = ctx.rt.block_on(ctx.state.tunnel.status());
        let sessions = ctx.state.db.list_active_sessions().unwrap_or_default();
        let prev = preview::build_access_preview(&cfg, &diag);
        let mode = mode_from_cfg(&cfg.network_mode);
        let port = web_port(&cfg.bind_addr);

        check_service_alive();
        let on = service_on();
        let rdp_was = RDP_OK.swap(diag.rdp_port_open, Ordering::Relaxed);
        let default_pw = DEFAULT_PW.load(Ordering::Relaxed);
        let mut colors: Vec<(isize, u32)> = Vec::new();

        // Status utama
        set_text(u.btn_service, if on { "■   Hentikan Remote" } else { "▶   Mulai Remote" });
        let (state_txt, state_clr) = if !on {
            ("●  Remote mati — PC ini tidak bisa diremote", pal().red)
        } else if mode == MODE_CLOUDFLARE && !tunnel.running {
            ("●  Siap di jaringan lokal — tunnel internet belum terhubung", pal().amber)
        } else {
            ("●  Siap — PC ini bisa diremote", pal().green)
        };
        set_text(u.lbl_state, state_txt);
        colors.push((u.lbl_state, state_clr));

        if on {
            set_text(u.lbl_web_v, &format!("●  Aktif (port {port})"));
            colors.push((u.lbl_web_v, pal().green));
        } else {
            set_text(u.lbl_web_v, "○  Mati");
            colors.push((u.lbl_web_v, pal().muted));
        }

        if diag.rdp_port_open {
            set_text(u.lbl_rdp_v, &format!("●  Aktif (port {})", cfg.rdp_port));
            colors.push((u.lbl_rdp_v, pal().green));
        } else {
            set_text(u.lbl_rdp_v, "○  Belum aktif (opsional)");
            colors.push((u.lbl_rdp_v, pal().muted));
        }

        let (net_txt, net_clr) = match mode {
            MODE_LOCAL => ("○  Hanya jaringan lokal / Tailscale".to_string(), pal().muted),
            _ if !on => ("○  Mati".to_string(), pal().muted),
            MODE_CLOUDFLARE if tunnel.running => ("●  Terhubung lewat Cloudflare Tunnel".to_string(), pal().green),
            MODE_CLOUDFLARE => ("●  Cloudflare Tunnel belum terhubung".to_string(), pal().amber),
            MODE_DOMAIN => (format!("●  Lewat domain sendiri ({})", cfg.web_base_url()), pal().text),
            _ => ("○  Hanya jaringan lokal / Tailscale".to_string(), pal().muted),
        };
        set_text(u.lbl_net_v, &net_txt);
        colors.push((u.lbl_net_v, net_clr));

        let sess_txt = if !on {
            "Tidak ada (remote mati)".to_string()
        } else if sessions.is_empty() {
            "Belum ada perangkat yang terhubung".to_string()
        } else {
            // Kelompokkan per akun: "admin ×3 · budi" (IP lengkap ada di Dashboard Web)
            let mut per_user: Vec<(String, usize)> = Vec::new();
            for s in &sessions {
                match per_user.iter_mut().find(|(n, _)| *n == s.username) {
                    Some((_, c)) => *c += 1,
                    None => per_user.push((s.username.clone(), 1)),
                }
            }
            let names: Vec<String> = per_user
                .iter()
                .take(4)
                .map(|(n, c)| if *c > 1 { format!("{n} ×{c}") } else { n.clone() })
                .collect();
            let more = if per_user.len() > 4 { format!(" +{}", per_user.len() - 4) } else { String::new() };
            format!("{} sesi  ·  {}{more}", sessions.len(), names.join(", "))
        };
        set_text(u.lbl_sess_v, &sess_txt);
        colors.push((u.lbl_sess_v, if sessions.is_empty() || !on { pal().muted } else { pal().accent }));

        // Alamat akses
        if on {
            set_text(u.lbl_conn_hint, "Buka salah satu alamat di bawah lewat browser di perangkat lain, lalu login.");
            colors.push((u.lbl_conn_hint, pal().muted));
        } else {
            set_text(u.lbl_conn_hint, "Remote sedang mati — klik \"Mulai Remote\" di atas agar alamat ini bisa dipakai.");
            colors.push((u.lbl_conn_hint, pal().amber));
        }
        set_text(u.edt_lan, &prev.lan_web_url);
        match &prev.tailscale_web_url {
            Some(url) => {
                set_text(u.edt_ts, url);
                enable(u.btn_copy_ts, true);
            }
            None => {
                set_text(u.edt_ts, "Belum terpasang — install & login Tailscale untuk akses dari mana saja");
                enable(u.btn_copy_ts, false);
            }
        }
        let domain_set = !cfg.public_domain.trim().is_empty();
        let (pub_txt, pub_ok) = match mode {
            MODE_LOCAL => ("Tidak aktif — atur di tab Pengaturan".to_string(), false),
            _ if !domain_set => ("Isi alamat domain di tab Pengaturan".to_string(), false),
            _ => (cfg.web_base_url(), true),
        };
        set_text(u.edt_pub, &pub_txt);
        enable(u.btn_copy_pub, pub_ok);
        set_text(u.edt_rdpaddr, &prev.rdp_address);

        if default_pw {
            set_text(u.lbl_login, "⚠  Login awal: admin / admin123 — segera ganti password di tab Pengguna.");
            colors.push((u.lbl_login, pal().amber));
        } else {
            set_text(u.lbl_login, "✓  Login memakai akun yang terdaftar di tab Pengguna.");
            colors.push((u.lbl_login, pal().green));
        }

        enable(u.btn_tunnel_start, !tunnel.running && on);
        enable(u.btn_tunnel_stop, tunnel.running);

        if let Ok(mut v) = ctx.value_colors.lock() {
            v.retain(|(h, _)| *h == u.lbl_footer);
            v.extend(colors);
        }
        for h in [u.lbl_state, u.lbl_web_v, u.lbl_rdp_v, u.lbl_net_v, u.lbl_sess_v, u.lbl_login, u.lbl_conn_hint, u.btn_service] {
            unsafe {
                RedrawWindow(h as HWND, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE);
            }
        }

        if rdp_was != diag.rdp_port_open {
            apply_visibility();
            layout_controls(hwnd);
        }
    }

    // ───────────────────────── Layanan remote (Mulai / Hentikan) ─────────────────────────

    fn service_on() -> bool {
        SERVICE_ON.load(Ordering::Relaxed)
    }

    /// Menyalakan server web remote (+ Cloudflare Tunnel jika dipakai)
    fn start_service(hwnd: HWND) -> Result<(), String> {
        let Some(ctx) = CTX.get() else {
            return Err("Aplikasi belum siap".into());
        };
        if service_on() {
            return Ok(());
        }
        let cfg = ctx.state.get_config();
        ctx.state.stop_signal.send_replace(false);
        let listener = ctx
            .rt
            .block_on(tokio::net::TcpListener::bind(cfg.bind_addr.clone()))
            .map_err(|e| {
                format!(
                    "Port {} tidak bisa dibuka — kemungkinan sedang dipakai aplikasi lain.\n\nDetail: {e}",
                    web_port(&cfg.bind_addr)
                )
            })?;
        let state = Arc::clone(&ctx.state);
        let task = ctx.rt.spawn(async move {
            let cfg = state.get_config();
            if cfg.network_mode == NetworkMode::CloudflareTunnel && !cfg.cloudflare_token.trim().is_empty() {
                let _ = state.tunnel.start_from_config(&cfg).await;
            }
            if let Err(e) = desktop_remote_server::serve_listener(state, listener).await {
                tracing::error!("server error: {e}");
            }
        });
        if let Ok(mut t) = SERVER_TASK.lock() {
            *t = Some(task);
        }
        SERVICE_ON.store(true, Ordering::Relaxed);
        let _ = platform::apply_prevent_sleep(cfg.prevent_sleep);
        let _ = ctx
            .state
            .db
            .add_audit("desktop-host", "service_started", "127.0.0.1", "Layanan remote dimulai");
        on_service_changed(hwnd);
        Ok(())
    }

    /// Mematikan server web, memutus semua sesi remote & tunnel
    fn stop_service(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        ctx.state.stop_signal.send_replace(true);
        let task = SERVER_TASK.lock().ok().and_then(|mut t| t.take());
        ctx.rt.block_on(async {
            let _ = ctx.state.tunnel.stop().await;
            if let Some(mut task) = task {
                if tokio::time::timeout(Duration::from_secs(5), &mut task).await.is_err() {
                    task.abort();
                }
            }
        });
        if SERVICE_ON.swap(false, Ordering::Relaxed) {
            let _ = ctx
                .state
                .db
                .add_audit("desktop-host", "service_stopped", "127.0.0.1", "Layanan remote dihentikan");
        }
        let _ = platform::apply_prevent_sleep(false);
        on_service_changed(hwnd);
    }

    fn toggle_service(hwnd: HWND) {
        if service_on() {
            stop_service(hwnd);
        } else if let Err(e) = start_service(hwnd) {
            msg_box_icon(hwnd, "Remote Gagal Dimulai", &e, MB_ICONERROR);
        }
    }

    fn on_service_changed(hwnd: HWND) {
        update_call_status();
        let on = service_on();
        set_tray_tip(
            hwnd,
            &if on {
                format!("{APP_NAME} — remote AKTIF")
            } else {
                format!("{APP_NAME} — remote MATI")
            },
        );
        refresh_status(hwnd, false);
    }

    /// Deteksi jika server berhenti sendiri (misal error)
    fn check_service_alive() {
        if !service_on() {
            return;
        }
        let dead = SERVER_TASK
            .lock()
            .map(|t| t.as_ref().is_none_or(|h| h.is_finished()))
            .unwrap_or(false);
        if dead {
            SERVICE_ON.store(false, Ordering::Relaxed);
        }
    }

    // ───────────────────────── Update otomatis dari GitHub ─────────────────────────

    fn set_footer_msg(msg: &str) {
        if let Ok(mut m) = FOOTER_MSG.lock() {
            *m = msg.to_string();
        }
    }

    fn update_footer() {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        let custom = FOOTER_MSG.lock().map(|m| m.clone()).unwrap_or_default();
        let info = UPDATE_INFO.lock().ok().and_then(|i| i.clone());
        let (txt, clr) = if !custom.is_empty() {
            (custom, pal().accent)
        } else if let (true, Some(i)) = (UPDATE_AVAIL.load(Ordering::Relaxed), &info) {
            (format!("⬆  Versi baru v{} tersedia (sekarang v{CURRENT_VERSION})", i.version), pal().accent)
        } else {
            let admin = if platform::is_elevated() { " · Administrator" } else { "" };
            (format!("{APP_NAME} v{CURRENT_VERSION}{admin}"), pal().muted)
        };
        if let Ok(mut v) = ctx.value_colors.lock() {
            v.retain(|(h, _)| *h != u.lbl_footer);
            v.push((u.lbl_footer, clr));
        }
        set_text(u.lbl_footer, &txt);
        if let Some(i) = &info {
            set_text(u.btn_do_update, &format!("Perbarui ke v{}", i.version));
        }
        unsafe {
            RedrawWindow(u.lbl_footer as HWND, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE);
        }
    }

    /// Cek rilis terbaru di thread latar; hasil dikirim lewat WM_UPDATE_RESULT
    fn check_update_async(hwnd: HWND, manual: bool) {
        if UPDATE_BUSY.swap(true, Ordering::Relaxed) {
            return;
        }
        if manual {
            set_footer_msg("Memeriksa update...");
            update_footer();
        }
        let h = hwnd as isize;
        std::thread::spawn(move || {
            let code = match update::check_latest() {
                Ok(Some(info)) => {
                    if let Ok(mut i) = UPDATE_INFO.lock() {
                        *i = Some(info);
                    }
                    1
                }
                Ok(None) => 0,
                Err(e) => {
                    if let Ok(mut m) = UPDATE_ERR.lock() {
                        *m = format!("{e:#}");
                    }
                    2
                }
            };
            unsafe {
                PostMessageW(h as HWND, WM_UPDATE_RESULT, code, manual as LPARAM);
            }
        });
    }

    fn on_update_result(hwnd: HWND, code: usize, manual: bool) {
        UPDATE_BUSY.store(false, Ordering::Relaxed);
        set_footer_msg("");
        let info = UPDATE_INFO.lock().ok().and_then(|i| i.clone());
        match (code, info) {
            (1, Some(info)) => {
                UPDATE_AVAIL.store(true, Ordering::Relaxed);
                apply_visibility();
                update_footer();
                if manual {
                    start_update(hwnd);
                } else if !UPDATE_NOTIFIED.swap(true, Ordering::Relaxed) {
                    tray_balloon(
                        hwnd,
                        &format!("Update {APP_NAME} v{} tersedia", info.version),
                        "Buka aplikasi lalu klik \"Perbarui\" di bagian bawah.",
                    );
                }
            }
            (2, _) => {
                update_footer();
                if manual {
                    let err = UPDATE_ERR.lock().map(|e| e.clone()).unwrap_or_default();
                    msg_box_icon(hwnd, "Gagal Memeriksa Update", &format!("Tidak bisa memeriksa update.\n\n{err}"), MB_ICONWARNING);
                }
            }
            _ => {
                update_footer();
                if manual {
                    msg_box(
                        hwnd,
                        "Sudah Versi Terbaru",
                        &format!("Anda sudah memakai versi terbaru ({APP_NAME} v{CURRENT_VERSION})."),
                    );
                }
            }
        }
    }

    /// Unduh & pasang update di thread latar, lalu restart otomatis
    fn start_update(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        let Some(info) = UPDATE_INFO.lock().ok().and_then(|i| i.clone()) else { return };
        if info.asset_url.is_none() {
            if confirm(
                hwnd,
                "Update Manual",
                &format!("Rilis v{} belum menyertakan file .exe.\n\nBuka halaman unduhan di GitHub?", info.version),
            ) {
                open_url(&info.page_url);
            }
            return;
        }
        if !confirm(
            hwnd,
            &format!("Perbarui ke v{}?", info.version),
            &format!(
                "Versi baru {APP_NAME} v{} tersedia (sekarang v{CURRENT_VERSION}).\n\n\
                 Aplikasi akan mengunduh versi baru, lalu menutup dan membuka ulang otomatis.\n\
                 Sesi remote yang sedang aktif akan terputus sebentar.\n\nPerbarui sekarang?",
                info.version
            ),
        ) {
            return;
        }
        if UPDATE_BUSY.swap(true, Ordering::Relaxed) {
            return;
        }
        enable(ctx.ui.btn_do_update, false);
        set_footer_msg("Mengunduh update... 0%");
        update_footer();
        let h = hwnd as isize;
        std::thread::spawn(move || {
            let mut last = u64::MAX;
            let res = update::download_and_install(&info, |got, total| {
                let pct = total.filter(|t| *t > 0).map(|t| got * 100 / t).unwrap_or(0);
                if pct != last {
                    last = pct;
                    unsafe {
                        PostMessageW(h as HWND, WM_UPDATE_PROGRESS, pct as WPARAM, 0);
                    }
                }
            });
            let ok = match res {
                Ok(()) => 1,
                Err(e) => {
                    if let Ok(mut m) = UPDATE_ERR.lock() {
                        *m = format!("{e:#}");
                    }
                    0
                }
            };
            unsafe {
                PostMessageW(h as HWND, WM_UPDATE_DONE, ok, 0);
            }
        });
    }

    fn on_update_done(hwnd: HWND, ok: bool) {
        let Some(ctx) = CTX.get() else { return };
        if !ok {
            UPDATE_BUSY.store(false, Ordering::Relaxed);
            enable(ctx.ui.btn_do_update, true);
            set_footer_msg("");
            update_footer();
            let err = UPDATE_ERR.lock().map(|e| e.clone()).unwrap_or_default();
            let page = UPDATE_INFO.lock().ok().and_then(|i| i.as_ref().map(|i| i.page_url.clone()));
            if confirm(
                hwnd,
                "Update Gagal",
                &format!("Update gagal dipasang:\n{err}\n\nBuka halaman unduhan untuk update manual?"),
            ) {
                if let Some(p) = page {
                    open_url(&p);
                }
            }
            return;
        }
        set_footer_msg("Memasang update & membuka ulang...");
        update_footer();
        // Matikan layanan agar port bebas untuk versi baru, lalu jalankan versi baru
        stop_service(hwnd);
        let spawned = std::env::current_exe()
            .and_then(|exe| std::process::Command::new(exe).arg("--updated").spawn())
            .is_ok();
        if !spawned {
            msg_box(hwnd, "Update Terpasang", "Update berhasil dipasang. Silakan buka ulang aplikasi.");
        }
        remove_tray_icon(hwnd);
        unsafe {
            DestroyWindow(hwnd);
        }
    }

    fn save_from_ui(hwnd: HWND, show_popup: bool) -> bool {
        let Some(ctx) = CTX.get() else { return false };
        let u = &ctx.ui;
        let mut cfg = ctx.state.get_config();
        let name = get_text(u.edt_device).trim().to_string();
        if !name.is_empty() {
            cfg.device_name = name;
        }
        cfg.public_domain = get_text(u.edt_domain).trim().to_string();
        cfg.rdp_host_hint = get_text(u.edt_rdphost).trim().to_string();
        let old_bind = cfg.bind_addr.clone();
        let port: u16 = match get_text(u.edt_port).trim().parse::<u16>() {
            Ok(p) if p > 0 => p,
            _ => {
                msg_box_icon(hwnd, "Port Tidak Valid", "Isi port web dengan angka 1–65535, misalnya 8787.", MB_ICONWARNING);
                return false;
            }
        };
        let host_part = old_bind.rsplit_once(':').map(|(h, _)| h.to_string()).unwrap_or_else(|| "0.0.0.0".into());
        cfg.bind_addr = format!("{host_part}:{port}");
        let port_changed = cfg.bind_addr != old_bind;
        let new_token = get_text(u.edt_token).trim().to_string();
        if new_token != cfg.cloudflare_token {
            // Token ditempel manual -> tunnel dari dashboard Cloudflare
            cfg.cloudflare_login = false;
        }
        cfg.cloudflare_token = new_token;

        let mode_idx = unsafe { SendMessageW(u.cmb_mode as HWND, CB_GETCURSEL, 0, 0) } as usize;
        cfg.network_mode = match mode_idx {
            MODE_CLOUDFLARE => NetworkMode::CloudflareTunnel,
            MODE_DOMAIN => NetworkMode::PublicDomain,
            _ => NetworkMode::PrivateVpn,
        };

        let want_autostart = is_checked(u.chk_autostart);
        let want_admin = is_checked(u.chk_admin);
        let uac_msg = apply_uac_toggle(hwnd, u.chk_uac, &mut cfg);
        let admin_changed = cfg.run_as_admin != want_admin;
        cfg.run_as_admin = want_admin;
        let autostart_changed = cfg.auto_start != want_autostart || (admin_changed && want_autostart);
        cfg.auto_start = want_autostart;
        cfg.prevent_sleep = is_checked(u.chk_antisleep);
        cfg.start_service_on_launch = is_checked(u.chk_service_launch);

        match ctx.state.update_config(cfg.clone()) {
            Ok(()) => {
                let _ = platform::apply_prevent_sleep(cfg.prevent_sleep && service_on());
                let mut port_msg = String::new();
                if port_changed {
                    port_msg = apply_port_change(hwnd, &old_bind, port);
                }
                if cfg.network_mode != NetworkMode::CloudflareTunnel {
                    let _ = ctx.rt.block_on(ctx.state.tunnel.stop());
                }
                let startup_msg = if autostart_changed { apply_autostart(&cfg) } else { String::new() };
                let _ = ctx.state.db.add_audit(
                    "desktop-host",
                    "config_saved",
                    "127.0.0.1",
                    &format!("Domain={}, Mode={:?}", cfg.public_domain, cfg.network_mode),
                );
                refresh_status(hwnd, true);
                if admin_changed && want_admin && !platform::is_elevated() {
                    if confirm(
                        hwnd,
                        "Buka Ulang sebagai Administrator?",
                        "Aplikasi akan ditutup lalu dibuka lagi sebagai Administrator. Windows akan meminta \
                         konfirmasi (UAC) satu kali — klik Yes di PC ini.\n\nRemote akan tersambung lagi otomatis.\n\nLanjutkan sekarang?",
                    ) {
                        relaunch_as_admin(hwnd);
                    }
                    return true;
                }
                // Alamat diganti pada tunnel hasil login -> daftarkan alamat baru ke Cloudflare
                // (sudah login sebelumnya, jadi tidak perlu buka browser lagi)
                let route_changed = show_popup
                    && mode_idx == MODE_CLOUDFLARE
                    && cfg.cloudflare_login
                    // kosong = kembali ke default remote.<domain>
                    && (cfg.public_domain.is_empty() || !cfg.public_domain.eq_ignore_ascii_case(&cfg.cloudflare_route));
                if route_changed && service_on() {
                    cf_login_start(hwnd);
                    return true;
                }
                if show_popup {
                    let mut body = format!("Pengaturan berhasil disimpan.{startup_msg}{port_msg}{uac_msg}");
                    if admin_changed && !want_admin && platform::is_elevated() {
                        body.push_str("\n\nAplikasi berhenti berjalan sebagai Administrator setelah dibuka ulang.");
                    }
                    if mode_idx == MODE_CLOUDFLARE && cfg.cloudflare_token.is_empty() {
                        body.push_str("\n\nCatatan: token Cloudflare masih kosong, jadi tunnel belum bisa dihubungkan.");
                    }
                    if route_changed {
                        body.push_str(
                            "\n\nAlamat baru belum terdaftar di Cloudflare. Klik \"Mulai Remote\", lalu \
                             klik \"Login dengan Cloudflare\" untuk mendaftarkannya.",
                        );
                    }
                    msg_box(hwnd, "Tersimpan", &body);
                }
                true
            }
            Err(e) => {
                msg_box_icon(hwnd, "Gagal Menyimpan", &format!("Pengaturan gagal disimpan:\n{e}"), MB_ICONERROR);
                false
            }
        }
    }

    // ───────────────────────── System Tray ─────────────────────────

    fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid
    }

    fn copy_into(dst: &mut [u16], s: &str) {
        for (i, ch) in wide(s).iter().take(dst.len() - 1).enumerate() {
            dst[i] = *ch;
        }
    }

    fn add_tray_icon(hwnd: HWND) {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = match CTX.get() {
            Some(c) => c.icon_small as _,
            None => unsafe { LoadIconW(null_mut(), IDI_APPLICATION) },
        };
        copy_into(&mut nid.szTip, &format!("{APP_NAME} — berjalan (klik untuk membuka)"));
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    fn set_tray_tip(hwnd: HWND, tip: &str) {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_TIP;
        copy_into(&mut nid.szTip, tip);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn tray_balloon(hwnd: HWND, title: &str, body: &str) {
        let mut nid = tray_data(hwnd);
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        copy_into(&mut nid.szInfoTitle, title);
        copy_into(&mut nid.szInfo, body);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    fn remove_tray_icon(hwnd: HWND) {
        let nid = tray_data(hwnd);
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    fn hide_to_tray(hwnd: HWND) {
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
        if !TRAY_HINT_SHOWN.swap(true, Ordering::Relaxed) {
            tray_balloon(
                hwnd,
                &format!("{APP_NAME} tetap berjalan"),
                "PC ini masih bisa diremote. Klik ikon ini untuk membuka lagi, atau klik kanan → Keluar.",
            );
        }
    }

    fn show_window(hwnd: HWND) {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }

    fn quit_app(hwnd: HWND) {
        if !confirm(
            hwnd,
            &format!("Keluar dari {APP_NAME}?"),
            "Jika keluar, PC ini tidak bisa diremote lewat browser sampai aplikasi dibuka lagi.\n\nYakin ingin keluar?",
        ) {
            return;
        }
        stop_service(hwnd);
        remove_tray_icon(hwnd);
        unsafe {
            DestroyWindow(hwnd);
        }
    }

    // ───────────────────────── Aksi tombol ─────────────────────────

    fn on_copy(hwnd: HWND, btn: isize, field: isize) {
        let text = get_text(field);
        if copy_to_clipboard(hwnd, &text) {
            set_text(btn, "Tersalin ✓");
            unsafe {
                SetTimer(hwnd, TIMER_COPY_RESET, 1500, None);
            }
        }
    }

    fn on_command(hwnd: HWND, id: usize, code: u32) {
        let Some(ctx) = CTX.get() else { return };
        let u = &ctx.ui;
        match id {
            ID_NAV_HOME => switch_tab(hwnd, TAB_HOME),
            ID_NAV_SETTINGS => switch_tab(hwnd, TAB_SETTINGS),
            ID_NAV_USERS => switch_tab(hwnd, TAB_USERS),
            ID_NAV_CHAT => switch_tab(hwnd, TAB_CHAT),
            ID_BTN_CHAT_SEND => chat_send(),
            // Enter di kotak pesan (IsDialogMessage mengirim IDOK = 1)
            1 if unsafe { GetFocus() } as isize == u.edt_chat_in => chat_send(),
            ID_BTN_CALL => {
                if !service_on() {
                    msg_box_icon(hwnd, "Remote Sedang Mati", "Klik \"Mulai Remote\" di tab Beranda terlebih dahulu.", MB_ICONWARNING);
                } else {
                    open_call_window(hwnd, "ring");
                }
            }
            ID_BTN_CALL_ACCEPT => open_call_window(hwnd, "accept"),
            ID_BTN_CALL_REJECT => {
                let name = ctx.state.get_config().device_name;
                ctx.state.chat.call_action(true, "decline", &name);
            }
            ID_BTN_CALL_END => {
                let name = ctx.state.get_config().device_name;
                ctx.state.chat.call_action(true, "end", &name);
            }
            ID_BTN_SERVICE | ID_TRAY_TOGGLE => toggle_service(hwnd),
            ID_BTN_CHECK_UPDATE => check_update_async(hwnd, true),
            ID_BTN_DO_UPDATE => start_update(hwnd),
            ID_BTN_OPEN_WEB | ID_TRAY_WEB => {
                if !service_on() {
                    if !confirm(
                        hwnd,
                        "Remote Sedang Mati",
                        "Dashboard Web hanya bisa dibuka saat remote aktif.\n\nMulai remote sekarang?",
                    ) {
                        return;
                    }
                    if let Err(e) = start_service(hwnd) {
                        msg_box_icon(hwnd, "Remote Gagal Dimulai", &e, MB_ICONERROR);
                        return;
                    }
                }
                let port = web_port(&ctx.state.get_config().bind_addr);
                open_url(&format!("http://127.0.0.1:{port}/dashboard"));
            }
            ID_BTN_TRAY => hide_to_tray(hwnd),
            ID_BTN_THEME => {
                let dark = !DARK_ON.load(Ordering::Relaxed);
                apply_theme(hwnd, dark);
                let mut cfg = ctx.state.get_config();
                cfg.theme = if dark { "dark" } else { "light" }.to_string();
                let _ = ctx.state.update_config(cfg);
            }
            ID_TRAY_SHOW => show_window(hwnd),
            ID_TRAY_QUIT => quit_app(hwnd),
            ID_BTN_COPY_LAN => on_copy(hwnd, u.btn_copy_lan, u.edt_lan),
            ID_BTN_COPY_TS => on_copy(hwnd, u.btn_copy_ts, u.edt_ts),
            ID_BTN_COPY_PUB => on_copy(hwnd, u.btn_copy_pub, u.edt_pub),
            ID_CMB_MODE if code == CBN_SELCHANGE => {
                let idx = (unsafe { SendMessageW(u.cmb_mode as HWND, CB_GETCURSEL, 0, 0) } as usize).min(2);
                MODE.store(idx, Ordering::Relaxed);
                set_text(u.lbl_mode_hint, mode_hint(idx));
                apply_visibility();
                layout_controls(hwnd);
            }
            ID_BTN_SAVE => {
                save_from_ui(hwnd, true);
            }
            ID_BTN_TUNNEL_START => {
                if !service_on() {
                    msg_box_icon(hwnd, "Remote Sedang Mati", "Klik \"Mulai Remote\" di tab Beranda terlebih dahulu.", MB_ICONWARNING);
                    return;
                }
                if get_text(u.edt_token).trim().is_empty() {
                    msg_box_icon(
                        hwnd,
                        "Token Belum Diisi",
                        "Tempel token Cloudflare Tunnel terlebih dahulu.\n\nCara mendapatkannya:\n\
                         1. Buka dash.cloudflare.com → Zero Trust\n\
                         2. Networks → Tunnels → Create a tunnel\n\
                         3. Salin token yang diberikan, lalu tempel di sini",
                        MB_ICONWARNING,
                    );
                    return;
                }
                if !save_from_ui(hwnd, false) {
                    return;
                }
                let cfg = ctx.state.get_config();
                match ctx.rt.block_on(ctx.state.tunnel.start_from_config(&cfg)) {
                    Ok(st) => {
                        refresh_status(hwnd, false);
                        msg_box(hwnd, "Cloudflare Tunnel", &st.message);
                    }
                    Err(e) => msg_box_icon(hwnd, "Tunnel Gagal Dihubungkan", &format!("{e}"), MB_ICONERROR),
                }
            }
            ID_BTN_CF_LOGIN => cf_login_start(hwnd),
            ID_BTN_TUNNEL_STOP => {
                let _ = ctx.rt.block_on(ctx.state.tunnel.stop());
                refresh_status(hwnd, false);
                msg_box(hwnd, "Cloudflare Tunnel", "Tunnel sudah diputuskan.");
            }
            ID_BTN_ENABLE_RDP => match platform::enable_windows_rdp() {
                Ok(m) => {
                    refresh_status(hwnd, true);
                    msg_box(hwnd, "Windows RDP", &m);
                }
                Err(_) => msg_box_icon(
                    hwnd,
                    "Perlu Izin Administrator",
                    &format!(
                        "Windows RDP belum bisa diaktifkan karena butuh hak Administrator.\n\n\
                         Caranya:\n\
                         1. Keluar dari {APP_NAME} (klik kanan ikon di tray → Keluar)\n\
                         2. Klik kanan DesktopRemote.exe → Run as administrator\n\
                         3. Klik \"Aktifkan RDP\" lagi"
                    ),
                    MB_ICONWARNING,
                ),
            },
            ID_BTN_EXPORT_RDP => {
                let cfg = ctx.state.get_config();
                let diag = platform::collect_diagnostics(cfg.rdp_port);
                let rdp_txt = preview::generate_rdp_file(&cfg, &diag, "admin");
                let out_path = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|d| d.join("DesktopRemote.rdp")))
                    .unwrap_or_else(|| ctx.state.data_dir.join("DesktopRemote.rdp"));
                match std::fs::write(&out_path, rdp_txt) {
                    Ok(()) => msg_box(
                        hwnd,
                        "File RDP Tersimpan",
                        &format!(
                            "File disimpan di:\n{}\n\nKirim file ini ke komputer lain, lalu klik 2x untuk terhubung lewat Remote Desktop Windows.",
                            out_path.display()
                        ),
                    ),
                    Err(e) => msg_box_icon(hwnd, "Gagal Menyimpan", &format!("File .rdp gagal dibuat: {e}"), MB_ICONERROR),
                }
            }
            ID_BTN_ADD_USER => {
                if deny_remote_user_change(hwnd) {
                    return;
                }
                let name = get_text(u.edt_nu).trim().to_string();
                let pass = get_text(u.edt_np);
                if name.is_empty() || pass.len() < 4 {
                    msg_box_icon(
                        hwnd,
                        "Data Belum Lengkap",
                        "Isi username dan password (minimal 4 karakter).",
                        MB_ICONWARNING,
                    );
                    return;
                }
                let role = combo_role(u.cmb_role);
                match ctx.state.db.create_user(&name, &name, &pass, role) {
                    Ok(()) => {
                        set_text(u.edt_nu, "");
                        set_text(u.edt_np, "");
                        msg_box(
                            hwnd,
                            "Pengguna Ditambahkan",
                            &format!(
                                "Pengguna '{}' berhasil dibuat ({}) dan sudah bisa login.",
                                name.to_lowercase(),
                                access::role_label(role)
                            ),
                        );
                        host_audit("user_created", &format!("Membuat user {} ({}) dari aplikasi PC", name.to_lowercase(), role));
                        refresh_user_list(Some(&name.to_lowercase()));
                    }
                    Err(e) => msg_box_icon(hwnd, "Gagal Menambah Pengguna", &format!("{e:#}"), MB_ICONERROR),
                }
            }
            ID_BTN_UROLE_SAVE | ID_BTN_UTOGGLE | ID_BTN_UDELETE => {
                if deny_remote_user_change(hwnd) {
                    return;
                }
                let Some(sel) = selected_user() else {
                    msg_box_icon(hwnd, "Pilih Akun", "Pilih akun di daftar pengguna terlebih dahulu.", MB_ICONWARNING);
                    return;
                };
                let db = &ctx.state.db;
                let res = match id {
                    ID_BTN_UROLE_SAVE => {
                        let role = combo_role(u.cmb_urole);
                        db.set_user_role(sel.id, role).map(|_| {
                            host_audit("user_role", &format!("Hak akses {} diubah menjadi {} dari aplikasi PC", sel.username, access::role_label(role)));
                            format!("Hak akses '{}' sekarang: {}.", sel.username, access::role_label(role))
                        })
                    }
                    ID_BTN_UTOGGLE => db.toggle_user_enabled(sel.id, !sel.enabled).map(|_| {
                        let st = if sel.enabled { "dinonaktifkan" } else { "diaktifkan" };
                        host_audit("user_toggle", &format!("User {} {st} dari aplikasi PC", sel.username));
                        format!("Akun '{}' {st}.", sel.username)
                    }),
                    _ => {
                        if !confirm(
                            hwnd,
                            "Hapus Pengguna?",
                            &format!("Akun '{}' akan dihapus permanen dan tidak bisa login lagi.\n\nLanjutkan?", sel.username),
                        ) {
                            return;
                        }
                        db.delete_user(sel.id).map(|_| {
                            host_audit("user_deleted", &format!("User {} dihapus dari aplikasi PC", sel.username));
                            format!("Akun '{}' dihapus.", sel.username)
                        })
                    }
                };
                match res {
                    Ok(m) => {
                        refresh_user_list(Some(&sel.username));
                        refresh_status(hwnd, true);
                        msg_box(hwnd, "Pengguna Diperbarui", &m);
                    }
                    Err(e) => msg_box_icon(hwnd, "Gagal", &format!("{e:#}"), MB_ICONWARNING),
                }
            }
            ID_BTN_CHANGE_PW => {
                if deny_remote_user_change(hwnd) {
                    return;
                }
                let p1 = get_text(u.edt_pw1);
                let p2 = get_text(u.edt_pw2);
                if p1.len() < 4 {
                    msg_box_icon(hwnd, "Password Terlalu Pendek", "Password minimal 4 karakter.", MB_ICONWARNING);
                    return;
                }
                if p1 != p2 {
                    msg_box_icon(hwnd, "Password Tidak Sama", "Kedua kolom password harus sama.", MB_ICONWARNING);
                    return;
                }
                let Some(sel) = selected_user() else {
                    msg_box_icon(hwnd, "Pilih Akun", "Pilih akun di daftar pengguna terlebih dahulu.", MB_ICONWARNING);
                    return;
                };
                match ctx.state.db.update_password(sel.id, &p1) {
                    Ok(()) => {
                        set_text(u.edt_pw1, "");
                        set_text(u.edt_pw2, "");
                        host_audit("password_changed", &format!("Password {} diganti dari aplikasi PC", sel.username));
                        refresh_status(hwnd, true);
                        msg_box(hwnd, "Password Diganti", &format!("Password '{}' berhasil diganti.", sel.username));
                    }
                    Err(e) => msg_box_icon(hwnd, "Gagal Mengganti Password", &format!("{e:#}"), MB_ICONERROR),
                }
            }
            _ => {}
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_GETMINMAXINFO => {
                let mmi = lparam as *mut MINMAXINFO;
                if !mmi.is_null() {
                    let max_h = unsafe { GetSystemMetrics(SM_CYFULLSCREEN) };
                    unsafe {
                        (*mmi).ptMinTrackSize.x = sc(MIN_W);
                        (*mmi).ptMinTrackSize.y = sc(MIN_H).min(max_h.max(300));
                    }
                }
                0
            }
            WM_SIZE => {
                layout_controls(hwnd);
                0
            }
            WM_NOTIFY => {
                let nm = unsafe { &*(lparam as *const NMHDR) };
                if nm.idFrom == ID_LV_USERS && nm.code == LVN_ITEMCHANGED {
                    update_user_actions();
                }
                0
            }
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_DRAWITEM => {
                let dis = lparam as *const DRAWITEMSTRUCT;
                if !dis.is_null() {
                    draw_button(unsafe { &*dis });
                    return 1;
                }
                0
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if DARK_ON.load(Ordering::Relaxed) => unsafe {
                let hdc = wparam as HDC;
                SetTextColor(hdc, pal().text);
                SetBkColor(hdc, pal().field);
                br_field() as LRESULT
            },
            WM_SETTINGCHANGE => {
                // Windows berganti mode terang/gelap
                if lparam != 0 && wide_eq(lparam as *const u16, "ImmersiveColorSet") {
                    if let Some(ctx) = CTX.get() {
                        if ctx.state.get_config().theme == "system" {
                            apply_theme(hwnd, system_dark());
                        }
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => match ctl_color(wparam as HDC, lparam as isize) {
                Some(r) => r,
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            },
            WM_TIMER => {
                if wparam == TIMER_REFRESH {
                    refresh_status(hwnd, false);
                } else if wparam == TIMER_RING {
                    if CALL_UI.load(Ordering::Relaxed) == 1 {
                        unsafe {
                            MessageBeep(MB_ICONASTERISK);
                        }
                    } else {
                        unsafe {
                            KillTimer(hwnd, TIMER_RING);
                        }
                    }
                } else if wparam == TIMER_WHATS_NEW {
                    unsafe {
                        KillTimer(hwnd, TIMER_WHATS_NEW);
                    }
                    show_whats_new(hwnd);
                } else if wparam == TIMER_UPDATE_FIRST {
                    unsafe {
                        KillTimer(hwnd, TIMER_UPDATE_FIRST);
                    }
                    check_update_async(hwnd, false);
                } else if wparam == TIMER_UPDATE {
                    check_update_async(hwnd, false);
                } else if wparam == TIMER_COPY_RESET {
                    unsafe {
                        KillTimer(hwnd, TIMER_COPY_RESET);
                    }
                    if let Some(ctx) = CTX.get() {
                        for b in [ctx.ui.btn_copy_lan, ctx.ui.btn_copy_ts, ctx.ui.btn_copy_pub] {
                            set_text(b, "Salin");
                        }
                    }
                }
                0
            }
            WM_UPDATE_RESULT => {
                on_update_result(hwnd, wparam, lparam != 0);
                0
            }
            WM_UPDATE_PROGRESS => {
                set_footer_msg(&format!("Mengunduh update... {wparam}%"));
                update_footer();
                0
            }
            WM_CF_PROGRESS => {
                if let Some(ctx) = CTX.get() {
                    let m = CF_MSG.lock().map(|m| m.clone()).unwrap_or_default();
                    set_text(ctx.ui.lbl_token_help, &m);
                }
                0
            }
            WM_CF_DONE => {
                cf_login_done(hwnd);
                0
            }
            WM_HUB => {
                on_hub_events(hwnd);
                0
            }
            WM_UPDATE_DONE => {
                on_update_done(hwnd, wparam == 1);
                0
            }
            WM_TRAYICON => {
                let ev = (lparam & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    show_window(hwnd);
                } else if ev == WM_RBUTTONUP {
                    unsafe {
                        let menu = CreatePopupMenu();
                        let s1 = wide(&format!("Buka {APP_NAME}"));
                        let s2 = wide("Buka Dashboard Web");
                        let s3 = wide("Keluar");
                        let s0 = wide(if service_on() { "Hentikan Remote" } else { "Mulai Remote" });
                        AppendMenuW(menu, MF_STRING, ID_TRAY_TOGGLE, s0.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, ID_TRAY_SHOW, s1.as_ptr());
                        AppendMenuW(menu, MF_STRING, ID_TRAY_WEB, s2.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT, s3.as_ptr());
                        let mut pt = std::mem::zeroed();
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                        TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, null());
                        DestroyMenu(menu);
                    }
                }
                0
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                let code = ((wparam >> 16) & 0xFFFF) as u32;
                on_command(hwnd, id, code);
                0
            }
            WM_CLOSE => {
                hide_to_tray(hwnd);
                0
            }
            WM_DESTROY => {
                remove_tray_icon(hwnd);
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    // ───────────────────────── Pembuatan jendela ─────────────────────────

    /// Aktifkan tampilan modern Windows (Common Controls v6) & mode DPI-aware saat runtime.
    /// Manifest disimpan sebagai resource ID 2 agar tidak bentrok dengan manifest bawaan toolchain Rust.
    fn enable_modern_look() {
        use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
            ActivateActCtx, CreateActCtxW, ACTCTXW,
        };
        use windows_sys::Win32::System::WindowsProgramming::{
            ACTCTX_FLAG_HMODULE_VALID, ACTCTX_FLAG_RESOURCE_NAME_VALID,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;
        unsafe {
            SetProcessDPIAware();
            let exe = std::env::current_exe()
                .map(|p| wide(&p.to_string_lossy()))
                .unwrap_or_else(|_| wide(""));
            let mut ctx: ACTCTXW = std::mem::zeroed();
            ctx.cbSize = std::mem::size_of::<ACTCTXW>() as u32;
            ctx.dwFlags = ACTCTX_FLAG_RESOURCE_NAME_VALID | ACTCTX_FLAG_HMODULE_VALID;
            ctx.lpSource = exe.as_ptr();
            ctx.hModule = GetModuleHandleW(null());
            ctx.lpResourceName = 2usize as *const u16;
            let h = CreateActCtxW(&ctx);
            if !h.is_null() && h as isize != -1 {
                let mut cookie = 0usize;
                ActivateActCtx(h, &mut cookie);
            }
        }
    }

    /// Setelah update: tunggu versi lama benar-benar tertutup (maks. 20 detik)
    pub fn wait_for_previous_instance_exit() {
        let cls = wide(WINDOW_CLASS);
        for _ in 0..80 {
            if unsafe { FindWindowW(cls.as_ptr(), null()) }.is_null() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        // beri jeda agar port server lama benar-benar dilepas
        std::thread::sleep(Duration::from_millis(500));
    }

    pub fn run_native_window(state: Arc<CoreState>, rt: Handle, just_updated: bool) {
        let cfg = state.get_config();
        let diag = platform::collect_diagnostics(cfg.rdp_port);
        let class_name = wide(WINDOW_CLASS);
        let title = wide(APP_NAME);
        enable_modern_look();

        unsafe {
            // DPI layar (aplikasi DPI-aware lewat manifest)
            let sdc = GetDC(null_mut());
            if !sdc.is_null() {
                DPI.store(GetDeviceCaps(sdc, LOGPIXELSX as i32).max(96), Ordering::Relaxed);
                ReleaseDC(null_mut(), sdc);
            }

            // Tema: ikut pengaturan / Windows
            DARK_ON.store(want_dark(&cfg.theme), Ordering::Relaxed);
            set_app_dark_mode(DARK_ON.load(Ordering::Relaxed));
            make_brushes();
            let br_bg = br_bg() as HBRUSH;
            let hinst = GetModuleHandleW(null());
            let res_icon = 1usize as *const u16;
            let mut icon_big = LoadIconW(hinst, res_icon);
            if icon_big.is_null() {
                icon_big = LoadIconW(null_mut(), IDI_APPLICATION);
            }
            let mut icon_small = LoadImageW(
                hinst,
                res_icon,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            );
            if icon_small.is_null() {
                icon_small = icon_big;
            }

            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: icon_big,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: br_bg,
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let max_h = GetSystemMetrics(SM_CYFULLSCREEN);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                sc(START_W),
                sc(START_H).min(max_h.max(400)),
                null_mut(),
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                show_error_box(APP_NAME, "Gagal membuat jendela utama aplikasi.");
                return;
            }

            let f_title = make_font(24, FW_BOLD as i32, "Segoe UI");
            let f_head = make_font(16, FW_SEMIBOLD as i32, "Segoe UI");
            let f_state = make_font(17, FW_SEMIBOLD as i32, "Segoe UI");
            let f_reg = make_font(14, FW_NORMAL as i32, "Segoe UI");
            let f_btn = make_font(14, FW_SEMIBOLD as i32, "Segoe UI");
            let f_small = make_font(13, FW_NORMAL as i32, "Segoe UI");
            let f_mono = make_font(14, FW_NORMAL as i32, "Consolas");

            let mut b = Builder { parent: hwnd, reg: Vec::new() };
            let home = Some(TAB_HOME);
            let sett = Some(TAB_SETTINGS);
            let users = Some(TAB_USERS);
            let chat = Some(TAB_CHAT);
            let a = Cond::Always;

            // ── Global ──
            let lbl_title = b.label(None, a, Kind::OnGray, APP_NAME, f_title);
            let lbl_sub = b.label(
                None,
                a,
                Kind::MutedGray,
                "Kendalikan PC ini dari HP, laptop, atau browser di perangkat lain.",
                f_reg,
            );
            let btn_open_web = b.owner_button(None, a, Kind::OnGray, "Buka Dashboard Web", ID_BTN_OPEN_WEB, f_btn);
            let btn_theme = b.owner_button(None, a, Kind::OnGray, theme_label(), ID_BTN_THEME, f_btn);
            let nav = [
                b.owner_button(None, a, Kind::OnGray, "Beranda", ID_NAV_HOME, f_btn),
                b.owner_button(None, a, Kind::OnGray, "Pengaturan", ID_NAV_SETTINGS, f_btn),
                b.owner_button(None, a, Kind::OnGray, "Pengguna", ID_NAV_USERS, f_btn),
                b.owner_button(None, a, Kind::OnGray, "Chat", ID_NAV_CHAT, f_btn),
            ];
            let lbl_footer = b.label(None, a, Kind::ValueGray, "", f_small);
            let btn_check_update = b.button(None, Cond::NoUpdate, Kind::OnGray, "Cek Update", ID_BTN_CHECK_UPDATE, f_reg);
            let btn_do_update = b.owner_button(None, Cond::UpdateAvail, Kind::OnGray, "Perbarui Sekarang", ID_BTN_DO_UPDATE, f_btn);
            let btn_tray = b.button(None, a, Kind::OnGray, "Sembunyikan ke Tray", ID_BTN_TRAY, f_reg);

            // ── Beranda: status ──
            let lbl_state = b.label(home, a, Kind::Value, "Memeriksa status...", f_state);
            let btn_service = b.owner_button(home, a, Kind::Card, "▶   Mulai Remote", ID_BTN_SERVICE, f_btn);
            let lbl_web_k = b.label(home, a, Kind::CardMuted, "Remote lewat browser", f_reg);
            let lbl_web_v = b.label(home, a, Kind::Value, "", f_btn);
            let lbl_rdp_k = b.label(home, a, Kind::CardMuted, "Windows RDP", f_reg);
            let lbl_rdp_v = b.label(home, a, Kind::Value, "", f_btn);
            let btn_enable_rdp = b.button(home, Cond::RdpOff, Kind::Ctrl, "Aktifkan RDP", ID_BTN_ENABLE_RDP, f_reg);
            let lbl_net_k = b.label(home, a, Kind::CardMuted, "Akses internet", f_reg);
            let lbl_net_v = b.label(home, a, Kind::Value, "", f_btn);
            let lbl_sess_k = b.label(home, a, Kind::CardMuted, "Sedang terhubung", f_reg);
            let lbl_sess_v = b.label(home, a, Kind::Value, "", f_reg);

            // ── Beranda: cara menghubungkan ──
            let lbl_conn_title = b.label(home, a, Kind::Card, "Cara menghubungkan", f_head);
            let lbl_conn_hint = b.label(
                home,
                a,
                Kind::Value,
                "Buka salah satu alamat di bawah lewat browser di perangkat lain, lalu login.",
                f_reg,
            );
            let lbl_lan_k = b.label(home, a, Kind::Card, "WiFi / jaringan sama", f_reg);
            let edt_lan = b.field(home, f_mono);
            let btn_copy_lan = b.button(home, a, Kind::Ctrl, "Salin", ID_BTN_COPY_LAN, f_reg);
            let lbl_ts_k = b.label(home, a, Kind::Card, "Tailscale VPN", f_reg);
            let edt_ts = b.field(home, f_mono);
            let btn_copy_ts = b.button(home, a, Kind::Ctrl, "Salin", ID_BTN_COPY_TS, f_reg);
            let lbl_pub_k = b.label(home, a, Kind::Card, "Internet (publik)", f_reg);
            let edt_pub = b.field(home, f_mono);
            let btn_copy_pub = b.button(home, a, Kind::Ctrl, "Salin", ID_BTN_COPY_PUB, f_reg);
            let lbl_rdpaddr_k = b.label(home, a, Kind::Card, "Aplikasi Remote Desktop", f_reg);
            let edt_rdpaddr = b.field(home, f_mono);
            let btn_export_rdp = b.button(home, a, Kind::Ctrl, "Simpan file .rdp", ID_BTN_EXPORT_RDP, f_reg);
            let lbl_login = b.label(home, a, Kind::Value, "", f_reg);

            // ── Pengaturan: umum ──
            let lbl_gen_title = b.label(sett, a, Kind::Card, "Umum", f_head);
            let lbl_device_k = b.label(sett, a, Kind::Card, "Nama PC", f_reg);
            let edt_device = b.edit(sett, a, &cfg.device_name, 0, "Nama yang tampil di Dashboard Web", f_reg);
            let lbl_port_k = b.label(sett, a, Kind::Card, "Port web", f_reg);
            let edt_port = b.edit(sett, a, &web_port(&cfg.bind_addr), ES_NUMBER as u32, "8787", f_reg);
            let chk_autostart = b.checkbox(sett, "Jalankan otomatis", cfg.auto_start, f_reg);
            let chk_service_launch = b.checkbox(sett, "Langsung aktifkan remote", cfg.start_service_on_launch, f_reg);
            let chk_admin = b.checkbox(sett, "Jalankan sebagai Administrator", cfg.run_as_admin, f_reg);
            let chk_uac = b.checkbox(
                sett,
                "Selalu izinkan (tanpa konfirmasi UAC)",
                platform::uac_auto_approve(),
                f_reg,
            );
            let lbl_admin_hint = b.label(
                sett,
                a,
                Kind::CardMuted,
                "Agar jendela Administrator (Rename PC, regedit) bisa dikontrol dari jauh.",
                f_small,
            );
            let chk_antisleep = b.checkbox(sett, "Cegah PC masuk mode Sleep", cfg.prevent_sleep, f_reg);
            let lbl_start_k = b.label(sett, a, Kind::Card, "Saat Windows menyala", f_reg);
            let lbl_power_k = b.label(sett, a, Kind::Card, "Daya", f_reg);
            let lbl_adm_k = b.label(sett, a, Kind::Card, "Administrator", f_reg);

            // ── Pengaturan: akses dari luar ──
            let lbl_acc_title = b.label(sett, a, Kind::Card, "Akses dari luar jaringan", f_head);
            let lbl_mode_k = b.label(sett, a, Kind::Card, "Cara akses", f_reg);
            let cmb_mode = b.add(
                sett,
                a,
                Kind::Ctrl,
                0,
                "COMBOBOX",
                "",
                WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
                ID_CMB_MODE,
                f_reg,
            );
            for opt in [
                "Jaringan lokal / Tailscale (disarankan)",
                "Internet lewat Cloudflare Tunnel",
                "Internet lewat domain sendiri (lanjutan)",
            ] {
                let w = wide(opt);
                SendMessageW(cmb_mode as HWND, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let mode = mode_from_cfg(&cfg.network_mode);
            MODE.store(mode, Ordering::Relaxed);
            SendMessageW(cmb_mode as HWND, CB_SETCURSEL, mode, 0);
            let lbl_mode_hint = b.para(sett, a, Kind::CardMuted, mode_hint(mode), f_small);

            let lbl_cf_k = b.label(sett, Cond::Cloudflare, Kind::Card, "Akun Cloudflare", f_reg);
            let btn_cf_login = b.owner_button(sett, Cond::Cloudflare, Kind::Card, "Login dengan Cloudflare", ID_BTN_CF_LOGIN, f_btn);
            let lbl_token_k = b.label(sett, Cond::Cloudflare, Kind::Card, "Token (manual)", f_reg);
            let edt_token = b.edit(sett, Cond::Cloudflare, &cfg.cloudflare_token, ES_PASSWORD as u32, "Opsional — jika tunnel dibuat sendiri di dashboard Cloudflare", f_reg);
            let btn_tunnel_start = b.button(sett, Cond::Cloudflare, Kind::Ctrl, "Hubungkan", ID_BTN_TUNNEL_START, f_reg);
            let btn_tunnel_stop = b.button(sett, Cond::Cloudflare, Kind::Ctrl, "Putuskan", ID_BTN_TUNNEL_STOP, f_reg);
            let lbl_token_help = b.para(
                sett,
                Cond::Cloudflare,
                Kind::CardMuted,
                CF_HELP,
                f_small,
            );
            let lbl_domain_k = b.label(sett, Cond::NotLocal, Kind::Card, "Alamat domain", f_reg);
            let edt_domain = b.edit(sett, Cond::NotLocal, &cfg.public_domain, 0, "kosongkan untuk remote.<domain Anda>", f_reg);

            let rdp_hint = if cfg.rdp_host_hint.trim() == "100.64.0.10" {
                String::new()
            } else {
                cfg.rdp_host_hint.clone()
            };
            let auto_ip = diag.tailscale_ip.clone().unwrap_or_else(|| diag.local_ip.clone());
            let lbl_rdphost_k = b.label(sett, a, Kind::Card, "Alamat RDP (opsional)", f_reg);
            let edt_rdphost = b.edit(sett, a, &rdp_hint, 0, &format!("Kosongkan untuk otomatis ({auto_ip})"), f_reg);
            let btn_save = b.owner_button(sett, a, Kind::OnGray, "Simpan Pengaturan", ID_BTN_SAVE, f_btn);

            // ── Pengguna ──
            let lbl_add_title = b.label(users, a, Kind::Card, "Tambah pengguna", f_head);
            let lbl_add_hint = b.label(
                users,
                a,
                Kind::CardMuted,
                "Akun sendiri per orang. Hanya bisa diubah di PC ini langsung, atau oleh admin lewat Dashboard Web.",
                f_reg,
            );
            let lbl_nu_k = b.label(users, a, Kind::Card, "Username", f_reg);
            let edt_nu = b.edit(users, a, "", 0, "misal: budi", f_reg);
            let lbl_np_k = b.label(users, a, Kind::Card, "Password", f_reg);
            let edt_np = b.edit(users, a, "", ES_PASSWORD as u32, "min. 4 karakter", f_reg);
            let btn_add_user = b.button(users, a, Kind::Ctrl, "+ Tambah Pengguna", ID_BTN_ADD_USER, f_reg);
            let lbl_role_k = b.label(users, a, Kind::Card, "Hak akses", f_reg);
            let cmb_role = b.add(
                users,
                a,
                Kind::Ctrl,
                0,
                "COMBOBOX",
                "",
                WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
                ID_CMB_ROLE,
                f_reg,
            );
            for opt in ROLE_OPTIONS {
                let w = wide(opt.1);
                SendMessageW(cmb_role as HWND, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            SendMessageW(cmb_role as HWND, CB_SETCURSEL, 0, 0);

            let lbl_pw_title = b.label(users, a, Kind::Card, "Daftar pengguna", f_head);
            let lbl_pw_hint = b.label(
                users,
                a,
                Kind::CardMuted,
                "Pilih akun, lalu ubah hak akses, aktif/nonaktif, ganti password, atau hapus.",
                f_reg,
            );
            let lv_users = b.add(
                users,
                a,
                Kind::Ctrl,
                0,
                "SysListView32",
                "",
                WS_TABSTOP
                    | WS_BORDER
                    | (LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER) as u32,
                ID_LV_USERS,
                f_reg,
            );
            SendMessageW(
                lv_users as HWND,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                0,
                (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM,
            );
            for (i, (name, w)) in [("Username", 160), ("Hak akses", 130), ("Status", 100), ("Login terakhir", 220)]
                .iter()
                .enumerate()
            {
                let text = wide(name);
                let mut col: LVCOLUMNW = std::mem::zeroed();
                col.mask = LVCF_TEXT | LVCF_WIDTH;
                col.cx = sc(*w);
                col.pszText = text.as_ptr() as *mut u16;
                SendMessageW(lv_users as HWND, LVM_INSERTCOLUMNW, i, &col as *const _ as LPARAM);
            }
            let lbl_urole_k = b.label(users, a, Kind::Card, "Hak akses", f_reg);
            let cmb_urole = b.add(
                users,
                a,
                Kind::Ctrl,
                0,
                "COMBOBOX",
                "",
                WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
                ID_CMB_UROLE,
                f_reg,
            );
            for opt in ROLE_OPTIONS {
                let w = wide(opt.1);
                SendMessageW(cmb_urole as HWND, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let btn_urole_save = b.button(users, a, Kind::Ctrl, "Simpan Hak Akses", ID_BTN_UROLE_SAVE, f_reg);
            let btn_utoggle = b.button(users, a, Kind::Ctrl, "Nonaktifkan", ID_BTN_UTOGGLE, f_reg);
            let btn_udelete = b.button(users, a, Kind::Ctrl, "Hapus", ID_BTN_UDELETE, f_reg);
            let lbl_pw1_k = b.label(users, a, Kind::Card, "Password baru", f_reg);
            let edt_pw1 = b.edit(users, a, "", ES_PASSWORD as u32, "min. 4 karakter", f_reg);
            let lbl_pw2_k = b.label(users, a, Kind::Card, "Ulangi password", f_reg);
            let edt_pw2 = b.edit(users, a, "", ES_PASSWORD as u32, "ulangi password", f_reg);
            let btn_change_pw = b.button(users, a, Kind::Ctrl, "Ganti Password", ID_BTN_CHANGE_PW, f_reg);
            let lbl_users_note = b.para(
                users,
                a,
                Kind::MutedGray,
                "Untuk melihat semua pengguna, memutus perangkat yang terhubung, dan riwayat aktivitas, klik \"Buka Dashboard Web\".",
                f_small,
            );

            // ── Chat ──
            let lbl_chat_title = b.label(chat, a, Kind::Card, "Chat dengan pengguna remote", f_head);
            let lbl_call_status = b.label(chat, a, Kind::CardMuted, "", f_reg);
            let btn_call = b.owner_button(chat, Cond::CallIdle, Kind::Card, "📞  Panggil Suara", ID_BTN_CALL, f_btn);
            let btn_call_accept = b.owner_button(chat, Cond::CallIn, Kind::Card, "Angkat", ID_BTN_CALL_ACCEPT, f_btn);
            let btn_call_reject = b.owner_button(chat, Cond::CallIn, Kind::Card, "Tolak", ID_BTN_CALL_REJECT, f_btn);
            let btn_call_end = b.owner_button(chat, Cond::CallBusy, Kind::Card, "Akhiri", ID_BTN_CALL_END, f_btn);
            let edt_chat_log = b.add(
                chat,
                a,
                Kind::Log,
                WS_EX_CLIENTEDGE,
                "EDIT",
                "",
                WS_TABSTOP | WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32,
                0,
                f_reg,
            );
            SendMessageW(edt_chat_log as HWND, EM_SETLIMITTEXT, 0, 0);
            let edt_chat_in = b.edit(chat, a, "", 0, "Tulis pesan, lalu tekan Enter", f_reg);
            SendMessageW(edt_chat_in as HWND, EM_SETLIMITTEXT, 2000, 0);
            let btn_chat_send = b.button(chat, a, Kind::Ctrl, "Kirim", ID_BTN_CHAT_SEND, f_reg);
            let lbl_chat_note = b.label(
                chat,
                a,
                Kind::CardMuted,
                "Pengguna membuka Chat dari tombol 💬 di layar remote browser. Riwayat hilang saat aplikasi ditutup.",
                f_small,
            );

            let ui = Ui {
                lbl_title, lbl_sub, btn_open_web, btn_theme, nav, lbl_footer, btn_tray,
                btn_check_update, btn_do_update,
                lbl_state, btn_service, lbl_web_k, lbl_web_v, lbl_rdp_k, lbl_rdp_v, btn_enable_rdp,
                lbl_net_k, lbl_net_v, lbl_sess_k, lbl_sess_v,
                lbl_conn_title, lbl_conn_hint, lbl_lan_k, edt_lan, btn_copy_lan,
                lbl_ts_k, edt_ts, btn_copy_ts, lbl_pub_k, edt_pub, btn_copy_pub,
                lbl_rdpaddr_k, edt_rdpaddr, btn_export_rdp, lbl_login,
                lbl_gen_title, lbl_device_k, edt_device, lbl_port_k, edt_port, chk_autostart, chk_antisleep, chk_service_launch, chk_admin, chk_uac, lbl_start_k, lbl_power_k, lbl_adm_k, lbl_admin_hint,
                lbl_acc_title, lbl_mode_k, cmb_mode, lbl_mode_hint,
                lbl_cf_k, btn_cf_login, lbl_token_k, edt_token, btn_tunnel_start, btn_tunnel_stop, lbl_token_help,
                lbl_domain_k, edt_domain, lbl_rdphost_k, edt_rdphost, btn_save,
                lbl_add_title, lbl_add_hint, lbl_nu_k, edt_nu, lbl_np_k, edt_np, lbl_role_k, cmb_role, lv_users, lbl_urole_k, cmb_urole, btn_urole_save, btn_utoggle, btn_udelete, btn_add_user,
                lbl_pw_title, lbl_pw_hint, lbl_pw1_k, edt_pw1, lbl_pw2_k, edt_pw2, btn_change_pw,
                lbl_users_note,
                lbl_chat_title, lbl_call_status, btn_call, btn_call_accept, btn_call_reject, btn_call_end,
                edt_chat_log, edt_chat_in, btn_chat_send, lbl_chat_note,
            };

            RDP_OK.store(diag.rdp_port_open, Ordering::Relaxed);
            let _ = CTX.set(AppContext {
                state,
                rt,
                cached_diag: Mutex::new(diag),
                ui,
                reg: b.reg,
                cards: Mutex::new(Vec::new()),
                value_colors: Mutex::new(Vec::new()),
                font_btn: f_btn as isize,
                icon_small: icon_small as isize,
            });

            apply_theme(hwnd, DARK_ON.load(Ordering::Relaxed));
            add_tray_icon(hwnd);
            start_hub_listener(hwnd);
            update_call_status();
            update_footer();
            let force_start = std::env::args().any(|a| a == "--start-service");
            if cfg.start_service_on_launch || force_start {
                if let Err(e) = start_service(hwnd) {
                    msg_box_icon(hwnd, "Remote Gagal Dimulai", &e, MB_ICONERROR);
                }
            }
            refresh_status(hwnd, true);
            on_service_changed(hwnd);
            apply_visibility();
            layout_controls(hwnd);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetTimer(hwnd, TIMER_REFRESH, 4000, None);
            // Cek update 5 detik setelah dibuka, lalu tiap 6 jam
            SetTimer(hwnd, TIMER_UPDATE_FIRST, 5000, None);
            SetTimer(hwnd, TIMER_UPDATE, UPDATE_INTERVAL_MS, None);
            // Pertama kali membuka versi baru -> tampilkan "Yang baru" (bukan saat instalasi pertama)
            if cfg.last_version != CURRENT_VERSION {
                if just_updated || !cfg.last_version.is_empty() {
                    SetTimer(hwnd, TIMER_WHATS_NEW, 1200, None);
                }
                if let Some(ctx) = CTX.get() {
                    let mut c = ctx.state.get_config();
                    c.last_version = CURRENT_VERSION.to_string();
                    let _ = ctx.state.update_config(c);
                }
            }

            let mut msg: MSG = std::mem::zeroed();
            if let (Some(ctx), Ok(mut v)) = (CTX.get(), DANGER_BTNS.lock()) {
                v.push(ctx.ui.btn_udelete);
                if let Ok(mut sec) = SECONDARY_BTNS.lock() {
                    sec.retain(|h| *h != ctx.ui.btn_udelete);
                }
            }
            install_input_hooks();
            if let Some(ctx) = CTX.get() {
                SetWindowSubclass(ctx.ui.lv_users as HWND, Some(lv_subclass), 1, 0);
            }
            refresh_user_list(None);
            theme_user_list(DARK_ON.load(Ordering::Relaxed));
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                // IsDialogMessage = pindah antar kolom pakai tombol Tab
                if IsDialogMessageW(hwnd, &msg) != 0 {
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Log ke file `<data>\logs\desktop-remote.log` (aplikasi GUI tidak punya console).
/// File diganti baru jika sudah > 5 MB.
fn init_logging() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=warn,hyper=warn"));
    let dir = desktop_remote_core::config::AppConfig::data_dir().join("logs");
    let path = dir.join("desktop-remote.log");
    let file = std::fs::create_dir_all(&dir).ok().and_then(|_| {
        let too_big = std::fs::metadata(&path).map(|m| m.len() > 5_000_000).unwrap_or(false);
        std::fs::OpenOptions::new()
            .create(true)
            .append(!too_big)
            .write(true)
            .truncate(too_big)
            .open(&path)
            .ok()
    });
    match file {
        Some(f) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .init(),
        None => tracing_subscriber::fmt().with_env_filter(filter).init(),
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    let just_updated = std::env::args().any(|a| a == "--updated");

    #[cfg(target_os = "windows")]
    {
        // Jika terjadi panic, tampilkan dialog error agar tidak keluar diam-diam
        std::panic::set_hook(Box::new(|info| {
            win_gui::show_error_box(&format!("{APP_NAME} — Error"), &format!("{info}"));
        }));

        if just_updated || std::env::args().any(|a| a == "--elevated") {
            // Dibuka ulang oleh versi lama setelah update: tunggu versi lama tertutup
            win_gui::wait_for_previous_instance_exit();
        } else if win_gui::focus_existing_instance() {
            // Aplikasi sudah berjalan (tersembunyi di System Tray) -> tampilkan ke depan
            return;
        }
        update::cleanup_old_exe();
    }

    init_logging();

    let state = match CoreState::init() {
        Ok(s) => s,
        Err(e) => {
            #[cfg(target_os = "windows")]
            win_gui::show_error_box(
                &format!("{APP_NAME} — Gagal Memulai"),
                &format!("Gagal membuka pengaturan/database:\n{e:#}"),
            );
            #[cfg(not(target_os = "windows"))]
            eprintln!("Gagal memulai: {e:#}");
            return;
        }
    };

    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            #[cfg(target_os = "windows")]
            win_gui::show_error_box(&format!("{APP_NAME} — Error"), &format!("{e}"));
            #[cfg(not(target_os = "windows"))]
            eprintln!("Runtime error: {e}");
            return;
        }
    };

    // "Jalankan sebagai Administrator": buka ulang dengan hak Administrator (UAC sekali)
    #[cfg(target_os = "windows")]
    if state.get_config().run_as_admin
        && !desktop_remote_core::platform::is_elevated()
        && !std::env::args().any(|a| a == "--elevated")
    {
        let extra = if just_updated { "--updated" } else { "" };
        if win_gui::launch_elevated(extra) {
            return;
        }
    }

    // Di Windows, server remote dinyalakan/dimatikan lewat tombol "Mulai/Hentikan Remote"
    #[cfg(target_os = "windows")]
    {
        win_gui::run_native_window(state, rt.handle().clone(), just_updated);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let bind_addr = state.get_config().bind_addr.clone();
        rt.block_on(async move {
            tokio::select! {
                res = desktop_remote_server::serve(state, &bind_addr) => {
                    if let Err(e) = res {
                        eprintln!("Server error: {e}");
                    }
                }
                _ = tokio::signal::ctrl_c() => {}
            }
        });
    }
}
