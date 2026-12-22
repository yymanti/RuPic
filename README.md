# RuPic

使用 Rust（`winit + wgpu + egui`）开发的极速、低占用、支持全设备图片库与多格式（含 TIFF）的本地看图软件。

## 文档索引

- [需求规划与架构设计文档 (PRD)](./docs/PRD.md)（v0.3，含最新进度与未落地清单）

## 当前进度：M1–M3 核心已完成

- **三级界面与单实例**：主界面（欢迎页）、图库界面（时间线 / 文件夹双视图 + 内嵌大图）、独立看图窗口；每级仅允许存在一个窗口实例
- **双主题与原生视觉**：浅色 / 深色 / 跟随系统（浅色采用黄色文件夹图标）、高亮跟随 Windows 主题色、Win11 DWM 原生圆角、矢量 Logo 与图标
- **极速看图体验**：无边框模式（`B`）、置顶（`P`）、丝滑无级缩放、四边可吸附/可调节缩略图栏（`T`）、滑动窗口预解码 + 渐进式渲染
- **多格式与全能 TIFF（M4）**：升级 `tiff 0.11`（无限制内存、8/12/16-bit、32-bit Float、CMYK/YCbCr/Lab/Palette/Multiband、多页 TIFF + WIC 原生回退）；支持 `EXR/HDR/DDS/PNM/QOI/TGA`、`SVG/SVGZ`（`resvg`）、`PSD/PSB`、`JXL`（`jxl-oxide`）、相机 RAW 内嵌预览（`DNG/CR2/CR3/NEF/ARW/ORF/RW2/PEF/RAF/SRW`）及 Windows WIC 格式（`HEIC/HEIF/AVIF/JXR`）
- **云端缩略图与自定义扫描（M4）**：`IShellItemImageFactory` 零下载读取云端占位文件缓存缩略图；设置面板支持自定义小图体积/边长阈值与排除目录
- **ICC 色彩管理与 QuickLook 预览（M5）**：基于 `qcms` 自动将内嵌 ICC Profile 转换至 sRGB 并在信息面板展示；支持 `--quicklook` 托盘守护进程在资源管理器中按空格秒开/关闭预览
- **文件夹图库（M2）**：后台异步目录树探测（零卡顿）、过滤纯空目录、网格 / 瀑布流虚拟化布局、`Ctrl + 滚轮` 缩放密度
- **系统集成**：右键菜单注册/卸载（HKCU）、右键「设为壁纸」「复制图片/文件夹路径（不带引号）」、配置持久化（`%APPDATA%\RuPic\config.ini`）

## 构建与运行

```powershell
# 构建 Release 版（推荐）
cargo build --release

# 运行单元测试
cargo test

# 打包便携版 ZIP（若已安装 Inno Setup 也会生成 EXE 安装包）
powershell -ExecutionPolicy Bypass -File .\packaging\build-release.ps1 -Version 0.1.0

# 常规启动
.\target\release\rupic.exe

# 打开单张图片（独立看图窗口）
.\target\release\rupic.exe "D:\Photos\sample.tif"

# 打开文件夹（资源管理器右键模式，根目录封顶）
.\target\release\rupic.exe --dir "D:\Photos"
```

## 目录结构

```text
RuPic/
├── docs/
│   └── PRD.md                 # 需求规划与进度文档
├── src/
│   ├── main.rs                # 入口、单实例控制与窗口创建
│   ├── app.rs                 # 应用状态、路由与快捷键
│   ├── cache.rs               # 异步预解码、并行缩略图池与 LRU 缓存
│   ├── cli.rs                 # CLI 参数解析
│   ├── config.rs              # 配置持久化
│   ├── device_scanner.rs      # 全设备并发扫描与 notify 增量监听
│   ├── fonts.rs               # Windows 中文字体加载
│   ├── image_loader.rs        # 多格式与多页 TIFF 解码、EXIF 读取
│   ├── library_db.rs          # SQLite WAL 图库索引
│   ├── scanner.rs             # 目录扫描与递归判空
│   ├── thumb_disk_cache.rs    # 缩略图磁盘缓存
│   ├── win_shell.rs           # Win32 集成（圆角/主题/右键/壁纸/云端检测/单实例）
│   └── ui/
│       ├── browser.rs         # 文件夹视图（异步目录树 + 网格/瀑布流）
│       ├── timeline.rs        # 时间线视图（时间树 + 呼吸短横条）
│       ├── filmstrip.rs       # 四边吸附缩略图通览栏
│       ├── viewer.rs          # GPU 看图画布与无级缩放
│       ├── info_panel.rs      # EXIF 信息悬浮面板
│       ├── settings_panel.rs  # 设置面板
│       ├── icons.rs           # 矢量 Logo 与图标库
│       └── theme.rs           # 双主题配色与鼠标上方悬浮提示
└── README.md
```
