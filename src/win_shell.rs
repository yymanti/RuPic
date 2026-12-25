//! Windows 资源管理器右键上下文菜单注册/卸载（基于 HKCU，无需管理员权限）

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001_u32 as i32 as isize;
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_WRITE: u32 = 0x0002_0006;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: i32 = 0;

    const BG_KEY: &str = r"Software\Classes\Directory\Background\shell\RuPic";
    const DIR_KEY: &str = r"Software\Classes\Directory\shell\RuPic";

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            reserved: u32,
            lp_class: *const u16,
            dw_options: u32,
            sam_desired: u32,
            lp_security_attributes: *const core::ffi::c_void,
            phk_result: *mut Hkey,
            lpdw_disposition: *mut u32,
        ) -> i32;

        fn RegSetValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            lp_data: *const u8,
            cb_data: u32,
        ) -> i32;

        fn RegOpenKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut Hkey,
        ) -> i32;

        fn RegDeleteTreeW(h_key: Hkey, lp_sub_key: *const u16) -> i32;
        fn RegQueryValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            lp_reserved: *mut u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> i32;
        fn RegCloseKey(h_key: Hkey) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
        fn GetFileAttributesW(lp_file_name: *const u16) -> u32;
        fn CreateMutexW(
            lp_mutex_attributes: *const core::ffi::c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> isize;
        fn GetLastError() -> u32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

    /// 零下载检测是否为 OneDrive / iCloud 等纯云端占位文件（仅读 NTFS 属性）
    pub fn is_cloud_placeholder(path: &std::path::Path) -> bool {
        let w = to_wide(&path.to_string_lossy());
        let attrs = unsafe { GetFileAttributesW(w.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            return false;
        }
        (attrs
            & (FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS))
            != 0
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    #[repr(C)]
    struct ShFileOpStructW {
        hwnd: isize,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_operations_aborted: i32,
        h_name_mappings: *mut core::ffi::c_void,
        lpsz_progress_title: *const u16,
    }

    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;

    /// 在 Windows 资源管理器中打开并选中指定文件
    pub fn reveal_in_explorer(path: &std::path::Path) {
        let arg = format!("/select,{}", path.to_string_lossy());
        let _ = std::process::Command::new("explorer.exe").arg(arg).spawn();
    }

    /// 安全删除文件至 Windows 回收站
    pub fn delete_to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        wide.push(0); // 双空结尾
        let mut op = ShFileOpStructW {
            hwnd: 0,
            w_func: FO_DELETE,
            p_from: wide.as_ptr(),
            p_to: ptr::null(),
            f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT,
            f_any_operations_aborted: 0,
            h_name_mappings: ptr::null_mut(),
            lpsz_progress_title: ptr::null(),
        };
        let res = unsafe { SHFileOperationW(&mut op) };
        if res == 0 && op.f_any_operations_aborted == 0 {
            Ok(())
        } else {
            Err(format!("删除至回收站失败 (code={res})"))
        }
    }

    /// 批量安全删除文件至 Windows 回收站（单次 Shell 调用处理一批，速度提升数十倍）
    pub fn delete_batch_to_recycle_bin(paths: &[std::path::PathBuf]) -> Result<(), String> {
        const FOF_NOERRORUI: u16 = 0x0400;
        if paths.is_empty() {
            return Ok(());
        }
        let mut wide: Vec<u16> = Vec::new();
        for p in paths {
            wide.extend(p.as_os_str().encode_wide());
            wide.push(0);
        }
        wide.push(0); // 双空结尾
        let mut op = ShFileOpStructW {
            hwnd: 0,
            w_func: FO_DELETE,
            p_from: wide.as_ptr(),
            p_to: ptr::null(),
            f_flags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
            f_any_operations_aborted: 0,
            h_name_mappings: ptr::null_mut(),
            lpsz_progress_title: ptr::null(),
        };
        let res = unsafe { SHFileOperationW(&mut op) };
        if res == 0 && op.f_any_operations_aborted == 0 {
            Ok(())
        } else {
            Err(format!("批量删除至回收站失败 (code={res})"))
        }
    }

    #[link(name = "user32")]
    extern "system" {
        fn SystemParametersInfoW(
            ui_action: u32,
            ui_param: u32,
            pv_param: *const u16,
            f_win_ini: u32,
        ) -> i32;
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
        fn ShowWindow(h_wnd: isize, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(h_wnd: isize) -> i32;
        fn OpenClipboard(h_wnd_new_owner: isize) -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: isize) -> isize;
        fn CloseClipboard() -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> isize;
        fn GlobalLock(h_mem: isize) -> *mut u8;
        fn GlobalUnlock(h_mem: isize) -> i32;
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    const CF_DIB: u32 = 8;
    const GMEM_MOVEABLE: u32 = 0x0002;

    /// 将 RGBA8 图像作为 CF_DIB 位图复制到 Windows 剪贴板
    pub fn copy_image_to_clipboard(width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        let header_size = std::mem::size_of::<BitmapInfoHeader>();
        let pixel_bytes = (width as usize) * (height as usize) * 4;
        if rgba.len() < pixel_bytes {
            return Err("图像像素数据不完整".to_owned());
        }
        let total = header_size + pixel_bytes;
        let h_mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, total) };
        if h_mem == 0 {
            return Err("剪贴板内存分配失败".to_owned());
        }
        let dst = unsafe { GlobalLock(h_mem) };
        if dst.is_null() {
            return Err("锁定剪贴板内存失败".to_owned());
        }
        let header = BitmapInfoHeader {
            bi_size: header_size as u32,
            bi_width: width as i32,
            bi_height: height as i32, // 正值表示自底向上
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0, // BI_RGB
            bi_size_image: pixel_bytes as u32,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };
        unsafe {
            ptr::copy_nonoverlapping(
                (&header as *const BitmapInfoHeader).cast::<u8>(),
                dst,
                header_size,
            );
            let out_pixels = dst.add(header_size);
            let row_stride = width as usize * 4;
            for y in 0..height as usize {
                let src_row = &rgba[(height as usize - 1 - y) * row_stride..(height as usize - y) * row_stride];
                let dst_row = out_pixels.add(y * row_stride);
                for x in 0..width as usize {
                    let i = x * 4;
                    *dst_row.add(i) = src_row[i + 2];     // B
                    *dst_row.add(i + 1) = src_row[i + 1]; // G
                    *dst_row.add(i + 2) = src_row[i];     // R
                    *dst_row.add(i + 3) = src_row[i + 3]; // A
                }
            }
            GlobalUnlock(h_mem);
            if OpenClipboard(0) == 0 {
                return Err("无法打开剪贴板".to_owned());
            }
            EmptyClipboard();
            let set_res = SetClipboardData(CF_DIB, h_mem);
            CloseClipboard();
            if set_res == 0 {
                return Err("写入剪贴板失败".to_owned());
            }
        }
        Ok(())
    }

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_RESTORE: i32 = 9;

    pub struct SingleInstanceGuard(isize);

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn ipc_path(is_viewer: bool) -> Option<std::path::PathBuf> {
        let base = std::env::var_os("APPDATA")?;
        let name = if is_viewer {
            "ipc_viewer.txt"
        } else {
            "ipc_main.txt"
        };
        Some(std::path::PathBuf::from(base).join("RuPic").join(name))
    }

    pub fn try_acquire_single_instance(
        is_viewer: bool,
        handoff_payload: Option<&str>,
    ) -> Option<SingleInstanceGuard> {
        let mutex_name = if is_viewer {
            r"Local\RuPic_ViewerWindow_Mutex"
        } else {
            r"Local\RuPic_MainWindow_Mutex"
        };
        let mw = to_wide(mutex_name);
        let handle = unsafe { CreateMutexW(ptr::null(), 1, mw.as_ptr()) };
        if handle == 0 {
            return Some(SingleInstanceGuard(0));
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            if let Some(payload) = handoff_payload {
                if let Some(p) = ipc_path(is_viewer) {
                    if let Some(parent) = p.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(p, payload);
                }
            }
            let title = if is_viewer { "RuPic Viewer" } else { "RuPic" };
            let tw = to_wide(title);
            let hwnd = unsafe { FindWindowW(ptr::null(), tw.as_ptr()) };
            if hwnd != 0 {
                unsafe {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
            }
            unsafe { CloseHandle(handle) };
            return None;
        }
        Some(SingleInstanceGuard(handle))
    }

    pub fn poll_ipc_payload(is_viewer: bool) -> Option<String> {
        let p = ipc_path(is_viewer)?;
        if !p.is_file() {
            return None;
        }
        let text = std::fs::read_to_string(&p).ok()?;
        let _ = std::fs::remove_file(&p);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    }

    const SPI_SETDESKWALLPAPER: u32 = 0x0014;
    const SPIF_UPDATEINIFILE: u32 = 0x01;
    const SPIF_SENDCHANGE: u32 = 0x02;

    pub fn set_wallpaper(path: &std::path::Path) -> Result<(), String> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let target_path = if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp") {
            path.to_path_buf()
        } else {
            // 将 WebP/TIFF 等格式转换为 PNG 后设为壁纸
            let decoded = crate::image_loader::load_image(path, 0)?;
            let base = std::env::var_os("APPDATA")
                .ok_or_else(|| "无法定位 APPDATA 目录".to_owned())?;
            let dir = std::path::PathBuf::from(base).join("RuPic");
            let _ = std::fs::create_dir_all(&dir);
            let out = dir.join("wallpaper.png");
            let img = image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba)
                .ok_or_else(|| "构造壁纸图像失败".to_owned())?;
            img.save(&out).map_err(|e| format!("保存壁纸失败: {e}"))?;
            out
        };

        let wide = to_wide(&target_path.to_string_lossy());
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_SETDESKWALLPAPER,
                0,
                wide.as_ptr(),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        };
        if ok != 0 {
            Ok(())
        } else {
            Err("系统设置壁纸调用失败".to_owned())
        }
    }

    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;

    pub fn list_fixed_drives() -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            let root_w = to_wide(&root);
            if unsafe { GetDriveTypeW(root_w.as_ptr()) } == DRIVE_FIXED {
                out.push(std::path::PathBuf::from(root));
            }
        }
        out
    }

    pub fn get_accent_color() -> Option<(u8, u8, u8)> {
        let sub_w = to_wide(r"Software\Microsoft\Windows\DWM");
        let mut hkey: Hkey = 0;
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if status != ERROR_SUCCESS {
            return None;
        }
        let val_name = to_wide("AccentColor");
        let mut val: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let mut val_type: u32 = 0;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                ptr::null_mut(),
                &mut val_type,
                (&mut val as *mut u32).cast(),
                &mut size,
            )
        };
        unsafe { RegCloseKey(hkey) };
        if q == ERROR_SUCCESS && size == 4 {
            // DWM AccentColor 为 0xAABBGGRR
            let r = (val & 0xFF) as u8;
            let g = ((val >> 8) & 0xFF) as u8;
            let b = ((val >> 16) & 0xFF) as u8;
            Some((r, g, b))
        } else {
            None
        }
    }

    pub fn is_system_light_theme() -> bool {
        let sub_w = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let mut hkey: Hkey = 0;
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if status != ERROR_SUCCESS {
            return false;
        }
        let val_name = to_wide("AppsUseLightTheme");
        let mut val: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let mut val_type: u32 = 0;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                val_name.as_ptr(),
                ptr::null_mut(),
                &mut val_type,
                (&mut val as *mut u32).cast(),
                &mut size,
            )
        };
        unsafe { RegCloseKey(hkey) };
        q == ERROR_SUCCESS && size == 4 && val == 1
    }

    pub fn is_network_path(path: &std::path::Path) -> bool {
        let s = path.to_string_lossy();
        if s.starts_with(r"\\") {
            return true;
        }
        let bytes = s.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' {
            let root = format!("{}:\\", bytes[0] as char);
            let root_w = to_wide(&root);
            return unsafe { GetDriveTypeW(root_w.as_ptr()) } == DRIVE_REMOTE;
        }
        false
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn set_sz_value(hkey: Hkey, name: Option<&str>, value: &str) -> Result<(), String> {
        let name_w = name.map(to_wide);
        let val_w = to_wide(value);
        let byte_len = (val_w.len() * std::mem::size_of::<u16>()) as u32;
        let status = unsafe {
            RegSetValueExW(
                hkey,
                name_w.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
                0,
                REG_SZ,
                val_w.as_ptr().cast(),
                byte_len,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("写入注册表值失败 (code={status})"))
        }
    }

    fn register_single(subkey: &str, exe_path: &str, arg_token: &str) -> Result<(), String> {
        let sub_w = to_wide(subkey);
        let mut hkey: Hkey = 0;
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_w.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_WRITE,
                ptr::null(),
                &mut hkey,
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("创建注册表项失败 (code={status})"));
        }

        let r1 = set_sz_value(hkey, None, "在此处打开 RuPic");
        let r2 = set_sz_value(hkey, Some("Icon"), exe_path);
        unsafe { RegCloseKey(hkey) };
        r1?;
        r2?;

        let cmd_sub = format!(r"{subkey}\command");
        let cmd_sub_w = to_wide(&cmd_sub);
        let mut cmd_key: Hkey = 0;
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                cmd_sub_w.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_WRITE,
                ptr::null(),
                &mut cmd_key,
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("创建命令项失败 (code={status})"));
        }

        let cmd = format!("\"{exe_path}\" --dir \"{arg_token}\"");
        let r3 = set_sz_value(cmd_key, None, &cmd);
        unsafe { RegCloseKey(cmd_key) };
        r3
    }

    pub fn is_registered() -> bool {
        let sub_w = to_wide(BG_KEY);
        let mut hkey: Hkey = 0;
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) };
        if status == ERROR_SUCCESS {
            unsafe { RegCloseKey(hkey) };
            true
        } else {
            false
        }
    }

    pub fn register() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("获取程序路径失败: {e}"))?;
        let exe_str = exe.to_string_lossy();
        register_single(BG_KEY, &exe_str, "%V")?;
        register_single(DIR_KEY, &exe_str, "%1")?;
        Ok(())
    }

    pub fn unregister() -> Result<(), String> {
        for subkey in [BG_KEY, DIR_KEY] {
            let sub_w = to_wide(subkey);
            let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, sub_w.as_ptr()) };
            // 0 = 成功, 2 = ERROR_FILE_NOT_FOUND（已不存在）
            if status != ERROR_SUCCESS && status != 2 {
                return Err(format!("卸载注册表项失败 (code={status})"));
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn is_context_menu_registered() -> bool {
    imp::is_registered()
}

#[cfg(target_os = "windows")]
pub fn register_context_menu() -> Result<(), String> {
    imp::register()
}

#[cfg(target_os = "windows")]
pub fn unregister_context_menu() -> Result<(), String> {
    imp::unregister()
}

#[cfg(target_os = "windows")]
pub fn get_system_accent_color() -> Option<(u8, u8, u8)> {
    imp::get_accent_color()
}

#[cfg(target_os = "windows")]
pub fn is_system_light_theme() -> bool {
    imp::is_system_light_theme()
}

#[cfg(not(target_os = "windows"))]
pub fn is_system_light_theme() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn is_network_path(path: &std::path::Path) -> bool {
    imp::is_network_path(path)
}

fn cloud_attr_cache() -> &'static std::sync::RwLock<std::collections::HashMap<std::path::PathBuf, bool>> {
    static CACHE: std::sync::OnceLock<
        std::sync::RwLock<std::collections::HashMap<std::path::PathBuf, bool>>,
    > = std::sync::OnceLock::new();
    CACHE.get_or_init(|| std::sync::RwLock::new(std::collections::HashMap::new()))
}

