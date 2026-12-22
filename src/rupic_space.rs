//! RuPic Space 全局空格键预览守护进程
//!
//! 特性：
//! - 使用内嵌 RuPic 应用图标驻留系统托盘，悬浮提示为 "RuPic Space"。
//! - 扫描常见空格键预览工具（QuickLook、Seer、PowerToys Peek）的运行状态，并定时保持钩子链最前。
//! - 通过原生 Windows Shell COM 接口毫秒级判断资源管理器当前选中项：
//!   仅当选中受支持图片时拦截空格并打开/关闭 RuPic 预览；非图片或处于输入编辑框时原样放行。

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::ptr;

    use crate::i18n;

    const CLASS_NAME: &str = "RuPic_Space_MsgWnd";
    const MUTEX_NAME: &str = r"Local\RuPic_Space_Mutex";

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TIMER: u32 = 0x0113;
    const WM_APP_TRAY: u32 = 0x8000 + 1;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;

    const TIMER_REHOOK_ID: usize = 1;
    const TIMER_REHOOK_MS: u32 = 4000;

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
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTCOLOR: u32 = 0x0000;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const CLSCTX_LOCAL_SERVER: u32 = 0x4;
    const VT_I4: u16 = 3;
    const SVGIO_SELECTION: u32 = 1;
    const CF_HDROP: u16 = 15;
    const DVASPECT_CONTENT: u32 = 1;
    const TYMED_HGLOBAL: u32 = 1;

    static mut KB_HOOK: isize = 0;
    static mut LAST_CONFLICT_SIG: u64 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // CLSID_ShellWindows: {9ba05972-f6a8-11cf-a442-00a0c90a8f39}
    const CLSID_SHELL_WINDOWS: Guid = Guid {
        data1: 0x9ba0_5972,
        data2: 0xf6a8,
        data3: 0x11cf,
        data4: [0xa4, 0x42, 0x00, 0xa0, 0xc9, 0x0a, 0x8f, 0x39],
    };

    // IID_IShellWindows: {85cb6900-4d95-11cf-960c-0080c7f4ee85}
    const IID_ISHELL_WINDOWS: Guid = Guid {
        data1: 0x85cb_6900,
        data2: 0x4d95,
        data3: 0x11cf,
        data4: [0x96, 0x0c, 0x00, 0x80, 0xc7, 0xf4, 0xee, 0x85],
    };

    // IID_IServiceProvider: {6d5140c1-7436-11ce-8034-00aa006009fa}
    const IID_ISERVICE_PROVIDER: Guid = Guid {
        data1: 0x6d51_40c1,
        data2: 0x7436,
        data3: 0x11ce,
        data4: [0x80, 0x34, 0x00, 0xaa, 0x00, 0x60, 0x09, 0xfa],
    };

    // SID_STopLevelBrowser: {4c96be40-915c-11cf-99d3-00aa004ae837}
    const SID_TOP_LEVEL_BROWSER: Guid = Guid {
        data1: 0x4c96_be40,
        data2: 0x915c,
        data3: 0x11cf,
        data4: [0x99, 0xd3, 0x00, 0xaa, 0x00, 0x4a, 0xe8, 0x37],
    };

    // IID_IShellBrowser: {000214e2-0000-0000-c000-000000000046}
    const IID_ISHELL_BROWSER: Guid = Guid {
        data1: 0x0002_14e2,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    // IID_IDataObject: {0000010e-0000-0000-c000-000000000046}
    const IID_IDATA_OBJECT: Guid = Guid {
        data1: 0x0000_010e,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Variant {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        data: [u64; 2],
    }

    #[repr(C)]
    struct FormatEtc {
        cf_format: u16,
        ptd: *mut c_void,
        dw_aspect: u32,
        lindex: i32,
        tymed: u32,
    }

    #[repr(C)]
    struct StgMedium {
        tymed: u32,
        data: *mut c_void,
        p_unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct GuiThreadInfo {
        cb_size: u32,
        flags: u32,
        hwnd_active: isize,
        hwnd_focus: isize,
        hwnd_capture: isize,
        hwnd_menu_owner: isize,
        hwnd_move_size: isize,
        hwnd_caret: isize,
        rc_caret: Rect,
    }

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
        fn CreateMutexW(
            lp_mutex_attributes: *const c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> isize;
        fn GetLastError() -> u32;
        fn CloseHandle(h_object: isize) -> i32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Process32FirstW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn ReleaseStgMedium(p_medium: *mut StgMedium);
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NotifyIconDataW) -> i32;
        fn DragQueryFileW(
            h_drop: *mut c_void,
            i_file: u32,
            lpsz_file: *mut u16,
            cch: u32,
        ) -> u32;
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
            lp_param: *mut c_void,
        ) -> isize;
        fn DefWindowProcW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn DestroyWindow(h_wnd: isize) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetMessageW(
            lp_msg: *mut Msg,
            h_wnd: isize,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostMessageW(h_wnd: isize, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
        fn GetForegroundWindow() -> isize;
        fn GetWindowTextW(h_wnd: isize, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetClassNameW(h_wnd: isize, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowThreadProcessId(h_wnd: isize, lpdw_process_id: *mut u32) -> u32;
        fn GetGUIThreadInfo(id_thread: u32, pgui: *mut GuiThreadInfo) -> i32;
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
        fn LoadImageW(
            h_inst: isize,
            name: *const u16,
            img_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> isize;
        fn DestroyIcon(h_icon: isize) -> i32;
        fn CreatePopupMenu() -> isize;
        fn DestroyMenu(h_menu: isize) -> i32;
        fn AppendMenuW(
            h_menu: isize,
            u_flags: u32,
            u_id_new_item: usize,
            lp_new_item: *const u16,
        ) -> i32;
        fn TrackPopupMenu(
            h_menu: isize,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: isize,
            prc_rect: *const c_void,
        ) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
        fn SetTimer(h_wnd: isize, n_id_event: usize, u_elapse: u32, lp_timer_func: *const c_void)
            -> usize;
        fn KillTimer(h_wnd: isize, u_id_event: usize) -> i32;
    }

    struct ComPtr(*mut c_void);
    impl ComPtr {
        fn new(ptr: *mut c_void) -> Option<Self> {
            if ptr.is_null() {
                None
            } else {
                Some(Self(ptr))
            }
        }
        unsafe fn vtable(&self) -> *const usize {
            *(self.0 as *const *const usize)
        }
        fn query_interface(&self, iid: &Guid) -> Option<ComPtr> {
            let mut out: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                let func: extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
                    std::mem::transmute(*self.vtable());
                func(self.0, iid, &mut out)
            };
            if hr >= 0 {
                ComPtr::new(out)
            } else {
                None
            }
        }
    }
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*self.vtable().add(2));
                    release(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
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

    fn scan_conflicts_with_sig() -> (Vec<String>, u64) {
        let mut names = Vec::new();
        let mut sig: u64 = 0;
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == -1 || snap == 0 {
            return (names, sig);
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
        while ok != 0 {
            let end = entry
                .sz_exe_file
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.sz_exe_file.len());
            let exe = String::from_utf16_lossy(&entry.sz_exe_file[..end]).to_ascii_lowercase();
            let label = match exe.as_str() {
                "quicklook.exe" => Some("QuickLook"),
                "seer.exe" => Some("Seer"),
                "powertoys.peek.ui.exe" => Some("PowerToys Peek"),
                _ => None,
            };
            if let Some(name) = label {
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_owned());
                }
                sig = sig.wrapping_mul(131).wrapping_add(entry.th32_process_id as u64);
            }
            ok = unsafe { Process32NextW(snap, &mut entry) };
        }
        unsafe { CloseHandle(snap) };
        (names, sig)
    }

    pub fn detect_space_conflicts() -> Vec<String> {
        scan_conflicts_with_sig().0
    }

    fn is_focus_in_text_input(fg_hwnd: isize) -> bool {
        let mut pid: u32 = 0;
        let tid = unsafe { GetWindowThreadProcessId(fg_hwnd, &mut pid) };
        if tid == 0 {
            return false;
        }
        let mut info = GuiThreadInfo {
            cb_size: std::mem::size_of::<GuiThreadInfo>() as u32,
            flags: 0,
            hwnd_active: 0,
            hwnd_focus: 0,
            hwnd_capture: 0,
            hwnd_menu_owner: 0,
            hwnd_move_size: 0,
            hwnd_caret: 0,
            rc_caret: Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
        };
        if unsafe { GetGUIThreadInfo(tid, &mut info) } == 0 || info.hwnd_focus == 0 {
            return false;
        }
        let cls = window_class(info.hwnd_focus).to_ascii_lowercase();
        cls.contains("edit") || cls.contains("textbox") || cls.contains("richedit")
    }

    /// 通过原生 Windows Shell COM 接口获取前台资源管理器选中的首个文件路径（通常 < 2ms）
    fn get_explorer_selected_path_com(fg_hwnd: isize) -> Option<PathBuf> {
        let mut sw_raw: *mut c_void = ptr::null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_SHELL_WINDOWS,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
                &IID_ISHELL_WINDOWS,
                &mut sw_raw,
            )
        };
        if hr < 0 {
            return None;
        }
        let shell_windows = ComPtr::new(sw_raw)?;

        let mut count: i32 = 0;
        let hr = unsafe {
            // IShellWindows::Count vtable index = 7
            let func: extern "system" fn(*mut c_void, *mut i32) -> i32 =
                std::mem::transmute(*shell_windows.vtable().add(7));
            func(shell_windows.0, &mut count)
        };
        if hr < 0 || count <= 0 {
            return None;
        }

        for i in 0..count {
            let var = Variant {
                vt: VT_I4,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                data: [i as u64, 0],
            };
            let mut disp_raw: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                // IShellWindows::Item vtable index = 8
                let func: extern "system" fn(*mut c_void, Variant, *mut *mut c_void) -> i32 =
                    std::mem::transmute(*shell_windows.vtable().add(8));
                func(shell_windows.0, var, &mut disp_raw)
            };
            if hr < 0 || disp_raw.is_null() {
                continue;
            }
            let disp = ComPtr(disp_raw);
            let Some(sp) = disp.query_interface(&IID_ISERVICE_PROVIDER) else {
                continue;
            };
            let mut sb_raw: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                // IServiceProvider::QueryService vtable index = 3
                let func: extern "system" fn(
                    *mut c_void,
                    *const Guid,
                    *const Guid,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*sp.vtable().add(3));
                func(sp.0, &SID_TOP_LEVEL_BROWSER, &IID_ISHELL_BROWSER, &mut sb_raw)
            };
            if hr < 0 || sb_raw.is_null() {
                continue;
            }
            let sb = ComPtr(sb_raw);
            let mut wnd: isize = 0;
            let hr = unsafe {
                // IOleWindow::GetWindow vtable index = 3
                let func: extern "system" fn(*mut c_void, *mut isize) -> i32 =
                    std::mem::transmute(*sb.vtable().add(3));
                func(sb.0, &mut wnd)
            };
            if hr < 0 || wnd != fg_hwnd {
                continue;
            }

            let mut sv_raw: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                // IShellBrowser::QueryActiveShellView vtable index = 15
                let func: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                    std::mem::transmute(*sb.vtable().add(15));
                func(sb.0, &mut sv_raw)
            };
            if hr < 0 || sv_raw.is_null() {
                return None;
            }
            let sv = ComPtr(sv_raw);

            let mut dao_raw: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                // IShellView::GetItemObject vtable index = 15
                let func: extern "system" fn(
                    *mut c_void,
                    u32,
                    *const Guid,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*sv.vtable().add(15));
                func(sv.0, SVGIO_SELECTION, &IID_IDATA_OBJECT, &mut dao_raw)
            };
            if hr < 0 || dao_raw.is_null() {
                return None;
            }
            let dao = ComPtr(dao_raw);

            let fmt = FormatEtc {
                cf_format: CF_HDROP,
                ptd: ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            };
            let mut stg = StgMedium {
                tymed: 0,
                data: ptr::null_mut(),
                p_unk_for_release: ptr::null_mut(),
            };
            let hr = unsafe {
                // IDataObject::GetData vtable index = 3
                let func: extern "system" fn(
                    *mut c_void,
                    *const FormatEtc,
                    *mut StgMedium,
                ) -> i32 = std::mem::transmute(*dao.vtable().add(3));
                func(dao.0, &fmt, &mut stg)
            };
            if hr < 0 || stg.data.is_null() {
                return None;
            }

            let mut result_path = None;
            let file_count = unsafe { DragQueryFileW(stg.data, u32::MAX, ptr::null_mut(), 0) };
            if file_count > 0 {
                let len = unsafe { DragQueryFileW(stg.data, 0, ptr::null_mut(), 0) };
                if len > 0 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    let written =
                        unsafe { DragQueryFileW(stg.data, 0, buf.as_mut_ptr(), buf.len() as u32) };
                    if written > 0 {
                        let p = PathBuf::from(String::from_utf16_lossy(&buf[..written as usize]));
                        if p.is_file() {
                            result_path = Some(p);
                        }
                    }
                }
            }
            unsafe { ReleaseStgMedium(&mut stg) };
            return result_path;
        }
        None
    }

    fn spawn_rupic_with_arg(arg: Option<PathBuf>) {
        std::thread::spawn(move || {
            if let Ok(exe) = std::env::current_exe() {
                let mut cmd = std::process::Command::new(exe);
                if let Some(p) = arg {
                    cmd.arg(p);
                }
                let _ = cmd.spawn();
            }
        });
    }

    fn reinstall_hook() {
        unsafe {
            if KB_HOOK != 0 {
                UnhookWindowsHookEx(KB_HOOK);
                KB_HOOK = 0;
            }
            KB_HOOK = SetWindowsHookExW(WH_KEYBOARD_LL, kb_hook_proc, 0, 0);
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
                    if (cls == "CabinetWClass" || cls == "ExploreWClass")
                        && !is_focus_in_text_input(fg)
                    {
                        // 仅接管受支持的图片文件，其余类型原样放行给下层预览工具（如 QuickLook）
                        if let Some(path) = get_explorer_selected_path_com(fg) {
                            if crate::scanner::is_supported_image(&path) {
                                spawn_rupic_with_arg(Some(path));
                                return 1;
                            }
                        }
                    }
                }
            }
        }
        unsafe { CallNextHookEx(KB_HOOK, n_code, w_param, l_param) }
    }

    extern "system" fn wnd_proc(hwnd: isize, msg: u32, w_param: usize, l_param: isize) -> isize {
        match msg {
            WM_TIMER => {
                if w_param == TIMER_REHOOK_ID {
                    let (_, sig) = scan_conflicts_with_sig();
                    unsafe {
                        if sig != LAST_CONFLICT_SIG {
                            LAST_CONFLICT_SIG = sig;
                            reinstall_hook();
                        }
                    }
                }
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
                        let open_txt = to_wide(i18n::t("打开 RuPic", "Open RuPic"));
                        let exit_txt = to_wide(i18n::t("退出 RuPic Space", "Exit RuPic Space"));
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
                unsafe {
                    KillTimer(hwnd, TIMER_REHOOK_ID);
                    DestroyWindow(hwnd);
                }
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
            .arg("--space")
            .spawn()
            .map_err(|e| format!("启动 RuPic Space 失败: {e}"))?;
        Ok(())
    }

    pub fn run_daemon() {
        let cfg = crate::config::AppConfig::load();
        i18n::set_language(cfg.language);

        let mutex_w = to_wide(MUTEX_NAME);
        let mutex = unsafe { CreateMutexW(ptr::null(), 1, mutex_w.as_ptr()) };
        if mutex != 0 && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(mutex) };
            return;
        }

        let _ = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };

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
            unsafe {
                CoUninitialize();
                if mutex != 0 {
                    CloseHandle(mutex);
                }
            }
            return;
        }

        // 加载内嵌 RuPic 应用图标（resource ID = 1）
        let custom_icon =
            unsafe { LoadImageW(h_inst, 1 as *const u16, IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR) };
        let tray_icon = if custom_icon != 0 {
            custom_icon
        } else {
            unsafe { LoadIconW(0, IDI_APPLICATION as *const u16) }
        };

        let mut nid = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            h_wnd: hwnd,
            u_id: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_APP_TRAY,
            h_icon: tray_icon,
            sz_tip: [0u16; 128],
        };
        let tip = to_wide("RuPic Space");
        let copy_len = tip.len().min(nid.sz_tip.len());
        nid.sz_tip[..copy_len].copy_from_slice(&tip[..copy_len]);
        unsafe { Shell_NotifyIconW(NIM_ADD, &mut nid) };

        let (_, sig) = scan_conflicts_with_sig();
        unsafe {
            LAST_CONFLICT_SIG = sig;
            KB_HOOK = SetWindowsHookExW(WH_KEYBOARD_LL, kb_hook_proc, 0, 0);
            SetTimer(hwnd, TIMER_REHOOK_ID, TIMER_REHOOK_MS, ptr::null());
        }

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

        unsafe {
            if KB_HOOK != 0 {
                UnhookWindowsHookEx(KB_HOOK);
                KB_HOOK = 0;
            }
            Shell_NotifyIconW(NIM_DELETE, &mut nid);
            if custom_icon != 0 {
                DestroyIcon(custom_icon);
            }
            CoUninitialize();
            if mutex != 0 {
                CloseHandle(mutex);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{detect_space_conflicts, is_daemon_running, run_daemon, spawn_daemon, stop_daemon};

#[cfg(not(target_os = "windows"))]
pub fn detect_space_conflicts() -> Vec<String> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn is_daemon_running() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_daemon() -> Result<(), String> {
    Err("RuPic Space is only supported on Windows".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn stop_daemon() {}

#[cfg(not(target_os = "windows"))]
pub fn run_daemon() {}
