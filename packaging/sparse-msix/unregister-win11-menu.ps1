$ErrorActionPreference = "Stop"

$pkg = Get-AppxPackage -Name "RuPic.ImageViewer" -ErrorAction SilentlyContinue
if ($null -eq $pkg) {
    Write-Host "未检测到已注册的 RuPic.ImageViewer Sparse MSIX 包。" -ForegroundColor Yellow
    exit 0
}

Remove-AppxPackage -Package $pkg.PackageFullName
Write-Host "已卸载 Win11 Sparse MSIX 顶层右键菜单。" -ForegroundColor Green