pub fn invalidate_cloud_cache(path: &std::path::Path) {
    if let Ok(mut map) = cloud_attr_cache().write() {
        map.remove(path);
    }
}

#[cfg(target_os = "windows")]
pub fn is_cloud_placeholder(path: &std::path::Path) -> bool {
    if let Ok(map) = cloud_attr_cache().read() {
        if let Some(&cached) = map.get(path) {
            return cached;
        }
    }
    let res = imp::is_cloud_placeholder(path);
    if let Ok(mut map) = cloud_attr_cache().write() {
        if map.len() > 50_000 {
            map.clear();
        }
        map.insert(path.to_path_buf(), res);
    }
    res
}

#[cfg(not(target_os = "windows"))]
pub fn is_cloud_placeholder(_path: &std::path::Path) -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn list_fixed_drives() -> Vec<std::path::PathBuf> {
    imp::list_fixed_drives()
}

#[cfg(target_os = "windows")]
pub use imp::SingleInstanceGuard;

#[cfg(target_os = "windows")]
pub fn try_acquire_single_instance(
    is_viewer: bool,
    handoff_payload: Option<&str>,
) -> Option<SingleInstanceGuard> {
    imp::try_acquire_single_instance(is_viewer, handoff_payload)
}

#[cfg(target_os = "windows")]
pub fn poll_ipc_payload(is_viewer: bool) -> Option<String> {
    imp::poll_ipc_payload(is_viewer)
}

