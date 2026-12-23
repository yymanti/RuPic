# RuPic

使用 Rust（`winit + wgpu + egui`）构建的轻量、快速、低占用的 Windows 本地看图、图片库管理与 AI 识图软件。

## 界面预览

| 主界面 | 看图与悬浮编辑栏 |
| :---: | :---: |
| ![RuPic Home](./docs/screenshots/home.png) | ![RuPic Viewer and Editor](./docs/screenshots/viewer-editor.jpg) |

| 时间线图库 |
| :---: |
| ![RuPic Timeline Gallery](./docs/screenshots/timeline-gallery.jpg) |

## 主要特性

- **极速看图与超大图 1:1 细节**：无边框窗口与 Win11 DWM 原生圆角、单图冷启动秒开、滑动窗口预解码、有界 LRU 缓存、无级平滑缩放、动图播放、多页 TIFF 翻页；超大图（> 8192 px / > 3200 万像素）自动降采样防显存闪退，同时支持**放大局部 1:1 原始像素细节按需叠加**（低显存、零卡顿）。
- **双视图图库管理**：
  - **时间线视图**：按年/月/日层级组织（优先 EXIF 拍摄时间），支持点击直达对应日期位置、右键「锁定/解锁范围」、顶部可点击 `年 / 月 / 日` 斜线面包屑、收起态侧栏呼吸短横条。
  - **文件夹视图**：异步目录树探测、可点击 `/` 路径面包屑、网格/瀑布流布局、`Ctrl + 滚轮` 缩放密度、多选批量操作、排序与实时搜索。
- **广泛格式与色彩管理**：支持 JPG/PNG/WebP/GIF/BMP/ICO/TIFF/AVIF/HEIC/SVG/PSD/JXL/相机 RAW 内嵌预览与 Windows WIC 解码器；内置基于 `qcms` 的 ICC/sRGB 自动转换。
- **多模型 AI 识图与对话**：支持同时启用本地模型（Qwen 9B/14B/35B、Ollama）与主流云端模型（OpenAI、Claude、Gemini、DeepSeek、通义千问、智谱 GLM、Kimi、豆包、SiliconFlow、OpenRouter）；独立无边框吸附窗口、右键二级选单调用、切换模型自动卸载旧本地模型、按「图片 + 模型」隔离 SQLite 缓存、单框终端式对话与原生 Markdown 渲染。
- **内置编辑与标注**：旋转、预设比例裁切、线条、箭头、形状、涂鸦、橡皮擦、撤销/重做与操作记录管理。
- **云端占位文件保护**：零下载检测 OneDrive 等云端占位文件，仅读取 Windows Shell 缓存缩略图，支持按需下载单张或整个文件夹。
- **文件格式关联与双语支持**：支持在安装包或「设置面板」中自定义常见格式（默认勾选）与专业/RAW 格式（默认不勾选）的默认打开关联；内置简体中文 / English 双语（编译期强校验 `Tr` 枚举）。
- **系统集成与自动更新**：免管理员权限 HKCU 右键菜单、设为壁纸、复制图片/路径、配置持久化（`%APPDATA%\RuPic\`），支持自动检查 GitHub Releases 更新。

## 安装与使用

前往 [Releases](https://github.com/yymanti/RuPic/releases) 下载最新版本：

- **安装包（推荐）**：`RuPic-vX.Y.Z-windows-x64-setup.exe`（支持默认看图格式关联与右键菜单）
- **便携版**：`RuPic-vX.Y.Z-windows-x64-portable.zip`（解压即用）

### 常用命令行参数

```powershell
# 启动主界面
.\rupic.exe

# 独立看图窗口打开单张图片
.\rupic.exe "D:\Photos\sample.png"

# 打开文件夹
.\rupic.exe --dir "D:\Photos"
```

## 构建与打包

```powershell
# 运行单元测试（含多语言零遗漏门禁检查）
cargo test

# 构建 Release 版本
cargo build --release

# 打包便携版 ZIP（若已安装 Inno Setup 6 也会同时生成 EXE 安装包）
powershell -ExecutionPolicy Bypass -File .\packaging\build-release.ps1 -Version 0.4.0
```

## 后续规划（Roadmap）

1. [x] **超大图 1:1 局部细节叠加**：已接入后端分块裁剪与看图画布防抖叠加，放大超大图时按需渲染 1:1 原始像素细节。
2. [x] **批量 AI 识图与结构化导出**：已支持批量队列进度条与一键导出汇总 Markdown / TXT / JSON。
3. [ ] **图库智能检索与管理**（已支持**基于已缓存 OCR 文本的全文搜索**与**星标收藏/筛选**）：后续推进近似图 / 重复图查重（感知哈希）与自定义标签（Tag）。
4. [ ] **色彩与专业摄影增强**：多显示器 ICC 色彩配置自动切换、RAW 真实全尺寸解码、EXIF 柱状图与拍摄参数快速筛选。
5. [ ] **轻量化插件 / 外部工具集成**：自定义外部工具调用（如一键「用 Photoshop / 画图打开」）与命令行工作流集成。

## 开源协议

基于 [MIT License](./LICENSE) 开源。
