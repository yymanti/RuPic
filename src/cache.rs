use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use crossbeam_channel::{select, unbounded, Receiver, Sender};

use crate::image_loader::{self, DecodedImage};

pub const THUMB_MAX_EDGE: u32 = 280;

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct ImageKey {
    pub path: PathBuf,
    pub page: usize,
}

pub enum DecodeEvent {
    FullReady {
        key: ImageKey,
        result: Result<Arc<DecodedImage>, String>,
    },
    ThumbReady {
        path: PathBuf,
        result: Result<(u32, u32, Vec<u8>), String>,
    },
    DimsReady {
        path: PathBuf,
        dims: (u32, u32),
    },
}

/// 异步预解码管理器 + 有界 LRU 缓存（高优先级当前图通道 + 并行缩略图池 + 快速尺寸读取）
pub struct ImageCache {
    priority_tx: Sender<ImageKey>,
    full_tx: Sender<ImageKey>,
    thumb_tx: Sender<PathBuf>,
    dims_tx: Sender<PathBuf>,
    event_rx: Receiver<DecodeEvent>,

    full_entries: HashMap<ImageKey, Arc<DecodedImage>>,
    full_order: VecDeque<ImageKey>,
    full_bytes: usize,
    max_full_bytes: usize,
    full_inflight: HashSet<ImageKey>,
    full_errors: HashMap<ImageKey, String>,

    thumb_entries: HashMap<PathBuf, (u32, u32, Vec<u8>)>,
    thumb_order: VecDeque<PathBuf>,
    max_thumbs: usize,
    thumb_inflight: HashSet<PathBuf>,
    thumb_skipped: HashSet<PathBuf>,

    dims_entries: HashMap<PathBuf, (u32, u32)>,
    dims_inflight: HashSet<PathBuf>,
    dims_skipped: HashSet<PathBuf>,
}

impl ImageCache {
    pub fn new(max_full_bytes: usize, max_thumbs: usize) -> Self {
        let (priority_tx, priority_rx) = unbounded::<ImageKey>();
        let (full_tx, full_rx) = unbounded::<ImageKey>();
        let (thumb_tx, thumb_rx) = unbounded::<PathBuf>();
        let (dims_tx, dims_rx) = unbounded::<PathBuf>();
        let (event_tx, event_rx) = unbounded::<DecodeEvent>();

        // 大图解码工作线程（3 线程并发，优先处理当前正在查看的图片）
        for _ in 0..3 {
            let prx = priority_rx.clone();
            let rx = full_rx.clone();
            let tx = event_tx.clone();
            thread::spawn(move || loop {
                let key = if let Ok(k) = prx.try_recv() {
                    k
                } else {
                    select! {
                        recv(prx) -> msg => match msg {
                            Ok(k) => k,
                            Err(_) => break,
                        },
                        recv(rx) -> msg => match msg {
                            Ok(k) => k,
                            Err(_) => break,
                        },
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    image_loader::load_image(&key.path, key.page)
                }))
                .unwrap_or_else(|_| Err("解码异常（文件可能损坏或过大）".to_owned()))
                .map(Arc::new);
                let _ = tx.send(DecodeEvent::FullReady { key, result });
            });
        }