#[cfg(not(target_os = "windows"))]
pub struct SingleInstanceGuard;

#[cfg(not(target_os = "windows"))]
pub fn try_acquire_single_instance(
    _is_viewer: bool,
    _handoff_payload: Option<&str>,
) -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

#[cfg(not(target_os = "windows"))]
pub fn poll_ipc_payload(_is_viewer: bool) -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
pub fn set_as_wallpaper(path: &std::path::Path) -> Result<(), String> {
    imp::set_wallpaper(path)
}

#[cfg(target_os = "windows")]
pub fn reveal_in_explorer(path: &std::path::Path) {
    imp::reveal_in_explorer(path);
}

#[cfg(target_os = "windows")]
pub fn delete_to_recycle_bin(path: &std::path::Path) -> Result<(), String> {
    imp::delete_to_recycle_bin(path)
}

#[cfg(target_os = "windows")]
pub fn delete_batch_to_recycle_bin(paths: &[std::path::PathBuf]) -> Result<(), String> {
    imp::delete_batch_to_recycle_bin(paths)
}

#[cfg(target_os = "windows")]
pub fn copy_image_to_clipboard(width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    imp::copy_image_to_clipboard(width, height, rgba)
}

#[cfg(not(target_os = "windows"))]
pub fn reveal_in_explorer(_path: &std::path::Path) {}

