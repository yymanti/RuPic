# Changelog

## v0.1.0 (2026-12-22)

首个正式发布版本！

### 核心特性
- **极速原生看图**：基于 Rust + `eframe` (`winit + wgpu + egui`)，单图冷启动秒开，滑动窗口预解码 + 有界 LRU 缓存。
- **三级单实例界面**：欢迎页、图库（时间线 / 文件夹双视图 + 内嵌大图）、独立看图窗口。
- **全能 TIFF 与多格式支持**：
  - `tiff 0.11` 无限制内存解码，支持 8/12/16-bit、32-bit Float、CMYK/YCbCr/Lab/Palette/Multiband 及多页 TIFF，自动回退 Windows WIC。
  - 支持 `JPG / PNG / WebP / GIF / BMP / ICO / CUR / TGA / QOI / PNM / HDR / EXR / DDS / FF`、`SVG / SVGZ`（`resvg`）、`PSD / PSB`、`JXL`（`jxl-oxide`）、相机 RAW 内嵌预览（`DNG / CR2 / CR3 / NEF / ARW / ORF / RW2 / PEF / RAF / SRW`）与 WIC 原生格式（`HEIC / HEIF / HIF / AVIF / JXR / WDP / HDP`）。
- **ICC / sRGB 色彩管理**：基于 `qcms` 自动将内嵌 ICC Profile 转换至 sRGB，并在信息面板 (`I`) 显示色彩空间名称。
- **全设备图库与时间线**：`rayon` 并发扫描、SQLite WAL 索引、`notify` 增量监听、自定义小图阈值与排除目录。
- **云端文件零下载保护**：OneDrive 等占位文件零下载检测，通过 `IShellItemImageFactory` 仅读取系统缓存缩略图。
- **编辑与标注模式**：旋转、裁切（含预设比例）、线条、箭头、形状、涂鸦、橡皮擦、撤销/重做与操作记录卡片。
- **QuickLook 空格键预览**：支持 `--quicklook` 托盘守护进程，在资源管理器中按空格秒开/关闭预览。
- **系统集成与打包**：HKCU 免管理员右键菜单、Win11 Sparse MSIX 菜单清单、Inno Setup 6 安装包脚本、便携版打包脚本与 GitHub Actions 自动发布工作流。
