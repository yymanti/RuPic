use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn in_round_rect(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, rl: f32, rr: f32) -> bool {
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let r = if px < (x0 + x1) * 0.5 { rl } else { rr };
    if r <= 0.0 {
        return true;
    }
    let cx = if px < x0 + r {
        x0 + r
    } else if px > x1 - r {
        x1 - r
    } else {
        return true;
    };
    let cy = if py < y0 + r {
        y0 + r
    } else if py > y1 - r {
        y1 - r
    } else {
        return true;
    };
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= r * r
}

fn render_icon_dib(size: u32) -> Vec<u8> {
    let mut bgra = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = (x as f32 + (sx as f32 + 0.5) * 0.25) / size as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) * 0.25) / size as f32;
                    if !in_round_rect(u, v, 0.02, 0.02, 0.98, 0.98, 0.23, 0.23) {
                        continue;
                    }
                    let lx = u - 0.5;
                    let ly = v - 0.5;
                    let stem = in_round_rect(lx, ly, -0.26, -0.29, -0.12, 0.29, 0.03, 0.03);
                    let bowl = in_round_rect(lx, ly, -0.26, -0.29, 0.25, 0.04, 0.03, 0.165);
                    let hole = in_round_rect(lx, ly, -0.12, -0.165, 0.11, -0.085, 0.0, 0.04);
                    let dx = lx - 0.155;
                    let dy = ly - 0.19;
                    let dot = dx * dx + dy * dy <= 0.10 * 0.10;

                    let (r, g, b) = if dot {
                        (255.0, 122.0, 24.0)
                    } else if (stem || bowl) && !hole {
                        (255.0, 255.0, 255.0)
                    } else {
                        (18.0, 18.0, 22.0)
                    };
                    acc[0] += b;
                    acc[1] += g;
                    acc[2] += r;
                    acc[3] += 255.0;
                }
            }
            // BMP/ICO DIB rows are stored bottom-to-top
            let dst_y = size - 1 - y;
            let idx = ((dst_y * size + x) * 4) as usize;
            let n = 16.0;
            bgra[idx] = (acc[0] / n).round() as u8;
            bgra[idx + 1] = (acc[1] / n).round() as u8;
            bgra[idx + 2] = (acc[2] / n).round() as u8;
            bgra[idx + 3] = (acc[3] / n).round() as u8;
        }
    }

    let and_stride = size.div_ceil(32) * 4;
    let and_mask_len = (and_stride * size) as usize;
    let mut dib = Vec::with_capacity(40 + bgra.len() + and_mask_len);
    // BITMAPINFOHEADER (40 bytes)
    dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
    dib.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    dib.extend_from_slice(&(bgra.len() as u32).to_le_bytes()); // biSizeImage
    dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant
    dib.extend_from_slice(&bgra);
    dib.resize(dib.len() + and_mask_len, 0);
    dib
}

fn write_ico(path: &Path, sizes: &[u32]) {
    let images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&s| (s, render_icon_dib(s))).collect();
    let mut ico = Vec::new();
    // ICONDIR
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = icon
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());

    let mut offset = 6u32 + 16u32 * images.len() as u32;
    for (s, dib) in &images {
        let dim = if *s >= 256 { 0u8 } else { *s as u8 };
        ico.push(dim); // width
        ico.push(dim); // height
        ico.push(0); // color count
        ico.push(0); // reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bit count
        ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset += dib.len() as u32;
    }
    for (_, dib) in &images {
        ico.extend_from_slice(dib);
    }
    fs::write(path, ico).expect("failed to write rupic.ico");
}

fn find_rc_exe() -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let ico_path = out_dir.join("rupic.ico");
    let rc_path = out_dir.join("rupic.rc");
    let res_path = out_dir.join("rupic.res");

    write_ico(&ico_path, &[16, 32, 48, 64, 256]);
    fs::write(&rc_path, "1 ICON \"rupic.ico\"\n").expect("failed to write rupic.rc");

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; skipping Windows icon embedding");
        return;
    };

    let status = Command::new(rc_exe)
        .current_dir(&out_dir)
        .args(["/nologo", "/fo", "rupic.res", "rupic.rc"])
        .status()
        .expect("failed to invoke rc.exe");

    if status.success() {
        println!("cargo:rustc-link-arg-bin=rupic={}", res_path.display());
    } else {
        println!("cargo:warning=rc.exe failed with status {status}");
    }
}