#[cfg(not(target_os = "windows"))]
pub fn delete_to_recycle_bin(_path: &std::path::Path) -> Result<(), String> {
    Err("仅支持 Windows 平台".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn delete_batch_to_recycle_bin(_paths: &[std::path::PathBuf]) -> Result<(), String> {
    Err("仅支持 Windows 平台".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn copy_image_to_clipboard(_width: u32, _height: u32, _rgba: &[u8]) -> Result<(), String> {
    Err("仅支持 Windows 平台".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn is_context_menu_registered() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn register_context_menu() -> Result<(), String> {
    Err("仅支持 Windows 平台".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn unregister_context_menu() -> Result<(), String> {
    Err("仅支持 Windows 平台".to_owned())
}

#[cfg(not(target_os = "windows"))]
pub fn get_system_accent_color() -> Option<(u8, u8, u8)> {
    None
}

#[cfg(not(target_os = "windows"))]
pub fn is_network_path(_path: &std::path::Path) -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn list_fixed_drives() -> Vec<std::path::PathBuf> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
pub fn set_as_wallpaper(_path: &std::path::Path) -> Result<(), String> {
    Err("仅支持 Windows 平台".to_owned())
}

/// 触发系统云端按需文件（OneDrive 等）下载单个图片到本地，并通过回调报告 0.0..=1.0 进度
pub fn hydrate_cloud_file_with_progress(
    path: &std::path::Path,
    mut on_progress: impl FnMut(f32),
) -> Result<(), String> {
    use std::io::Read;
    let total = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    on_progress(0.05);
    let mut f = std::fs::File::open(path).map_err(|e| format!("打开云端文件失败：{e}"))?;
    let mut buf = [0u8; 65536];
    let mut read_bytes = 0u64;
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                read_bytes += n as u64;
                if total > 0 {
                    on_progress((read_bytes as f32 / total as f32).clamp(0.05, 0.99));
                }
            }
            Err(e) => return Err(format!("下载云端文件失败：{e}")),
        }
    }
    on_progress(1.0);
    invalidate_cloud_cache(path);
    Ok(())
}

/// 快速判断目录本身或其中直接图片文件是否包含云端占位文件
pub fn dir_has_cloud_images(dir: &std::path::Path) -> bool {
    if is_cloud_placeholder(dir) {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.filter_map(Result::ok) {
        let p = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_file())
            && crate::scanner::is_supported_image(&p)
            && is_cloud_placeholder(&p)
        {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
pub fn minimize_window(hwnd: isize) {
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
    }
    unsafe {
        let _ = ShowWindow(hwnd, 6); // SW_MINIMIZE
    }
}

#[cfg(target_os = "windows")]
pub fn is_window_maximized(hwnd: isize) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn IsZoomed(hwnd: isize) -> i32;
    }
    unsafe { IsZoomed(hwnd) != 0 }
}

#[cfg(target_os = "windows")]
pub fn toggle_maximize_window(hwnd: isize) {
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, n_cmd_show: i32) -> i32;
    }
    let cmd = if is_window_maximized(hwnd) { 9 } else { 3 }; // SW_RESTORE / SW_MAXIMIZE
    unsafe {
        let _ = ShowWindow(hwnd, cmd);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn minimize_window(_hwnd: isize) {}

#[cfg(not(target_os = "windows"))]
pub fn is_window_maximized(_hwnd: isize) -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn toggle_maximize_window(_hwnd: isize) {}

static ALLOW_CLOUD_THUMB_DOWNLOAD: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

pub fn set_allow_cloud_thumb_download(allow: bool) {
    ALLOW_CLOUD_THUMB_DOWNLOAD.store(allow, std::sync::atomic::Ordering::Relaxed);
}

pub fn allow_cloud_thumb_download() -> bool {
    ALLOW_CLOUD_THUMB_DOWNLOAD.load(std::sync::atomic::Ordering::Relaxed)
}

/// 从 Windows Shell 获取云端占位文件缩略图（优先仅读本地缓存；允许时回退到仅拉取云端缩略图，不下载原图）
#[cfg(target_os = "windows")]
pub fn get_shell_thumbnail(
    path: &std::path::Path,
    max_edge: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // IID_IShellItemImageFactory: {bcc18b79-ba16-442f-80c4-8a59c30c463b}
    const IID_SHELL_ITEM_IMAGE_FACTORY: Guid = Guid {
        data1: 0xbcc1_8b79,
        data2: 0xba16,
        data3: 0x442f,
        data4: [0x80, 0xc4, 0x8a, 0x59, 0xc3, 0x0c, 0x46, 0x3b],
    };

    #[repr(C)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[repr(C)]
    struct Bitmap {
        bm_type: i32,
        bm_width: i32,
        bm_height: i32,
        bm_width_bytes: i32,
        bm_planes: u16,
        bm_bits_pixel: u16,
        bm_bits: *mut c_void,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const SIIGBF_BIGGERSIZEOK: i32 = 0x0000_0001;
    const SIIGBF_THUMBNAILONLY: i32 = 0x0000_0008;
    const SIIGBF_INCACHEONLY: i32 = 0x0000_0010;
    const DIB_RGB_COLORS: u32 = 0;

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHCreateItemFromParsingName(
            psz_path: *const u16,
            pbc: *mut c_void,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn GetObjectW(h: isize, c: i32, pv: *mut c_void) -> i32;
        fn GetDIBits(
            hdc: isize,
            hbm: isize,
            start: u32,
            c_lines: u32,
            lpv_bits: *mut c_void,
            lpbmi: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
        fn DeleteObject(ho: isize) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: isize) -> isize;
        fn ReleaseDC(hwnd: isize, hdc: isize) -> i32;
    }

    let hr_com = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };
    let need_uninit = hr_com == S_OK || hr_com == S_FALSE;
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _guard = ComGuard(need_uninit);

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut factory: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        SHCreateItemFromParsingName(
            wide.as_ptr(),
            ptr::null_mut(),
            &IID_SHELL_ITEM_IMAGE_FACTORY,
            &mut factory,
        )
    };
    if hr < 0 || factory.is_null() {
        return Err("SHCreateItemFromParsingName 失败".to_owned());
    }

    struct ComObj(*mut c_void);
    impl Drop for ComObj {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtable = *(self.0 as *const *const usize);
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*vtable.add(2));
                    release(self.0);
                }
            }
        }
    }
    let factory_guard = ComObj(factory);

    let mut hbitmap: isize = 0;
    let flags_cache = SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY | SIIGBF_BIGGERSIZEOK;
    let mut hr = unsafe {
        let vtable = *(factory_guard.0 as *const *const usize);
        // IShellItemImageFactory::GetImage vtable index = 3
        let get_image: extern "system" fn(*mut c_void, Size, i32, *mut isize) -> i32 =
            std::mem::transmute(*vtable.add(3));
        get_image(
            factory_guard.0,
            Size {
                cx: max_edge as i32,
                cy: max_edge as i32,
            },
            flags_cache,
            &mut hbitmap,
        )
    };
    if (hr < 0 || hbitmap == 0) && allow_cloud_thumb_download() {
        hbitmap = 0;
        let flags_cloud = SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK;
        hr = unsafe {
            let vtable = *(factory_guard.0 as *const *const usize);
            let get_image: extern "system" fn(*mut c_void, Size, i32, *mut isize) -> i32 =
                std::mem::transmute(*vtable.add(3));
            get_image(
                factory_guard.0,
                Size {
                    cx: max_edge as i32,
                    cy: max_edge as i32,
                },
                flags_cloud,
                &mut hbitmap,
            )
        };
    }
    if hr < 0 || hbitmap == 0 {
        return Err("Shell 缓存中无缩略图".to_owned());
    }

    struct BmpGuard(isize);
    impl Drop for BmpGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe { DeleteObject(self.0) };
            }
        }
    }
    let bmp_guard = BmpGuard(hbitmap);

    let mut bmp = Bitmap {
        bm_type: 0,
        bm_width: 0,
        bm_height: 0,
        bm_width_bytes: 0,
        bm_planes: 0,
        bm_bits_pixel: 0,
        bm_bits: ptr::null_mut(),
    };
    if unsafe {
        GetObjectW(
            bmp_guard.0,
            std::mem::size_of::<Bitmap>() as i32,
            (&mut bmp as *mut Bitmap).cast(),
        )
    } == 0
        || bmp.bm_width <= 0
        || bmp.bm_height <= 0
    {
        return Err("读取缩略图位图信息失败".to_owned());
    }

    let w = bmp.bm_width as u32;
    let h = bmp.bm_height as u32;
    let mut bi = BitmapInfo {
        header: BitmapInfoHeader {
            bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
            bi_width: w as i32,
            bi_height: -(h as i32), // top-down
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: 0, // BI_RGB
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        },
        colors: [0],
    };

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let hdc = unsafe { GetDC(0) };
    let lines = unsafe {
        GetDIBits(
            hdc,
            bmp_guard.0,
            0,
            h,
            pixels.as_mut_ptr().cast(),
            &mut bi,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(0, hdc) };
    if lines == 0 {
        return Err("读取缩略图像素失败".to_owned());
    }

    // BGRA -> RGBA（若全部 alpha 为 0 则视为不透明）
    let mut any_alpha = false;
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        if px[3] != 0 {
            any_alpha = true;
        }
    }
    if !any_alpha {
        for px in pixels.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    Ok((w, h, pixels))
}

