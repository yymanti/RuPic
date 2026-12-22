# RuPic

使用 Rust（`winit + wgpu + egui`）构建的轻量、快速、低占用的 Windows 本地看图与图片库管理软件。

## 主要特性

- **极速看图体验**：无边框窗口与 Win11 DWM 原生圆角、单图冷启动秒开、滑动窗口预解码、有界 LRU 缓存与邻图纹理预上传、无级平滑缩放、动图播放、多页图像翻页。
- **双视图图库管理**：
  - **时间线视图**：按年/月/日层级组织（优先 EXIF 拍摄时间），支持收起态侧栏短横条指示与内嵌大图同步切换。
  - **文件夹视图**：异步目录树探测、网格/瀑布流虚拟化布局、`Ctrl + 滚轮` 缩放密度、多选批量操作与实时搜索。
- **广泛格式与色彩管理**：支持常见光栅图像、高动态范围与科学图像、矢量图、设计稿、现代压缩格式、相机 RAW 内嵌预览与 Windows WIC 编解码器；内置基于 `qcms` 的 ICC/sRGB 色彩空间自动转换。
- **云端占位文件保护**：零下载检测 OneDrive 等云端占位文件，仅从 Windows Shell 缓存读取缩略图，支持按需下载单张图片或整个文件夹。
- **内置编辑与标注**：旋转、预设比例裁切、线条、箭头、形状、涂鸦、橡皮擦、撤销/重做与操作记录管理。
- **RuPic Space（空格键预览）**：系统托盘驻留，在 Windows 资源管理器中按空格秒开/关闭图片预览；自动扫描并兼容 QuickLook 等预览工具，仅接管受支持的图片文件，其余文件原样放行。
- **双语与自动更新**：支持简体中文 / English / 跟随系统；启动时自动检查 GitHub Releases 更新并在右下角弹出主题风格更新卡片（可在设置中关闭）。
- **系统集成**：免管理员权限 HKCU 右键菜单、设为壁纸、复制图片/路径、配置持久化（`%APPDATA%\RuPic\config.ini`）。

## 安装与使用

前往 [Releases](https://github.com/yymanti/RuPic/releases) 下载最新版本：

- **安装包（推荐）**：`RuPic-vX.Y.Z-windows-x64-setup.exe`（支持默认看图关联、右键菜单与 RuPic Space 开机自启）
- **便携版**：`RuPic-vX.Y.Z-windows-x64-portable.zip`（解压即用）

### 常用命令行参数

```powershell
# 启动主界面
.\rupic.exe

# 独立看图窗口打开单张图片
.\rupic.exe "D:\Photos\sample.png"

# 打开文件夹
.\rupic.exe --dir "D:\Photos"

# 启动 RuPic Space 托盘守护进程
.\rupic.exe --space
```

## 构建与打包

```powershell
# 运行单元测试
cargo test

# 构建 Release 版本
cargo build --release

# 打包便携版 ZIP（若已安装 Inno Setup 6 也会同时生成 EXE 安装包）
powershell -ExecutionPolicy Bypass -File .\packaging\build-release.ps1 -Version 0.1.0
```

## 项目结构

```text
RuPic/
├── .github/workflows/release.yml   # GitHub Actions 自动测试与发布
├── docs/PRD.md                     # 产品需求与架构设计文档
├── packaging/
│   ├── RuPic.iss                   # Inno Setup 6 安装包脚本
│   ├── build-release.ps1           # 本地一键打包脚本
│   └── sparse-msix/                # Windows 11 顶层右键菜单清单与脚本
├── src/
│   ├── main.rs                     # 入口、单实例控制与窗口创建
│   ├── app.rs                      # 应用状态、路由、快捷键与更新提示
│   ├── cache.rs                    # 异步预解码、并行缩略图池与 LRU 缓存
│   ├── cli.rs                      # 命令行参数解析
│   ├── color_mgmt.rs               # ICC / sRGB 色彩管理
│   ├── config.rs                   # 配置持久化
│   ├── device_scanner.rs           # 全设备并发扫描与增量监听
│   ├── fonts.rs                    # 字体加载
│   ├── formats/                    # JXL / PSD / RAW 预览 / SVG 解码器
│   ├── i18n.rs                     # 中英文双语支持
│   ├── image_loader.rs             # 统一图像解码、多页与 EXIF 解析
│   ├── library_db.rs               # SQLite WAL 图库索引
│   ├── rupic_space.rs              # RuPic Space 托盘守护进程与共存逻辑
│   ├── scanner.rs                  # 扩展名识别、目录扫描与自然序排序
│   ├── thumb_disk_cache.rs         # 缩略图磁盘缓存
│   ├── updater.rs                  # GitHub Releases 自动检查更新
│   ├── win_shell.rs                # Windows Shell 集成与云端缩略图读取
│   ├── win_wic.rs                  # Windows Imaging Component 原生解码器
│   └── ui/                         # 界面视图、主题、图标与面板
├── build.rs                        # Windows 应用图标生成与内嵌
├── CHANGELOG.md
└── LICENSE
```

## 开源协议

基于 [MIT License](./LICENSE) 开源。
