# Changelog

## v0.1.0

### 新增与特性
- 极速原生 Rust 看图器与三级单实例窗口架构（欢迎页 / 图库 / 独立看图窗口）。
- 全面的图像格式解码支持（含多页 TIFF 全位深/浮点、JXL、SVG、PSD、HDR/EXR、RAW 内嵌预览、HEIC/AVIF 及 WIC 原生回退）。
- 基于 `qcms` 的 ICC / sRGB 色彩管理，支持信息面板展示与设置开关。
- 双视图图库（时间线 / 文件夹）、`rayon` 并发全盘扫描、SQLite WAL 索引、增量监听与自定义扫描过滤。
- 云端占位文件零下载保护与 Shell 缓存缩略图读取，支持按需下载。
- 内置轻量编辑与标注模式（旋转、裁切、线条、箭头、形状、涂鸦、橡皮擦、撤销/重做）。
- RuPic Space 空格键预览托盘守护进程（内嵌图标、冲突扫描、仅接管图片与 QuickLook 无缝共存）。
- 中英文双语支持（跟随系统 / 简体中文 / English）。
- GitHub Releases 自动检查更新与右下角更新提示卡片。
- Windows 安装包（Inno Setup 6）、便携版打包脚本、Win11 Sparse MSIX 清单及 GitHub Actions 自动发布工作流。
