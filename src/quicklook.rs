//! QuickLook 风格全局空格键预览守护进程（托盘驻留 + WH_KEYBOARD_LL）
//! 在 Windows 资源管理器中选中受支持的图片后按空格键，立即打开 RuPic 独立看图窗口预览；
//! 预览窗口聚焦时再次按空格键自动关闭。

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::ptr;

    const CLASS_NAME: &str = "RuPic_QuickLook_MsgWnd";
    const MUTEX_NAME: &str = r"Local\RuPic_QuickLook_Mutex";

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_APP_TRAY: u32 = 0x8000 + 1;
    const WM_APP_QUICKLOOK: u32 = 0x8000 + 2;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;

    const ID_MENU_OPEN: usize = 1001;
    const ID_MENU_EXIT: usize = 1002;

    const WH_KEYBOARD_LL: i32 = 13;
    const WM_KEYDOWN: usize = 0x0100;
    const VK_SPACE: u32 = 0x20;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_SHIFT: i32 = 0x10;

    const NIM_ADD: u32 = 0;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 0x0001;
    const NIF_ICON: u32 = 0x0002;
    const NIF_TIP: u32 = 0x0004;

    const TPM_BOTTOMALIGN: u32 = 0x0020;
    const TPM_LEFTALIGN: u32 = 0x0000;
    const TPM_RETURNCMD: u32 = 0x0100;
    const MF_STRING: u32 = 0x0000;
    const IDI_APPLICATION: usize = 32512;

    static mut MSG_HWND: isize = 0;
    static mut KB_HOOK: isize = 0;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<extern "system" fn(isize, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
        fn CreateMutexW(lp_mutex_attributes: *const core::ffi::c_void, b_initial_owner: i32, lp_name: *const u16) -> isize;
        fn GetLastError() -> u32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: isize,
            h_menu: isize,
            h_instance: isize,
            lp_param: *mut core::ffi::c_void,
        ) -> isize;
        fn DefWindowProcW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn DestroyWindow(h_wnd: isize) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetMessageW(lp_msg: *mut Msg, h_wnd: isize, w_msg_filter_min: u32, w_msg_filter_max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostMessageW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
        fn GetForegroundWindow() -> isize;
        fn GetWindowTextW(h_wnd: isize, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetClassNameW(h_wnd: isize, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn SetWindowsHookExW(
            id_hook: i32,
            lpfn: extern "system" fn(i32, usize, isize) -> isize,
            hmod: isize,
            dw_thread_id: u32,
        ) -> isize;
        fn UnhookWindowsHookEx(hhk: isize) -> i32;
        fn CallNextHookEx(hhk: isize, n_code: i32, w_param: usize, l_param: isize) -> isize;
        fn LoadIconW(h_instance: isize, lp_icon_name: *const u16) -> isize;
        fn CreatePopupMenu() -> isize;
        fn DestroyMenu(h_menu: isize) -> i32;
        fn AppendMenuW(h_menu: isize, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> i32;
        fn TrackPopupMenu(
            h_menu: isize,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: isize,
            prc_rect: *const core::ffi::c_void,
        ) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NotifyIconDataW) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn window_title(hwnd: isize) -> String {
        let mut buf = [0u16; 256];
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }

    fn window_class(hwnd: isize) -> String {
        let mut buf = [0u16; 128];
        let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if len > 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }

    /// 通过 PowerShell + Shell.Application 快速获取当前前台资源管理器选中的首个文件路径
    fn get_explorer_selected_path(fg_hwnd: isize) -> Option<PathBuf> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = format!(
            "$sh = New-Object -ComObject Shell.Application; \
             foreach ($w in $sh.Windows()) {{ \
               if ($w.HWND -eq {fg_hwnd}) {{ \
                 $sel = $w.Document.SelectedItems(); \
                 if ($sel.Count -gt 0) {{ Write-Output $sel.Item(0).Path; break }} \
               }} \
             }}"
        );
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if s.is_empty() {
            None
        } else {
            let p = PathBuf::from(s);
            if p.is_file() { Some(p) } else { None }
        }
    }

    fn spawn_rupic_with_arg(arg: Option<&PathBuf>) {
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(exe);
            if let Some(p) = arg {
                cmd.arg(p);
            }
            let _ = cmd.spawn();
        }
    }

    extern "system" fn kb_hook_proc(n_code: i32, w_param: usize, l_param: isize) -> isize {
        if n_code >= 0 && w_param == WM_KEYDOWN {
            let info = unsafe { &*(l_param as *const KbdLlHookStruct) };
            if info.vk_code == VK_SPACE {
                let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL) } < 0;
                let alt = unsafe { GetAsyncKeyState(VK_MENU) } < 0;
                let shift = unsafe { GetAsyncKeyState(VK_SHIFT) } < 0;
                if !ctrl && !alt && !shift {
                    let fg = unsafe { GetForegroundWindow() };
                    let title = window_title(fg);
                    if title == "RuPic Viewer" {
                        unsafe { PostMessageW(fg, WM_CLOSE, 0, 0) };
                        return 1;
                    }
                    let cls = window_class(fg);
                    if cls == "CabinetWClass" || cls == "ExploreWClass" {
                        unsafe {
                            if MSG_HWND != 0 {
                                PostMessageW(MSG_HWND, WM_APP_QUICKLOOK, fg as usize, 0);
                            }
                        }
                        return 1;
                    }
                }
            }
        }
        unsafe { CallNextHookEx(KB_HOOK, n_code, w_param, l_param) }
    }

    extern "system" fn wnd_proc(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize {
        match msg {
            WM_APP_QUICKLOOK => {
                let fg_hwnd = w_param as isize;
                std::thread::spawn(move || {
                    if let Some(path) = get_explorer_selected_path(fg_hwnd) {
                        if crate::scanner::is_supported_image(&path) {
                            spawn_rupic_with_arg(Some(&path));
                        }
                    }
                });
                0
            }
            WM_APP_TRAY => {
                let ev = (l_param & 0xFFFF) as u32;
                if ev == WM_LBUTTONDBLCLK {
                    spawn_rupic_with_arg(None);
                } else if ev == WM_RBUTTONUP {
                    let mut pt = Point { x: 0, y: 0 };
                    unsafe {
                        GetCursorPos(&mut pt);
                        let menu = CreatePopupMenu();
                        let open_txt = to_wide("打开 RuPic");
                        let exit_txt = to_wide("退出 QuickLook 预览");
                        AppendMenuW(menu, MF_STRING, ID_MENU_OPEN, open_txt.as_ptr());
                        AppendMenuW(menu, MF_STRING, ID_MENU_EXIT, exit_txt.as_ptr());
                        SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(
                            menu,
                            TPM_BOTTOMALIGN | TPM_LEFTALIGN | TPM_RETURNCMD,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            ptr::null(),
                        ) as usize;
                        DestroyMenu(menu);
                        if cmd == ID_MENU_OPEN {
                            spawn_rupic_with_arg(None);
                        } else if cmd == ID_MENU_EXIT {
                            PostMessageW(hwnd, WM_CLOSE, 0, 0);
                        }
                    }
                }
                0
            }
            WM_COMMAND => {
                let id = w_param & 0xFFFF;
                if id == ID_MENU_OPEN {
                    spawn_rupic_with_arg(None);
                } else if id == ID_MENU_EXIT {
                    unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
                }
                0
            }
            WM_CLOSE => {
                unsafe { DestroyWindow(hwnd) };
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, w_param, l_param) },
        }
    }

    pub fn is_daemon_running() -> bool {
        let cls = to_wide(CLASS_NAME);
        unsafe { FindWindowW(cls.as_ptr(), ptr::null()) != 0 }
    }

    pub fn stop_daemon() {
        let cls = to_wide(CLASS_NAME);
        let hwnd = unsafe { FindWindowW(cls.as_ptr(), ptr::null()) };
        if hwnd != 0 {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
    }

    pub fn spawn_daemon() -> Result<(), String> {
        if is_daemon_running() {
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
        std::process::Command::new(exe)
            .arg("--quicklook")
            .spawn()
            .map_err(|e| format!("启动 QuickLook 守护进程失败: {e}"))?;
        Ok(())
    }

    pub fn run_daemon() {
        let mutex_w = to_wide(MUTEX_NAME);
        let mutex = unsafe { CreateMutexW(ptr::null(), 1, mutex_w.as_ptr()) };
        if mutex != 0 && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(mutex) };
            return;
        }

        let h_inst = unsafe { GetModuleHandleW(ptr::null()) };
        let cls_w = to_wide(CLASS_NAME);
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: h_inst,
            h_icon: 0,
            h_cursor: 0,
            hbr_background: 0,
            lpsz_menu_name: ptr::null(),
            lpsz_class_name: cls_w.as_ptr(),
        };
        unsafe { RegisterClassW(&wc) };

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                cls_w.as_ptr(),
                cls_w.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                h_inst,
                ptr::null_mut(),
            )
        };
        if hwnd == 0 {
            if mutex != 0 {
                unsafe { CloseHandle(mutex) };
            }
            return;
        }
        unsafe { MSG_HWND = hwnd };

        // 添加系统托盘图标
        let mut nid = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            h_wnd: hwnd,
            u_id: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_APP_TRAY,
            h_icon: unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) },
            sz_tip: [0u16; 128],
        };
        let tip = to_wide("RuPic QuickLook（资源管理器中按空格键预览图片）");
        let copy_len = tip.len().min(nid.sz_tip.len());
        nid.sz_tip[..copy_len].copy_from_slice(&tip[..copy_len]);
        unsafe { Shell_NotifyIconW(NIM_ADD, &mut nid) };

        // 安装低级键盘钩子
        let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, kb_hook_proc, 0, 0) };
        unsafe { KB_HOOK = hook };

        let mut msg = Msg {
            hwnd: 0,
            message: 0,
            w_param: 0,
            l_param: 0,
            time: 0,
            pt: Point { x: 0, y: 0 },
        };
        while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        if hook != 0 {
            unsafe { UnhookWindowsHookEx(hook) };
        }
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if mutex != 0 {
                CloseHandle(mutex);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{is_daemon_running, run_daemon, spawn_daemon, stop_daemon};

#[cfg(not(target_os = "windows"))]
pub fn is_daemon_running() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_daemon() -> Result<(), String> {
    Err("QuickLook 守护进程仅支持 Windows 平台".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn stop_daemon() {}

#[cfg(not(target_os = "windows"))]
pub fn run_daemon() {}
