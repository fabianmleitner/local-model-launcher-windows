//! Native Windows System Tray controller and frameless tray-popup window helpers.
//!
//! Renders a full-bleed high-contrast 32x32 folder-and-arrow tray icon (matching the
//! Local Model Launcher mark, filling ~90% of the tray icon box so it stays large and
//! legible at 16x16–32x32 DPI), spawns a Win32 message-only tray thread, and provides
//! bottom-right work-area positioning + instant Show/Hide toggling for the GPUI popup.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Toggle,
    ToggleModel,
    OpenSettings,
    Quit,
}

#[cfg(target_os = "windows")]
mod win {
    use super::TrayCommand;
    use gpui::{point, px, size, Bounds, WindowBounds};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{mpsc, Arc, Once};
    use std::thread::JoinHandle;
    use windows_sys::Win32::Foundation::{
        BOOL, FALSE, HWND, LPARAM, LRESULT, POINT, RECT, TRUE, WPARAM,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, CreateRoundRectRgn, DeleteObject, GetDC, GetDeviceCaps,
        ReleaseDC, SetWindowRgn, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, LOGPIXELSX,
        RGBQUAD,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, EnumWindows, GetClassNameW,
        GetCursorPos, GetMessageW, GetWindow, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsWindow, IsWindowVisible, PostMessageW, PostQuitMessage,
        RegisterClassExW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        SystemParametersInfoW, TrackPopupMenu, TranslateMessage, GWL_EXSTYLE, GWL_STYLE,
        GWLP_USERDATA, GW_OWNER, HICON, HWND_MESSAGE, HWND_TOPMOST, ICONINFO, MF_SEPARATOR,
        MF_STRING, MSG, SPI_GETWORKAREA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER,
        SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
        TPM_RIGHTALIGN, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_USER,
        WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME,
    };

    const EMBEDDED_ICON_PNG: &[u8] = include_bytes!("../assets/AppIconSource.png");
    const TRAY_CLASS_NAME: &str = "LocalModelLauncherTrayMsgWindow";
    const TRAY_TOOLTIP: &str = "Local Model Launcher";
    const TRAY_ICON_UID: u32 = 1;
    const WM_TRAY_CALLBACK: u32 = WM_USER + 1;
    const WM_TRAY_SHUTDOWN: u32 = WM_USER + 2;

    const MENU_ID_TOGGLE: usize = 1001;
    const MENU_ID_MODEL: usize = 1002;
    const MENU_ID_SETTINGS: usize = 1003;
    const MENU_ID_QUIT: usize = 1004;

    const POPUP_RIGHT_MARGIN_LOGICAL: f32 = 10.0;
    const POPUP_BOTTOM_MARGIN_LOGICAL: f32 = 10.0;

    static REGISTER_CLASS_ONCE: Once = Once::new();
    static TRAY_WINDOW_HWND: AtomicIsize = AtomicIsize::new(0);
    static APP_WINDOW_HWND: AtomicIsize = AtomicIsize::new(0);

