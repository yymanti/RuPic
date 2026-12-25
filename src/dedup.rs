//! 智能与安全的重复/相似图片检测引擎（纯 Rust，零额外依赖）
//!
//! - 阶段 1：按文件大小 -> 首尾 32KB 快速哈希 -> 完整 SHA-256，精确识别完全相同图片；
//! - 阶段 2（可选）：使用 64-bit dHash（9×8 灰度水平梯度）+ 宽高比 + 平均 RGB 颜色距离，
//!   结合并查集（Union-Find）聚类视觉相似图片；
//! - 智能推荐保留顺序：收藏 > 分辨率 > 格式无损等级 > 文件体积 > 非副本命名 > 路径更短 > 更早修改时间；
//! - 默认安全策略：完全相同组仅勾选非收藏的冗余项；视觉相似组默认全部不勾选，等待用户人工确认。

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use crossbeam_channel::Sender;
use rayon::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DedupScope {
    CurrentFolder,
    CurrentFolderRecursive,
    WholeLibrary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimilarityLevel {
    Strict,
    Balanced,
    Loose,
}

impl SimilarityLevel {
    pub fn max_hamming(self) -> u32 {
        match self {
            Self::Strict => 4,
            Self::Balanced => 8,
            Self::Loose => 12,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Strict => crate::i18n::t("严格 (几乎一致)", "Strict"),
            Self::Balanced => crate::i18n::t("均衡 (推荐)", "Balanced"),
            Self::Loose => crate::i18n::t("宽松 (连拍/轻改)", "Loose"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupKind {
    Exact,
    Similar,
}

#[derive(Debug, Clone)]
pub struct DedupItem {
    pub path: PathBuf,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub modified_ts: i64,
    pub is_favorite: bool,
    pub recommended_keep: bool,
    pub checked_for_delete: bool,
    pub similarity_pct: u8,
}

#[derive(Debug, Clone)]
pub struct DedupGroup {
    #[allow(dead_code)]
    pub id: usize,
    pub kind: GroupKind,
    pub items: Vec<DedupItem>,
}

#[derive(Debug, Clone, Default)]
pub struct DedupProgress {
    pub stage: String,
    pub done: usize,
    pub total: usize,
}

pub enum DedupEvent {
    Progress(DedupProgress),
    Finished {
        groups: Vec<DedupGroup>,
        skipped_protected: usize,
    },
}

// ---------------------------------------------------------------------------
// 极简纯 Rust SHA-256（FIPS 180-4）
// ---------------------------------------------------------------------------

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_len: 0,
        }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            if data.len() < need {
                self.buf[self.buf_len..self.buf_len + data.len()].copy_from_slice(data);
                self.buf_len += data.len();
                return;
            }
            self.buf[self.buf_len..64].copy_from_slice(&data[..need]);
            Self::compress(&mut self.state, &self.buf);
            data = &data[need..];
            self.buf_len = 0;
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = [0u8; 64];
            self.update(&pad[..64 - self.buf_len]);
        }
        let pad = [0u8; 64];
        if self.buf_len < 56 {
            self.update(&pad[..56 - self.buf_len]);
        }
        self.update(&bit_len.to_be_bytes());
        let mut out = [0u8; 32];
        for (i, s) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&s.to_be_bytes());
        }
        out
    }
}

pub fn sha256_file(path: &Path) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hasher.finalize())
}

fn partial_hash_file(path: &Path, size: u64) -> Option<[u8; 32]> {
    const CHUNK: u64 = 32 * 1024;
    let mut file = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&size.to_le_bytes());
    let mut buf = vec![0u8; CHUNK as usize];
    let n = file.read(&mut buf).ok()?;
    hasher.update(&buf[..n]);
    if size > CHUNK {
        let seek_pos = size.saturating_sub(CHUNK);
        file.seek(SeekFrom::Start(seek_pos)).ok()?;
        let n2 = file.read(&mut buf).ok()?;
        hasher.update(&buf[..n2]);
    }
    Some(hasher.finalize())
}

