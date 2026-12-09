# 更新 ProjectStart：停 daemon → 编译 → 部署 → 启动
# 用法（在仓库根或任意目录）：
#   .\script\update.ps1            完整更新并启动 GUI
#   .\script\update.ps1 -NoStart   只构建 + 部署，不启动（供 CI/手动验证）
param([switch]$NoStart)

$ErrorActionPreference = "Stop"
# 脚本放在 script\ 下，仓库根是它的上一级
$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$root = Split-Path -Parent $scriptDir
Set-Location $root

# 从运行时配置（优先）或仓库模板读 daemon 端口，默认 17891
$port = 17891
$deployToml = Join-Path $root "target\release\projectstart.toml"
$toml = Join-Path $root "projectstart.toml"
if (-not (Test-Path $toml)) { $toml = Join-Path $root "projectstart.example.toml" }
$portToml = if (Test-Path $deployToml) { $deployToml } else { $toml }
if (Test-Path $portToml) {
    $m = Select-String -Path $portToml -Pattern '^\s*port\s*=\s*(\d+)' | Select-Object -First 1
    if ($m) { $port = [int]$m.Matches[0].Groups[1].Value }
}

# 1) 停 daemon（在跑的话）—— 注意会连带杀掉受管项目进程和 GUI 终端命令
$tokenFile = Join-Path $env:LOCALAPPDATA "zj\daemon-$port.token"
if (Test-Path $tokenFile) {
    $token = (Get-Content $tokenFile -Raw).Trim()
    try {
        Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:$port/shutdown" `
            -Headers @{ Authorization = "Bearer $token" } -TimeoutSec 3 | Out-Null
        Write-Host "[stop] requested daemon shutdown (port $port)"
    } catch {
        Write-Host "[stop] daemon not responding, skipped"
    }
}
Get-Process projectstart -ErrorAction SilentlyContinue | Stop-Process -Force
for ($i = 0; $i -lt 10 -and (Get-Process projectstart -ErrorAction SilentlyContinue); $i++) {
    Start-Sleep -Milliseconds 300
}
if (Get-Process projectstart -ErrorAction SilentlyContinue) {
    Write-Error "projectstart still running; cannot overwrite exe"
    exit 1
}

# 2) 编译（MSVC 链接器必须排在 Git 自带 link.exe 之前；clean 全量构建另需 perl + NASM）
$msvc = "D:\visual2022\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64"
if (Test-Path $msvc) { $env:Path = "$msvc;" + $env:Path }
Write-Host "[build] cargo build --release"
cargo build --release
if ($LASTEXITCODE -ne 0) {
    Write-Error "build failed (exit $LASTEXITCODE)"
    exit $LASTEXITCODE
}

# 3) 部署：配置必须与 exe 同目录；已存在则保留用户本地配置，避免覆盖项目记录
$exe = Join-Path $root "target\release\projectstart.exe"
if (-not (Test-Path $deployToml)) {
    Copy-Item $toml $deployToml
    Write-Host "[deploy] initialized $deployToml"
} else {
    Write-Host "[deploy] kept existing $deployToml"
}
Write-Host "[deploy] $exe"

# 4) 启动
if (-not $NoStart) {
    Write-Host "[start] launching GUI"
    Start-Process $exe -ArgumentList "gui"
} else {
    Write-Host "[done] built & deployed (-NoStart, not started)"
}