#[cfg(not(target_os = "windows"))]
pub fn get_shell_thumbnail(
    _path: &std::path::Path,
    _max_edge: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    Err("仅支持 Windows 平台".to_owned())
}

#[cfg(target_os = "windows")]
pub fn apply_win11_round_by_title(title: &str) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> isize;
    }
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const core::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;

    let wide: Vec<u16> = OsStr::new(title).encode_wide().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), wide.as_ptr());
        if hwnd != 0 {
            let pref: u32 = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&pref as *const u32).cast(),
                std::mem::size_of::<u32>() as u32,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_win11_round_by_title(_title: &str) {}

pub const COMMON_IMAGE_EXTS: &[&str] = &[
    ".jpg", ".jpeg", ".png", ".webp", ".bmp", ".gif", ".ico", ".tif", ".tiff", ".avif", ".heic",
    ".heif",
];

pub const PRO_IMAGE_EXTS: &[&str] = &[
    ".psd", ".svg", ".jxl", ".dng", ".cr2", ".nef", ".arw", ".orf", ".rw2", ".pef", ".raf", ".srw",
];

#[cfg(target_os = "windows")]
pub fn get_associated_exts() -> std::collections::HashSet<String> {
    use std::collections::HashSet;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            h_key: isize,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut isize,
        ) -> i32;
        fn RegEnumValueW(
            h_key: isize,
            dw_index: u32,
            lp_value_name: *mut u16,
            lpcch_value_name: *mut u32,
            lp_reserved: *mut u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> i32;
        fn RegCloseKey(h_key: isize) -> i32;
    }

    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const KEY_READ: u32 = 0x0002_0019;
    const ERROR_SUCCESS: i32 = 0;

    let sub: Vec<u16> = OsStr::new(r"Software\RuPic\Capabilities\FileAssociations")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut hkey: isize = 0;
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return COMMON_IMAGE_EXTS.iter().map(|s| (*s).to_owned()).collect();
    }

    let mut out = HashSet::new();
    let mut index = 0u32;
    loop {
        let mut name_buf = [0u16; 64];
        let mut name_len = name_buf.len() as u32;
        let res = unsafe {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if res != ERROR_SUCCESS {
            break;
        }
        let s = String::from_utf16_lossy(&name_buf[..name_len as usize]).to_ascii_lowercase();
        if !s.is_empty() {
            out.insert(s);
        }
        index += 1;
    }
    unsafe { RegCloseKey(hkey) };
    out
}

#[cfg(not(target_os = "windows"))]
pub fn get_associated_exts() -> std::collections::HashSet<String> {
    COMMON_IMAGE_EXTS.iter().map(|s| (*s).to_owned()).collect()
}

