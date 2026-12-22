param(
    [string]$Version = "0.1.0"
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $Root

Write-Host "==> 1/3 构建 Release 二进制..."
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$DistDir = Join-Path $Root "dist"
if (Test-Path $DistDir) {
    Remove-Item -Path $DistDir -Recurse -Force
}
New-Item -ItemType Directory -Path $DistDir | Out-Null

Write-Host "==> 2/3 打包便携版 ZIP..."
$StageDir = Join-Path $DistDir "RuPic-v$Version-windows-x64-portable"
New-Item -ItemType Directory -Path $StageDir | Out-Null
Copy-Item "target\release\rupic.exe" $StageDir
Copy-Item "README.md" $StageDir
Copy-Item "LICENSE" $StageDir
Copy-Item "CHANGELOG.md" $StageDir
Copy-Item "packaging\sparse-msix" (Join-Path $StageDir "sparse-msix") -Recurse

$ZipPath = Join-Path $DistDir "RuPic-v$Version-windows-x64-portable.zip"
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -Force
Remove-Item -Path $StageDir -Recurse -Force
Write-Host "已生成: $ZipPath" -ForegroundColor Green

$IsccPath = $null
$IsccCmd = Get-Command iscc -ErrorAction SilentlyContinue
if ($null -ne $IsccCmd) {
    $IsccPath = $IsccCmd.Source
} else {
    $candidates = @(
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    )
    foreach ($c in $candidates) {
        if ($c -and (Test-Path $c)) {
            $IsccPath = $c
            break
        }
    }
}

if ($null -ne $IsccPath) {
    Write-Host "==> 检测到 Inno Setup ($IsccPath)，正在编译安装包 EXE..."
    & $IsccPath "/DMyAppVersion=$Version" "packaging\RuPic.iss"
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Host "==> 未检测到 iscc.exe，跳过 EXE 安装包编译（GitHub Actions 将自动生成）。" -ForegroundColor Yellow
}

Write-Host "==> 3/3 生成 SHA256SUMS.txt..."
$SumFile = Join-Path $DistDir "SHA256SUMS.txt"
Get-ChildItem -Path $DistDir -File | Sort-Object Name | ForEach-Object {
    $hash = (Get-FileHash -Path $_.FullName -Algorithm SHA256).Hash.ToLower()
    "$hash  $($_.Name)"
} | Set-Content -Path $SumFile -Encoding UTF8

Write-Host "`n打包完成！产物列表：" -ForegroundColor Green
Get-ChildItem -Path $DistDir -File | Format-Table Name, Length