/// 计算 64-bit dHash (9x8) + 平均 RGB
fn compute_dhash_from_rgba(w: u32, h: u32, rgba: &[u8]) -> Option<(u64, [u8; 3])> {
    if w == 0 || h == 0 || rgba.len() < (w as usize) * (h as usize) * 4 {
        return None;
    }
    let mut grid = [0f32; 9 * 8];
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut cnt = 0u64;
    for gy in 0..8usize {
        let y = ((gy * 2 + 1) * h as usize / 16).min(h as usize - 1);
        for gx in 0..9usize {
            let x = ((gx * 2 + 1) * w as usize / 18).min(w as usize - 1);
            let off = (y * w as usize + x) * 4;
            let r = rgba[off] as u64;
            let g = rgba[off + 1] as u64;
            let b = rgba[off + 2] as u64;
            r_sum += r;
            g_sum += g;
            b_sum += b;
            cnt += 1;
            grid[gy * 9 + gx] = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
        }
    }
    let mut hash = 0u64;
    let mut bit = 0u32;
    for gy in 0..8usize {
        for gx in 0..8usize {
            if grid[gy * 9 + gx] > grid[gy * 9 + gx + 1] {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    let mean = [
        (r_sum / cnt.max(1)) as u8,
        (g_sum / cnt.max(1)) as u8,
        (b_sum / cnt.max(1)) as u8,
    ];
    Some((hash, mean))
}

fn compute_visual_sig(path: &Path) -> Option<(u64, [u8; 3], u32, u32)> {
    let dims = crate::image_loader::read_image_dimensions(path).unwrap_or((0, 0));
    let (tw, th, rgba) = crate::thumb_disk_cache::load(path)
        .or_else(|| crate::image_loader::load_thumbnail(path, 64).ok())?;
    let (hash, mean) = compute_dhash_from_rgba(tw, th, &rgba)?;
    Some((hash, mean, dims.0.max(tw), dims.1.max(th)))
}

fn format_tier(path: &Path) -> u8 {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "tif" | "tiff" | "psd" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "orf"
        | "rw2" | "pef" | "raf" | "srw" => 3,
        "webp" | "jxl" | "heic" | "heif" | "avif" => 2,
        "jpg" | "jpeg" => 1,
        _ => 0,
    }
}

fn is_copy_like_name(path: &Path) -> bool {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_lowercase();
    name.contains(" (1)")
        || name.contains(" (2)")
        || name.contains(" (3)")
        || name.contains(" - 副本")
        || name.contains("_copy")
        || name.ends_with(" copy")
        || name.contains("副本")
}

/// 智能排序并设置默认保留/勾选状态
pub fn rank_and_mark_group(items: &mut [DedupItem], kind: GroupKind) {
    items.sort_by(|a, b| {
        b.is_favorite
            .cmp(&a.is_favorite)
            .then_with(|| {
                let pa = (a.width as u64).saturating_mul(a.height as u64);
                let pb = (b.width as u64).saturating_mul(b.height as u64);
                pb.cmp(&pa)
            })
            .then_with(|| format_tier(&b.path).cmp(&format_tier(&a.path)))
            .then_with(|| b.file_size.cmp(&a.file_size))
            .then_with(|| is_copy_like_name(&a.path).cmp(&is_copy_like_name(&b.path)))
            .then_with(|| {
                a.path
                    .to_string_lossy()
                    .len()
                    .cmp(&b.path.to_string_lossy().len())
            })
            .then_with(|| a.modified_ts.cmp(&b.modified_ts))
    });
    for (i, item) in items.iter_mut().enumerate() {
        item.recommended_keep = i == 0;
        item.checked_for_delete = match kind {
            GroupKind::Exact => i > 0 && !item.is_favorite,
            GroupKind::Similar => false,
        };
    }
}

/// 智能勾选冗余项（永远保留每组最优项与所有已收藏图片）
pub fn smart_select_redundant(groups: &mut [DedupGroup], include_similar: bool) {
    for g in groups {
        if g.kind == GroupKind::Similar && !include_similar {
            continue;
        }
        for (i, item) in g.items.iter_mut().enumerate() {
            item.checked_for_delete = i > 0 && !item.is_favorite;
        }
    }
}

/// 安全守卫：是否存在某一组所有图片都被勾选（禁止一键删光所有副本）
pub fn has_all_checked_group(groups: &[DedupGroup]) -> bool {
    groups
        .iter()
        .any(|g| !g.items.is_empty() && g.items.iter().all(|it| it.checked_for_delete))
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

const PROTECTED_DIR_NAMES: &[&str] = &[
    "steam",
    "steamlibrary",
    "steamapps",
    "epic games",
    "wegame",
    "xboxgames",
    "riot games",
    "ubisoft",
    "battle.net",
    "origin games",
    "ea games",
    "gog galaxy",
    "mihoyo",
    "hoyoverse",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "windowsapps",
    "node_modules",
    ".git",
    "target",
    ".venv",
    "venv",
    "__pycache__",
    "jetbrains",
    "android",
    "unity",
    "unreal",
];

const PERSONAL_DIR_NAMES: &[&str] = &[
    "desktop",
    "downloads",
    "pictures",
    "photos",
    "camera roll",
    "saved pictures",
    "screenshots",
    "dcim",
    "my pictures",
    "图片",
    "照片",
    "相册",
    "桌面",
    "下载",
];

fn dir_looks_like_app_or_game(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut exe_count = 0usize;
    for (i, entry) in entries.filter_map(Result::ok).enumerate() {
        if i >= 200 {
            break;
        }
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let name_lower = entry
            .file_name()
            .to_str()
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            name_lower.as_str(),
            "steam_appid.txt" | "package.json" | "unins000.exe"
        ) {
            return true;
        }
        let ext_lower = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            ext_lower.as_str(),
            "dll" | "pak" | "vpk" | "unity3d" | "sys" | "drv"
        ) {
            return true;
        }
        if ext_lower == "exe" {
            exe_count += 1;
            if exe_count >= 2 {
                return true;
            }
        }
    }
    false
}

/// 三层智能保护：避免误删软件/游戏资源图片
pub fn is_protected_app_or_game_asset(
    path: &Path,
    dir_cache: &mut HashMap<PathBuf, bool>,
) -> bool {
    // 层 1A：游戏贴图与程序图标类专用扩展名
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "dds" | "tga" | "ico" | "cur" | "svg" | "svgz" | "hdr" | "exr"
        ) {
            return true;
        }
    }

    // 层 1B：常见游戏平台与系统/软件目录名
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            if let Some(name) = os.to_str() {
                let lower = name.to_ascii_lowercase();
                if PROTECTED_DIR_NAMES.contains(&lower.as_str()) {
                    return true;
                }
            }
        }
    }

    // 层 1C：向上最多检查 4 层父目录是否包含可执行程序/游戏包特征文件（带缓存）
    let mut cur = path.parent();
    for _ in 0..4 {
        let Some(dir) = cur else { break };
        if dir.parent().is_none() {
            break;
        }
        let name_lower = dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if PERSONAL_DIR_NAMES.contains(&name_lower.as_str()) {
            break;
        }
        let is_app = if let Some(&cached) = dir_cache.get(dir) {
            cached
        } else {
            let detected = dir_looks_like_app_or_game(dir);
            dir_cache.insert(dir.to_path_buf(), detected);
            detected
        };
        if is_app {
            return true;
        }
        cur = dir.parent();
    }

    false
}