    fn encode_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Decodes the brand `AppIconSource.png`, tightly crops away its outer white/transparent
    /// margin so the dark rounded tile fills 100% of the tray slot, converts any white outer
    /// corner pixels to transparent, and Lanczos3-resamples to a crisp 32x32 Win32 HICON.
    fn create_crisp_tray_hicon() -> Option<HICON> {
        let mut src = image::load_from_memory(EMBEDDED_ICON_PNG).ok()?.to_rgba8();
        let (sw, sh) = src.dimensions();

        // Find tight bounding box of the dark rounded tile (ignoring outer white/transparent border).
        let is_outer_bg = |p: &image::Rgba<u8>| -> bool {
            p[3] < 24 || (p[0] > 240 && p[1] > 240 && p[2] > 240)
        };

        let mut min_x = sw;
        let mut min_y = sh;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        for y in 0..sh {
            for x in 0..sw {
                let px = src.get_pixel(x, y);
                if !is_outer_bg(px) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        // Make outer white corner pixels transparent around the rounded tile.
        let crop_rect = if max_x > min_x && max_y > min_y {
            let cw = max_x - min_x + 1;
            let ch = max_y - min_y + 1;
            image::imageops::crop(&mut src, min_x, min_y, cw, ch).to_image()
        } else {
            src
        };

        let mut cleaned = crop_rect;
        let (cw, ch) = cleaned.dimensions();
        let corner_r = (cw.min(ch) as f32) * 0.24;
        for y in 0..ch {
            for x in 0..cw {
                let p = cleaned.get_pixel_mut(x, y);
                // Clear white outer corner pixels outside the rounded tile
                let dx = if (x as f32) < corner_r {
                    corner_r - x as f32
                } else if (x as f32) > (cw as f32 - 1.0 - corner_r) {
                    x as f32 - (cw as f32 - 1.0 - corner_r)
                } else {
                    0.0
                };
                let dy = if (y as f32) < corner_r {
                    corner_r - y as f32
                } else if (y as f32) > (ch as f32 - 1.0 - corner_r) {
                    y as f32 - (ch as f32 - 1.0 - corner_r)
                } else {
                    0.0
                };
                if dx > 0.0 && dy > 0.0 && (dx * dx + dy * dy) > corner_r * corner_r
                    && p[0] > 210 && p[1] > 210 && p[2] > 210
                {
                    p[3] = 0;
                }
            }
        }

        const W: u32 = 32;
        const H: u32 = 32;
        let resized =
            image::imageops::resize(&cleaned, W, H, image::imageops::FilterType::Lanczos3);
        let rgba = resized.as_raw();

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: W as i32,
                biHeight: -(H as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };

        unsafe {
            let mut bits: *mut c_void = null_mut();
            let hbm_color = CreateDIBSection(
                null_mut(),
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                null_mut(),
                0,
            );
            if hbm_color.is_null() || bits.is_null() {
                return None;
            }

            let dst = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (W * H * 4) as usize);
            for i in 0..(W * H) as usize {
                let o = i * 4;
                dst[o] = rgba[o + 2];     // B
                dst[o + 1] = rgba[o + 1]; // G
                dst[o + 2] = rgba[o];     // R
                dst[o + 3] = rgba[o + 3]; // A
            }

            let mask = vec![0u8; ((W * H) / 8) as usize];
            let hbm_mask = CreateBitmap(W as i32, H as i32, 1, 1, mask.as_ptr().cast());

            let icon_info = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: hbm_mask,
                hbmColor: hbm_color,
            };
            let hicon = CreateIconIndirect(&icon_info);
            DeleteObject(hbm_color.cast());
            if !hbm_mask.is_null() {
                DeleteObject(hbm_mask.cast());
            }
            if hicon.is_null() { None } else { Some(hicon) }
        }
    }

    struct TrayWindowState {
        tx: mpsc::Sender<TrayCommand>,
        model_running: Arc<AtomicBool>,
        nid: NOTIFYICONDATAW,
        icon_added: bool,
    }

    impl TrayWindowState {
        fn remove_icon(&mut self) {
            if self.icon_added {
                unsafe {
                    Shell_NotifyIconW(NIM_DELETE, &self.nid);
                }
                self.icon_added = false;
            }
            if !self.nid.hIcon.is_null() {
                unsafe {
                    DestroyIcon(self.nid.hIcon);
                }
                self.nid.hIcon = null_mut();
            }
        }
    }

    fn show_tray_context_menu(hwnd: HWND, tx: &mpsc::Sender<TrayCommand>, running: bool) {
        unsafe {
            SetForegroundWindow(hwnd);
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }

            let open_lbl = encode_wide("Show / Hide Local Model Launcher");
            let model_lbl = encode_wide(if running { "Stop Model" } else { "Start Model" });
            let settings_lbl = encode_wide("Settings…");
            let quit_lbl = encode_wide("Quit Local Model Launcher");

            AppendMenuW(menu, MF_STRING, MENU_ID_TOGGLE, open_lbl.as_ptr());
            AppendMenuW(menu, MF_STRING, MENU_ID_MODEL, model_lbl.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_ID_SETTINGS, settings_lbl.as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_ID_QUIT, quit_lbl.as_ptr());

            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);

            let cmd = TrackPopupMenu(
                menu,
                TPM_RIGHTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                pt.x,
                pt.y,
                0,
                hwnd,
                null(),
            ) as usize;

            PostMessageW(hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);

