//! 超大 TIFF 流式解码
//!
//! 旧实现会一次性 `read_image()` 整张图，再整体转换为 f32 归一化缓冲（原始数据 ×4 字节），
//! 再转换为 RGBA8、克隆、保留原图……一张 5 GB 的 TIFF 峰值内存可达 30 GB 以上。
//!
//! 本模块改为按条带 / 瓦片逐块解码并即时降采样到显示分辨率：
//! - 内存占用 ≈ 输出缓冲 + 每个工作线程一个块，与原图尺寸无关；
//! - 多线程（rayon）并行解码各块；
//! - 条带图仅解码包含采样行的条带，未压缩条带直接按行读取文件，无需读完整个文件；
//! - 若文件内含金字塔缩略层（NewSubfileType=1），优先从最接近目标尺寸的层解码；
//! - 局部 1:1 放大时按需仅解码可见区域（`TileSource::decode_region`）。

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rayon::prelude::*;
use tiff::decoder::{ChunkType, Decoder, DecodingResult, Limits};
use tiff::tags::{ByteOrder, Tag};
use tiff::ColorType;

type Dec = Decoder<BufReader<File>>;

/// 统计采样网格（用于 16-bit / 浮点等需要全局范围的格式），以及最多参与统计的块数
const STATS_GRID: i64 = 24;
const STATS_MAX_CHUNKS: usize = 640;
/// 局部细节区域最大允许解码的原图像素数（超过时显示纹理已足够清晰）
pub const MAX_REGION_DECODE_PIXELS: f64 = 160_000_000.0;

fn open_at(path: &Path, ifd_index: usize) -> Result<Dec, String> {
    let file = File::open(path).map_err(|e| format!("无法打开 TIFF 文件: {e}"))?;
    let mut dec = Decoder::new(BufReader::with_capacity(256 * 1024, file))
        .map_err(|e| format!("TIFF 解析失败: {e}"))?
        .with_limits(Limits::unlimited());
    if ifd_index > 0 {
        dec.seek_to_image(ifd_index)
            .map_err(|e| format!("无法跳转到 TIFF 第 {} 个图像目录: {e}", ifd_index + 1))?;
    }
    Ok(dec)
}

#[derive(Debug, Clone, Copy)]
struct IfdSummary {
    width: u32,
    height: u32,
    subfile: u32,
}

impl IfdSummary {
    fn is_reduced(&self) -> bool {
        self.subfile & 1 != 0
    }
    fn is_mask(&self) -> bool {
        self.subfile & 4 != 0
    }
}

struct TiffProbe {
    ifds: Vec<IfdSummary>,
    /// 逻辑页 → IFD 索引（跳过金字塔缩略层与透明蒙版）
    pages: Vec<usize>,
}

fn probe(path: &Path) -> Result<TiffProbe, String> {
    let mut dec = open_at(path, 0)?;
    let mut ifds = Vec::new();
    loop {
        let (w, h) = dec.dimensions().unwrap_or((0, 0));
        let subfile = dec
            .find_tag_unsigned::<u32>(Tag::NewSubfileType)
            .ok()
            .flatten()
            .unwrap_or(0);
        ifds.push(IfdSummary {
            width: w,
            height: h,
            subfile,
        });
        if !dec.more_images() || ifds.len() >= 4096 {
            break;
        }
        if dec.next_image().is_err() {
            break;
        }
    }
    let mut pages: Vec<usize> = ifds
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.is_reduced() && !s.is_mask() && s.width > 0 && s.height > 0)
        .map(|(i, _)| i)
        .collect();
    if pages.is_empty() {
        pages = (0..ifds.len()).collect();
    }
    Ok(TiffProbe { ifds, pages })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F16,
    F32,
    F64,
}

fn kind_of(bits: u8, sample_format: u16) -> Option<Kind> {
    match sample_format {
        2 => match bits {
            8 => Some(Kind::I8),
            16 => Some(Kind::I16),
            32 => Some(Kind::I32),
            64 => Some(Kind::I64),
            _ => None,
        },
        3 => match bits {
            16 => Some(Kind::F16),
            32 => Some(Kind::F32),
            64 => Some(Kind::F64),
            _ => None,
        },
        _ => match bits {
            1 | 2 | 4 | 8 => Some(Kind::U8),
            16 => Some(Kind::U16),
            32 => Some(Kind::U32),
            64 => Some(Kind::U64),
            _ => None,
        },
    }
}

fn color_samples(color: ColorType) -> Option<usize> {
    Some(match color {
        ColorType::Gray(_) => 1,
        ColorType::GrayA(_) => 2,
        ColorType::RGB(_) => 3,
        ColorType::RGBA(_) => 4,
        ColorType::CMYK(_) => 4,
        ColorType::CMYKA(_) => 5,
        ColorType::YCbCr(_) => 3,
        ColorType::Lab(_) => 3,
        ColorType::Palette(_) => 1,
        ColorType::Multiband { num_samples, .. } => num_samples as usize,
        _ => return None,
    })
}

/// 未压缩条带：可直接按行从文件读取，无需整条带解码
#[derive(Debug, Clone)]
struct DirectStrips {
    offsets: Vec<u64>,
    row_bytes: usize,
    big_endian: bool,
}

#[derive(Debug, Clone)]
pub struct IfdInfo {
    ifd_index: usize,
    width: u32,
    height: u32,
    color: ColorType,
    spp: usize,
    bits: u8,
    kind: Kind,
    planar: bool,
    chunk_w: u32,
    chunk_h: u32,
    chunks_across: u32,
    chunks_down: u32,
    palette: Option<Vec<u16>>,
    direct: Option<DirectStrips>,
}

