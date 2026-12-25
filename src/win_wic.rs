//! Windows WIC (Windows Imaging Component) 原生解码器
//! 通过轻量 COM vtable FFI 调用 IWICImagingFactory，无需引入庞大的 windows-rs 依赖。
//! 支持 HEIC/HEIF/HIF、AVIF、JXR/WDP/HDP、特殊压缩 TIFF 以及部分相机 RAW 等系统编解码器。

use std::path::Path;

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    // {cacaf262-9370-4615-a13b-9f5539da4c0a}
    const CLSID_WIC_IMAGING_FACTORY: Guid = Guid {
        data1: 0xcaca_f262,
        data2: 0x9370,
        data3: 0x4615,
        data4: [0xa1, 0x3b, 0x9f, 0x55, 0x39, 0xda, 0x4c, 0x0a],
    };

    // {ec5ec8a9-c395-4314-9c77-54d7a935ff70}
    const IID_IWIC_IMAGING_FACTORY: Guid = Guid {
        data1: 0xec5e_c8a9,
        data2: 0xc395,
        data3: 0x4314,
        data4: [0x9c, 0x77, 0x54, 0xd7, 0xa9, 0x35, 0xff, 0x70],
    };

    // {f5c7ad2d-6a8d-43dd-a7a8-a29935261ae9} (32bppRGBA)
    const GUID_WIC_PIXEL_FORMAT_32BPP_RGBA: Guid = Guid {
        data1: 0xf5c7_ad2d,
        data2: 0x6a8d,
        data3: 0x43dd,
        data4: [0xa7, 0xa8, 0xa2, 0x99, 0x35, 0x26, 0x1a, 0xe9],
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const GENERIC_READ: u32 = 0x8000_0000;
    const WIC_DECODE_METADATA_CACHE_ON_DEMAND: u32 = 0;
    const WIC_BITMAP_DITHER_TYPE_NONE: u32 = 0;
    const WIC_BITMAP_PALETTE_TYPE_CUSTOM: u32 = 0;

    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;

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
    }

    struct ComInitGuard {
        should_uninit: bool,
    }

    impl ComInitGuard {
        fn new() -> Result<Self, String> {
            let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_MULTITHREADED) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                // 当前线程已由其他组件（如 winit/rfd）以 STA 初始化，直接复用
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                Err(format!("COM 初始化失败 (0x{:08X})", hr as u32))
            }
        }
    }

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct ComPtr {
        ptr: *mut c_void,
    }

    impl ComPtr {
        fn new(ptr: *mut c_void) -> Option<Self> {
            if ptr.is_null() {
                None
            } else {
                Some(Self { ptr })
            }
        }

        fn vtable(&self) -> *const usize {
            unsafe { *(self.ptr as *const *const usize) }
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe {
                    let release: extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(*self.vtable().add(2));
                    release(self.ptr);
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

    fn create_factory() -> Result<ComPtr, String> {
        let mut factory: *mut c_void = ptr::null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_WIC_IMAGING_FACTORY,
                ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IWIC_IMAGING_FACTORY,
                &mut factory,
            )
        };
        if hr < 0 {
            return Err(format!("创建 WIC 工厂失败 (0x{:08X})", hr as u32));
        }
        ComPtr::new(factory).ok_or_else(|| "WIC 工厂指针为空".to_owned())
    }

    fn create_decoder(factory: &ComPtr, path: &Path) -> Result<ComPtr, String> {
        let wide = to_wide(&path.to_string_lossy());
        let mut decoder: *mut c_void = ptr::null_mut();
        // IWICImagingFactory::CreateDecoderFromFilename vtable index = 3
        let hr = unsafe {
            let func: extern "system" fn(
                *mut c_void,
                *const u16,
                *const Guid,
                u32,
                u32,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(*factory.vtable().add(3));
            func(
                factory.ptr,
                wide.as_ptr(),
                ptr::null(),
                GENERIC_READ,
                WIC_DECODE_METADATA_CACHE_ON_DEMAND,
                &mut decoder,
            )
        };
        if hr < 0 {
            return Err(format!("WIC 打开文件失败 (0x{:08X})", hr as u32));
        }
        ComPtr::new(decoder).ok_or_else(|| "WIC 解码器指针为空".to_owned())
    }

    fn get_frame_count(decoder: &ComPtr) -> usize {
        let mut count: u32 = 1;
        // IWICBitmapDecoder::GetFrameCount vtable index = 12
        let hr = unsafe {
            let func: extern "system" fn(*mut c_void, *mut u32) -> i32 =
                std::mem::transmute(*decoder.vtable().add(12));
            func(decoder.ptr, &mut count)
        };
        if hr >= 0 && count > 0 {
            count as usize
        } else {
            1
        }
    }

    fn get_frame(decoder: &ComPtr, index: u32) -> Result<ComPtr, String> {
        let mut frame: *mut c_void = ptr::null_mut();
        // IWICBitmapDecoder::GetFrame vtable index = 13
        let hr = unsafe {
            let func: extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
                std::mem::transmute(*decoder.vtable().add(13));
            func(decoder.ptr, index, &mut frame)
        };
        if hr < 0 {
            return Err(format!("WIC 读取帧失败 (0x{:08X})", hr as u32));
        }
        ComPtr::new(frame).ok_or_else(|| "WIC 帧指针为空".to_owned())
    }

    fn get_size(source: &ComPtr) -> Result<(u32, u32), String> {
        let mut w: u32 = 0;
        let mut h: u32 = 0;
        // IWICBitmapSource::GetSize vtable index = 3
        let hr = unsafe {
            let func: extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32 =
                std::mem::transmute(*source.vtable().add(3));
            func(source.ptr, &mut w, &mut h)
        };
        if hr < 0 || w == 0 || h == 0 {
            return Err(format!("WIC 读取尺寸失败 (0x{:08X})", hr as u32));
        }
        Ok((w, h))
    }

    pub fn read_dimensions_wic(path: &Path) -> Result<(u32, u32), String> {
        let _com = ComInitGuard::new()?;
        let factory = create_factory()?;
        let decoder = create_decoder(&factory, path)?;
        let frame = get_frame(&decoder, 0)?;
        get_size(&frame)
    }

    pub fn decode_image_wic(
        path: &Path,
        requested_page: usize,
    ) -> Result<(u32, u32, Vec<u8>, usize, usize), String> {
        let (w, h, _, _, rgba, count, page) =
            decode_image_wic_scaled(path, requested_page, 0, 0)?;
        Ok((w, h, rgba, count, page))
    }

    pub fn decode_image_wic_scaled(
        path: &Path,
        requested_page: usize,
        max_edge: u32,
        max_pixels: u64,
    ) -> Result<(u32, u32, u32, u32, Vec<u8>, usize, usize), String> {
        const WIC_BITMAP_INTERPOLATION_MODE_FANT: u32 = 3;

        let _com = ComInitGuard::new()?;
        let factory = create_factory()?;
        let decoder = create_decoder(&factory, path)?;

        let count = get_frame_count(&decoder);
        let target_page = requested_page.min(count.saturating_sub(1));
        let frame = get_frame(&decoder, target_page as u32)?;
        let (orig_w, orig_h) = get_size(&frame)?;

        let (tw, th, source_ptr) = if let Some(target_edge) =
            crate::image_loader::compute_safe_display_edge(orig_w, orig_h, max_edge, max_pixels)
        {
            let scale = target_edge as f64 / orig_w.max(orig_h) as f64;
            let sw = ((orig_w as f64 * scale).round() as u32).max(1);
            let sh = ((orig_h as f64 * scale).round() as u32).max(1);

            // IWICImagingFactory::CreateBitmapScaler vtable index = 11
            let mut scaler_raw: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                let func: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                    std::mem::transmute(*factory.vtable().add(11));
                func(factory.ptr, &mut scaler_raw)
            };
            if hr >= 0 {
                if let Some(scaler) = ComPtr::new(scaler_raw) {
                    // IWICBitmapScaler::Initialize vtable index = 8
                    let hr_init = unsafe {
                        let func: extern "system" fn(
                            *mut c_void,
                            *mut c_void,
                            u32,
                            u32,
                            u32,
                        ) -> i32 = std::mem::transmute(*scaler.vtable().add(8));
                        func(
                            scaler.ptr,
                            frame.ptr,
                            sw,
                            sh,
                            WIC_BITMAP_INTERPOLATION_MODE_FANT,
                        )
                    };
                    if hr_init >= 0 {
                        (sw, sh, Some(scaler))
                    } else {
                        (orig_w, orig_h, None)
                    }
                } else {
                    (orig_w, orig_h, None)
                }
            } else {
                (orig_w, orig_h, None)
            }
        } else {
            (orig_w, orig_h, None)
        };

        // IWICImagingFactory::CreateFormatConverter vtable index = 10
        let mut converter_raw: *mut c_void = ptr::null_mut();
        let hr = unsafe {
            let func: extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                std::mem::transmute(*factory.vtable().add(10));
            func(factory.ptr, &mut converter_raw)
        };
        if hr < 0 {
            return Err(format!("WIC 创建格式转换器失败 (0x{:08X})", hr as u32));
        }
        let converter =
            ComPtr::new(converter_raw).ok_or_else(|| "WIC 格式转换器指针为空".to_owned())?;

        let src = source_ptr
            .as_ref()
            .map_or(frame.ptr, |s| s.ptr);

        // IWICFormatConverter::Initialize vtable index = 8
        let hr = unsafe {
            let func: extern "system" fn(
                *mut c_void,
                *mut c_void,
                *const Guid,
                u32,
                *mut c_void,
                f64,
                u32,
            ) -> i32 = std::mem::transmute(*converter.vtable().add(8));
            func(
                converter.ptr,
                src,
                &GUID_WIC_PIXEL_FORMAT_32BPP_RGBA,
                WIC_BITMAP_DITHER_TYPE_NONE,
                ptr::null_mut(),
                0.0,
                WIC_BITMAP_PALETTE_TYPE_CUSTOM,
            )
        };
        if hr < 0 {
            return Err(format!("WIC 像素格式转换失败 (0x{:08X})", hr as u32));
        }

        let stride = (tw as usize)
            .checked_mul(4)
            .ok_or_else(|| "WIC 图像尺寸溢出".to_owned())?;
        let total_bytes = stride
            .checked_mul(th as usize)
            .ok_or_else(|| "WIC 图像内存溢出".to_owned())?;
        let mut rgba = vec![0u8; total_bytes];

        // IWICBitmapSource::CopyPixels vtable index = 7
        let hr = unsafe {
            let func: extern "system" fn(
                *mut c_void,
                *const c_void,
                u32,
                u32,
                *mut u8,
            ) -> i32 = std::mem::transmute(*converter.vtable().add(7));
            func(
                converter.ptr,
                ptr::null(),
                stride as u32,
                total_bytes as u32,
                rgba.as_mut_ptr(),
            )
        };
        if hr < 0 {
            return Err(format!("WIC 拷贝像素失败 (0x{:08X})", hr as u32));
        }

        Ok((tw, th, orig_w, orig_h, rgba, count, target_page))
    }
}

