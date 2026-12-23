//! OpenAI 兼容本地视觉模型（Qwen3.5-VL-9B / llama-server Router）接入客户端
//!
//! 关键工程约束（遵循 D:\AI_Local\Docs\本地Qwen能力接入与API调用指南.md）：
//! - 直接使用 std::net::TcpStream 发 HTTP/1.1 请求，100% 绕过 FlClash 等系统全局代理
//! - 默认关闭深度思考：chat_template_kwargs: { enable_thinking: false }
//! - 单并发串行队列（parallel = 1），防 RX 6700 XT 12GB 显存溢出
//! - 内存中 EXIF 纠偏 + 透明 PNG 铺白底 + 等比缩放 + JPEG Base64 编码，绝不修改原图
//! - 支持 OCR 模式（多方案可配置、SQLite 持久化）与对话模式（多轮上下文）

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{unbounded, Receiver, Sender};

use crate::image_loader;
use crate::library_db::LibraryDb;

const LLAMA_SERVER_EXE: &str = r"D:\AI_Local\02_backend\llama_cpp\llama-server.exe";
const LLAMA_SERVER_DIR: &str = r"D:\AI_Local\02_backend\llama_cpp";
const LLAMA_MODELS_INI: &str = r"D:\AI_Local\03_scripts\models.ini";
const LLAMA_LOG_FILE: &str = r"D:\AI_Local\02_backend\logs\llama_router.log";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiCallMode {
    Ocr,
    Chat,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrPresetConfig {
    pub name: String,
    pub max_edge: u32,
    pub jpeg_quality: u8,
    pub prompt: String,
}

pub fn display_ocr_preset_name(name: &str) -> &str {
    if !crate::i18n::is_english() {
        return name;
    }
    match name {
        "现代文档" => "Modern Doc",
        "古籍竖排" => "Classical Vertical",
        "手写模糊" => "Handwriting",
        "表格转MD" => "Table to MD",
        "画面描述" => "Image Description",
        other => other,
    }
}

pub fn display_provider_name(name: &str) -> &str {
    if !crate::i18n::is_english() {
        return name;
    }
    match name {
        "Qwen 9B (本地)" | "本地模型 · Qwen 9B" => "Local · Qwen 9B",
        "本地模型 · Qwen 14B" => "Local · Qwen 14B",
        "本地模型 · Qwen 35B" => "Local · Qwen 35B",
        "本地模型 · Ollama" => "Local · Ollama",
        "通义千问 (阿里云)" => "Alibaba Qwen",
        "智谱 GLM" => "Zhipu GLM",
        "月之暗面 Kimi" => "Moonshot Kimi",
        "豆包 (火山引擎)" => "Doubao (Volcengine)",
        "硅基流动 SiliconFlow" => "SiliconFlow",
        other => other,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProviderConfig {
    pub enabled: bool,
    pub name: String,
    pub endpoint: String,
    pub model: String,
    pub api_key: String,
    pub auto_launch: bool,
}

impl AiProviderConfig {
    pub fn is_local(&self) -> bool {
        let ep = self.endpoint.trim().to_ascii_lowercase();
        ep.starts_with("http://127.0.0.1") || ep.starts_with("http://localhost")
    }

    pub fn is_anthropic(&self) -> bool {
        let ep = self.endpoint.trim().to_ascii_lowercase();
        ep.contains("anthropic.com") || ep.ends_with("/v1/messages")
    }

    pub fn default_local() -> Self {
        Self {
            enabled: true,
            name: crate::i18n::t("本地模型 · Qwen 9B", "Local · Qwen 9B").to_owned(),
            endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_owned(),
            model: "qwen3.5-VL-9b".to_owned(),
            api_key: "sk-local".to_owned(),
            auto_launch: true,
        }
    }

    pub fn builtin_local_presets() -> Vec<Self> {
        vec![
            Self::default_local(),
            Self {
                enabled: true,
                name: crate::i18n::t("本地模型 · Qwen 14B", "Local · Qwen 14B").to_owned(),
                endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_owned(),
                model: "qwen3.5-VL-14b".to_owned(),
                api_key: "sk-local".to_owned(),
                auto_launch: true,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("本地模型 · Qwen 35B", "Local · Qwen 35B").to_owned(),
                endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_owned(),
                model: "qwen3.5-VL-35b".to_owned(),
                api_key: "sk-local".to_owned(),
                auto_launch: true,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("本地模型 · Ollama", "Local · Ollama").to_owned(),
                endpoint: "http://127.0.0.1:11434/v1/chat/completions".to_owned(),
                model: "qwen2.5vl:7b".to_owned(),
                api_key: "ollama".to_owned(),
                auto_launch: false,
            },
        ]
    }

    pub fn builtin_cloud_presets() -> Vec<Self> {
        vec![
            Self {
                enabled: true,
                name: "OpenAI (GPT-4o)".to_owned(),
                endpoint: "https://api.openai.com/v1/chat/completions".to_owned(),
                model: "gpt-4o-mini".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: "Claude (Anthropic)".to_owned(),
                endpoint: "https://api.anthropic.com/v1/messages".to_owned(),
                model: "claude-sonnet-4-20250514".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: "Google Gemini".to_owned(),
                endpoint:
                    "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
                        .to_owned(),
                model: "gemini-2.5-flash".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: "DeepSeek".to_owned(),
                endpoint: "https://api.deepseek.com/v1/chat/completions".to_owned(),
                model: "deepseek-chat".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("通义千问 (阿里云)", "Alibaba Qwen (DashScope)").to_owned(),
                endpoint: "https://dashscope.aliyuncs.com/compatible-mode/v1/chat/completions"
                    .to_owned(),
                model: "qwen-vl-max".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("智谱 GLM", "Zhipu GLM").to_owned(),
                endpoint: "https://open.bigmodel.cn/api/paas/v4/chat/completions".to_owned(),
                model: "glm-4v-flash".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("月之暗面 Kimi", "Moonshot Kimi").to_owned(),
                endpoint: "https://api.moonshot.cn/v1/chat/completions".to_owned(),
                model: "moonshot-v1-8k-vision-preview".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("豆包 (火山引擎)", "Doubao (Volcengine)").to_owned(),
                endpoint: "https://ark.cn-beijing.volces.com/api/v3/chat/completions".to_owned(),
                model: "doubao-1-5-vision-pro-32k-250115".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: crate::i18n::t("硅基流动 SiliconFlow", "SiliconFlow").to_owned(),
                endpoint: "https://api.siliconflow.cn/v1/chat/completions".to_owned(),
                model: "Qwen/Qwen2.5-VL-72B-Instruct".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
            Self {
                enabled: true,
                name: "OpenRouter".to_owned(),
                endpoint: "https://openrouter.ai/api/v1/chat/completions".to_owned(),
                model: "anthropic/claude-sonnet-4".to_owned(),
                api_key: String::new(),
                auto_launch: false,
            },
        ]
    }

    #[allow(dead_code)]
    pub fn builtin_presets() -> Vec<Self> {
        let mut v = Self::builtin_local_presets();
        v.extend(Self::builtin_cloud_presets());
        v
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProfileConfig {
    pub enabled: bool,
    pub auto_unload_on_switch: bool,
    pub active_provider_idx: usize,
    pub providers: Vec<AiProviderConfig>,
    pub ocr_presets: Vec<OcrPresetConfig>,
}

impl Default for AiProfileConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_unload_on_switch: true,
            active_provider_idx: 0,
            providers: vec![AiProviderConfig::default_local()],
            ocr_presets: vec![
                OcrPresetConfig {
                    name: "现代文档".to_owned(),
                    max_edge: 1600,
                    jpeg_quality: 90,
                    prompt: "请逐行准确提取图中所有文字，保留原有标点与段落，只输出正文。".to_owned(),
                },
                OcrPresetConfig {
                    name: "古籍竖排".to_owned(),
                    max_edge: 2560,
                    jpeg_quality: 96,
                    prompt: "这是一张古籍/地方志/家谱图片，请按正确的竖排或繁体阅读顺序准确识别全部文字，保留原有标点与断句，只输出正文。".to_owned(),
                },
                OcrPresetConfig {
                    name: "手写模糊".to_owned(),
                    max_edge: 2560,
                    jpeg_quality: 97,
                    prompt: "这是一张手写笔记或模糊残页图片，请尽可能准确地识别其中所有文字，不确定处可用 [?] 标注，只输出正文。".to_owned(),
                },
                OcrPresetConfig {
                    name: "表格转MD".to_owned(),
                    max_edge: 2048,
                    jpeg_quality: 93,
                    prompt: "请准确识别图中的表格/清单内容，并直接输出标准 Markdown 表格，确保行列对齐且数值无误。".to_owned(),
                },
                OcrPresetConfig {
                    name: "画面描述".to_owned(),
                    max_edge: 1600,
                    jpeg_quality: 90,
                    prompt: "请用清晰简洁的中文描述这张图片的主要内容、主体细节、构图氛围，以及图中包含的关键文字信息。".to_owned(),
                },
            ],
        }
    }
}

impl AiProfileConfig {
    pub fn active_provider(&self) -> &AiProviderConfig {
        let idx = self
            .active_provider_idx
            .min(self.providers.len().saturating_sub(1));
        &self.providers[idx]
    }

    pub fn active_provider_mut(&mut self) -> &mut AiProviderConfig {
        if self.providers.is_empty() {
            self.providers.push(AiProviderConfig::default_local());
            self.active_provider_idx = 0;
        } else if self.active_provider_idx >= self.providers.len() {
            self.active_provider_idx = self.providers.len() - 1;
        }
        &mut self.providers[self.active_provider_idx]
    }

    pub fn enabled_providers(&self) -> Vec<(usize, String)> {
        if !self.enabled {
            return Vec::new();
        }
        self.providers
            .iter()
            .enumerate()
            .filter(|(_, p)| p.enabled)
            .map(|(i, p)| {
                let n = if p.name.trim().is_empty() {
                    crate::i18n::t("未命名模型", "Untitled").to_owned()
                } else {
                    display_provider_name(&p.name).to_owned()
                };
                (i, n)
            })
            .collect()
    }

    pub fn active_name(&self) -> &str {
        if self.providers.is_empty() {
            "AI"
        } else {
            display_provider_name(&self.active_provider().name)
        }
    }

    pub fn profile_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(base).join("RuPic").join("ai_profile.ini"))
    }

    pub fn load() -> Self {
        let Some(p) = Self::profile_path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(p) else {
            return Self::default();
        };
        let mut parsed = Self::parse(&text);
        if parsed.providers.is_empty() {
            return Self::default();
        }
        if parsed.active_provider_idx >= parsed.providers.len() {
            parsed.active_provider_idx = 0;
        }
        if parsed.ocr_presets.is_empty() {
            parsed.ocr_presets = Self::default().ocr_presets;
        }
        parsed
    }

    pub fn save(&self) {
        let Some(p) = Self::profile_path() else {
            return;
        };
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(p, self.serialize());
    }

    #[allow(dead_code)]
    pub fn blank_template() -> String {
        "# RuPic AI 模型接入配置文件（空白模板，支持多家 AI）\n\
         # 在 RuPic「设置 → AI 模型接入 → 导入配置文件」中选择此文件即可一键导入。\n\n\
         [global]\n\
         enabled=true\n\
         active_provider=0\n\n\
         # 模型方案：可复制以下 [provider] 区块添加多个 AI（也兼容旧版 [model]）\n\
         [provider]\n\
         # 方案显示名称（例如：DeepSeek 或 Qwen 9B (本地)）\n\
         name=\n\
         # OpenAI 兼容 Chat Completions 接口地址\n\
         endpoint=\n\
         # 模型 ID（例如：deepseek-chat / gpt-4o-mini / qwen3.5-VL-9b）\n\
         model=\n\
         # API Key（本地服务可随意填写，如 sk-local）\n\
         api_key=\n\
         # 若本机 127.0.0.1:8080 未启动，是否自动静默拉起 llama-server（true / false）\n\
         auto_launch=\n\n\
         # OCR 模式方案：可复制以下 [ocr] 区块添加多个方案\n\
         [ocr]\n\
         name=\n\
         max_edge=\n\
         jpeg_quality=\n\
         prompt=\n"
            .to_owned()
    }

    pub fn serialize(&self) -> String {
        let mut out = format!(
            "[global]\nenabled={}\nauto_unload_on_switch={}\nactive_provider={}\n",
            self.enabled, self.auto_unload_on_switch, self.active_provider_idx
        );
        for prov in &self.providers {
            out.push_str(&format!(
                "\n[provider]\nenabled={}\nname={}\nendpoint={}\nmodel={}\napi_key={}\nauto_launch={}\n",
                prov.enabled, prov.name, prov.endpoint, prov.model, prov.api_key, prov.auto_launch
            ));
        }
        for p in &self.ocr_presets {
            let one_line_prompt = p.prompt.replace('\n', "\\n");
            out.push_str(&format!(
                "\n[ocr]\nname={}\nmax_edge={}\njpeg_quality={}\nprompt={one_line_prompt}\n",
                p.name, p.max_edge, p.jpeg_quality
            ));
        }
        out
    }

    pub fn parse(text: &str) -> Self {
        let mut cfg = Self {
            enabled: true,
            auto_unload_on_switch: true,
            active_provider_idx: 0,
            providers: Vec::new(),
            ocr_presets: Vec::new(),
        };
        enum Section {
            None,
            Global,
            Provider,
            Ocr,
        }
        let mut sec = Section::None;
        let mut cur_prov: Option<AiProviderConfig> = None;
        let mut cur_ocr: Option<OcrPresetConfig> = None;

        let flush = |prov: &mut Option<AiProviderConfig>,
                     ocr: &mut Option<OcrPresetConfig>,
                     cfg: &mut AiProfileConfig| {
            if let Some(p) = prov.take() {
                if !p.name.is_empty() || !p.endpoint.is_empty() || !p.model.is_empty() {
                    cfg.providers.push(p);
                }
            }
            if let Some(o) = ocr.take() {
                if !o.name.is_empty() {
                    cfg.ocr_presets.push(o);
                }
            }
        };

        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == "[global]" {
                flush(&mut cur_prov, &mut cur_ocr, &mut cfg);
                sec = Section::Global;
                continue;
            }
            if line == "[provider]" || line == "[model]" {
                flush(&mut cur_prov, &mut cur_ocr, &mut cfg);
                cur_prov = Some(AiProviderConfig {
                    enabled: true,
                    name: String::new(),
                    endpoint: String::new(),
                    model: String::new(),
                    api_key: String::new(),
                    auto_launch: false,
                });
                sec = Section::Provider;
                continue;
            }
            if line == "[ocr]" {
                flush(&mut cur_prov, &mut cur_ocr, &mut cfg);
                cur_ocr = Some(OcrPresetConfig {
                    name: String::new(),
                    max_edge: 1600,
                    jpeg_quality: 90,
                    prompt: String::new(),
                });
                sec = Section::Ocr;
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            match sec {
                Section::Global => match key {
                    "enabled" => cfg.enabled = val != "false",
                    "auto_unload_on_switch" => cfg.auto_unload_on_switch = val != "false",
                    "active_provider" => {
                        if let Ok(idx) = val.parse::<usize>() {
                            cfg.active_provider_idx = idx;
                        }
                    }
                    _ => {}
                },
                Section::Provider => {
                    if let Some(ref mut p) = cur_prov {
                        match key {
                            "enabled" => p.enabled = val != "false",
                            "name" => p.name = val.to_owned(),
                            "endpoint" => p.endpoint = val.to_owned(),
                            "model" => p.model = val.to_owned(),
                            "api_key" => p.api_key = val.to_owned(),
                            "auto_launch" => {
                                if !val.is_empty() {
                                    p.auto_launch = val != "false";
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Section::Ocr => {
                    if let Some(ref mut o) = cur_ocr {
                        match key {
                            "name" => o.name = val.to_owned(),
                            "max_edge" => {
                                if let Ok(n) = val.parse::<u32>() {
                                    o.max_edge = n.clamp(512, 4096);
                                }
                            }
                            "jpeg_quality" => {
                                if let Ok(n) = val.parse::<u8>() {
                                    o.jpeg_quality = n.clamp(50, 100);
                                }
                            }
                            "prompt" => o.prompt = val.replace("\\n", "\n"),
                            _ => {}
                        }
                    }
                }
                Section::None => {}
            }
        }
        flush(&mut cur_prov, &mut cur_ocr, &mut cfg);
        cfg
    }
}

enum JobKind {
    Ocr {
        preset_name: String,
        prompt: String,
        max_edge: u32,
        jpeg_quality: u8,
    },
    Chat {
        messages: Vec<(String, String)>,
    },
}

struct AiJob {
    path: PathBuf,
    kind: JobKind,
    provider: AiProviderConfig,
    prev_local_to_unload: Option<(String, String)>,
    cancel: Arc<AtomicBool>,
}

enum AiEvent {
    Status(String),
    Started(PathBuf, String, bool),
    Delta(PathBuf, String, bool),
    Done {
        path: PathBuf,
        model: String,
        preset: String,
        content: String,
        is_chat: bool,
    },
    Failed {
        path: PathBuf,
        err: String,
    },
}

pub struct AiVisionManager {
    job_tx: Sender<AiJob>,
    evt_tx: Sender<AiEvent>,
    evt_rx: Receiver<AiEvent>,
    pub call_mode: AiCallMode,
    pub selected_ocr_idx: usize,
    pub active_path: Option<PathBuf>,
    pub active_model: Option<String>,
    pub last_viewed_key: Option<(PathBuf, String)>,
    last_loaded_local: Option<(String, String)>,
    pub last_parent_outer: Option<eframe::egui::Rect>,
    pub copied_at: Option<std::time::Instant>,
    pub pending_paths: Vec<PathBuf>,
    pub queue: Vec<PathBuf>,
    pub batch_paths: Vec<PathBuf>,
    pub batch_done: usize,
    pub status: String,
    pub streaming_text: String,
    pub custom_prompt: String,
    pub chat_input: String,
    pub chat_history: HashMap<(PathBuf, String), Vec<(String, String)>>,
    pub results_cache: HashMap<(PathBuf, String), String>,
    cancel_flag: Arc<AtomicBool>,
}

impl Default for AiVisionManager {
    fn default() -> Self {
        let (job_tx, job_rx) = unbounded::<AiJob>();
        let (evt_tx, evt_rx) = unbounded::<AiEvent>();
        let worker_tx = evt_tx.clone();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                if job.cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let is_chat = matches!(job.kind, JobKind::Chat { .. });
                let _ = worker_tx.send(AiEvent::Started(
                    job.path.clone(),
                    job.provider.model.clone(),
                    is_chat,
                ));
                run_single_job(job, &worker_tx);
            }
        });

        let results_cache = LibraryDb::open()
            .map(|db| db.load_all_ocr_text())
            .unwrap_or_default();

        Self {
            job_tx,
            evt_tx,
            evt_rx,
            call_mode: AiCallMode::Ocr,
            selected_ocr_idx: 0,
            active_path: None,
            active_model: None,
            last_viewed_key: None,
            last_loaded_local: None,
            last_parent_outer: None,
            copied_at: None,
            pending_paths: Vec::new(),
            queue: Vec::new(),
            batch_paths: Vec::new(),
            batch_done: 0,
            status: crate::i18n::t("待机", "Idle").to_owned(),
            streaming_text: String::new(),
            custom_prompt: String::new(),
            chat_input: String::new(),
            chat_history: HashMap::new(),
            results_cache,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl AiVisionManager {
    pub fn is_busy(&self) -> bool {
        self.active_path.is_some()
    }

    fn take_prev_local_for(&mut self, prov: &AiProviderConfig, auto_unload: bool) -> Option<(String, String)> {
        let unload = if auto_unload {
            match self.last_loaded_local.clone() {
                Some((old_hp, old_model)) if old_model != prov.model => Some((old_hp, old_model)),
                _ => None,
            }
        } else {
            None
        };
        if prov.is_local() {
            let (hp, _) = parse_http_endpoint(&prov.endpoint);
            self.last_loaded_local = Some((hp, prov.model.clone()));
        } else if unload.is_some() {
            self.last_loaded_local = None;
        }
        unload
    }

    pub fn enqueue_ocr(
        &mut self,
        paths: Vec<PathBuf>,
        preset: OcrPresetConfig,
        profile: &AiProfileConfig,
        force: bool,
    ) {
        let prov = profile.active_provider();
        if !force
            && paths.len() == 1
            && self
                .results_cache
                .contains_key(&(paths[0].clone(), prov.model.clone()))
        {
            self.status = crate::i18n::t("已加载缓存结果", "Cached result loaded").to_owned();
            return;
        }
        let prompt = if self.custom_prompt.trim().is_empty() {
            preset.prompt.clone()
        } else {
            self.custom_prompt.trim().to_owned()
        };
        let cancel = self.cancel_flag.clone();
        cancel.store(false, Ordering::Relaxed);
        self.batch_paths = paths.clone();
        self.batch_done = 0;
        let mut unload_prev = self.take_prev_local_for(prov, profile.auto_unload_on_switch);
        for p in paths {
            if !self.queue.contains(&p) {
                self.queue.push(p.clone());
            }
            let _ = self.job_tx.send(AiJob {
                path: p,
                kind: JobKind::Ocr {
                    preset_name: preset.name.clone(),
                    prompt: prompt.clone(),
                    max_edge: preset.max_edge,
                    jpeg_quality: preset.jpeg_quality,
                },
                provider: prov.clone(),
                prev_local_to_unload: unload_prev.take(),
                cancel: cancel.clone(),
            });
        }
    }

    pub fn send_chat(&mut self, path: PathBuf, user_msg: String, profile: &AiProfileConfig) {
        let msg = user_msg.trim().to_owned();
        if msg.is_empty() {
            return;
        }
        let prov = profile.active_provider();
        let key = (path.clone(), prov.model.clone());
        let hist = self.chat_history.entry(key).or_default();
        hist.push(("user".to_owned(), msg));
        let snapshot = hist.clone();
        let cancel = self.cancel_flag.clone();
        cancel.store(false, Ordering::Relaxed);
        let unload_prev = self.take_prev_local_for(prov, profile.auto_unload_on_switch);
        let _ = self.job_tx.send(AiJob {
            path,
            kind: JobKind::Chat { messages: snapshot },
            provider: prov.clone(),
            prev_local_to_unload: unload_prev,
            cancel,
        });
    }

    pub fn cancel_all(&mut self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
        self.queue.clear();
        self.active_path = None;
        self.active_model = None;
        self.status = crate::i18n::t("已取消", "Cancelled").to_owned();
        self.cancel_flag = Arc::new(AtomicBool::new(false));
    }

    pub fn unload_async(&mut self, endpoint: String, model: String) {
        self.last_loaded_local = None;
        self.status = crate::i18n::t("正在释放模型占用...", "Unloading model...").to_owned();
        let (host_port, _) = parse_http_endpoint(&endpoint);
        let tx = self.evt_tx.clone();
        std::thread::spawn(move || {
            let body = format!("{{\"model\":\"{}\"}}", json_escape(&model));
            match http_post_read_status(&host_port, "/models/unload", &body) {
                Ok(code) if code >= 200 && code < 300 => {
                    let _ = tx.send(AiEvent::Status(crate::i18n::t("已释放模型占用", "Model unloaded").to_owned()));
                }
                Ok(code) => {
                    let _ = tx.send(AiEvent::Status(format!("释放返回 HTTP {code}")));
                }
                Err(e) => {
                    let _ = tx.send(AiEvent::Status(format!("释放失败：{e}")));
                }
            }
        });
    }

    pub fn poll_events(&mut self) -> bool {
        let mut any = false;
        while let Ok(evt) = self.evt_rx.try_recv() {
            any = true;
            match evt {
                AiEvent::Status(s) => self.status = s,
                AiEvent::Started(p, m, _is_chat) => {
                    self.active_path = Some(p);
                    self.active_model = Some(m);
                    self.streaming_text.clear();
                    self.status = crate::i18n::t("正在预处理图片...", "Preprocessing image...").to_owned();
                }
                AiEvent::Delta(p, chunk, _is_chat) => {
                    if self.active_path.as_ref() == Some(&p) {
                        self.streaming_text.push_str(&chunk);
                        self.status = crate::i18n::t("生成中...", "Generating...").to_owned();
                    }
                }
                AiEvent::Done {
                    path,
                    model,
                    preset,
                    content,
                    is_chat,
                } => {
                    let final_text = content.trim().to_owned();
                    if is_chat {
                        if !final_text.is_empty() {
                            self.chat_history
                                .entry((path.clone(), model.clone()))
                                .or_default()
                                .push(("assistant".to_owned(), final_text));
                        }
                        self.streaming_text.clear();
                    } else if !final_text.is_empty() {
                        if let Ok(db) = LibraryDb::open() {
                            db.upsert_ocr(&path, &model, &preset, &final_text);
                        }
                        self.results_cache
                            .insert((path.clone(), model), final_text);
                    }
                    self.queue.retain(|x| x != &path);
                    if !is_chat && self.batch_paths.contains(&path) {
                        self.batch_done = (self.batch_done + 1).min(self.batch_paths.len());
                    }
                    if self.active_path.as_ref() == Some(&path) {
                        self.active_path = None;
                        self.active_model = None;
                    }
                    self.status = if self.queue.is_empty() {
                        crate::i18n::t("已完成", "Done").to_owned()
                    } else if crate::i18n::is_english() {
                        format!("Done ({} left)", self.queue.len())
                    } else {
                        format!("已完成，队列剩余 {} 张", self.queue.len())
                    };
                }
                AiEvent::Failed { path, err } => {
                    self.queue.retain(|x| x != &path);
                    if self.batch_paths.contains(&path) {
                        self.batch_done = (self.batch_done + 1).min(self.batch_paths.len());
                    }
                    if self.active_path.as_ref() == Some(&path) {
                        self.active_path = None;
                        self.active_model = None;
                    }
                    self.status = format!("{}{err}", crate::i18n::t("失败：", "Error: "));
                }
            }
        }
        any
    }

    pub fn text_for(&self, path: &Path, model: &str) -> &str {
        if self.active_path.as_ref().is_some_and(|p| p == path)
            && self.active_model.as_deref() == Some(model)
            && !self.streaming_text.is_empty()
        {
            return &self.streaming_text;
        }
        self.results_cache
            .get(&(path.to_path_buf(), model.to_owned()))
            .map(String::as_str)
            .unwrap_or("")
    }

    /// 检查指定图片在任意模型下的已缓存 OCR 结果是否包含查询词（忽略大小写）
    pub fn matches_ocr_text(&self, path: &Path, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        self.results_cache
            .iter()
            .any(|((p, _), text)| p == path && text.to_lowercase().contains(query_lower))
    }

    /// 返回包含查询词的 OCR 文本摘要片段（用于悬浮提示匹配理由）
    pub fn ocr_match_snippet(&self, path: &Path, query_lower: &str) -> Option<String> {
        if query_lower.is_empty() {
            return None;
        }
        for ((p, _), text) in &self.results_cache {
            if p != path {
                continue;
            }
            let flat: String = text
                .chars()
                .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
                .collect();
            let lower_chars: Vec<char> = flat.to_lowercase().chars().collect();
            let q_chars: Vec<char> = query_lower.chars().collect();
            let orig_chars: Vec<char> = flat.chars().collect();
            if q_chars.is_empty() || lower_chars.len() != orig_chars.len() {
                if flat.to_lowercase().contains(query_lower) {
                    let s: String = orig_chars.iter().take(40).collect();
                    return Some(s.trim().to_owned());
                }
                continue;
            }
            if let Some(pos) = lower_chars
                .windows(q_chars.len())
                .position(|w| w == q_chars.as_slice())
            {
                let start = pos.saturating_sub(12);
                let end = (pos + q_chars.len() + 28).min(orig_chars.len());
                let mut snippet = String::new();
                if start > 0 {
                    snippet.push_str("...");
                }
                for ch in &orig_chars[start..end] {
                    snippet.push(*ch);
                }
                if end < orig_chars.len() {
                    snippet.push_str("...");
                }
                return Some(snippet.trim().to_owned());
            }
        }
        None
    }

    /// 收集当前可导出的 OCR 结果（批量模式优先导出整批已完成项）
    pub fn collect_export_items(
        &self,
        target_path: Option<&Path>,
        model: &str,
    ) -> Vec<(PathBuf, String)> {
        if self.batch_paths.len() > 1 {
            self.batch_paths
                .iter()
                .filter_map(|p| {
                    let text = self.results_cache.get(&(p.clone(), model.to_owned()))?;
                    if text.trim().is_empty() {
                        None
                    } else {
                        Some((p.clone(), text.clone()))
                    }
                })
                .collect()
        } else if let Some(p) = target_path {
            let text = self.text_for(p, model);
            if text.trim().is_empty() {
                Vec::new()
            } else {
                vec![(p.to_path_buf(), text.to_owned())]
            }
        } else {
            Vec::new()
        }
    }

    pub fn format_export_md(items: &[(PathBuf, String)], model: &str) -> String {
        let mut out = String::new();
        out.push_str(&format!("# RuPic OCR Export ({model})\n\n"));
        for (p, text) in items {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("image");
            out.push_str(&format!(
                "## {name}\n\n- Path: `{}`\n\n{text}\n\n---\n\n",
                p.display()
            ));
        }
        out
    }

    pub fn format_export_txt(items: &[(PathBuf, String)], model: &str) -> String {
        let mut out = String::new();
        out.push_str(&format!("RuPic OCR Export ({model})\n\n"));
        for (p, text) in items {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("image");
            out.push_str(&format!("=== {name} ===\n{}\n\n{text}\n\n", p.display()));
        }
        out
    }

    pub fn format_export_json(items: &[(PathBuf, String)], model: &str) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!("  \"model\": \"{}\",\n", json_escape(model)));
        out.push_str("  \"items\": [\n");
        for (i, (p, text)) in items.iter().enumerate() {
            let comma = if i + 1 < items.len() { "," } else { "" };
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("image");
            out.push_str(&format!(
                "    {{\"name\": \"{}\", \"path\": \"{}\", \"text\": \"{}\"}}{comma}\n",
                json_escape(name),
                json_escape(&p.to_string_lossy()),
                json_escape(text),
            ));
        }
        out.push_str("  ]\n}\n");
        out
    }
}

fn parse_http_endpoint(url: &str) -> (String, String) {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .unwrap_or(trimmed);
    if let Some((hp, path)) = without_scheme.split_once('/') {
        (hp.to_owned(), format!("/{path}"))
    } else {
        (without_scheme.to_owned(), "/v1/chat/completions".to_owned())
    }
}

fn connect_tcp(host_port: &str, timeout: Duration) -> Result<TcpStream, String> {
    let mut addrs = host_port
        .to_socket_addrs()
        .map_err(|e| format!("解析地址 {host_port} 失败：{e}"))?;
    let addr = addrs.next().ok_or_else(|| "无可用地址".to_owned())?;
    TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("连接 {host_port} 失败：{e}"))
}

fn probe_models(host_port: &str) -> bool {
    let Ok(mut stream) = connect_tcp(host_port, Duration::from_millis(1200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let req = format!("GET /models HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut line).is_ok() && line.contains("200")
}

fn http_post_read_status(host_port: &str, path: &str, body: &str) -> Result<u16, String> {
    let mut stream = connect_tcp(host_port, Duration::from_secs(2))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut line = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let code = line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    Ok(code)
}

fn auto_launch_llama_server(host_port: &str, tx: &Sender<AiEvent>) -> Result<(), String> {
    if !Path::new(LLAMA_SERVER_EXE).is_file() {
        return Err(format!("未找到本地后端：{LLAMA_SERVER_EXE}"));
    }
    let _ = tx.send(AiEvent::Status(crate::i18n::t("正在唤醒本地视觉模型...", "Starting local vision model...").to_owned()));

    let mut cmd = std::process::Command::new(LLAMA_SERVER_EXE);
    cmd.args([
        "--models-preset",
        LLAMA_MODELS_INI,
        "--models-max",
        "1",
        "--host",
        "127.0.0.1",
        "--port",
        "8080",
        "--log-file",
        LLAMA_LOG_FILE,
    ]);
    let old_path = std::env::var("PATH").unwrap_or_default();
    cmd.env("PATH", format!("{LLAMA_SERVER_DIR};{old_path}"));

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    cmd.spawn()
        .map_err(|e| format!("拉起 llama-server 失败：{e}"))?;

    for _ in 0..16 {
        std::thread::sleep(Duration::from_millis(500));
        if probe_models(host_port) {
            return Ok(());
        }
    }
    Err("等待 llama-server 启动超时".to_owned())
}

fn preprocess_image_to_jpeg(path: &Path, max_edge: u32, quality: u8) -> Result<Vec<u8>, String> {
    let decoded = image_loader::load_image(path, 0)?;
    let (tw, th, resized) = image_loader::downscale_rgba_fast(
        decoded.width,
        decoded.height,
        &decoded.rgba,
        max_edge,
    );

    let mut rgb = Vec::with_capacity((tw * th * 3) as usize);
    for px in resized.chunks_exact(4) {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        rgb.push((px[0] as f32 * a + 255.0 * inv).round() as u8);
        rgb.push((px[1] as f32 * a + 255.0 * inv).round() as u8);
        rgb.push((px[2] as f32 * a + 255.0 * inv).round() as u8);
    }

    let img = image::RgbImage::from_raw(tw, th, rgb)
        .ok_or_else(|| "构造预处理图像失败".to_owned())?;
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    enc.encode_image(&img)
        .map_err(|e| format!("JPEG 编码失败：{e}"))?;
    Ok(out)
}

#[cfg(target_os = "windows")]
fn stream_https_sse(
    endpoint: &str,
    api_key: &str,
    is_anthropic: bool,
    body: &str,
    cancel: &AtomicBool,
    mut on_delta: impl FnMut(String),
) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type HInternet = *mut core::ffi::c_void;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: u32,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpConnect(
            h_session: HInternet,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            h_connect: HInternet,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSendRequest(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *mut core::ffi::c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(
            h_request: HInternet,
            lp_reserved: *mut core::ffi::c_void,
        ) -> i32;
        fn WinHttpQueryHeaders(
            h_request: HInternet,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut core::ffi::c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(
            h_request: HInternet,
            lpdw_number_of_bytes_available: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            h_request: HInternet,
            lp_buffer: *mut core::ffi::c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h_internet: HInternet) -> i32;
        fn WinHttpSetTimeouts(
            h_internet: HInternet,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> i32;
    }

    struct HandleGuard(HInternet);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    let (host_port, api_path) = parse_http_endpoint(endpoint);
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        (h.to_owned(), p.parse::<u16>().unwrap_or(443))
    } else {
        (host_port, 443)
    };

    let agent = to_wide("RuPic-AI/1.0");
    let session = unsafe {
        WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen 失败".to_owned());
    }
    let _sg = HandleGuard(session);
    unsafe {
        WinHttpSetTimeouts(session, 10_000, 15_000, 30_000, 240_000);
    }

    let host_w = to_wide(&host);
    let connect = unsafe { WinHttpConnect(session, host_w.as_ptr(), port, 0) };
    if connect.is_null() {
        return Err(format!("连接 {host}:{port} 失败"));
    }
    let _cg = HandleGuard(connect);

    let verb_w = to_wide("POST");
    let path_w = to_wide(&api_path);
    let request = unsafe {
        WinHttpOpenRequest(
            connect,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    if request.is_null() {
        return Err("WinHttpOpenRequest 失败".to_owned());
    }
    let _rg = HandleGuard(request);

    let mut hdr = String::from("Content-Type: application/json\r\nAccept: text/event-stream\r\n");
    if !api_key.trim().is_empty() {
        if is_anthropic {
            hdr.push_str(&format!(
                "x-api-key: {}\r\nanthropic-version: 2023-06-01\r\n",
                api_key.trim()
            ));
        } else {
            hdr.push_str(&format!("Authorization: Bearer {}\r\n", api_key.trim()));
        }
    }
    let hdr_w = to_wide(&hdr);
    let body_bytes = body.as_bytes();
    let sent = unsafe {
        WinHttpSendRequest(
            request,
            hdr_w.as_ptr(),
            u32::MAX,
            body_bytes.as_ptr() as *mut core::ffi::c_void,
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        )
    };
    if sent == 0 {
        return Err("HTTPS 请求发送失败".to_owned());
    }
    if unsafe { WinHttpReceiveResponse(request, ptr::null_mut()) } == 0 {
        return Err("等待 HTTPS 响应失败".to_owned());
    }

    let mut status_code: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let _ = unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut status_code as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
        )
    };
    if !(200..300).contains(&status_code) {
        let mut err_buf = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if unsafe { WinHttpQueryDataAvailable(request, &mut avail) } == 0 || avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    request,
                    chunk.as_mut_ptr().cast(),
                    avail,
                    &mut read,
                )
            } == 0
                || read == 0
            {
                break;
            }
            chunk.truncate(read as usize);
            err_buf.extend_from_slice(&chunk);
            if err_buf.len() > 512 {
                break;
            }
        }
        let msg = String::from_utf8_lossy(&err_buf);
        let snippet: String = msg.chars().take(160).collect();
        return Err(format!("HTTP {status_code}：{snippet}"));
    }

    let mut pending = Vec::<u8>::new();
    let mut buf = [0u8; 4096];
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut read: u32 = 0;
        let ok = unsafe {
            WinHttpReadData(
                request,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
        };
        if ok == 0 || read == 0 {
            break;
        }
        pending.extend_from_slice(&buf[..read as usize]);
        while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = pending.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let trimmed = line.trim();
            if let Some(data) = trimmed.strip_prefix("data:") {
                let payload = data.trim();
                if payload == "[DONE]" {
                    return Ok(());
                }
                if let Some(delta) = extract_sse_delta_content(payload) {
                    if !delta.is_empty() {
                        on_delta(delta);
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn stream_https_sse(
    _endpoint: &str,
    _api_key: &str,
    _is_anthropic: bool,
    _body: &str,
    _cancel: &AtomicBool,
    _on_delta: impl FnMut(String),
) -> Result<(), String> {
    Err("HTTPS AI 接入目前仅支持 Windows 平台".to_owned())
}

fn run_single_job(job: AiJob, tx: &Sender<AiEvent>) {
    if let Some((old_hp, old_model)) = job.prev_local_to_unload.clone() {
        let _ = tx.send(AiEvent::Status(if crate::i18n::is_english() {
            format!("Unloading {old_model}...")
        } else {
            format!("正在卸载旧模型 {old_model}...")
        }));
        let unload_body = format!("{{\"model\":\"{}\"}}", json_escape(&old_model));
        let _ = http_post_read_status(&old_hp, "/models/unload", &unload_body);
    }
    let is_https = job.provider.endpoint.trim().starts_with("https://");
    let (host_port, api_path) = parse_http_endpoint(&job.provider.endpoint);
    if !is_https && !probe_models(&host_port) {
        if job.provider.auto_launch && host_port.starts_with("127.0.0.1") {
            if let Err(e) = auto_launch_llama_server(&host_port, tx) {
                let _ = tx.send(AiEvent::Failed {
                    path: job.path,
                    err: e,
                });
                return;
            }
        } else {
            let _ = tx.send(AiEvent::Failed {
                path: job.path,
                err: format!("服务未启动 ({host_port})"),
            });
            return;
        }
    }

    if job.cancel.load(Ordering::Relaxed) {
        return;
    }

    let (is_chat, preset_name, max_edge, quality) = match &job.kind {
        JobKind::Ocr {
            preset_name,
            max_edge,
            jpeg_quality,
            ..
        } => (false, preset_name.clone(), *max_edge, *jpeg_quality),
        JobKind::Chat { .. } => (true, "对话".to_owned(), 1600, 90),
    };

    let jpeg_bytes = match preprocess_image_to_jpeg(&job.path, max_edge, quality) {
        Ok(b) => b,
        Err(e) => {
            let _ = tx.send(AiEvent::Failed {
                path: job.path,
                err: e,
            });
            return;
        }
    };
    let b64 = base64_encode(&jpeg_bytes);
    let extra_kwargs = if job.provider.is_local() {
        "\"chat_template_kwargs\":{\"enable_thinking\":false},"
    } else {
        ""
    };

    let is_anthropic = job.provider.is_anthropic();
    let body = if is_anthropic {
        match &job.kind {
            JobKind::Ocr { prompt, .. } => format!(
                "{{\"model\":\"{}\",\"max_tokens\":4096,\"stream\":true,\"messages\":[{{\"role\":\"user\",\"content\":[{{\"type\":\"image\",\"source\":{{\"type\":\"base64\",\"media_type\":\"image/jpeg\",\"data\":\"{b64}\"}}}},{{\"type\":\"text\",\"text\":\"{}\"}}]}}]}}",
                json_escape(&job.provider.model),
                json_escape(prompt),
            ),
            JobKind::Chat { messages } => {
                let mut msgs_json = String::new();
                for (i, (role, content)) in messages.iter().enumerate() {
                    if i > 0 {
                        msgs_json.push(',');
                    }
                    if i == 0 && role == "user" {
                        msgs_json.push_str(&format!(
                            "{{\"role\":\"user\",\"content\":[{{\"type\":\"image\",\"source\":{{\"type\":\"base64\",\"media_type\":\"image/jpeg\",\"data\":\"{b64}\"}}}},{{\"type\":\"text\",\"text\":\"{}\"}}]}}",
                            json_escape(content),
                        ));
                    } else {
                        msgs_json.push_str(&format!(
                            "{{\"role\":\"{}\",\"content\":\"{}\"}}",
                            json_escape(role),
                            json_escape(content),
                        ));
                    }
                }
                format!(
                    "{{\"model\":\"{}\",\"max_tokens\":4096,\"stream\":true,\"messages\":[{msgs_json}]}}",
                    json_escape(&job.provider.model),
                )
            }
        }
    } else {
        match &job.kind {
            JobKind::Ocr { prompt, .. } => format!(
                "{{\"model\":\"{}\",\"stream\":true,\"temperature\":0.1,\"max_tokens\":4096,{extra_kwargs}\"messages\":[{{\"role\":\"user\",\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}},{{\"type\":\"image_url\",\"image_url\":{{\"url\":\"data:image/jpeg;base64,{b64}\"}}}}]}}]}}",
                json_escape(&job.provider.model),
                json_escape(prompt),
            ),
            JobKind::Chat { messages } => {
                let mut msgs_json = String::new();
                for (i, (role, content)) in messages.iter().enumerate() {
                    if i > 0 {
                        msgs_json.push(',');
                    }
                    if i == 0 && role == "user" {
                        msgs_json.push_str(&format!(
                            "{{\"role\":\"user\",\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}},{{\"type\":\"image_url\",\"image_url\":{{\"url\":\"data:image/jpeg;base64,{b64}\"}}}}]}}",
                            json_escape(content),
                        ));
                    } else {
                        msgs_json.push_str(&format!(
                            "{{\"role\":\"{}\",\"content\":\"{}\"}}",
                            json_escape(role),
                            json_escape(content),
                        ));
                    }
                }
                format!(
                    "{{\"model\":\"{}\",\"stream\":true,\"temperature\":0.3,\"max_tokens\":4096,{extra_kwargs}\"messages\":[{msgs_json}]}}",
                    json_escape(&job.provider.model),
                )
            }
        }
    };

    let _ = tx.send(AiEvent::Status(crate::i18n::t("读图中...", "Analyzing image...").to_owned()));

    let mut full_content = String::new();
    if is_https {
        let res = stream_https_sse(
            &job.provider.endpoint,
            &job.provider.api_key,
            is_anthropic,
            &body,
            &job.cancel,
            |delta| {
                full_content.push_str(&delta);
                let _ = tx.send(AiEvent::Delta(job.path.clone(), delta, is_chat));
            },
        );
        if let Err(e) = res {
            let _ = tx.send(AiEvent::Failed {
                path: job.path,
                err: e,
            });
            return;
        }
        let _ = tx.send(AiEvent::Done {
            path: job.path,
            model: job.provider.model,
            preset: preset_name,
            content: full_content,
            is_chat,
        });
        return;
    }

    let mut stream = match connect_tcp(&host_port, Duration::from_secs(5)) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(AiEvent::Failed {
                path: job.path,
                err: e,
            });
            return;
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(240)));
    let auth = if job.provider.api_key.is_empty() {
        "sk-local"
    } else {
        job.provider.api_key.as_str()
    };
    let req = format!(
        "POST {api_path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nAuthorization: Bearer {auth}\r\nAccept: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(e) = stream.write_all(req.as_bytes()) {
        let _ = tx.send(AiEvent::Failed {
            path: job.path,
            err: format!("发送请求失败：{e}"),
        });
        return;
    }

    let mut reader = BufReader::new(stream);
    let mut header_line = String::new();
    let mut status_ok = false;
    loop {
        header_line.clear();
        match reader.read_line(&mut header_line) {
            Ok(0) => break,
            Ok(_) => {
                if header_line.starts_with("HTTP/") && header_line.contains(" 200") {
                    status_ok = true;
                }
                if header_line == "\r\n" || header_line == "\n" {
                    break;
                }
            }
            Err(e) => {
                let _ = tx.send(AiEvent::Failed {
                    path: job.path,
                    err: format!("读取响应头失败：{e}"),
                });
                return;
            }
        }
    }
    if !status_ok {
        let mut err_body = String::new();
        let _ = reader.read_to_string(&mut err_body);
        let snippet: String = err_body.chars().take(120).collect();
        let _ = tx.send(AiEvent::Failed {
            path: job.path,
            err: format!("服务端返回异常：{snippet}"),
        });
        return;
    }

    let mut line = String::new();
    loop {
        if job.cancel.load(Ordering::Relaxed) {
            return;
        }
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if let Some(data) = trimmed.strip_prefix("data:") {
                    let payload = data.trim();
                    if payload == "[DONE]" {
                        break;
                    }
                    if let Some(delta) = extract_sse_delta_content(payload) {
                        if !delta.is_empty() {
                            full_content.push_str(&delta);
                            let _ = tx.send(AiEvent::Delta(job.path.clone(), delta, is_chat));
                        }
                    }
                }
            }
            Err(e) => {
                let _ = tx.send(AiEvent::Failed {
                    path: job.path,
                    err: format!("流式读取中断：{e}"),
                });
                return;
            }
        }
    }

    let _ = tx.send(AiEvent::Done {
        path: job.path,
        model: job.provider.model,
        preset: preset_name,
        content: full_content,
        is_chat,
    });
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn extract_sse_delta_content(json: &str) -> Option<String> {
    let delta_idx = json.find("\"delta\"")?;
    let rest = &json[delta_idx..];
    let c_idx = if let Some(p) = rest.find("\"content\":") {
        p + "\"content\":".len()
    } else if let Some(p) = rest.find("\"text\":") {
        p + "\"text\":".len()
    } else {
        return None;
    };
    let mut chars = rest[c_idx..].chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else {
            break;
        }
    }
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '"' {
            return Some(out);
        }
        if c == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'u' => {
                    let mut hex = String::with_capacity(4);
                    for _ in 0..4 {
                        hex.push(chars.next()?);
                    }
                    if let Ok(code) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                }
                other => out.push(other),
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if i + 1 < input.len() {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if i + 2 < input.len() {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
        i += 3;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_encode() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn test_extract_sse_delta_content() {
        let chunk = r#"{"choices":[{"delta":{"content":"你好\n世界\"!"}}]}"#;
        assert_eq!(
            extract_sse_delta_content(chunk).as_deref(),
            Some("你好\n世界\"!")
        );
        let claude_chunk = r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Claude 回复"}}"#;
        assert_eq!(
            extract_sse_delta_content(claude_chunk).as_deref(),
            Some("Claude 回复")
        );
        assert_eq!(extract_sse_delta_content(r#"{"choices":[{"delta":{"content":null}}]}"#), None);
    }

    #[test]
    fn test_ai_profile_roundtrip_and_blank_template() {
        let mut def = AiProfileConfig::default();
        def.providers.push(AiProviderConfig {
            enabled: true,
            name: "DeepSeek".to_owned(),
            endpoint: "https://api.deepseek.com/v1/chat/completions".to_owned(),
            model: "deepseek-chat".to_owned(),
            api_key: "sk-test".to_owned(),
            auto_launch: false,
        });
        def.active_provider_idx = 1;
        let parsed = AiProfileConfig::parse(&def.serialize());
        assert_eq!(parsed.providers.len(), 2);
        assert_eq!(parsed.active_provider_idx, 1);
        assert_eq!(parsed.active_provider().name, "DeepSeek");
        assert_eq!(parsed.active_provider().model, "deepseek-chat");
        assert_eq!(parsed.ocr_presets.len(), def.ocr_presets.len());

        // Legacy [model] compatibility
        let legacy = "[model]\nenabled=true\nname=Old Qwen\nendpoint=http://127.0.0.1:8080/v1/chat/completions\nmodel=qwen\napi_key=sk-local\nauto_launch=true\n";
        let lp = AiProfileConfig::parse(legacy);
        assert_eq!(lp.providers.len(), 1);
        assert_eq!(lp.providers[0].name, "Old Qwen");

        // Builtin presets include DeepSeek
        let presets = AiProviderConfig::builtin_presets();
        assert!(presets.iter().any(|p| p.name.contains("DeepSeek")));

        let blank = AiProfileConfig::parse(&AiProfileConfig::blank_template());
        assert!(blank.providers.is_empty());
        assert!(blank.ocr_presets.is_empty());
    }

    #[test]
    fn test_matches_ocr_text() {
        let mut mgr = AiVisionManager::default();
        let p1 = PathBuf::from("C:/photos/doc1.png");
        let p2 = PathBuf::from("C:/photos/doc2.png");
        mgr.results_cache.insert(
            (p1.clone(), "qwen".to_owned()),
            "Hello World 古籍竖排测试".to_owned(),
        );
        assert!(mgr.matches_ocr_text(&p1, "hello"));
        assert!(mgr.matches_ocr_text(&p1, "古籍"));
        assert!(mgr.matches_ocr_text(&p1, ""));
        assert!(!mgr.matches_ocr_text(&p1, "missing"));
        assert!(!mgr.matches_ocr_text(&p2, "hello"));
    }

    #[test]
    fn test_ocr_match_snippet() {
        let mut mgr = AiVisionManager::default();
        let p = PathBuf::from("C:/photos/note.png");
        mgr.results_cache.insert(
            (p.clone(), "qwen".to_owned()),
            "这是一段测试文字\n用于验证 OCR 关键词高亮摘要".to_owned(),
        );
        let snip = mgr.ocr_match_snippet(&p, "ocr").expect("should find snippet");
        assert!(snip.contains("OCR"));
        assert!(!snip.contains('\n'));
        assert!(mgr.ocr_match_snippet(&p, "不存在").is_none());
    }

    #[test]
    fn test_export_batch_formats() {
        let items = vec![
            (PathBuf::from("C:/a.png"), "第一行\n\"quote\"".to_owned()),
            (PathBuf::from("C:/b.png"), "Second item".to_owned()),
        ];
        let md = AiVisionManager::format_export_md(&items, "qwen-9b");
        assert!(md.contains("## a.png"));
        assert!(md.contains("qwen-9b"));
        let txt = AiVisionManager::format_export_txt(&items, "qwen-9b");
        assert!(txt.contains("=== b.png ==="));
        let json = AiVisionManager::format_export_json(&items, "qwen-9b");
        assert!(json.contains("\"name\": \"a.png\""));
        assert!(json.contains("\\\"quote\\\""));
        assert!(json.contains("\\n"));
    }
}