fn read_info(dec: &mut Dec, ifd_index: usize) -> Result<IfdInfo, String> {
    let (width, height) = dec
        .dimensions()
        .map_err(|e| format!("读取 TIFF 尺寸失败: {e}"))?;
    if width == 0 || height == 0 {
        return Err("TIFF 尺寸为 0".to_owned());
    }
    let color = dec
        .colortype()
        .map_err(|e| format!("读取 TIFF 色彩格式失败: {e}"))?;
    let spp = color_samples(color).ok_or_else(|| format!("不支持的 TIFF 色彩类型: {color:?}"))?;
    let bits = color.bit_depth();
    let sample_format = dec
        .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)
        .ok()
        .flatten()
        .and_then(|v| v.first().copied())
        .unwrap_or(1);
    let kind = kind_of(bits, sample_format)
        .ok_or_else(|| format!("不支持的 TIFF 采样格式: {bits} bit / format {sample_format}"))?;
    let planar = spp > 1
        && dec
            .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
            .ok()
            .flatten()
            == Some(2);
    let is_strip = dec.get_chunk_type() == ChunkType::Strip;
    let (cw, ch) = dec.chunk_dimensions();
    let chunk_w = if is_strip { width } else { cw.max(1).min(width) };
    let chunk_h = ch.max(1).min(height);
    let chunks_across = width.div_ceil(chunk_w);
    let chunks_down = height.div_ceil(chunk_h);

    let palette = if matches!(color, ColorType::Palette(_)) {
        Some(
            dec.get_tag_u16_vec(Tag::ColorMap)
                .map_err(|e| format!("读取 TIFF 调色板失败: {e}"))?,
        )
    } else {
        None
    };

    let compression = dec
        .find_tag_unsigned::<u16>(Tag::Compression)
        .ok()
        .flatten()
        .unwrap_or(1);
    let photometric = dec
        .find_tag_unsigned::<u16>(Tag::PhotometricInterpretation)
        .ok()
        .flatten()
        .unwrap_or(1);
    let mut direct = None;
    if compression == 1
        && is_strip
        && !planar
        && bits % 8 == 0
        && kind != Kind::F16
        && photometric != 0
        && !matches!(color, ColorType::YCbCr(_))
    {
        let offsets = dec.get_tag_u64_vec(Tag::StripOffsets).ok();
        let counts = dec.get_tag_u64_vec(Tag::StripByteCounts).ok();
        let row_bytes = (width as usize) * spp * (bits as usize / 8);
        if let (Some(offsets), Some(counts)) = (offsets, counts) {
            let n = chunks_down as usize;
            let valid = offsets.len() >= n
                && counts.len() >= n
                && (0..n).all(|i| {
                    let rows = (height - i as u32 * chunk_h).min(chunk_h) as u64;
                    counts[i] >= rows * row_bytes as u64
                });
            if valid {
                direct = Some(DirectStrips {
                    offsets,
                    row_bytes,
                    big_endian: matches!(dec.byte_order(), ByteOrder::BigEndian),
                });
            }
        }
    }

    Ok(IfdInfo {
        ifd_index,
        width,
        height,
        color,
        spp,
        bits,
        kind,
        planar,
        chunk_w,
        chunk_h,
        chunks_across,
        chunks_down,
        palette,
        direct,
    })
}

// ---------------------------------------------------------------------------
// 归一化
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct Normalizer {
    min: f64,
    scale: f64,
    constant: Option<f32>,
    raw_index: bool,
}

impl Normalizer {
    #[inline]
    fn apply(&self, raw: f64) -> f32 {
        if self.raw_index {
            return raw as f32;
        }
        if !raw.is_finite() {
            return 0.0;
        }
        if let Some(c) = self.constant {
            return c;
        }
        (((raw - self.min) * self.scale) as f32).clamp(0.0, 1.0)
    }

    fn linear(denom: f64) -> Self {
        Self {
            min: 0.0,
            scale: 1.0 / denom.max(1.0),
            constant: None,
            raw_index: false,
        }
    }
}

fn needs_stats(info: &IfdInfo) -> bool {
    if info.palette.is_some() {
        return false;
    }
    match info.kind {
        Kind::U8 => false,
        Kind::U16 => info.bits >= 16,
        _ => true,
    }
}

fn build_normalizer(info: &IfdInfo, stats: Option<(f64, f64)>) -> Normalizer {
    if info.palette.is_some() {
        return Normalizer {
            min: 0.0,
            scale: 1.0,
            constant: None,
            raw_index: true,
        };
    }
    let constant = |c: f32| Normalizer {
        min: 0.0,
        scale: 1.0,
        constant: Some(c),
        raw_index: false,
    };
    let span_norm = |min: f64, max: f64| Normalizer {
        min,
        scale: 1.0 / (max - min),
        constant: None,
        raw_index: false,
    };
    match info.kind {
        Kind::U8 => {
            let denom = if info.bits < 8 {
                ((1u32 << info.bits) - 1) as f64
            } else {
                255.0
            };
            Normalizer::linear(denom)
        }
        Kind::U16 => {
            if info.bits < 16 {
                Normalizer::linear(((1u32 << info.bits) - 1) as f64)
            } else {
                // 常见 10/12-bit 显微/科学/医疗 TIFF 常存储在 16-bit 容器中，避免画面发黑
                let max = stats.map_or(0.0, |s| s.1);
                if max > 0.0 && max <= 4095.0 {
                    Normalizer::linear(max)
                } else {
                    Normalizer::linear(65535.0)
                }
            }
        }
        Kind::U32 | Kind::U64 => match stats {
            Some((min, max)) if max > min => span_norm(min, max),
            Some((_, max)) => constant(if max > 0.0 { 0.5 } else { 0.0 }),
            None => constant(0.0),
        },
        Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 => match stats {
            Some((min, max)) if max > min => span_norm(min, max),
            _ => constant(0.5),
        },
        Kind::F16 | Kind::F32 | Kind::F64 => match stats {
            None => constant(0.0),
            Some((min, max)) if min >= 0.0 && max <= 1.0 => Normalizer::linear(1.0),
            Some((min, max)) if max - min <= 1e-12 => constant(0.5),
            Some((min, max)) => span_norm(min, max),
        },
    }
}