            match cmd {
                MENU_ID_TOGGLE => {
                    let _ = tx.send(TrayCommand::Toggle);
                }
                MENU_ID_MODEL => {
                    let _ = tx.send(TrayCommand::ToggleModel);
                }
                MENU_ID_SETTINGS => {
                    let _ = tx.send(TrayCommand::OpenSettings);
                }
                MENU_ID_QUIT => {
                    let _ = tx.send(TrayCommand::Quit);
                }
                _ => {}
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAY_CALLBACK => {
                let mouse_msg = (lparam & 0xFFFF) as u32;
                let state_ptr =
                    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayWindowState;
                if !state_ptr.is_null() {
                    // Copy/clone needed fields before releasing `&TrayWindowState` so a
                    // nested modal TrackPopupMenu loop can never alias `&mut` in WM_DESTROY.
                    let (tx, running) = {
                        let state = unsafe { &*state_ptr };
                        (state.tx.clone(), state.model_running.load(Ordering::SeqCst))
                    };
                    match mouse_msg {
                        WM_LBUTTONUP => {
                            let _ = tx.send(TrayCommand::Toggle);
                        }
                        WM_RBUTTONUP => {
                            show_tray_context_menu(hwnd, &tx, running);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_TRAY_SHUTDOWN | WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                let state_ptr =
                    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayWindowState;
                if !state_ptr.is_null() {
                    let state = unsafe { &mut *state_ptr };
                    state.remove_icon();
                    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
                }
                TRAY_WINDOW_HWND.store(0, Ordering::Relaxed);
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn ensure_tray_class_registered() {
        REGISTER_CLASS_ONCE.call_once(|| unsafe {
            let hinstance = GetModuleHandleW(null());
            let class_name = encode_wide(TRAY_CLASS_NAME);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: null_mut(),
            };
            let _ = RegisterClassExW(&wc);
        });
    }

    pub struct TrayController {
        hwnd: isize,
        model_running: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl TrayController {
        pub fn start() -> (Self, mpsc::Receiver<TrayCommand>) {
            let (cmd_tx, cmd_rx) = mpsc::channel();
            let (ready_tx, ready_rx) = mpsc::channel::<isize>();
            let model_running = Arc::new(AtomicBool::new(false));
            let running_clone = model_running.clone();

            let thread = std::thread::Builder::new()
                .name("lml-tray".to_owned())
                .spawn(move || {
                    ensure_tray_class_registered();

                    let hinstance = unsafe { GetModuleHandleW(null()) };
                    let class_name = encode_wide(TRAY_CLASS_NAME);
                    let window_title = encode_wide(TRAY_TOOLTIP);

                    let hwnd = unsafe {
                        CreateWindowExW(
                            0,
                            class_name.as_ptr(),
                            window_title.as_ptr(),
                            0,
                            0,
                            0,
                            0,
                            0,
                            HWND_MESSAGE,
                            null_mut(),
                            hinstance,
                            null(),
                        )
                    };

                    if hwnd.is_null() {
                        let _ = ready_tx.send(0);
                        return;
                    }

                    TRAY_WINDOW_HWND.store(hwnd as isize, Ordering::Relaxed);

                    let hicon = create_crisp_tray_hicon().unwrap_or(null_mut());
                    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_ICON_UID;
                    nid.uFlags = NIF_MESSAGE | NIF_TIP | if !hicon.is_null() { NIF_ICON } else { 0 };
                    nid.uCallbackMessage = WM_TRAY_CALLBACK;
                    nid.hIcon = hicon;

                    let tip_wide = encode_wide(TRAY_TOOLTIP);
                    let tip_len = tip_wide.len().min(nid.szTip.len().saturating_sub(1));
                    nid.szTip[..tip_len].copy_from_slice(&tip_wide[..tip_len]);

                    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) } != FALSE;

                    let mut state = Box::new(TrayWindowState {
                        tx: cmd_tx,
                        model_running: running_clone,
                        nid,
                        icon_added: added,
                    });
                    let state_ptr = (&mut *state) as *mut TrayWindowState;
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
                    }

                    let _ = ready_tx.send(hwnd as isize);

                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
                        unsafe {
                            TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }

                    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
                    state.remove_icon();
                    TRAY_WINDOW_HWND.store(0, Ordering::Relaxed);
                })
                .ok();

            let hwnd = ready_rx.recv().unwrap_or(0);
            (
                Self {
                    hwnd,
                    model_running,
                    thread,
                },
                cmd_rx,
            )
        }

        pub fn set_model_running(&self, running: bool) {
            self.model_running.store(running, Ordering::SeqCst);
        }
    }

    impl Drop for TrayController {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                unsafe {
                    PostMessageW(self.hwnd as HWND, WM_TRAY_SHUTDOWN, 0, 0);
                }
                self.hwnd = 0;
            }
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }

    fn get_primary_dpi_scale() -> f32 {
        unsafe {
            let hdc = GetDC(null_mut());
            if hdc.is_null() {
                return 1.0;
            }
            let dpi = GetDeviceCaps(hdc, LOGPIXELSX as i32);
            ReleaseDC(null_mut(), hdc);
            if dpi > 0 {
                (dpi as f32 / 96.0).max(1.0)
            } else {
                1.0
            }
        }
    }

    fn get_work_area() -> RECT {
        let mut work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                (&mut work as *mut RECT).cast::<c_void>(),
                0,
            );
        }
        work
    }

    fn compute_bottom_right_physical_rect(width: i32, height: i32) -> (i32, i32, i32, i32) {
        let work = get_work_area();
        let scale = get_primary_dpi_scale();
        let phys_w = ((width as f32) * scale).round() as i32;
        let phys_h = ((height as f32) * scale).round() as i32;
        let right_margin = (POPUP_RIGHT_MARGIN_LOGICAL * scale).round() as i32;
        let bottom_margin = (POPUP_BOTTOM_MARGIN_LOGICAL * scale).round() as i32;
        let x = (work.right - phys_w - right_margin).max(work.left);
        let y = (work.bottom - phys_h - bottom_margin).max(work.top);
        (x, y, phys_w, phys_h)
    }

    pub fn bottom_right_window_bounds(width: f32, height: f32) -> WindowBounds {
        let work = get_work_area();
        let scale = get_primary_dpi_scale();
        let work_left = work.left as f32 / scale;
        let work_top = work.top as f32 / scale;
        let work_right = work.right as f32 / scale;
        let work_bottom = work.bottom as f32 / scale;
        let x = (work_right - width - POPUP_RIGHT_MARGIN_LOGICAL).max(work_left);
        let y = (work_bottom - height - POPUP_BOTTOM_MARGIN_LOGICAL).max(work_top);
        WindowBounds::Windowed(Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        })
    }

    fn is_system_helper_class(class_name: &str) -> bool {
        matches!(
            class_name,
            TRAY_CLASS_NAME
                | "Default IME"
                | "MSCTFIME UI"
                | "IME"
                | "CiceroUIWndFrame"
                | "GDI+ Hook Window Class"
                | "tooltips_class32"
        )
    }

    fn find_app_hwnd() -> Option<isize> {
        let cached = APP_WINDOW_HWND.load(Ordering::Relaxed);
        if cached != 0 && unsafe { IsWindow(cached as HWND) } != FALSE {
            return Some(cached);
        }

        struct EnumCtx {
            pid: u32,
            tray_hwnd: isize,
            preferred: isize,
            fallback: isize,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = unsafe { &mut *(lparam as *mut EnumCtx) };
            if hwnd as isize == ctx.tray_hwnd {
                return TRUE;
            }
            let mut pid: u32 = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid != ctx.pid {
                return TRUE;
            }
            if !unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
                return TRUE;
            }

            let mut class_buf = [0u16; 128];
            let len =
                unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
            if len > 0 {
                let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
                if is_system_helper_class(&class_name) {
                    return TRUE;
                }
            }

            let visible = unsafe { IsWindowVisible(hwnd) } != FALSE;
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            let has_size = unsafe { GetWindowRect(hwnd, &mut rect) } != FALSE
                && (rect.right - rect.left) > 100
                && (rect.bottom - rect.top) > 60;

            if visible && has_size {
                ctx.preferred = hwnd as isize;
                return FALSE;
            }
            if ctx.fallback == 0 && (visible || has_size) {
                ctx.fallback = hwnd as isize;
            }
            TRUE
        }

        let mut ctx = EnumCtx {
            pid: std::process::id(),
            tray_hwnd: TRAY_WINDOW_HWND.load(Ordering::Relaxed),
            preferred: 0,
            fallback: 0,
        };
        unsafe {
            EnumWindows(Some(enum_proc), (&mut ctx as *mut EnumCtx) as LPARAM);
        }

        let found = if ctx.preferred != 0 {
            ctx.preferred
        } else {
            ctx.fallback
        };
        if found != 0 {
            APP_WINDOW_HWND.store(found, Ordering::Relaxed);
            Some(found)
        } else {
            None
        }
    }

    const POPUP_CORNER_RADIUS_LOGICAL: f32 = 12.0;

    unsafe fn apply_rounded_region(hwnd: HWND, phys_w: i32, phys_h: i32) {
        let scale = get_primary_dpi_scale();
        let diameter = (POPUP_CORNER_RADIUS_LOGICAL * 2.0 * scale).round() as i32;
        let rgn = unsafe { CreateRoundRectRgn(0, 0, phys_w + 1, phys_h + 1, diameter, diameter) };
        if !rgn.is_null() {
            // SetWindowRgn takes ownership of `rgn` on success; only delete on failure.
            if unsafe { SetWindowRgn(hwnd, rgn, TRUE) } == 0 {
                unsafe { DeleteObject(rgn.cast()) };
            }
        }
    }

    /// Configures the GPUI window as a true borderless topmost tray popup without a
    /// taskbar icon, positioned flush above the Windows taskbar.
    pub fn configure_tray_popup_window(width: i32, height: i32, initially_visible: bool) {
        let Some(hwnd_raw) = find_app_hwnd() else {
            return;
        };
        let hwnd = hwnd_raw as HWND;
        let (x, y, phys_w, phys_h) = compute_bottom_right_physical_rect(width, height);

        unsafe {
            ShowWindow(hwnd, SW_HIDE);
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let strip_chrome = (WS_CAPTION
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_SYSMENU
                | WS_BORDER) as isize;
            let updated_style =
                (style & !strip_chrome) | (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS) as isize;
            SetWindowLongPtrW(hwnd, GWL_STYLE, updated_style);

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let updated_ex = (ex_style | (WS_EX_TOOLWINDOW as isize) | (WS_EX_TOPMOST as isize))
                & !(WS_EX_APPWINDOW as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated_ex);

            let flags = if initially_visible {
                SWP_FRAMECHANGED | SWP_SHOWWINDOW
            } else {
                SWP_FRAMECHANGED | SWP_NOACTIVATE
            };
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, phys_w, phys_h, flags);

            // Disable DWM rounding & border so Windows does not draw a translucent gray
            // halo around the black frameless popup; keep crisp edge-to-edge square corners.
            use windows_sys::Win32::Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
                DWMWCP_DONOTROUND,
            };
            let pref: u32 = DWMWCP_DONOTROUND as u32;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&pref as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
            let border_none: u32 = 0xFFFFFFFE; // DWMWA_COLOR_NONE
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR as u32,
                (&border_none as *const u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            );
            apply_rounded_region(hwnd, phys_w, phys_h);

            if initially_visible {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn resize_and_anchor_popup(width: i32, height: i32) {
        let Some(hwnd_raw) = find_app_hwnd() else {
            return;
        };
        let hwnd = hwnd_raw as HWND;
        let (x, y, phys_w, phys_h) = compute_bottom_right_physical_rect(width, height);
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                phys_w,
                phys_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            apply_rounded_region(hwnd, phys_w, phys_h);
        }
    }

    pub fn toggle_tray_popup_window(width: i32, height: i32) -> bool {
        let Some(hwnd_raw) = find_app_hwnd() else {
            return false;
        };
        let hwnd = hwnd_raw as HWND;
        unsafe {
            if IsWindowVisible(hwnd) != FALSE {
                ShowWindow(hwnd, SW_HIDE);
                false
            } else {
                let (x, y, phys_w, phys_h) = compute_bottom_right_physical_rect(width, height);
                SetWindowPos(hwnd, HWND_TOPMOST, x, y, phys_w, phys_h, SWP_SHOWWINDOW);
                apply_rounded_region(hwnd, phys_w, phys_h);
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
                true
            }
        }
    }

    pub fn show_tray_popup_window(width: i32, height: i32) {
        let Some(hwnd_raw) = find_app_hwnd() else {
            return;
        };
        let hwnd = hwnd_raw as HWND;
        let (x, y, phys_w, phys_h) = compute_bottom_right_physical_rect(width, height);
        unsafe {
            SetWindowPos(hwnd, HWND_TOPMOST, x, y, phys_w, phys_h, SWP_SHOWWINDOW);
            apply_rounded_region(hwnd, phys_w, phys_h);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
        }
    }

    pub fn hide_tray_popup_window() {
        if let Some(hwnd_raw) = find_app_hwnd() {
            unsafe {
                ShowWindow(hwnd_raw as HWND, SW_HIDE);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use win::{
    bottom_right_window_bounds, configure_tray_popup_window, hide_tray_popup_window,
    resize_and_anchor_popup, show_tray_popup_window, toggle_tray_popup_window, TrayController,
};
