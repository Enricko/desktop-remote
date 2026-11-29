#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use lufria_core::CoreState;
use std::sync::Arc;
use tracing_subscriber::EnvFilter;

#[cfg(target_os = "windows")]
mod win_gui {
    use lufria_core::{
        config::NetworkMode,
        platform::{self, HostDiagnostics},
        preview, CoreState,
    };
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex, OnceLock};
    use tokio::runtime::Handle;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, CreateSolidBrush, GetStockObject, InvalidateRect, SetBkMode, SetTextColor,
        COLOR_WINDOW, DEFAULT_CHARSET, DEFAULT_GUI_FONT, DEFAULT_PITCH, FW_BOLD, FW_NORMAL,
        FW_SEMIBOLD, HBRUSH, HDC, OUT_DEFAULT_PRECIS, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
        NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW,
        GetWindowTextLengthW, GetWindowTextW, LoadCursorW, LoadIconW, MessageBoxW, MoveWindow,
        PostQuitMessage, RegisterClassW, SendMessageW, SetForegroundWindow, SetTimer,
        SetWindowTextW, ShowWindow, TrackPopupMenu, TranslateMessage, BM_GETCHECK, BM_SETCHECK,
        BS_AUTOCHECKBOX, BS_GROUPBOX, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL,
        CBS_DROPDOWNLIST, CW_USEDEFAULT, ES_AUTOHSCROLL, ES_MULTILINE, ES_PASSWORD, ES_READONLY,
        IDC_ARROW, IDI_APPLICATION, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_SEPARATOR,
        MF_STRING, MINMAXINFO, MSG, SW_HIDE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        WM_APP, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DESTROY,
        WM_GETMINMAXINFO, WM_LBUTTONDBLCLK, WM_RBUTTONUP, WM_SETFONT, WM_SIZE, WM_TIMER,
        WNDCLASSW, WS_BORDER, WS_CHILD, WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
        WS_VISIBLE, WS_VSCROLL,
    };

    const WINDOW_CLASS: &str = "LufriaRemoteHostWindow";
    const WM_TRAYICON: u32 = WM_APP + 1;
    const TIMER_REFRESH: usize = 1;

    const MIN_W: i32 = 760;
    const MIN_H: i32 = 660;

    // Control IDs
    const ID_BTN_OPEN_WEB: usize = 1001;
    const ID_BTN_SAVE: usize = 1002;
    const ID_BTN_START_TUNNEL: usize = 1003;
    const ID_BTN_STOP_TUNNEL: usize = 1004;
    const ID_BTN_ENABLE_RDP: usize = 1005;
    const ID_BTN_EXPORT_RDP: usize = 1006;
    const ID_BTN_MINIMIZE_TRAY: usize = 1007;
    const ID_BTN_ADD_USER: usize = 1008;
    const ID_BTN_REFRESH_NET: usize = 1009;

    const ID_TRAY_SHOW: usize = 2001;
    const ID_TRAY_WEB: usize = 2002;
    const ID_TRAY_QUIT: usize = 2003;

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
    }

    const CLR_BG: u32 = rgb(244, 246, 250);
    const CLR_TEXT: u32 = rgb(15, 23, 42);
    const CLR_MUTED: u32 = rgb(71, 85, 105);

    struct AppContext {
        state: Arc<CoreState>,
        rt: Handle,
        cached_diag: Mutex<HostDiagnostics>,
        bg_brush: isize,
        // Header
        lbl_title: isize,
        lbl_sub: isize,
        btn_open_web: isize,
        // Group 1: Status & Preview Akses
        grp_access: isize,
        lbl_status: isize,
        edt_preview: isize,
        lbl_sessions: isize,
        btn_refresh_net: isize,
        // Group 2: Setup Jaringan & Startup
        grp_setup: isize,
        lbl_device: isize,
        edt_device: isize,
        lbl_mode: isize,
        cmb_mode: isize,
        lbl_domain: isize,
        edt_domain: isize,
        lbl_rdp_host: isize,
        edt_rdp_host: isize,
        lbl_cf_token: isize,
        edt_cf_token: isize,
        chk_autostart: isize,
        chk_antisleep: isize,
        btn_save: isize,
        btn_start_tunnel: isize,
        btn_stop_tunnel: isize,
        btn_enable_rdp: isize,
        // Group 3: Quick Add User
        grp_users: isize,
        lbl_new_user: isize,
        edt_new_user: isize,
        lbl_new_pass: isize,
        edt_new_pass: isize,
        btn_add_user: isize,
        // Footer
        btn_export_rdp: isize,
        btn_minimize_tray: isize,
        lbl_tips: isize,
    }

    static CTX: OnceLock<AppContext> = OnceLock::new();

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

    /// Jika aplikasi sudah berjalan (misal sedang di System Tray), munculkan jendelanya & return true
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

    fn get_text(hwnd: HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..len as usize])
        }
    }

    fn set_text(hwnd: HWND, text: &str) {
        let w = wide(text);
        unsafe {
            SetWindowTextW(hwnd, w.as_ptr());
        }
    }

    fn mv(hwnd: isize, x: i32, y: i32, w: i32, h: i32) {
        unsafe {
            MoveWindow(hwnd as HWND, x, y, w.max(10), h.max(10), 1);
        }
    }

    fn msg_box(hwnd: HWND, title: &str, body: &str) {
        let t = wide(title);
        let b = wide(body);
        unsafe {
            MessageBoxW(hwnd, b.as_ptr(), t.as_ptr(), MB_OK | MB_ICONINFORMATION);
        }
    }

    fn open_url(url: &str) {
        let op = wide("open");
        let target = wide(url);
        unsafe {
            ShellExecuteW(
                null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                null(),
                null(),
                SW_SHOW,
            );
        }
    }

    fn create_ctrl(
        ex_style: u32,
        class: &str,
        text: &str,
        style: u32,
        parent: HWND,
        id: usize,
        font: *mut core::ffi::c_void,
    ) -> HWND {
        let cls = wide(class);
        let txt = wide(text);
        unsafe {
            let hwnd = CreateWindowExW(
                ex_style,
                cls.as_ptr(),
                txt.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                0,
                0,
                100,
                24,
                parent,
                id as _,
                GetModuleHandleW(null()),
                null(),
            );
            SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
            hwnd
        }
    }

    fn layout_controls(hwnd: HWND) {
        let Some(ctx) = CTX.get() else { return };
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetClientRect(hwnd, &mut rc);
        }
        let cw = (rc.right - rc.left).max(MIN_W - 20);
        let ch = (rc.bottom - rc.top).max(MIN_H - 40);

        let pad = 16;
        let full_w = cw - pad * 2;
        let inner_x = pad + 14;
        let inner_w = full_w - 28;

        // 1. Header
        let btn_web_w = 185;
        mv(ctx.lbl_title, pad, 12, full_w - btn_web_w - 12, 24);
        mv(ctx.lbl_sub, pad, 36, full_w - btn_web_w - 12, 18);
        mv(ctx.btn_open_web, pad + full_w - btn_web_w, 14, btn_web_w, 34);

        // 2. Group 1: Status & Preview Akses
        let extra_h = (ch - 640).max(0);
        let g1_y = 62;
        let preview_h = 122 + (extra_h / 2).min(120);
        let g1_h = 26 + 22 + 8 + preview_h + 8 + 26 + 14;
        mv(ctx.grp_access, pad, g1_y, full_w, g1_h);

        let ref_w = 125;
        mv(ctx.lbl_status, inner_x, g1_y + 24, inner_w - ref_w - 10, 20);
        mv(ctx.btn_refresh_net, inner_x + inner_w - ref_w, g1_y + 20, ref_w, 26);
        mv(ctx.edt_preview, inner_x, g1_y + 52, inner_w, preview_h);
        mv(ctx.lbl_sessions, inner_x, g1_y + 52 + preview_h + 8, inner_w, 22);

        // 3. Group 2: Setup Jaringan, Cloudflare & Startup
        let g2_y = g1_y + g1_h + 12;
        let g2_h = 258;
        mv(ctx.grp_setup, pad, g2_y, full_w, g2_h);

        let lbl_w = 175;
        let fld_x = inner_x + lbl_w + 10;
        let fld_w = inner_w - lbl_w - 10;

        let mut ry = g2_y + 26;
        mv(ctx.lbl_device, inner_x, ry + 4, lbl_w, 20);
        mv(ctx.edt_device, fld_x, ry, fld_w, 26);

        ry += 34;
        mv(ctx.lbl_mode, inner_x, ry + 4, lbl_w, 20);
        mv(ctx.cmb_mode, fld_x, ry, fld_w, 130);

        ry += 34;
        mv(ctx.lbl_domain, inner_x, ry + 4, lbl_w, 20);
        mv(ctx.edt_domain, fld_x, ry, fld_w, 26);

        ry += 34;
        mv(ctx.lbl_rdp_host, inner_x, ry + 4, lbl_w, 20);
        mv(ctx.edt_rdp_host, fld_x, ry, fld_w, 26);

        ry += 34;
        mv(ctx.lbl_cf_token, inner_x, ry + 4, lbl_w, 20);
        mv(ctx.edt_cf_token, fld_x, ry, fld_w, 26);

        ry += 34;
        let half_chk = (fld_w - 10) / 2;
        mv(ctx.chk_autostart, fld_x, ry, half_chk, 24);
        mv(ctx.chk_antisleep, fld_x + half_chk + 10, ry, fld_w - half_chk - 10, 24);

        ry += 32;
        let gap = 10;
        let bw = (inner_w - gap * 3) / 4;
        mv(ctx.btn_save, inner_x, ry, bw, 32);
        mv(ctx.btn_start_tunnel, inner_x + (bw + gap), ry, bw, 32);
        mv(ctx.btn_stop_tunnel, inner_x + (bw + gap) * 2, ry, bw, 32);
        mv(ctx.btn_enable_rdp, inner_x + (bw + gap) * 3, ry, inner_w - (bw + gap) * 3, 32);

        // 4. Group 3: Quick Add User
        let g3_y = g2_y + g2_h + 12;
        let g3_h = 68;
        mv(ctx.grp_users, pad, g3_y, full_w, g3_h);

        let uy = g3_y + 26;
        let add_btn_w = 135;
        let avail_u = inner_w - add_btn_w - 12;
        let col_w = (avail_u - 14) / 2;
        let u_lbl_w = 72;
        mv(ctx.lbl_new_user, inner_x, uy + 4, u_lbl_w, 20);
        mv(ctx.edt_new_user, inner_x + u_lbl_w + 4, uy, col_w - u_lbl_w - 4, 26);

        let p_x = inner_x + col_w + 14;
        mv(ctx.lbl_new_pass, p_x, uy + 4, u_lbl_w, 20);
        mv(ctx.edt_new_pass, p_x + u_lbl_w + 4, uy, col_w - u_lbl_w - 4, 26);
        mv(ctx.btn_add_user, inner_x + inner_w - add_btn_w, uy - 1, add_btn_w, 28);

        // 5. Footer
        let fy = g3_y + g3_h + 12;
        let rdp_btn_w = 175;
        let tray_btn_w = 290;
        mv(ctx.btn_export_rdp, pad, fy, rdp_btn_w, 32);
        mv(ctx.btn_minimize_tray, pad + full_w - tray_btn_w, fy, tray_btn_w, 32);
        mv(ctx.lbl_tips, pad, fy + 40, full_w, 20);

        unsafe {
            InvalidateRect(hwnd, null(), 1);
        }
    }

    fn refresh_status(rescan_network: bool) {
        let Some(ctx) = CTX.get() else { return };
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

        let tunnel = ctx.rt.block_on(ctx.state.tunnel.status());
        let sessions = ctx.state.db.list_active_sessions().unwrap_or_default();
        let prev = preview::build_access_preview(&cfg, &diag);

        let status_txt = format!(
            "Host: AKTIF (:8787)   |   Windows RDP (:{}): {}   |   Cloudflare Tunnel: {}",
            cfg.rdp_port,
            if diag.rdp_port_open { "AKTIF" } else { "BELUM AKTIF" },
            if tunnel.running { "TERHUBUNG" } else { "BERHENTI" }
        );
        set_text(ctx.lbl_status as HWND, &status_txt);

        let lan_list = if diag.lan_ips.is_empty() {
            diag.local_ip.clone()
        } else {
            diag.lan_ips.join(", ")
        };

        let ts_line = match (&prev.tailscale_web_url, &prev.tailscale_rdp_address) {
            (Some(w), Some(r)) => {
                format!("• Tailscale VPN (Akses Aman dari Luar) : Web {w}  |  RDP {r}")
            }
            _ => "• Tailscale VPN (Akses Aman dari Luar) : Belum terdeteksi (install & login Tailscale untuk dapat IP 100.x.y.z)".to_string(),
        };

        let preview_txt = format!(
            "• Jaringan LAN Sama (WiFi/Kabel)       : Web {lan_web}  |  RDP {lan_rdp}  (IP: {lan_list})\r\n\
             {ts_line}\r\n\
             • Domain / Cloudflare Publik           : {pub_url}\r\n\
             • Login Web Portal Awal                : admin / admin123  (Status Tunnel: {tmsg})",
            lan_web = prev.lan_web_url,
            lan_rdp = prev.lan_rdp_address,
            pub_url = cfg.web_base_url(),
            tmsg = tunnel.message
        );
        set_text(ctx.edt_preview as HWND, &preview_txt);

        let who = if sessions.is_empty() {
            "Perangkat terhubung saat ini: belum ada (semua login & akses tercatat otomatis di Audit Log)."
                .to_string()
        } else {
            let names: Vec<String> = sessions
                .iter()
                .take(4)
                .map(|s| format!("{} ({})", s.username, s.ip_address))
                .collect();
            format!(
                "Sedang terhubung ({} perangkat): {}",
                sessions.len(),
                names.join(", ")
            )
        };
        set_text(ctx.lbl_sessions as HWND, &who);
    }

    fn save_from_ui(hwnd: HWND, show_popup: bool) {
        let Some(ctx) = CTX.get() else { return };
        let mut cfg = ctx.state.get_config();
        cfg.device_name = get_text(ctx.edt_device as HWND).trim().to_string();
        cfg.public_domain = get_text(ctx.edt_domain as HWND).trim().to_string();
        cfg.rdp_host_hint = get_text(ctx.edt_rdp_host as HWND).trim().to_string();
        cfg.cloudflare_token = get_text(ctx.edt_cf_token as HWND).trim().to_string();

        let mode_idx = unsafe { SendMessageW(ctx.cmb_mode as HWND, CB_GETCURSEL, 0, 0) };
        cfg.network_mode = match mode_idx {
            1 => NetworkMode::PublicDomain,
            2 => NetworkMode::PrivateVpn,
            _ => NetworkMode::CloudflareTunnel,
        };

        cfg.auto_start =
            unsafe { SendMessageW(ctx.chk_autostart as HWND, BM_GETCHECK, 0, 0) } == 1;
        cfg.prevent_sleep =
            unsafe { SendMessageW(ctx.chk_antisleep as HWND, BM_GETCHECK, 0, 0) } == 1;

        match ctx.state.update_config(cfg.clone()) {
            Ok(()) => {
                let startup = platform::apply_windows_autostart(cfg.auto_start)
                    .unwrap_or_else(|e| e.to_string());
                let _ = ctx.state.db.add_audit(
                    "desktop-host",
                    "config_saved",
                    "127.0.0.1",
                    &format!("Domain={}, Mode={:?}", cfg.public_domain, cfg.network_mode),
                );
                refresh_status(true);
                if show_popup {
                    msg_box(
                        hwnd,
                        "Berhasil Disimpan",
                        &format!("Konfigurasi tersimpan.\n{startup}"),
                    );
                }
            }
            Err(e) => msg_box(hwnd, "Error", &format!("Gagal menyimpan konfigurasi: {e}")),
        }
    }

    fn add_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        let tip = wide("Lufria Remote Host — Aktif (Klik 2x untuk buka)");
        for (i, ch) in tip.iter().take(nid.szTip.len() - 1).enumerate() {
            nid.szTip[i] = *ch;
        }
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    fn remove_tray_icon(hwnd: HWND) {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_GETMINMAXINFO => {
                let mmi = lparam as *mut MINMAXINFO;
                if !mmi.is_null() {
                    unsafe {
                        (*mmi).ptMinTrackSize.x = MIN_W;
                        (*mmi).ptMinTrackSize.y = MIN_H;
                    }
                }
                0
            }
            WM_SIZE => {
                layout_controls(hwnd);
                0
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                if let Some(ctx) = CTX.get() {
                    let hdc = wparam as HDC;
                    let ctrl = lparam as isize;
                    unsafe {
                        if ctrl == ctx.edt_preview {
                            return DefWindowProcW(hwnd, msg, wparam, lparam);
                        }
                        SetBkMode(hdc, TRANSPARENT as i32);
                        if ctrl == ctx.lbl_sub || ctrl == ctx.lbl_tips {
                            SetTextColor(hdc, CLR_MUTED);
                        } else {
                            SetTextColor(hdc, CLR_TEXT);
                        }
                        return ctx.bg_brush as LRESULT;
                    }
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_TIMER => {
                if wparam == TIMER_REFRESH {
                    refresh_status(false);
                }
                0
            }
            WM_TRAYICON => {
                let ev = (lparam & 0xFFFF) as u32;
                if ev == WM_LBUTTONDBLCLK {
                    unsafe {
                        ShowWindow(hwnd, SW_RESTORE);
                        SetForegroundWindow(hwnd);
                    }
                } else if ev == WM_RBUTTONUP {
                    unsafe {
                        let menu = CreatePopupMenu();
                        let s1 = wide("Buka Lufria Remote Host");
                        let s2 = wide("Buka Web Dashboard (Browser)");
                        let s3 = wide("Keluar (Matikan Host)");
                        AppendMenuW(menu, MF_STRING, ID_TRAY_SHOW, s1.as_ptr());
                        AppendMenuW(menu, MF_STRING, ID_TRAY_WEB, s2.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, ID_TRAY_QUIT, s3.as_ptr());
                        let mut pt = std::mem::zeroed();
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                        TrackPopupMenu(
                            menu,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            null(),
                        );
                        DestroyMenu(menu);
                    }
                }
                0
            }
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                match id {
                    ID_BTN_OPEN_WEB | ID_TRAY_WEB => open_url("http://127.0.0.1:8787"),
                    ID_BTN_REFRESH_NET => refresh_status(true),
                    ID_BTN_SAVE => save_from_ui(hwnd, true),
                    ID_BTN_START_TUNNEL => {
                        if let Some(ctx) = CTX.get() {
                            save_from_ui(hwnd, false);
                            let token = ctx.state.get_config().cloudflare_token;
                            match ctx.rt.block_on(ctx.state.tunnel.start_cloudflare(&token)) {
                                Ok(st) => {
                                    refresh_status(false);
                                    msg_box(hwnd, "Cloudflare Tunnel", &st.message);
                                }
                                Err(e) => msg_box(hwnd, "Gagal Start Tunnel", &format!("{e}")),
                            }
                        }
                    }
                    ID_BTN_STOP_TUNNEL => {
                        if let Some(ctx) = CTX.get() {
                            let _ = ctx.rt.block_on(ctx.state.tunnel.stop());
                            refresh_status(false);
                            msg_box(hwnd, "Cloudflare Tunnel", "Tunnel dihentikan.");
                        }
                    }
                    ID_BTN_ENABLE_RDP => match platform::enable_windows_rdp() {
                        Ok(m) => {
                            refresh_status(true);
                            msg_box(hwnd, "Windows RDP", &m);
                        }
                        Err(e) => msg_box(hwnd, "Windows RDP", &format!("{e}")),
                    },
                    ID_BTN_EXPORT_RDP => {
                        if let Some(ctx) = CTX.get() {
                            let cfg = ctx.state.get_config();
                            let diag = platform::collect_diagnostics(cfg.rdp_port);
                            let rdp_txt = preview::generate_rdp_file(&cfg, &diag, "admin");
                            let out_path = std::env::current_exe()
                                .ok()
                                .and_then(|p| p.parent().map(|d| d.join("LufriaRemote.rdp")))
                                .unwrap_or_else(|| ctx.state.data_dir.join("LufriaRemote.rdp"));
                            match std::fs::write(&out_path, rdp_txt) {
                                Ok(()) => msg_box(
                                    hwnd,
                                    "File .rdp Dibuat",
                                    &format!("File RDP disimpan di:\n{}", out_path.display()),
                                ),
                                Err(e) => msg_box(hwnd, "Error", &format!("Gagal menulis .rdp: {e}")),
                            }
                        }
                    }
                    ID_BTN_ADD_USER => {
                        if let Some(ctx) = CTX.get() {
                            let u = get_text(ctx.edt_new_user as HWND);
                            let p = get_text(ctx.edt_new_pass as HWND);
                            match ctx.state.db.create_user(&u, &u, &p, "user") {
                                Ok(()) => {
                                    set_text(ctx.edt_new_user as HWND, "");
                                    set_text(ctx.edt_new_pass as HWND, "");
                                    msg_box(
                                        hwnd,
                                        "User Dibuat",
                                        &format!(
                                            "User '{}' berhasil ditambahkan dan bisa login lewat Web Portal.",
                                            u.trim()
                                        ),
                                    );
                                }
                                Err(e) => msg_box(hwnd, "Gagal Tambah User", &format!("{e}")),
                            }
                        }
                    }
                    ID_BTN_MINIMIZE_TRAY => unsafe {
                        ShowWindow(hwnd, SW_HIDE);
                    },
                    ID_TRAY_SHOW => unsafe {
                        ShowWindow(hwnd, SW_RESTORE);
                        SetForegroundWindow(hwnd);
                    },
                    ID_TRAY_QUIT => {
                        if let Some(ctx) = CTX.get() {
                            let _ = ctx.rt.block_on(ctx.state.tunnel.stop());
                        }
                        remove_tray_icon(hwnd);
                        unsafe {
                            DestroyWindow(hwnd);
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                unsafe {
                    ShowWindow(hwnd, SW_HIDE);
                }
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

    pub fn run_native_window(state: Arc<CoreState>, rt: Handle) {
        let cfg = state.get_config();
        let diag = platform::collect_diagnostics(cfg.rdp_port);
        let class_name = wide(WINDOW_CLASS);
        let title = wide("Lufria Remote Host — Control Center (100% Rust)");

        unsafe {
            let bg_brush: HBRUSH = CreateSolidBrush(CLR_BG);
            let hinst = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: if bg_brush.is_null() {
                    (COLOR_WINDOW + 1) as _
                } else {
                    bg_brush
                },
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                840,
                695,
                null_mut(),
                null_mut(),
                hinst,
                null(),
            );
            if hwnd.is_null() {
                show_error_box(
                    "Lufria Remote Host",
                    "Gagal membuat jendela Windows utama (CreateWindowExW returned null).",
                );
                return;
            }

            let font_name = wide("Segoe UI");
            let font_title = CreateFontW(
                -19, 0, 0, 0, FW_BOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32, 0, 0, DEFAULT_PITCH as u32, font_name.as_ptr(),
            );
            let font_semi = CreateFontW(
                -14, 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32, 0, 0, DEFAULT_PITCH as u32, font_name.as_ptr(),
            );
            let font_reg = CreateFontW(
                -14, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32, 0, 0, DEFAULT_PITCH as u32, font_name.as_ptr(),
            );
            let font_mono_name = wide("Consolas");
            let font_mono = CreateFontW(
                -13, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0, DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32, 0, 0, DEFAULT_PITCH as u32, font_mono_name.as_ptr(),
            );

            let f_reg = if font_reg.is_null() { GetStockObject(DEFAULT_GUI_FONT) } else { font_reg };
            let f_semi = if font_semi.is_null() { f_reg } else { font_semi };
            let f_title = if font_title.is_null() { f_semi } else { font_title };
            let f_mono = if font_mono.is_null() { f_reg } else { font_mono };

            let lbl_title = create_ctrl(0, "STATIC", "Lufria Remote Host", 0, hwnd, 0, f_title);
            let lbl_sub = create_ctrl(
                0,
                "STATIC",
                "Remote PC Windows lewat Web Browser & RDP Native (Single .exe — 100% Rust)",
                0,
                hwnd,
                0,
                f_reg,
            );
            let btn_open_web = create_ctrl(
                0,
                "BUTTON",
                "Buka Web Dashboard",
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                hwnd,
                ID_BTN_OPEN_WEB,
                f_semi,
            );

            let grp_access = create_ctrl(
                0,
                "BUTTON",
                " Status Host & Alamat Akses (IP Private LAN, Tailscale VPN, Domain) ",
                BS_GROUPBOX as u32,
                hwnd,
                0,
                f_semi,
            );
            let lbl_status = create_ctrl(0, "STATIC", "Memuat status...", 0, hwnd, 0, f_semi);
            let btn_refresh_net = create_ctrl(
                0,
                "BUTTON",
                "Refresh IP",
                BS_PUSHBUTTON as u32 | WS_TABSTOP,
                hwnd,
                ID_BTN_REFRESH_NET,
                f_reg,
            );
            let edt_preview = create_ctrl(
                WS_EX_CLIENTEDGE,
                "EDIT",
                "Memuat alamat akses...",
                ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOHSCROLL as u32 | WS_VSCROLL | WS_BORDER,
                hwnd,
                0,
                f_mono,
            );
            let lbl_sessions = create_ctrl(0, "STATIC", "Memeriksa sesi aktif...", 0, hwnd, 0, f_reg);

            let grp_setup = create_ctrl(
                0,
                "BUTTON",
                " Konfigurasi Jaringan, Cloudflare Tunnel & Startup ",
                BS_GROUPBOX as u32,
                hwnd,
                0,
                f_semi,
            );
            let lbl_device = create_ctrl(0, "STATIC", "Nama Perangkat Host:", 0, hwnd, 0, f_reg);
            let edt_device = create_ctrl(
                WS_EX_CLIENTEDGE,
                "EDIT",
                &cfg.device_name,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
                hwnd,
                0,
                f_reg,
            );

            let lbl_mode = create_ctrl(0, "STATIC", "Mode Jaringan Utama:", 0, hwnd, 0, f_reg);
            let cmb_mode = create_ctrl(
                0,
                "COMBOBOX",
                "",
                WS_TABSTOP | CBS_DROPDOWNLIST as u32,
                hwnd,
                0,
                f_reg,
            );
            for opt in [
                "Cloudflare Tunnel (HTTPS otomatis, tanpa buka port)",
                "Domain / IP Public (Reverse Proxy + TLS)",
                "IP Private (Jaringan LAN Sama / Tailscale VPN)",
            ] {
                let w = wide(opt);
                SendMessageW(cmb_mode, CB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
            let sel = match cfg.network_mode {
                NetworkMode::CloudflareTunnel => 0,
                NetworkMode::PublicDomain => 1,
                NetworkMode::PrivateVpn => 2,
            };
            SendMessageW(cmb_mode, CB_SETCURSEL, sel, 0);

            let lbl_domain = create_ctrl(0, "STATIC", "Domain Publik Web:", 0, hwnd, 0, f_reg);
            let edt_domain = create_ctrl(
                WS_EX_CLIENTEDGE,
                "EDIT",
                &cfg.public_domain,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
                hwnd,
                0,
                f_reg,
            );

            let initial_rdp_hint =
                if cfg.rdp_host_hint.trim().is_empty() || cfg.rdp_host_hint == "100.64.0.10" {
                    diag.tailscale_ip
                        .clone()
                        .unwrap_or_else(|| diag.local_ip.clone())
                } else {
                    cfg.rdp_host_hint.clone()
                };
            let lbl_rdp_host = create_ctrl(0, "STATIC", "IP / Host RDP Native:", 0, hwnd, 0, f_reg);
            let edt_rdp_host = create_ctrl(
                WS_EX_CLIENTEDGE,
                "EDIT",
                &initial_rdp_hint,
                WS_TABSTOP | ES_AUTOHSCROLL as u32,
                hwnd,
                0,
                f_reg,
            );

            let lbl_cf_token = create_ctrl(0, "STATIC", "Cloudflare Tunnel Token:", 0, hwnd, 0, f_reg);
            let edt_cf_token = create_ctrl(
                WS_EX_CLIENTEDGE,
                "EDIT",
                &cfg.cloudflare_token,
                WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
                hwnd,
                0,
                f_reg,
            );

            let chk_autostart = create_ctrl(
                0,
                "BUTTON",
                "Jalankan saat Windows Startup",
                BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                hwnd,
                0,
                f_reg,
            );
            SendMessageW(chk_autostart, BM_SETCHECK, if cfg.auto_start { 1 } else { 0 }, 0);

            let chk_antisleep = create_ctrl(
                0,
                "BUTTON",
                "Anti-Sleep (Jaga PC tetap menyala)",
                BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                hwnd,
                0,
                f_reg,
            );
            SendMessageW(chk_antisleep, BM_SETCHECK, if cfg.prevent_sleep { 1 } else { 0 }, 0);

            let btn_save = create_ctrl(0, "BUTTON", "Simpan Konfigurasi", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_SAVE, f_semi);
            let btn_start_tunnel = create_ctrl(0, "BUTTON", "Start Cloudflare Tunnel", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_START_TUNNEL, f_semi);
            let btn_stop_tunnel = create_ctrl(0, "BUTTON", "Stop Tunnel", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_STOP_TUNNEL, f_reg);
            let btn_enable_rdp = create_ctrl(0, "BUTTON", "Aktifkan Windows RDP", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_ENABLE_RDP, f_reg);

            let grp_users = create_ctrl(
                0,
                "BUTTON",
                " Tambah User Remote Cepat (Agar Terlacak Siapa Saja yang Pakai) ",
                BS_GROUPBOX as u32,
                hwnd,
                0,
                f_semi,
            );
            let lbl_new_user = create_ctrl(0, "STATIC", "Username:", 0, hwnd, 0, f_reg);
            let edt_new_user = create_ctrl(WS_EX_CLIENTEDGE, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, hwnd, 0, f_reg);
            let lbl_new_pass = create_ctrl(0, "STATIC", "Password:", 0, hwnd, 0, f_reg);
            let edt_new_pass = create_ctrl(WS_EX_CLIENTEDGE, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32, hwnd, 0, f_reg);
            let btn_add_user = create_ctrl(0, "BUTTON", "+ Tambah User", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_ADD_USER, f_semi);

            let btn_export_rdp = create_ctrl(0, "BUTTON", "Simpan File .rdp", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_EXPORT_RDP, f_reg);
            let btn_minimize_tray = create_ctrl(0, "BUTTON", "Sembunyikan ke System Tray (Tetap Aktif)", BS_PUSHBUTTON as u32 | WS_TABSTOP, hwnd, ID_BTN_MINIMIZE_TRAY, f_reg);
            let lbl_tips = create_ctrl(
                0,
                "STATIC",
                "Tips: Klik 'Buka Web Dashboard' untuk QR Code, Audit Log lengkap, Kick sesi aktif, dan Web Remote dari browser.",
                0,
                hwnd,
                0,
                f_reg,
            );

            let _ = CTX.set(AppContext {
                state,
                rt,
                cached_diag: Mutex::new(diag),
                bg_brush: bg_brush as isize,
                lbl_title: lbl_title as isize,
                lbl_sub: lbl_sub as isize,
                btn_open_web: btn_open_web as isize,
                grp_access: grp_access as isize,
                lbl_status: lbl_status as isize,
                edt_preview: edt_preview as isize,
                lbl_sessions: lbl_sessions as isize,
                btn_refresh_net: btn_refresh_net as isize,
                grp_setup: grp_setup as isize,
                lbl_device: lbl_device as isize,
                edt_device: edt_device as isize,
                lbl_mode: lbl_mode as isize,
                cmb_mode: cmb_mode as isize,
                lbl_domain: lbl_domain as isize,
                edt_domain: edt_domain as isize,
                lbl_rdp_host: lbl_rdp_host as isize,
                edt_rdp_host: edt_rdp_host as isize,
                lbl_cf_token: lbl_cf_token as isize,
                edt_cf_token: edt_cf_token as isize,
                chk_autostart: chk_autostart as isize,
                chk_antisleep: chk_antisleep as isize,
                btn_save: btn_save as isize,
                btn_start_tunnel: btn_start_tunnel as isize,
                btn_stop_tunnel: btn_stop_tunnel as isize,
                btn_enable_rdp: btn_enable_rdp as isize,
                grp_users: grp_users as isize,
                lbl_new_user: lbl_new_user as isize,
                edt_new_user: edt_new_user as isize,
                lbl_new_pass: lbl_new_pass as isize,
                edt_new_pass: edt_new_pass as isize,
                btn_add_user: btn_add_user as isize,
                btn_export_rdp: btn_export_rdp as isize,
                btn_minimize_tray: btn_minimize_tray as isize,
                lbl_tips: lbl_tips as isize,
            });

            add_tray_icon(hwnd);
            layout_controls(hwnd);
            refresh_status(false);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetTimer(hwnd, TIMER_REFRESH, 4000, None);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    {
        // Jika terjadi panic, tampilkan dialog error agar tidak keluar diam-diam
        std::panic::set_hook(Box::new(|info| {
            win_gui::show_error_box("Lufria Remote Host — Error", &format!("{info}"));
        }));

        // Jika instance lama sudah jalan (tersembunyi di System Tray), langsung tampilkan ke depan!
        if win_gui::focus_existing_instance() {
            return;
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let state = match CoreState::init() {
        Ok(s) => s,
        Err(e) => {
            #[cfg(target_os = "windows")]
            win_gui::show_error_box(
                "Lufria Remote Host — Gagal Inisialisasi",
                &format!("Gagal membuka config/database:\n{e:#}"),
            );
            return;
        }
    };

    let cfg = state.get_config();
    let bind_addr = cfg.bind_addr.clone();

    let rt = match tokio::runtime::Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            #[cfg(target_os = "windows")]
            win_gui::show_error_box("Lufria Remote Host — Runtime Error", &format!("{e}"));
            return;
        }
    };
    let rt_handle = rt.handle().clone();

    let server_state = Arc::clone(&state);
    rt.spawn(async move {
        let cfg_now = server_state.get_config();
        if !cfg_now.cloudflare_token.trim().is_empty() {
            let _ = server_state
                .tunnel
                .start_cloudflare(&cfg_now.cloudflare_token)
                .await;
        }
        if let Err(e) = lufria_server::serve(server_state, &bind_addr).await {
            #[cfg(target_os = "windows")]
            win_gui::show_error_box(
                "Lufria Remote Host — Server Error",
                &format!("Port {bind_addr} gagal dibuka (mungkin versi lama masih berjalan di System Tray):\n{e}"),
            );
            #[cfg(not(target_os = "windows"))]
            eprintln!("Axum server error: {e}");
        }
    });

    #[cfg(target_os = "windows")]
    {
        win_gui::run_native_window(state, rt_handle);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = rt_handle;
        rt.block_on(async {
            let _ = tokio::signal::ctrl_c().await;
        });
    }
}