#[cfg(target_os = "windows")]
pub fn apply_file_associations(selected_exts: &[String]) -> Result<(), String> {
    use std::collections::HashSet;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            h_key: isize,
            lp_sub_key: *const u16,
            reserved: u32,
            lp_class: *const u16,
            dw_options: u32,
            sam_desired: u32,
            lp_security_attributes: *const core::ffi::c_void,
            phk_result: *mut isize,
            lpdw_disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            h_key: isize,
            lp_value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            lp_data: *const u8,
            cb_data: u32,
        ) -> i32;
        fn RegDeleteValueW(h_key: isize, lp_value_name: *const u16) -> i32;
        fn RegCloseKey(h_key: isize) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            w_event_id: i32,
            u_flags: u32,
            dw_item1: *const core::ffi::c_void,
            dw_item2: *const core::ffi::c_void,
        );
    }

    const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
    const KEY_WRITE: u32 = 0x0002_0006;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: i32 = 0;

    let wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain(Some(0)).collect() };
    let set_sz = |hkey: isize, name: Option<&str>, val: &str| {
        let nw = name.map(wide);
        let vw = wide(val);
        let len = (vw.len() * 2) as u32;
        unsafe {
            RegSetValueExW(
                hkey,
                nw.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
                0,
                REG_SZ,
                vw.as_ptr().cast(),
                len,
            )
        };
    };
    let open_write = |subkey: &str| -> Result<isize, String> {
        let sw = wide(subkey);
        let mut h: isize = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sw.as_ptr(),
                0,
                ptr::null(),
                0,
                KEY_WRITE,
                ptr::null(),
                &mut h,
                ptr::null_mut(),
            )
        };
        if rc == ERROR_SUCCESS {
            Ok(h)
        } else {
            Err(format!("RegCreateKeyExW failed ({rc})"))
        }
    };

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_str = exe.to_string_lossy();

    let h = open_write(r"Software\Classes\RuPic.Image")?;
    set_sz(h, None, "RuPic Image");
    unsafe { RegCloseKey(h) };
    let h = open_write(r"Software\Classes\RuPic.Image\DefaultIcon")?;
    set_sz(h, None, &format!("\"{exe_str}\",0"));
    unsafe { RegCloseKey(h) };
    let h = open_write(r"Software\Classes\RuPic.Image\shell\open\command")?;
    set_sz(h, None, &format!("\"{exe_str}\" \"%1\""));
    unsafe { RegCloseKey(h) };

    let h = open_write(r"Software\RuPic\Capabilities")?;
    set_sz(h, Some("ApplicationName"), "RuPic");
    set_sz(h, Some("ApplicationDescription"), "Fast Native Rust Image Viewer");
    unsafe { RegCloseKey(h) };

    let h = open_write(r"Software\RegisteredApplications")?;
    set_sz(h, Some("RuPic"), r"Software\RuPic\Capabilities");
    unsafe { RegCloseKey(h) };

    let chosen: HashSet<String> = selected_exts
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let cap_h = open_write(r"Software\RuPic\Capabilities\FileAssociations")?;
    for ext in COMMON_IMAGE_EXTS.iter().chain(PRO_IMAGE_EXTS.iter()) {
        let ew = wide(ext);
        let owp = open_write(&format!(r"Software\Classes\{ext}\OpenWithProgids"))?;
        let prog_w = wide("RuPic.Image");
        if chosen.contains(*ext) {
            set_sz(cap_h, Some(ext), "RuPic.Image");
            set_sz(owp, Some("RuPic.Image"), "");
        } else {
            unsafe {
                RegDeleteValueW(cap_h, ew.as_ptr());
                RegDeleteValueW(owp, prog_w.as_ptr());
            }
        }
        unsafe { RegCloseKey(owp) };
    }
    unsafe {
        RegCloseKey(cap_h);
        SHChangeNotify(0x0800_0000, 0, ptr::null(), ptr::null());
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn apply_file_associations(_selected_exts: &[String]) -> Result<(), String> {
    Err("Windows only".to_owned())
}

pub fn open_windows_default_apps() {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer.exe")
            .arg("ms-settings:defaultapps")
            .spawn();
    }
}

