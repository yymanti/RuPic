param(
    [string]$ExternalLocation = (Resolve-Path "$PSScriptRoot\..\..").Path,
    [string]$MsixPath = "$PSScriptRoot\RuPic-Sparse.msix"
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $MsixPath)) {
    Write-Host "未找到已签名的 Sparse MSIX 包: $MsixPath" -ForegroundColor Yellow
    Write-Host "前置步骤（需安装 Windows SDK 的 makeappx.exe 与 signtool.exe）:"
    Write-Host "  1. makeappx pack /d `"$PSScriptRoot`" /p `"$MsixPath`" /nv"
    Write-Host "  2. signtool sign /fd SHA256 /a /f <your-cert.pfx> `"$MsixPath`""
    Write-Host "  3. 重新运行本脚本执行注册。"
    exit 1
}

Write-Host "正在注册 Win11 Sparse MSIX 顶层右键菜单..."
Add-AppxPackage -Path $MsixPath -ExternalLocation $ExternalLocation
Write-Host "注册完成！请在 Windows 11 资源管理器右键菜单中查看 RuPic。" -ForegroundColor Green