pub fn spawn_dedup_scan(
    candidates: Vec<PathBuf>,
    favorites: HashSet<PathBuf>,
    include_similar: bool,
    level: SimilarityLevel,
    protect_app_assets: bool,
    cancel: Arc<AtomicBool>,
    tx: Sender<DedupEvent>,
    repaint_ctx: Option<eframe::egui::Context>,
) {
    std::thread::spawn(move || {
        let notify = |ctx: &Option<eframe::egui::Context>| {
            if let Some(c) = ctx {
                c.request_repaint();
            }
        };

        let _ = tx.send(DedupEvent::Progress(DedupProgress {
            stage: crate::i18n::t("正在收集文件信息...", "Collecting file metadata...").to_owned(),
            done: 0,
            total: candidates.len(),
        }));
        notify(&repaint_ctx);

        // 过滤云端占位与不存在文件，收集元数据
        struct MetaEntry {
            path: PathBuf,
            size: u64,
            modified_ts: i64,
        }
        let mut by_size: HashMap<u64, Vec<MetaEntry>> = HashMap::new();
        let mut all_valid: Vec<MetaEntry> = Vec::with_capacity(candidates.len());
        let mut dir_cache: HashMap<PathBuf, bool> = HashMap::new();
        let mut skipped_protected = 0usize;
        for p in candidates {
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(DedupEvent::Finished {
                    groups: Vec::new(),
                    skipped_protected,
                });
                notify(&repaint_ctx);
                return;
            }
            if protect_app_assets && is_protected_app_or_game_asset(&p, &mut dir_cache) {
                skipped_protected += 1;
                continue;
            }
            if crate::win_shell::is_cloud_placeholder(&p) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&p) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let size = meta.len();
            if size == 0 {
                continue;
            }
            let modified_ts = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let entry = MetaEntry {
                path: p.clone(),
                size,
                modified_ts,
            };
            by_size.entry(size).or_default().push(MetaEntry {
                path: p,
                size,
                modified_ts,
            });
            all_valid.push(entry);
        }

        // 阶段 1：完全相同图片检测（大小 -> 首尾 32KB 哈希 -> SHA-256）
        let size_dups: Vec<Vec<MetaEntry>> = by_size
            .into_values()
            .filter(|v| v.len() >= 2)
            .collect();
        let total_exact_candidates: usize = size_dups.iter().map(Vec::len).sum();
        let _ = tx.send(DedupEvent::Progress(DedupProgress {
            stage: crate::i18n::t("正在比对完全相同图片...", "Checking exact duplicates...")
                .to_owned(),
            done: 0,
            total: total_exact_candidates.max(1),
        }));
        notify(&repaint_ctx);

        let mut groups: Vec<DedupGroup> = Vec::new();
        let mut exact_member_paths: HashSet<PathBuf> = HashSet::new();
        let mut exact_reps: Vec<MetaEntry> = Vec::new();
        let mut next_id = 1usize;

        let mut processed = 0usize;
        for bucket in size_dups {
            if cancel.load(Ordering::Relaxed) {
                let _ = tx.send(DedupEvent::Finished {
                    groups,
                    skipped_protected,
                });
                notify(&repaint_ctx);
                return;
            }
            let mut by_partial: HashMap<[u8; 32], Vec<MetaEntry>> = HashMap::new();
            for e in bucket {
                if let Some(ph) = partial_hash_file(&e.path, e.size) {
                    by_partial.entry(ph).or_default().push(e);
                }
                processed += 1;
            }
            for p_bucket in by_partial.into_values().filter(|v| v.len() >= 2) {
                let mut by_sha: HashMap<[u8; 32], Vec<MetaEntry>> = HashMap::new();
                for e in p_bucket {
                    if let Some(h) = sha256_file(&e.path) {
                        by_sha.entry(h).or_default().push(e);
                    }
                }
                for mut s_bucket in by_sha.into_values().filter(|v| v.len() >= 2) {
                    let mut items: Vec<DedupItem> = s_bucket
                        .iter()
                        .map(|e| {
                            let (w, h) =
                                crate::image_loader::read_image_dimensions(&e.path).unwrap_or((0, 0));
                            DedupItem {
                                path: e.path.clone(),
                                file_size: e.size,
                                width: w,
                                height: h,
                                modified_ts: e.modified_ts,
                                is_favorite: favorites.contains(&e.path),
                                recommended_keep: false,
                                checked_for_delete: false,
                                similarity_pct: 100,
                            }
                        })
                        .collect();
                    rank_and_mark_group(&mut items, GroupKind::Exact);
                    for it in &items {
                        exact_member_paths.insert(it.path.clone());
                    }
                    if let Some(rep_path) = items.first().map(|it| it.path.clone()) {
                        if let Some(rep) = s_bucket.drain(..).find(|e| e.path == rep_path) {
                            exact_reps.push(rep);
                        }
                    }
                    groups.push(DedupGroup {
                        id: next_id,
                        kind: GroupKind::Exact,
                        items,
                    });
                    next_id += 1;
                }
            }
            let _ = tx.send(DedupEvent::Progress(DedupProgress {
                stage: crate::i18n::t("正在比对完全相同图片...", "Checking exact duplicates...")
                    .to_owned(),
                done: processed,
                total: total_exact_candidates.max(1),
            }));
            notify(&repaint_ctx);
        }

        // 阶段 2：视觉相似图片检测（dHash + 宽高比 + 平均色）
        if include_similar && !cancel.load(Ordering::Relaxed) {
            let mut sim_candidates: Vec<MetaEntry> = exact_reps;
            for e in all_valid {
                if !exact_member_paths.contains(&e.path) {
                    sim_candidates.push(e);
                }
            }
            let total_sim = sim_candidates.len();
            let done_counter = Arc::new(AtomicUsize::new(0));
            let _ = tx.send(DedupEvent::Progress(DedupProgress {
                stage: crate::i18n::t("正在计算视觉指纹...", "Computing visual fingerprints...")
                    .to_owned(),
                done: 0,
                total: total_sim.max(1),
            }));
            notify(&repaint_ctx);

            struct SigEntry {
                path: PathBuf,
                size: u64,
                modified_ts: i64,
                hash: u64,
                mean: [u8; 3],
                width: u32,
                height: u32,
            }
            let sigs: Vec<SigEntry> = sim_candidates
                .into_par_iter()
                .filter_map(|e| {
                    if cancel.load(Ordering::Relaxed) {
                        return None;
                    }
                    let res = compute_visual_sig(&e.path).map(|(hash, mean, width, height)| {
                        SigEntry {
                            path: e.path,
                            size: e.size,
                            modified_ts: e.modified_ts,
                            hash,
                            mean,
                            width,
                            height,
                        }
                    });
                    let d = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
                    if d % 16 == 0 || d == total_sim {
                        let _ = tx.send(DedupEvent::Progress(DedupProgress {
                            stage: crate::i18n::t(
                                "正在计算视觉指纹...",
                                "Computing visual fingerprints...",
                            )
                            .to_owned(),
                            done: d,
                            total: total_sim.max(1),
                        }));
                        notify(&repaint_ctx);
                    }
                    res
                })
                .collect();

            if !cancel.load(Ordering::Relaxed) && sigs.len() >= 2 {
                let max_hamming = level.max_hamming();
                let mut uf = UnionFind::new(sigs.len());
                let mut best_sim: Vec<u8> = vec![0; sigs.len()];

                for i in 0..sigs.len() {
                    let a = &sigs[i];
                    let ar_a = if a.height > 0 {
                        a.width as f32 / a.height as f32
                    } else {
                        1.0
                    };
                    for j in (i + 1)..sigs.len() {
                        let b = &sigs[j];
                        let dist = (a.hash ^ b.hash).count_ones();
                        if dist > max_hamming {
                            continue;
                        }
                        let ar_b = if b.height > 0 {
                            b.width as f32 / b.height as f32
                        } else {
                            1.0
                        };
                        let ratio = (ar_a / ar_b.max(0.01)).max(ar_b / ar_a.max(0.01));
                        if ratio > 1.25 {
                            continue;
                        }
                        let rgb_l1 = (a.mean[0] as i32 - b.mean[0] as i32).abs()
                            + (a.mean[1] as i32 - b.mean[1] as i32).abs()
                            + (a.mean[2] as i32 - b.mean[2] as i32).abs();
                        if rgb_l1 > 75 {
                            continue;
                        }
                        let pct = ((64 - dist) * 100 / 64).min(99) as u8;
                        uf.union(i, j);
                        best_sim[i] = best_sim[i].max(pct);
                        best_sim[j] = best_sim[j].max(pct);
                    }
                }

                let mut clusters: HashMap<usize, Vec<usize>> = HashMap::new();
                for i in 0..sigs.len() {
                    let r = uf.find(i);
                    clusters.entry(r).or_default().push(i);
                }
                for idxs in clusters.into_values().filter(|v| v.len() >= 2) {
                    let mut items: Vec<DedupItem> = idxs
                        .into_iter()
                        .map(|idx| {
                            let s = &sigs[idx];
                            DedupItem {
                                path: s.path.clone(),
                                file_size: s.size,
                                width: s.width,
                                height: s.height,
                                modified_ts: s.modified_ts,
                                is_favorite: favorites.contains(&s.path),
                                recommended_keep: false,
                                checked_for_delete: false,
                                similarity_pct: best_sim[idx].max(80),
                            }
                        })
                        .collect();
                    rank_and_mark_group(&mut items, GroupKind::Similar);
                    groups.push(DedupGroup {
                        id: next_id,
                        kind: GroupKind::Similar,
                        items,
                    });
                    next_id += 1;
                }
            }
        }

        let _ = tx.send(DedupEvent::Finished {
            groups,
            skipped_protected,
        });
        notify(&repaint_ctx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_app_and_game_assets() {
        let mut cache = HashMap::new();
        assert!(is_protected_app_or_game_asset(
            Path::new(r"D:\Photos\tex.dds"),
            &mut cache
        ));
        assert!(is_protected_app_or_game_asset(
            Path::new(r"D:\Photos\app.ico"),
            &mut cache
        ));
        assert!(is_protected_app_or_game_asset(
            Path::new(r"E:\SteamLibrary\steamapps\common\Game\ui\bg.png"),
            &mut cache
        ));

        let temp_app = std::env::temp_dir().join("rupic_protect_test_app");
        let _ = std::fs::create_dir_all(&temp_app);
        std::fs::write(temp_app.join("engine.dll"), b"mz").expect("write dll");
        assert!(dir_looks_like_app_or_game(&temp_app));
        let _ = std::fs::remove_dir_all(&temp_app);

        let temp_photos = std::env::temp_dir().join("rupic_protect_test_photos");
        let _ = std::fs::create_dir_all(&temp_photos);
        assert!(!dir_looks_like_app_or_game(&temp_photos));
        assert!(!is_protected_app_or_game_asset(
            Path::new(r"D:\Photos\2026\vacation.jpg"),
            &mut cache
        ));
        let _ = std::fs::remove_dir_all(&temp_photos);
    }

    #[test]
    fn test_sha256_matches_known_vector() {
        let p = std::env::temp_dir().join("rupic_dedup_sha256_test.bin");
        std::fs::write(&p, b"abc").expect("write");
        let h = sha256_file(&p).expect("sha256");
        let _ = std::fs::remove_file(&p);
        let hex: String = h.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn test_smart_ranking_and_safety_guard() {
        let mut items = vec![
            DedupItem {
                path: PathBuf::from(r"D:\Photos\cat (1).jpg"),
                file_size: 1000,
                width: 800,
                height: 600,
                modified_ts: 20,
                is_favorite: false,
                recommended_keep: false,
                checked_for_delete: false,
                similarity_pct: 100,
            },
            DedupItem {
                path: PathBuf::from(r"D:\Photos\cat_hi.png"),
                file_size: 5000,
                width: 1920,
                height: 1080,
                modified_ts: 30,
                is_favorite: false,
                recommended_keep: false,
                checked_for_delete: false,
                similarity_pct: 100,
            },
            DedupItem {
                path: PathBuf::from(r"D:\Photos\cat_fav.jpg"),
                file_size: 900,
                width: 640,
                height: 480,
                modified_ts: 10,
                is_favorite: true,
                recommended_keep: false,
                checked_for_delete: false,
                similarity_pct: 100,
            },
        ];
        rank_and_mark_group(&mut items, GroupKind::Exact);
        assert!(items[0].is_favorite && items[0].recommended_keep && !items[0].checked_for_delete);
        assert!(!items[1].recommended_keep && items[1].checked_for_delete);

        let mut groups = vec![DedupGroup {
            id: 1,
            kind: GroupKind::Exact,
            items,
        }];
        assert!(!has_all_checked_group(&groups));
        for it in &mut groups[0].items {
            it.checked_for_delete = true;
        }
        assert!(has_all_checked_group(&groups));
    }
}