#[cfg(target_os = "windows")]
pub fn decode_image_wic(
    path: &Path,
    requested_page: usize,
) -> Result<(u32, u32, Vec<u8>, usize, usize), String> {
    imp::decode_image_wic(path, requested_page)
}

#[cfg(not(target_os = "windows"))]
pub fn decode_image_wic(
    _path: &Path,
    _requested_page: usize,
) -> Result<(u32, u32, Vec<u8>, usize, usize), String> {
    Err("WIC 解码仅在 Windows 平台可用".to_owned())
}

#[cfg(target_os = "windows")]
pub fn decode_image_wic_scaled(
    path: &Path,
    requested_page: usize,
    max_edge: u32,
    max_pixels: u64,
) -> Result<(u32, u32, u32, u32, Vec<u8>, usize, usize), String> {
    imp::decode_image_wic_scaled(path, requested_page, max_edge, max_pixels)
}

#[cfg(not(target_os = "windows"))]
pub fn decode_image_wic_scaled(
    _path: &Path,
    _requested_page: usize,
    _max_edge: u32,
    _max_pixels: u64,
) -> Result<(u32, u32, u32, u32, Vec<u8>, usize, usize), String> {
    Err("WIC 缩放解码仅在 Windows 平台可用".to_owned())
}

#[cfg(target_os = "windows")]
pub fn read_dimensions_wic(path: &Path) -> Result<(u32, u32), String> {
    imp::read_dimensions_wic(path)
}

#[cfg(not(target_os = "windows"))]
pub fn read_dimensions_wic(_path: &Path) -> Result<(u32, u32), String> {
    Err("WIC 尺寸读取仅在 Windows 平台可用".to_owned())
}