// ---------------------------------------------------------------------------
// 块缓冲与采样
// ---------------------------------------------------------------------------

#[inline]
fn raw_at(r: &DecodingResult, i: usize) -> f64 {
    match r {
        DecodingResult::U8(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::U16(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::U32(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::U64(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::I8(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::I16(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::I32(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::I64(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::F16(v) => v.get(i).map_or(0.0, |x| x.to_f32() as f64),
        DecodingResult::F32(v) => v.get(i).map_or(0.0, |&x| x as f64),
        DecodingResult::F64(v) => v.get(i).copied().unwrap_or(0.0),
    }
}

fn minmax_into(r: &DecodingResult, lo: &mut f64, hi: &mut f64) {
    macro_rules! scan {
        ($v:expr, $conv:expr) => {
            for x in $v.iter() {
                let f: f64 = $conv(x);
                if f.is_finite() {
                    if f < *lo {
                        *lo = f;
                    }
                    if f > *hi {
                        *hi = f;
                    }
                }
            }
        };
    }
    match r {
        DecodingResult::U8(v) => scan!(v, |x: &u8| *x as f64),
        DecodingResult::U16(v) => scan!(v, |x: &u16| *x as f64),
        DecodingResult::U32(v) => scan!(v, |x: &u32| *x as f64),
        DecodingResult::U64(v) => scan!(v, |x: &u64| *x as f64),
        DecodingResult::I8(v) => scan!(v, |x: &i8| *x as f64),
        DecodingResult::I16(v) => scan!(v, |x: &i16| *x as f64),
        DecodingResult::I32(v) => scan!(v, |x: &i32| *x as f64),
        DecodingResult::I64(v) => scan!(v, |x: &i64| *x as f64),
        DecodingResult::F16(v) => {
            for x in v.iter() {
                let f = x.to_f32() as f64;
                if f.is_finite() {
                    *lo = lo.min(f);
                    *hi = hi.max(f);
                }
            }
        }
        DecodingResult::F32(v) => scan!(v, |x: &f32| *x as f64),
        DecodingResult::F64(v) => scan!(v, |x: &f64| *x),
    }
}

fn bytes_to_result(bytes: Vec<u8>, kind: Kind, big_endian: bool) -> DecodingResult {
    macro_rules! conv {
        ($t:ty, $n:expr, $variant:ident) => {
            DecodingResult::$variant(
                bytes
                    .chunks_exact($n)
                    .map(|c| {
                        let arr: [u8; $n] = c.try_into().unwrap_or([0u8; $n]);
                        if big_endian {
                            <$t>::from_be_bytes(arr)
                        } else {
                            <$t>::from_le_bytes(arr)
                        }
                    })
                    .collect(),
            )
        };
    }
    match kind {
        Kind::U8 => DecodingResult::U8(bytes),
        Kind::I8 => DecodingResult::I8(bytes.into_iter().map(|b| b as i8).collect()),
        Kind::U16 => conv!(u16, 2, U16),
        Kind::I16 => conv!(i16, 2, I16),
        Kind::U32 => conv!(u32, 4, U32),
        Kind::I32 => conv!(i32, 4, I32),
        Kind::F32 => conv!(f32, 4, F32),
        Kind::U64 => conv!(u64, 8, U64),
        Kind::I64 => conv!(i64, 8, I64),
        Kind::F64 => conv!(f64, 8, F64),
        // 直接读取模式已排除 F16
        Kind::F16 => DecodingResult::U8(Vec::new()),
    }
}

struct ChunkBuf {
    planes: Vec<DecodingResult>,
    /// 缓冲中每行像素数
    w: usize,
    /// 每个平面内每像素样本数（chunky = spp，planar = 1）
    spp_in_plane: usize,
    bits: u8,
    /// 直接读取模式下仅包含部分行：局部行号 → 缓冲行号
    row_lut: Option<Vec<u32>>,
}

impl ChunkBuf {
    #[inline]
    fn raw(&self, x: usize, y: usize, s: usize) -> f64 {
        let row = match &self.row_lut {
            Some(lut) => match lut.get(y) {
                Some(&r) if r != u32::MAX => r as usize,
                _ => return 0.0,
            },
            None => y,
        };
        let (plane, si) = if self.planes.len() > 1 {
            (&self.planes[s.min(self.planes.len() - 1)], 0)
        } else {
            (&self.planes[0], s)
        };
        if self.bits < 8 {
            let DecodingResult::U8(v) = plane else {
                return 0.0;
            };
            let bits = self.bits as usize;
            let row_bytes = (self.w * self.spp_in_plane * bits).div_ceil(8);
            let bit = (x * self.spp_in_plane + si) * bits;
            let Some(&byte) = v.get(row * row_bytes + bit / 8) else {
                return 0.0;
            };
            let shift = 8 - bits - (bit % 8);
            return ((byte >> shift) & (((1u16 << bits) - 1) as u8)) as f64;
        }
        raw_at(plane, (row * self.w + x) * self.spp_in_plane + si)
    }
}

struct ChunkReader<'a> {
    path: &'a Path,
    info: &'a IfdInfo,
    dec: Option<Dec>,
    file: Option<File>,
}

impl<'a> ChunkReader<'a> {
    fn new(path: &'a Path, info: &'a IfdInfo) -> Self {
        Self {
            path,
            info,
            dec: None,
            file: None,
        }
    }

    fn chunk_rect(&self, cx: u32, cy: u32) -> (u32, u32, u32, u32) {
        let x0 = cx * self.info.chunk_w;
        let y0 = cy * self.info.chunk_h;
        let w = self.info.chunk_w.min(self.info.width - x0);
        let h = self.info.chunk_h.min(self.info.height - y0);
        (x0, y0, w, h)
    }

    /// 读取块；`rows` 仅在直接读取模式下生效（局部行号，升序去重）
    fn load(&mut self, cx: u32, cy: u32, rows: Option<&[u32]>) -> Result<ChunkBuf, String> {
        let info = self.info;
        let (_, _, dw, dh) = self.chunk_rect(cx, cy);
        if let (Some(direct), Some(rows)) = (info.direct.as_ref(), rows) {
            if self.file.is_none() {
                self.file =
                    Some(File::open(self.path).map_err(|e| format!("无法打开 TIFF 文件: {e}"))?);
            }
            let file = self.file.as_mut().expect("file opened above");
            let base = *direct
                .offsets
                .get(cy as usize)
                .ok_or_else(|| "TIFF 条带偏移缺失".to_owned())?;
            let mut bytes = vec![0u8; rows.len() * direct.row_bytes];
            let mut lut = vec![u32::MAX; dh as usize];
            for (i, &r) in rows.iter().enumerate() {
                if r >= dh {
                    continue;
                }
                file.seek(SeekFrom::Start(base + r as u64 * direct.row_bytes as u64))
                    .map_err(|e| format!("TIFF 定位失败: {e}"))?;
                file.read_exact(&mut bytes[i * direct.row_bytes..(i + 1) * direct.row_bytes])
                    .map_err(|e| format!("TIFF 读取失败: {e}"))?;
                lut[r as usize] = i as u32;
            }
            return Ok(ChunkBuf {
                planes: vec![bytes_to_result(bytes, info.kind, direct.big_endian)],
                w: dw as usize,
                spp_in_plane: info.spp,
                bits: info.bits,
                row_lut: Some(lut),
            });
        }

        if self.dec.is_none() {
            self.dec = Some(open_at(self.path, info.ifd_index)?);
        }
        let dec = self.dec.as_mut().expect("decoder opened above");
        let idx = cy * info.chunks_across + cx;
        let planes = if info.planar {
            let per_plane = info.chunks_across * info.chunks_down;
            let mut v = Vec::with_capacity(info.spp);
            for p in 0..info.spp as u32 {
                v.push(
                    dec.read_chunk(idx + p * per_plane)
                        .map_err(|e| format!("解码 TIFF 块失败: {e}"))?,
                );
            }
            v
        } else {
            vec![dec
                .read_chunk(idx)
                .map_err(|e| format!("解码 TIFF 块失败: {e}"))?]
        };
        Ok(ChunkBuf {
            planes,
            w: dw as usize,
            spp_in_plane: if info.planar { 1 } else { info.spp },
            bits: info.bits,
            row_lut: None,
        })
    }
}

// ---------------------------------------------------------------------------
// 采样几何
// ---------------------------------------------------------------------------

/// 区域 → 输出网格的映射：输出像素 o 的采样中心 = r0 + o*s + off
struct Axis {
    r0: i64,
    len: i64,
    n: i64,
    off: i64,
    /// 块内子采样位置（相对块起点 center - s/2）
    subs: Vec<i64>,
}

impl Axis {
    fn new(r0: u32, len: u32, s: i64, k: i64) -> Self {
        let len = len.max(1) as i64;
        let n = (len / s).max(1);
        let off = (s / 2).min(len - 1 - (n - 1) * s).max(0);
        let k = k.clamp(1, s);
        let subs = (0..k).map(|j| j * s / k + s / (2 * k)).collect();
        Self {
            r0: r0 as i64,
            len,
            n,
            off,
            subs,
        }
    }

    #[inline]
    fn center(&self, o: i64, s: i64) -> i64 {
        self.r0 + o * s + self.off
    }

    /// 采样中心落在 [c0, c1) 内的输出索引范围 [lo, hi)
    fn owned(&self, c0: i64, c1: i64, s: i64) -> (i64, i64) {
        let a = c0 - self.r0 - self.off;
        let lo = if a <= 0 { 0 } else { (a + s - 1) / s };
        let b = c1 - 1 - self.r0 - self.off;
        if b < 0 {
            return (0, 0);
        }
        let hi = (b / s + 1).min(self.n);
        (lo.min(hi), hi)
    }

    /// 输出索引 o 在块 [c0, c1) 内的局部采样位置
    fn positions(&self, o: i64, s: i64, c0: i64, c1: i64, out: &mut Vec<u32>) {
        out.clear();
        let center = self.center(o, s);
        let start = center - s / 2;
        let lo = c0.max(self.r0);
        let hi = c1.min(self.r0 + self.len);
        for &d in &self.subs {
            let p = start + d;
            if p >= lo && p < hi {
                out.push((p - c0) as u32);
            }
        }
        if out.is_empty() {
            out.push((center - c0).clamp(0, c1 - c0 - 1) as u32);
        }
    }
}

struct ChunkJob {
    cx: u32,
    cy: u32,
    xlo: i64,
    xhi: i64,
    ylo: i64,
    yhi: i64,
}

fn plan_jobs(info: &IfdInfo, ax: &Axis, ay: &Axis, s: i64) -> Vec<ChunkJob> {
    let cw = info.chunk_w as i64;
    let ch = info.chunk_h as i64;
    let w = info.width as i64;
    let h = info.height as i64;
    let cx_lo = (ax.r0 / cw).max(0);
    let cx_hi = ((ax.r0 + ax.len - 1) / cw).min(info.chunks_across as i64 - 1);
    let cy_lo = (ay.r0 / ch).max(0);
    let cy_hi = ((ay.r0 + ay.len - 1) / ch).min(info.chunks_down as i64 - 1);
    let mut jobs = Vec::new();
    for cy in cy_lo..=cy_hi {
        let (ylo, yhi) = ay.owned(cy * ch, ((cy + 1) * ch).min(h), s);
        if ylo >= yhi {
            continue;
        }
        for cx in cx_lo..=cx_hi {
            let (xlo, xhi) = ax.owned(cx * cw, ((cx + 1) * cw).min(w), s);
            if xlo >= xhi {
                continue;
            }
            jobs.push(ChunkJob {
                cx: cx as u32,
                cy: cy as u32,
                xlo,
                xhi,
                ylo,
                yhi,
            });
        }
    }
    jobs
}

fn rows_needed(ay: &Axis, s: i64, job: &ChunkJob, c0: i64, c1: i64) -> Vec<u32> {
    let mut rows = Vec::new();
    let mut tmp = Vec::new();
    for oy in job.ylo..job.yhi {
        ay.positions(oy, s, c0, c1, &mut tmp);
        rows.extend_from_slice(&tmp);
    }
    rows.sort_unstable();
    rows.dedup();
    rows
}

// ---------------------------------------------------------------------------
// 色彩转换
// ---------------------------------------------------------------------------

/// 将 CIE L*a*b*（0..=1）近似转换为 sRGB
fn lab_to_rgb(l_norm: f32, a_norm: f32, b_norm: f32) -> (u8, u8, u8) {
    let l = l_norm * 100.0;
    let a = a_norm * 255.0 - 128.0;
    let b = b_norm * 255.0 - 128.0;

    let fy = (l + 16.0) / 116.0;
    let fx = a / 500.0 + fy;
    let fz = fy - b / 200.0;

    let f_inv = |t: f32| -> f32 {
        let t3 = t * t * t;
        if t3 > 0.008_856 {
            t3
        } else {
            (t - 16.0 / 116.0) / 7.787
        }
    };

    let x = 0.950_47 * f_inv(fx);
    let y = f_inv(fy);
    let z = 1.088_83 * f_inv(fz);

    let r_lin = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g_lin = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b_lin = 0.0557 * x - 0.2040 * y + 1.0570 * z;

    let gamma = |c: f32| -> u8 {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round().clamp(0.0, 255.0) as u8
    };

    (gamma(r_lin), gamma(g_lin), gamma(b_lin))
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn to_rgba(info: &IfdInfo, v: &[f32]) -> [u8; 4] {
    match info.color {
        ColorType::Gray(_) => {
            let g = to_u8(v[0]);
            [g, g, g, 255]
        }
        ColorType::GrayA(_) => {
            let g = to_u8(v[0]);
            [g, g, g, to_u8(v[1])]
        }
        ColorType::RGB(_) => [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), 255],
        ColorType::RGBA(_) => [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), to_u8(v[3])],
        ColorType::CMYK(_) | ColorType::CMYKA(_) => {
            let c = v[0].clamp(0.0, 1.0);
            let m = v[1].clamp(0.0, 1.0);
            let y = v[2].clamp(0.0, 1.0);
            let k = v[3].clamp(0.0, 1.0);
            let a = if matches!(info.color, ColorType::CMYKA(_)) {
                to_u8(v[4])
            } else {
                255
            };
            [
                ((1.0 - c) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8,
                ((1.0 - m) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8,
                ((1.0 - y) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8,
                a,
            ]
        }
        ColorType::YCbCr(_) => {
            let y = v[0].clamp(0.0, 1.0) * 255.0;
            let cb = v[1].clamp(0.0, 1.0) * 255.0 - 128.0;
            let cr = v[2].clamp(0.0, 1.0) * 255.0 - 128.0;
            [
                (y + 1.402 * cr).clamp(0.0, 255.0) as u8,
                (y - 0.344_136 * cb - 0.714_136 * cr).clamp(0.0, 255.0) as u8,
                (y + 1.772 * cb).clamp(0.0, 255.0) as u8,
                255,
            ]
        }
        ColorType::Lab(_) => {
            let (r, g, b) = lab_to_rgb(v[0], v[1], v[2]);
            [r, g, b, 255]
        }
        ColorType::Palette(_) => {
            let Some(cmap) = info.palette.as_deref() else {
                return [0, 0, 0, 255];
            };
            let entries = cmap.len() / 3;
            if entries == 0 {
                return [0, 0, 0, 255];
            }
            let idx = (v[0].round().max(0.0) as usize).min(entries - 1);
            [
                (cmap[idx] >> 8) as u8,
                (cmap[entries + idx] >> 8) as u8,
                (cmap[entries * 2 + idx] >> 8) as u8,
                255,
            ]
        }
        _ => {
            // Multiband
            let n = info.spp;
            if n >= 4 {
                [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), to_u8(v[3])]
            } else if n == 3 {
                [to_u8(v[0]), to_u8(v[1]), to_u8(v[2]), 255]
            } else if n == 2 {
                let g = to_u8(v[0]);
                [g, g, g, to_u8(v[1])]
            } else {
                let g = to_u8(v[0]);
                [g, g, g, 255]
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 渲染
// ---------------------------------------------------------------------------

/// 将 IFD 的指定区域按整数步长 `step` 降采样渲染为 RGBA8（块内子网格平均抗锯齿）
fn render(
    path: &Path,
    info: &IfdInfo,
    norm: &Normalizer,
    region: (u32, u32, u32, u32),
    step: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let (rx0, ry0, rw, rh) = region;
    if rw == 0 || rh == 0 || rx0 + rw > info.width || ry0 + rh > info.height {
        return Err("TIFF 区域越界".to_owned());
    }
    let s = step.max(1) as i64;
    let is_palette = info.palette.is_some();
    let kx = if is_palette { 1 } else { s.min(4) };
    let ky = if is_palette {
        1
    } else if info.direct.is_some() {
        // 未压缩直接读取时 I/O 为主要开销，纵向只取 2 行
        s.min(2)
    } else {
        s.min(4)
    };
    let ax = Axis::new(rx0, rw, s, kx);
    let ay = Axis::new(ry0, rh, s, ky);
    let nw = ax.n as usize;
    let nh = ay.n as usize;
    let out_len = nw
        .checked_mul(nh)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| "输出尺寸溢出".to_owned())?;

    let jobs = plan_jobs(info, &ax, &ay, s);
    let out = Mutex::new(vec![0u8; out_len]);
    let nch = info.spp.min(5);

    let threads = rayon::current_num_threads().max(1);
    let group = jobs.len().div_ceil(threads * 4).max(1);
    jobs.par_chunks(group).try_for_each(|grp| -> Result<(), String> {
        let mut reader = ChunkReader::new(path, info);
        let mut xs_tmp = Vec::new();
        let mut ys_tmp = Vec::new();
        for job in grp {
            let (cx0, cy0, cw, ch) = reader.chunk_rect(job.cx, job.cy);
            let (cx0, cy0) = (cx0 as i64, cy0 as i64);
            let (cx1, cy1) = (cx0 + cw as i64, cy0 + ch as i64);
            let rows = info
                .direct
                .as_ref()
                .map(|_| rows_needed(&ay, s, job, cy0, cy1));
            let buf = reader.load(job.cx, job.cy, rows.as_deref())?;

            // 预计算各输出列的局部采样位置
            let pw = (job.xhi - job.xlo) as usize;
            let ph = (job.yhi - job.ylo) as usize;
            let mut x_pos: Vec<Vec<u32>> = Vec::with_capacity(pw);
            for ox in job.xlo..job.xhi {
                ax.positions(ox, s, cx0, cx1, &mut xs_tmp);
                x_pos.push(xs_tmp.clone());
            }
            let mut patch = vec![0u8; pw * ph * 4];
            let mut acc = [0f32; 5];
            for (py_i, oy) in (job.ylo..job.yhi).enumerate() {
                ay.positions(oy, s, cy0, cy1, &mut ys_tmp);
                for (px_i, xs) in x_pos.iter().enumerate() {
                    acc[..nch].fill(0.0);
                    let mut count = 0u32;
                    for &ly in &ys_tmp {
                        for &lx in xs {
                            for (c, a) in acc[..nch].iter_mut().enumerate() {
                                *a += norm.apply(buf.raw(lx as usize, ly as usize, c));
                            }
                            count += 1;
                        }
                    }
                    let inv = 1.0 / count.max(1) as f32;
                    for a in acc[..nch].iter_mut() {
                        *a *= inv;
                    }
                    let px = to_rgba(info, &acc[..nch]);
                    let o = (py_i * pw + px_i) * 4;
                    patch[o..o + 4].copy_from_slice(&px);
                }
            }
            drop(buf);

            let mut guard = out.lock().map_err(|_| "输出缓冲锁失效".to_owned())?;
            for py_i in 0..ph {
                let dst = ((job.ylo as usize + py_i) * nw + job.xlo as usize) * 4;
                let src = py_i * pw * 4;
                guard[dst..dst + pw * 4].copy_from_slice(&patch[src..src + pw * 4]);
            }
        }
        Ok(())
    })?;

    let out = out.into_inner().map_err(|_| "输出缓冲锁失效".to_owned())?;
    Ok((nw as u32, nh as u32, out))
}

/// 基于均匀分布的部分块统计全局取值范围（16-bit / 32-bit / 浮点等格式需要）
fn compute_stats(path: &Path, info: &IfdInfo) -> Result<Option<(f64, f64)>, String> {
    let s = (info.width.max(info.height) as i64 / STATS_GRID).max(1);
    let ax = Axis::new(0, info.width, s, 1);
    let ay = Axis::new(0, info.height, s, 1);
    let mut jobs = plan_jobs(info, &ax, &ay, s);
    if jobs.len() > STATS_MAX_CHUNKS {
        let n = jobs.len();
        let mut picked = Vec::with_capacity(STATS_MAX_CHUNKS);
        let mut taken = 0usize;
        for (i, job) in jobs.into_iter().enumerate() {
            if i * STATS_MAX_CHUNKS / n >= taken {
                picked.push(job);
                taken += 1;
            }
        }
        jobs = picked;
    }
    let threads = rayon::current_num_threads().max(1);
    let group = jobs.len().div_ceil(threads * 2).max(1);
    let partials: Vec<(f64, f64)> = jobs
        .par_chunks(group)
        .map(|grp| -> Result<(f64, f64), String> {
            let mut reader = ChunkReader::new(path, info);
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for job in grp {
                let (_, cy0, _, ch) = reader.chunk_rect(job.cx, job.cy);
                let rows = info.direct.as_ref().map(|_| {
                    rows_needed(&ay, s, job, cy0 as i64, cy0 as i64 + ch as i64)
                });
                let buf = reader.load(job.cx, job.cy, rows.as_deref())?;
                for p in &buf.planes {
                    minmax_into(p, &mut lo, &mut hi);
                }
            }
            Ok((lo, hi))
        })
        .collect::<Result<_, _>>()?;
    let (lo, hi) = partials.into_iter().fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(a, b), (c, d)| (a.min(c), b.max(d)),
    );
    if lo.is_finite() && hi.is_finite() {
        Ok(Some((lo, hi)))
    } else {
        Ok(None)
    }
}

fn normalizer_for(path: &Path, info: &IfdInfo) -> Result<Normalizer, String> {
    let stats = if needs_stats(info) {
        compute_stats(path, info)?
    } else {
        None
    };
    Ok(build_normalizer(info, stats))
}

// ---------------------------------------------------------------------------
// 对外接口
// ---------------------------------------------------------------------------

/// 超大 TIFF 的按需局部解码源（用于 1:1 放大细节，避免常驻原图像素）
#[derive(Debug)]
pub struct TileSource {
    path: PathBuf,
    info: IfdInfo,
    norm: Normalizer,
    icc: Option<Vec<u8>>,
}

impl TileSource {
    /// 按归一化区域 [u0, v0, u1, v1] 解码局部细节，输出边长不超过 `max_out_edge`
    pub fn decode_region(
        &self,
        norm_rect: [f32; 4],
        max_out_edge: u32,
    ) -> Option<(u32, u32, Vec<u8>, [f32; 4])> {
        let ow = self.info.width;
        let oh = self.info.height;
        if max_out_edge == 0 {
            return None;
        }
        let u0 = norm_rect[0].clamp(0.0, 1.0);
        let v0 = norm_rect[1].clamp(0.0, 1.0);
        let u1 = norm_rect[2].clamp(u0, 1.0);
        let v1 = norm_rect[3].clamp(v0, 1.0);
        let x0 = ((u0 * ow as f32).floor() as u32).min(ow - 1);
        let y0 = ((v0 * oh as f32).floor() as u32).min(oh - 1);
        let x1 = ((u1 * ow as f32).ceil() as u32).clamp(x0 + 1, ow);
        let y1 = ((v1 * oh as f32).ceil() as u32).clamp(y0 + 1, oh);
        let rw = x1 - x0;
        let rh = y1 - y0;
        if (rw as f64) * (rh as f64) > MAX_REGION_DECODE_PIXELS {
            return None;
        }
        let step = rw.max(rh).div_ceil(max_out_edge).max(1);
        let (w, h, mut rgba) =
            render(&self.path, &self.info, &self.norm, (x0, y0, rw, rh), step).ok()?;
        if let Some(icc) = self.icc.as_deref() {
            crate::color_mgmt::convert_rgba_icc_to_srgb(&mut rgba, icc);
        }
        // 输出网格实际覆盖 [x0, x0 + n*step)
        let cover_w = if step > 1 { (w * step).min(rw) } else { rw };
        let cover_h = if step > 1 { (h * step).min(rh) } else { rh };
        let actual = [
            x0 as f32 / ow as f32,
            y0 as f32 / oh as f32,
            (x0 + cover_w) as f32 / ow as f32,
            (y0 + cover_h) as f32 / oh as f32,
        ];
        Some((w, h, rgba, actual))
    }
}

pub struct TiffDisplay {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub orig_width: u32,
    pub orig_height: u32,
    pub page_count: usize,
    pub current_page: usize,
    pub icc: Option<Vec<u8>>,
    /// 仅当显示图经过降采样时提供
    pub tile_source: Option<TileSource>,
}

/// 解码 TIFF 用于显示：小图全分辨率解码，大图流式降采样到 `max_edge` / `max_pixels` 以内
pub fn decode_display(
    path: &Path,
    page: usize,
    max_edge: u32,
    max_pixels: u64,
    want_tiles: bool,
) -> Result<TiffDisplay, String> {
    let probe = probe(path)?;
    let page_count = probe.pages.len().max(1);
    let current_page = page.min(page_count - 1);
    let main_ifd = probe.pages.get(current_page).copied().unwrap_or(0);

    let mut dec = open_at(path, main_ifd)?;
    let main_info = read_info(&mut dec, main_ifd)?;
    let icc = dec.get_tag_u8_vec(Tag::IccProfile).ok();
    drop(dec);

    let (ow, oh) = (main_info.width, main_info.height);
    let Some(target_edge) =
        crate::image_loader::compute_safe_display_edge(ow, oh, max_edge, max_pixels)
    else {
        let norm = normalizer_for(path, &main_info)?;
        let (w, h, rgba) = render(path, &main_info, &norm, (0, 0, ow, oh), 1)?;
        return Ok(TiffDisplay {
            width: w,
            height: h,
            rgba,
            orig_width: ow,
            orig_height: oh,
            page_count,
            current_page,
            icc,
            tile_source: None,
        });
    };

    // 金字塔 TIFF：选取不小于目标尺寸的最小缩略层
    let main_aspect = ow as f64 / oh as f64;
    let mut src_ifd = main_ifd;
    let mut src_max = ow.max(oh);
    let mut j = main_ifd + 1;
    while j < probe.ifds.len() && probe.ifds[j].is_reduced() {
        let s = probe.ifds[j];
        if s.width > 0 && s.height > 0 {
            let aspect = s.width as f64 / s.height as f64;
            let m = s.width.max(s.height);
            if m >= target_edge && m < src_max && (aspect / main_aspect - 1.0).abs() < 0.02 {
                src_ifd = j;
                src_max = m;
            }
        }
        j += 1;
    }
    let src_info = if src_ifd == main_ifd {
        main_info.clone()
    } else {
        match open_at(path, src_ifd).and_then(|mut d| read_info(&mut d, src_ifd)) {
            Ok(i) => i,
            Err(_) => main_info.clone(),
        }
    };
    let src_norm = normalizer_for(path, &src_info)?;
    let src_max = src_info.width.max(src_info.height);
    let ratio = src_max as f64 / target_edge as f64;
    let s_ceil = (ratio.ceil() as u32).max(1);
    let (step, needs_resize) = if (src_max / s_ceil) as f64 >= target_edge as f64 * 0.7 {
        (s_ceil, false)
    } else {
        ((ratio.floor() as u32).max(1), true)
    };
    let (mut w, mut h, mut rgba) = render(
        path,
        &src_info,
        &src_norm,
        (0, 0, src_info.width, src_info.height),
        step,
    )?;
    if needs_resize && w.max(h) > target_edge {
        let (nw, nh, buf) = crate::image_loader::downscale_rgba_fast(w, h, &rgba, target_edge);
        w = nw;
        h = nh;
        rgba = buf;
    }

    let tile_source = if want_tiles {
        let norm = if src_ifd == main_ifd {
            Some(src_norm)
        } else {
            normalizer_for(path, &main_info).ok()
        };
        norm.map(|norm| TileSource {
            path: path.to_path_buf(),
            info: main_info,
            norm,
            icc: icc.clone(),
        })
    } else {
        None
    };

    Ok(TiffDisplay {
        width: w,
        height: h,
        rgba,
        orig_width: ow,
        orig_height: oh,
        page_count,
        current_page,
        icc,
        tile_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiff::encoder::colortype::{Gray16, RGB8};
    use tiff::encoder::TiffEncoder;

    fn write_rgb(path: &Path, w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 3]) {
        let file = File::create(path).expect("create tif");
        let mut enc = TiffEncoder::new(file).expect("encoder");
        let mut data = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&f(x, y));
            }
        }
        enc.write_image::<RGB8>(w, h, &data).expect("write");
    }

    #[test]
    fn full_and_downscaled_match_pattern() {
        let p = std::env::temp_dir().join("rupic_stream_test_rgb.tif");
        // 左半红 / 右半蓝
        write_rgb(&p, 640, 320, |x, _| if x < 320 { [255, 0, 0] } else { [0, 0, 255] });

        let full = decode_display(&p, 0, 8192, u64::MAX, true).expect("full");
        assert_eq!((full.width, full.height), (640, 320));
        assert!(full.tile_source.is_none());
        assert_eq!(&full.rgba[0..4], &[255, 0, 0, 255]);
        let last = (640 * 320 - 1) * 4;
        assert_eq!(&full.rgba[last..last + 4], &[0, 0, 255, 255]);

        let small = decode_display(&p, 0, 64, u64::MAX, true).expect("small");
        assert!(small.width <= 64 && small.width >= 44, "w={}", small.width);
        assert_eq!((small.orig_width, small.orig_height), (640, 320));
        assert_eq!(&small.rgba[0..4], &[255, 0, 0, 255]);
        let row_end = ((small.width - 1) * 4) as usize;
        assert_eq!(&small.rgba[row_end..row_end + 4], &[0, 0, 255, 255]);

        let tiles = small.tile_source.expect("tile source");
        let (tw, th, buf, norm) = tiles.decode_region([0.5, 0.0, 1.0, 0.5], 2048).expect("region");
        assert_eq!((tw, th), (320, 160));
        assert_eq!(&buf[0..4], &[0, 0, 255, 255]);
        assert!((norm[0] - 0.5).abs() < 1e-4);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn gray16_12bit_range_is_stretched() {
        let p = std::env::temp_dir().join("rupic_stream_test_g16.tif");
        {
            let file = File::create(&p).expect("create");
            let mut enc = TiffEncoder::new(file).expect("encoder");
            let data: Vec<u16> = (0..256u32 * 256).map(|i| (i % 4096) as u16).collect();
            enc.write_image::<Gray16>(256, 256, &data).expect("write");
        }
        let d = decode_display(&p, 0, 64, u64::MAX, false).expect("decode");
        let max = d.rgba.chunks_exact(4).map(|px| px[0]).max().unwrap_or(0);
        assert!(max > 200, "expected stretched 12-bit data, got max {max}");
        let _ = std::fs::remove_file(p);
    }
}