/// 原生 Windows OLE 拖拽文件到其它应用（CF_HDROP + IDataObject + IDropSource + DoDragDrop）
#[cfg(target_os = "windows")]
pub fn start_file_drag(paths: &[std::path::PathBuf]) -> Result<(), String> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering};

    if paths.is_empty() {
        return Ok(());
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    impl PartialEq for Guid {
        fn eq(&self, other: &Self) -> bool {
            self.data1 == other.data1
                && self.data2 == other.data2
                && self.data3 == other.data3
                && self.data4 == other.data4
        }
    }

    const IID_IUNKNOWN: Guid = Guid {
        data1: 0x0000_0000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDATAOBJECT: Guid = Guid {
        data1: 0x0000_010E,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IDROPSOURCE: Guid = Guid {
        data1: 0x0000_0121,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IENUMFORMATETC: Guid = Guid {
        data1: 0x0000_0103,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
    const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
    const E_POINTER: i32 = 0x8000_4003_u32 as i32;
    const DV_E_FORMATETC: i32 = 0x8004_0064_u32 as i32;
    const DRAGDROP_S_DROP: i32 = 0x0004_0100;
    const DRAGDROP_S_CANCEL: i32 = 0x0004_0101;
    const DRAGDROP_S_USEDEFAULTCURSORS: i32 = 0x0004_0102;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_LINK: u32 = 4;
    const MK_LBUTTON: u32 = 0x0001;
    const CF_HDROP: u16 = 15;
    const DVASPECT_CONTENT: u32 = 1;
    const TYMED_HGLOBAL: u32 = 1;
    const DATADIR_GET: u32 = 1;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const GMEM_ZEROINIT: u32 = 0x0040;

    #[repr(C)]
    #[derive(Clone, Copy)]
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
        hglobal: isize,
        p_unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct DropFiles {
        p_files: u32,
        pt_x: i32,
        pt_y: i32,
        f_nc: i32,
        f_wide: i32,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(pv_reserved: *mut c_void) -> i32;
        fn OleUninitialize();
        fn DoDragDrop(
            p_data_obj: *mut c_void,
            p_drop_source: *mut c_void,
            dw_ok_effects: u32,
            pdw_effect: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> isize;
        fn GlobalLock(h_mem: isize) -> *mut u8;
        fn GlobalUnlock(h_mem: isize) -> i32;
        fn GlobalFree(h_mem: isize) -> isize;
    }

    fn build_hdrop(paths: &[std::path::PathBuf]) -> isize {
        let mut wide: Vec<u16> = Vec::new();
        for p in paths {
            wide.extend(p.as_os_str().encode_wide());
            wide.push(0);
        }
        wide.push(0);
        let hdr_size = std::mem::size_of::<DropFiles>();
        let total = hdr_size + wide.len() * 2;
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total);
            if h == 0 {
                return 0;
            }
            let ptr = GlobalLock(h);
            if ptr.is_null() {
                GlobalFree(h);
                return 0;
            }
            let df = DropFiles {
                p_files: hdr_size as u32,
                pt_x: 0,
                pt_y: 0,
                f_nc: 0,
                f_wide: 1,
            };
            ptr::copy_nonoverlapping(&df as *const DropFiles as *const u8, ptr, hdr_size);
            ptr::copy_nonoverlapping(
                wide.as_ptr() as *const u8,
                ptr.add(hdr_size),
                wide.len() * 2,
            );
            GlobalUnlock(h);
            h
        }
    }

    fn hdrop_format() -> FormatEtc {
        FormatEtc {
            cf_format: CF_HDROP,
            ptd: ptr::null_mut(),
            dw_aspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL,
        }
    }

    // --- IEnumFORMATETC ---
    #[repr(C)]
    struct EnumFmtVtbl {
        query_interface: extern "system" fn(*mut EnumFmtObj, *const Guid, *mut *mut c_void) -> i32,
        add_ref: extern "system" fn(*mut EnumFmtObj) -> u32,
        release: extern "system" fn(*mut EnumFmtObj) -> u32,
        next: extern "system" fn(*mut EnumFmtObj, u32, *mut FormatEtc, *mut u32) -> i32,
        skip: extern "system" fn(*mut EnumFmtObj, u32) -> i32,
        reset: extern "system" fn(*mut EnumFmtObj) -> i32,
        clone: extern "system" fn(*mut EnumFmtObj, *mut *mut c_void) -> i32,
    }

    #[repr(C)]
    struct EnumFmtObj {
        vtbl: *const EnumFmtVtbl,
        refs: AtomicU32,
        index: AtomicU32,
    }

    extern "system" fn ef_qi(this: *mut EnumFmtObj, riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
        unsafe {
            if ppv.is_null() {
                return E_POINTER;
            }
            if *riid == IID_IUNKNOWN || *riid == IID_IENUMFORMATETC {
                *ppv = this as *mut c_void;
                ef_addref(this);
                S_OK
            } else {
                *ppv = ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    extern "system" fn ef_addref(this: *mut EnumFmtObj) -> u32 {
        unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
    }
    extern "system" fn ef_release(this: *mut EnumFmtObj) -> u32 {
        unsafe {
            let prev = (*this).refs.fetch_sub(1, Ordering::Release);
            if prev == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                drop(Box::from_raw(this));
            }
            prev - 1
        }
    }
    extern "system" fn ef_next(
        this: *mut EnumFmtObj,
        celt: u32,
        rgelt: *mut FormatEtc,
        fetched: *mut u32,
    ) -> i32 {
        unsafe {
            let idx = (*this).index.load(Ordering::Relaxed);
            if celt > 0 && idx == 0 && !rgelt.is_null() {
                *rgelt = hdrop_format();
                (*this).index.store(1, Ordering::Relaxed);
                if !fetched.is_null() {
                    *fetched = 1;
                }
                if celt == 1 { S_OK } else { S_FALSE }
            } else {
                if !fetched.is_null() {
                    *fetched = 0;
                }
                S_FALSE
            }
        }
    }
    extern "system" fn ef_skip(this: *mut EnumFmtObj, celt: u32) -> i32 {
        unsafe {
            let next = (*this).index.load(Ordering::Relaxed).saturating_add(celt);
            (*this).index.store(next.min(1), Ordering::Relaxed);
            if next <= 1 { S_OK } else { S_FALSE }
        }
    }
    extern "system" fn ef_reset(this: *mut EnumFmtObj) -> i32 {
        unsafe {
            (*this).index.store(0, Ordering::Relaxed);
            S_OK
        }
    }
    extern "system" fn ef_clone(this: *mut EnumFmtObj, ppv: *mut *mut c_void) -> i32 {
        unsafe {
            if ppv.is_null() {
                return E_POINTER;
            }
            let obj = Box::new(EnumFmtObj {
                vtbl: &ENUM_FMT_VTBL,
                refs: AtomicU32::new(1),
                index: AtomicU32::new((*this).index.load(Ordering::Relaxed)),
            });
            *ppv = Box::into_raw(obj) as *mut c_void;
            S_OK
        }
    }

    static ENUM_FMT_VTBL: EnumFmtVtbl = EnumFmtVtbl {
        query_interface: ef_qi,
        add_ref: ef_addref,
        release: ef_release,
        next: ef_next,
        skip: ef_skip,
        reset: ef_reset,
        clone: ef_clone,
    };

    // --- IDropSource ---
    #[repr(C)]
    struct DropSourceVtbl {
        query_interface: extern "system" fn(*mut DropSourceObj, *const Guid, *mut *mut c_void) -> i32,
        add_ref: extern "system" fn(*mut DropSourceObj) -> u32,
        release: extern "system" fn(*mut DropSourceObj) -> u32,
        query_continue_drag: extern "system" fn(*mut DropSourceObj, i32, u32) -> i32,
        give_feedback: extern "system" fn(*mut DropSourceObj, u32) -> i32,
    }

    #[repr(C)]
    struct DropSourceObj {
        vtbl: *const DropSourceVtbl,
        refs: AtomicU32,
    }

    extern "system" fn ds_qi(this: *mut DropSourceObj, riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
        unsafe {
            if ppv.is_null() {
                return E_POINTER;
            }
            if *riid == IID_IUNKNOWN || *riid == IID_IDROPSOURCE {
                *ppv = this as *mut c_void;
                ds_addref(this);
                S_OK
            } else {
                *ppv = ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    extern "system" fn ds_addref(this: *mut DropSourceObj) -> u32 {
        unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
    }
    extern "system" fn ds_release(this: *mut DropSourceObj) -> u32 {
        unsafe {
            let prev = (*this).refs.fetch_sub(1, Ordering::Release);
            if prev == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                drop(Box::from_raw(this));
            }
            prev - 1
        }
    }
    extern "system" fn ds_query_continue(_this: *mut DropSourceObj, esc: i32, grf_key: u32) -> i32 {
        if esc != 0 {
            DRAGDROP_S_CANCEL
        } else if (grf_key & MK_LBUTTON) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    extern "system" fn ds_give_feedback(_this: *mut DropSourceObj, _effect: u32) -> i32 {
        DRAGDROP_S_USEDEFAULTCURSORS
    }

    static DROP_SOURCE_VTBL: DropSourceVtbl = DropSourceVtbl {
        query_interface: ds_qi,
        add_ref: ds_addref,
        release: ds_release,
        query_continue_drag: ds_query_continue,
        give_feedback: ds_give_feedback,
    };

    // --- IDataObject ---
    #[repr(C)]
    struct DataObjVtbl {
        query_interface: extern "system" fn(*mut DataObj, *const Guid, *mut *mut c_void) -> i32,
        add_ref: extern "system" fn(*mut DataObj) -> u32,
        release: extern "system" fn(*mut DataObj) -> u32,
        get_data: extern "system" fn(*mut DataObj, *const FormatEtc, *mut StgMedium) -> i32,
        get_data_here: extern "system" fn(*mut DataObj, *const FormatEtc, *mut StgMedium) -> i32,
        query_get_data: extern "system" fn(*mut DataObj, *const FormatEtc) -> i32,
        get_canonical_format_etc: extern "system" fn(*mut DataObj, *const FormatEtc, *mut FormatEtc) -> i32,
        set_data: extern "system" fn(*mut DataObj, *const FormatEtc, *const StgMedium, i32) -> i32,
        enum_format_etc: extern "system" fn(*mut DataObj, u32, *mut *mut c_void) -> i32,
        d_advise: extern "system" fn(*mut DataObj, *const FormatEtc, u32, *mut c_void, *mut u32) -> i32,
        d_unadvise: extern "system" fn(*mut DataObj, u32) -> i32,
        enum_d_advise: extern "system" fn(*mut DataObj, *mut *mut c_void) -> i32,
    }

    #[repr(C)]
    struct DataObj {
        vtbl: *const DataObjVtbl,
        refs: AtomicU32,
        paths: Vec<std::path::PathBuf>,
    }

    extern "system" fn do_qi(this: *mut DataObj, riid: *const Guid, ppv: *mut *mut c_void) -> i32 {
        unsafe {
            if ppv.is_null() {
                return E_POINTER;
            }
            if *riid == IID_IUNKNOWN || *riid == IID_IDATAOBJECT {
                *ppv = this as *mut c_void;
                do_addref(this);
                S_OK
            } else {
                *ppv = ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }
    extern "system" fn do_addref(this: *mut DataObj) -> u32 {
        unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
    }
    extern "system" fn do_release(this: *mut DataObj) -> u32 {
        unsafe {
            let prev = (*this).refs.fetch_sub(1, Ordering::Release);
            if prev == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                drop(Box::from_raw(this));
            }
            prev - 1
        }
    }
    extern "system" fn do_get_data(this: *mut DataObj, fmt: *const FormatEtc, med: *mut StgMedium) -> i32 {
        unsafe {
            if fmt.is_null() || med.is_null() {
                return E_POINTER;
            }
            if (*fmt).cf_format != CF_HDROP || ((*fmt).tymed & TYMED_HGLOBAL) == 0 {
                return DV_E_FORMATETC;
            }
            let h = build_hdrop(&(*this).paths);
            if h == 0 {
                return E_NOTIMPL;
            }
            *med = StgMedium {
                tymed: TYMED_HGLOBAL,
                hglobal: h,
                p_unk_for_release: ptr::null_mut(),
            };
            S_OK
        }
    }
    extern "system" fn do_get_data_here(_this: *mut DataObj, _fmt: *const FormatEtc, _med: *mut StgMedium) -> i32 {
        E_NOTIMPL
    }
    extern "system" fn do_query_get_data(_this: *mut DataObj, fmt: *const FormatEtc) -> i32 {
        unsafe {
            if !fmt.is_null() && (*fmt).cf_format == CF_HDROP && ((*fmt).tymed & TYMED_HGLOBAL) != 0 {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }
    }
    extern "system" fn do_canonical(_this: *mut DataObj, fmt_in: *const FormatEtc, fmt_out: *mut FormatEtc) -> i32 {
        unsafe {
            if fmt_in.is_null() || fmt_out.is_null() {
                return E_POINTER;
            }
            *fmt_out = *fmt_in;
            (*fmt_out).ptd = ptr::null_mut();
            S_OK
        }
    }
    extern "system" fn do_set_data(_this: *mut DataObj, _fmt: *const FormatEtc, _med: *const StgMedium, _release: i32) -> i32 {
        E_NOTIMPL
    }
    extern "system" fn do_enum_fmt(_this: *mut DataObj, dir: u32, ppv: *mut *mut c_void) -> i32 {
        unsafe {
            if ppv.is_null() {
                return E_POINTER;
            }
            if dir != DATADIR_GET {
                *ppv = ptr::null_mut();
                return E_NOTIMPL;
            }
            let obj = Box::new(EnumFmtObj {
                vtbl: &ENUM_FMT_VTBL,
                refs: AtomicU32::new(1),
                index: AtomicU32::new(0),
            });
            *ppv = Box::into_raw(obj) as *mut c_void;
            S_OK
        }
    }
    extern "system" fn do_advise(_this: *mut DataObj, _fmt: *const FormatEtc, _advf: u32, _sink: *mut c_void, _conn: *mut u32) -> i32 {
        E_NOTIMPL
    }
    extern "system" fn do_unadvise(_this: *mut DataObj, _conn: u32) -> i32 {
        E_NOTIMPL
    }
    extern "system" fn do_enum_advise(_this: *mut DataObj, _ppv: *mut *mut c_void) -> i32 {
        E_NOTIMPL
    }

    static DATA_OBJ_VTBL: DataObjVtbl = DataObjVtbl {
        query_interface: do_qi,
        add_ref: do_addref,
        release: do_release,
        get_data: do_get_data,
        get_data_here: do_get_data_here,
        query_get_data: do_query_get_data,
        get_canonical_format_etc: do_canonical,
        set_data: do_set_data,
        enum_format_etc: do_enum_fmt,
        d_advise: do_advise,
        d_unadvise: do_unadvise,
        enum_d_advise: do_enum_advise,
    };

    unsafe {
        let ole_hr = OleInitialize(ptr::null_mut());
        let data_obj = Box::into_raw(Box::new(DataObj {
            vtbl: &DATA_OBJ_VTBL,
            refs: AtomicU32::new(1),
            paths: paths.to_vec(),
        }));
        let drop_src = Box::into_raw(Box::new(DropSourceObj {
            vtbl: &DROP_SOURCE_VTBL,
            refs: AtomicU32::new(1),
        }));
        let mut effect = 0u32;
        let _ = DoDragDrop(
            data_obj as *mut c_void,
            drop_src as *mut c_void,
            DROPEFFECT_COPY | DROPEFFECT_LINK,
            &mut effect,
        );
        do_release(data_obj);
        ds_release(drop_src);
        if ole_hr == S_OK || ole_hr == S_FALSE {
            OleUninitialize();
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn start_file_drag(_paths: &[std::path::PathBuf]) -> Result<(), String> {
    Ok(())
}