        // 缩略图并行解码线程池（4–6 线程）
        let thumb_threads = thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(4, 6))
            .unwrap_or(4);
        for _ in 0..thumb_threads {
            let rx = thumb_rx.clone();
            let tx = event_tx.clone();
            thread::spawn(move || {
                while let Ok(path) = rx.recv() {
                    // 对云端占位文件绝不直接打开原图，仅尝试读取系统 Shell 缓存缩略图（SIIGBF_INCACHEONLY）
                    if crate::win_shell::is_cloud_placeholder(&path) {
                        let result = crate::win_shell::get_shell_thumbnail(&path, THUMB_MAX_EDGE)
                            .map_err(|_| "cloud_placeholder".to_owned());
                        let _ = tx.send(DecodeEvent::ThumbReady { path, result });
                        continue;
                    }
                    if let Some(cached) = crate::thumb_disk_cache::load(&path) {
                        let _ = tx.send(DecodeEvent::ThumbReady {
                            path,
                            result: Ok(cached),
                        });
                        continue;
                    }
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        image_loader::load_thumbnail(&path, THUMB_MAX_EDGE)
                    }))
                    .unwrap_or_else(|_| Err("缩略图解码异常".to_owned()));
                    if let Ok((w, h, ref rgba)) = result {
                        crate::thumb_disk_cache::save(&path, w, h, rgba);
                    }
                    let _ = tx.send(DecodeEvent::ThumbReady { path, result });
                }
            });
        }

        // 快速图片头尺寸读取线程（用于瀑布流零重排预计算）
        for _ in 0..2 {
            let rx = dims_rx.clone();
            let tx = event_tx.clone();
            thread::spawn(move || {
                while let Ok(path) = rx.recv() {
                    if crate::win_shell::is_cloud_placeholder(&path) {
                        continue;
                    }
                    if let Ok(dims) = crate::image_loader::read_image_dimensions(&path) {
                        if dims.0 > 0 && dims.1 > 0 {
                            let _ = tx.send(DecodeEvent::DimsReady { path, dims });
                        }
                    }
                }
            });
        }

        Self {
            priority_tx,
            full_tx,
            thumb_tx,
            dims_tx,
            event_rx,
            full_entries: HashMap::new(),
            full_order: VecDeque::new(),
            full_bytes: 0,
            max_full_bytes,
            full_inflight: HashSet::new(),
            full_errors: HashMap::new(),
            thumb_entries: HashMap::new(),
            thumb_order: VecDeque::new(),
            max_thumbs,
            thumb_inflight: HashSet::new(),
            thumb_skipped: HashSet::new(),
            dims_entries: HashMap::new(),
            dims_inflight: HashSet::new(),
            dims_skipped: HashSet::new(),
        }
    }

    /// 非阻塞轮询已完成的解码任务
    pub fn poll_ready(&mut self) -> bool {
        let mut any = false;

        while let Ok(event) = self.event_rx.try_recv() {
            any = true;
            match event {
                DecodeEvent::FullReady { key, result } => {
                    self.full_inflight.remove(&key);
                    match result {
                        Ok(img) => {
                            if key.page == 0 {
                                self.dims_entries
                                    .insert(key.path.clone(), (img.width, img.height));
                                if !self.thumb_entries.contains_key(&key.path) {
                                    let thumb = image_loader::downscale_rgba_fast(
                                        img.width,
                                        img.height,
                                        &img.rgba,
                                        THUMB_MAX_EDGE,
                                    );
                                    self.thumb_entries.insert(key.path.clone(), thumb);
                                    self.touch_thumb(&key.path);
                                    self.evict_thumb();
                                }
                            }

                            let bytes = img.rgba.len()
                                + img.orig_rgba.as_ref().map_or(0, Vec::len);
                            self.full_errors.remove(&key);
                            if let Some(prev) = self.full_entries.insert(key.clone(), img) {
                                let prev_bytes = prev.rgba.len()
                                    + prev.orig_rgba.as_ref().map_or(0, Vec::len);
                                self.full_bytes = self.full_bytes.saturating_sub(prev_bytes);
                            }
                            self.full_bytes += bytes;
                            self.touch_full(&key);
                            self.evict_full();
                        }
                        Err(err) => {
                            self.full_errors.insert(key, err);
                        }
                    }
                }
                DecodeEvent::ThumbReady { path, result } => {
                    self.thumb_inflight.remove(&path);
                    match result {
                        Ok(data) => {
                            self.thumb_skipped.remove(&path);
                            self.thumb_entries.insert(path.clone(), data);
                            self.touch_thumb(&path);
                            self.evict_thumb();
                        }
                        Err(_) => {
                            self.thumb_skipped.insert(path);
                        }
                    }
                }
                DecodeEvent::DimsReady { path, dims } => {
                    self.dims_inflight.remove(&path);
                    self.dims_entries.insert(path, dims);
                }
            }
        }

        any
    }

    pub fn request_full_with_priority(&mut self, path: &Path, page: usize, high_priority: bool) {
        let key = ImageKey {
            path: path.to_path_buf(),
            page,
        };
        if self.full_entries.contains_key(&key) {
            self.touch_full(&key);
            return;
        }
        if self.full_errors.contains_key(&key) || self.full_inflight.contains(&key) {
            return;
        }
        self.full_inflight.insert(key.clone());
        if high_priority {
            let _ = self.priority_tx.send(key);
        } else {
            let _ = self.full_tx.send(key);
        }
    }

    pub fn request_thumb(&mut self, path: &Path) {
        if self.thumb_entries.contains_key(path) {
            self.touch_thumb(path);
            return;
        }
        if self.thumb_inflight.contains(path) || self.thumb_skipped.contains(path) {
            return;
        }
        let p = path.to_path_buf();
        self.thumb_inflight.insert(p.clone());
        let _ = self.thumb_tx.send(p);
    }

    pub fn request_dimensions(&mut self, path: &Path) {
        if self.dims_entries.contains_key(path)
            || self.dims_inflight.contains(path)
            || self.dims_skipped.contains(path)
        {
            return;
        }
        let p = path.to_path_buf();
        self.dims_inflight.insert(p.clone());
        let _ = self.dims_tx.send(p);
    }

    pub fn clear_thumb_skipped(&mut self) {
        self.thumb_skipped.clear();
    }

    pub fn invalidate_path(&mut self, path: &Path) {
        crate::win_shell::invalidate_cloud_cache(path);
        self.thumb_inflight.remove(path);
        self.thumb_skipped.remove(path);
        self.thumb_entries.remove(path);
        self.thumb_order.retain(|p| p != path);
        self.dims_inflight.remove(path);
        self.dims_skipped.remove(path);
        self.dims_entries.remove(path);
        self.dims_inflight.remove(path);
        self.full_inflight.retain(|k| k.path != path);
        self.full_errors.retain(|k, _| k.path != path);
        self.full_order.retain(|k| k.path != path);
        let mut freed = 0usize;
        self.full_entries.retain(|k, v| {
            if k.path == path {
                freed += v.rgba.len() + v.orig_rgba.as_ref().map_or(0, Vec::len);
                false
            } else {
                true
            }
        });
        self.full_bytes = self.full_bytes.saturating_sub(freed);
    }

    pub fn get_dimensions(&self, path: &Path) -> Option<(u32, u32)> {
        self.dims_entries.get(path).copied()
    }

    pub fn get_full(&self, path: &Path, page: usize) -> Option<&Arc<DecodedImage>> {
        let key = ImageKey {
            path: path.to_path_buf(),
            page,
        };
        self.full_entries.get(&key)
    }

    pub fn get_error(&self, path: &Path, page: usize) -> Option<&str> {
        let key = ImageKey {
            path: path.to_path_buf(),
            page,
        };
        self.full_errors.get(&key).map(|s| s.as_str())
    }

    pub fn get_thumb(&self, path: &Path) -> Option<&(u32, u32, Vec<u8>)> {
        self.thumb_entries.get(path)
    }

    /// 预解码滑动窗口 `[-2, -1, 0, +1, +2]`，当前图走高优先级通道
    pub fn prefetch_window(&mut self, files: &[PathBuf], current: usize, current_page: usize) {
        if files.is_empty() {
            return;
        }
        let len = files.len() as isize;
        let offsets = [0isize, 1, -1, 2, -2];
        for off in offsets {
            let idx = current as isize + off;
            if idx >= 0 && idx < len {
                let page = if off == 0 { current_page } else { 0 };
                self.request_full_with_priority(&files[idx as usize], page, off == 0);
            }
        }
    }

    fn touch_full(&mut self, key: &ImageKey) {
        self.full_order.retain(|k| k != key);
        self.full_order.push_back(key.clone());
    }

    fn evict_full(&mut self) {
        while self.full_bytes > self.max_full_bytes && self.full_order.len() > 2 {
            if let Some(old) = self.full_order.pop_front() {
                if let Some(removed) = self.full_entries.remove(&old) {
                    let bytes =
                        removed.rgba.len() + removed.orig_rgba.as_ref().map_or(0, Vec::len);
                    self.full_bytes = self.full_bytes.saturating_sub(bytes);
                }
            }
        }
    }

    fn touch_thumb(&mut self, path: &Path) {
        self.thumb_order.retain(|p| p != path);
        self.thumb_order.push_back(path.to_path_buf());
    }

    fn evict_thumb(&mut self) {
        while self.thumb_order.len() > self.max_thumbs {
            if let Some(old) = self.thumb_order.pop_front() {
                self.thumb_entries.remove(&old);
            }
        }
    }
}
