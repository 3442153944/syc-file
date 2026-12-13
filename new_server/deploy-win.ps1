<#
.SYNOPSIS
  构建 Windows 后端，更新安装文件并重启 NSSM 服务 FileSyncBackend。
.EXAMPLE
  powershell -NoProfile -File new_server\deploy-win.ps1 -SkipGui
.EXAMPLE
  powershell -NoProfile -File new_server\deploy-win.ps1 -ConfigPath D:\config.yaml
.NOTES
  默认保留安装目录的配置。-Force 仅兼容旧调用，不会强杀进程。
#>
[CmdletBinding()]
param(
    [string]$InstallDir = 'E:\fileSynchronization\syc-file-win',
    [ValidateRange(1,65535)][int]$Port = 8991,
    [switch]$SkipBuild,
    [switch]$Force,
    [string]$ConfigPath = '',
    [switch]$SkipGui,
    [string]$QtDir = 'C:\Qt\6.9.3\mingw_64',
    [switch]$SkipTools
)

$ErrorActionPreference = 'Stop'
$Repo = Split-Path $PSScriptRoot
$InstallDir = (Resolve-Path -LiteralPath $InstallDir).ProviderPath.TrimEnd('\')
$serviceName = 'FileSyncBackend'
$exe = Join-Path $InstallDir 'syc-file.exe'
$configFile = Join-Path $InstallDir 'config\config.yaml'
$pingUrl = "http://127.0.0.1:$Port/v1/ping"

function Step([string]$m) { Write-Host $m -ForegroundColor Cyan }
function Ok([string]$m) { Write-Host $m -ForegroundColor Green }
function Die([string]$m) { throw $m }

function Assert-ServiceTarget {
    $null = Get-Service -Name $serviceName
    $params = Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Services\$serviceName\Parameters" -Name Application,AppDirectory
    if ($params.Application.Trim('"') -ne $exe -or $params.AppDirectory.Trim('"').TrimEnd('\') -ne $InstallDir) {
        throw "$serviceName 注册的程序或工作目录与 $InstallDir 不匹配"
    }
}

function Test-BackendOwner {
    $listeners = @(Get-NetTCPConnection -State Listen | Where-Object LocalPort -eq $Port |
        Select-Object -ExpandProperty OwningProcess -Unique)
    if (!$listeners.Count) { return $false }
    $svc = Get-CimInstance Win32_Service -Filter "Name='$serviceName'"
    $child = Get-CimInstance Win32_Process -Filter "ProcessId=$($listeners[0])"
    if ($listeners.Count -ne 1 -or !$svc.ProcessId -or $child.ParentProcessId -ne $svc.ProcessId -or $child.ExecutablePath -ne $exe) {
        throw "端口 $Port 未由 $serviceName 的后端独占，拒绝继续"
    }
    return $true
}

function Stop-Backend {
    $svc = Get-Service -Name $serviceName
    if ($svc.Status -ne 'Stopped') {
        Stop-Service -Name $serviceName
        $svc.WaitForStatus('Stopped', [TimeSpan]::FromSeconds(30))
    }
}

function Start-Backend {
    Start-Service -Name $serviceName
    $deadline = (Get-Date).AddSeconds(60)
    do {
        Start-Sleep -Seconds 1
        if ((Get-Service -Name $serviceName).Status -eq 'Stopped') { break }
        if (!(Test-BackendOwner)) { continue }
        try { $r = Invoke-RestMethod -Uri $pingUrl -TimeoutSec 2 } catch { continue }
        if ($r.code -eq 200 -and (Get-Service -Name $serviceName).Status -eq 'Running') { return }
    } while ((Get-Date) -lt $deadline)
    throw "$serviceName 启动失败或 $pingUrl 健康检查未通过"
}

function Build-Backend {
    $go = (Get-Command go).Source
    $null = Get-Command gcc,cargo
    Step '构建 sys_core'
    $sysCoreBuild = Join-Path $Repo 'sys_core\build.ps1'
    if (-not (Test-Path $sysCoreBuild)) { Die "找不到 $sysCoreBuild" }
    & powershell -NoProfile -ExecutionPolicy Bypass -File $sysCoreBuild --offline
    if ($LASTEXITCODE -ne 0) { Die "sys_core 构建失败 ($LASTEXITCODE)" }
    Ok 'sys_core 构建完成'

    Step '构建后端 (go build)'
    $lib = Join-Path $Repo 'sys_core\lib\libsys_core.a'
    if (-not (Test-Path $lib)) { Die "找不到 $lib" }
    $coreSha = (Get-FileHash $lib -Algorithm SHA256).Hash.ToLowerInvariant()
    $ffmpegZip = Join-Path $PSScriptRoot 'internal\thumb\embedded\windows_amd64\ffmpeg.zip'
    if (-not (Test-Path $ffmpegZip)) { Die "缺少内嵌 ffmpeg 归档: $ffmpegZip" }
    $env:CGO_ENABLED = '1'
    $env:CC = 'gcc'
    Push-Location $PSScriptRoot
    try {
        & $go build -ldflags "-X syc-file/pkg/synccore.CoreArchiveSHA256=$coreSha" -trimpath -o (Join-Path $stage 'syc-file.exe') ./cmd
        if ($LASTEXITCODE -ne 0) { Die "go build 失败 ($LASTEXITCODE)" }
    } finally { Pop-Location }
    Ok 'syc-file.exe 构建完成'

    # 桌面控制台（独立 C++/Qt6 项目 server_ui/）：与后端解耦，只通过 config.yaml、
    # 日志文件和 localapi（runtime.json + token）通信。
    # -SkipGui 可在没有 Qt 工具链的机器上跳过；Qt 路径可用 -QtDir 覆盖。
    if (-not $SkipGui) {
        Step '构建桌面控制台 (C++/Qt6 · server_ui)'
        $serverUi = Join-Path $Repo 'server_ui'
        if (-not (Test-Path (Join-Path $serverUi 'CMakeLists.txt'))) { Die "找不到 $serverUi\CMakeLists.txt" }
        $qtBin = Join-Path $QtDir 'bin'
        if (-not (Test-Path (Join-Path $qtBin 'windeployqt.exe'))) { Die "找不到 Qt（$QtDir），可用 -QtDir 指定 Qt 6 的 mingw_64 目录" }
        $qtRoot = Split-Path (Split-Path $QtDir -Parent) -Parent
        $mingwBin = Join-Path $qtRoot 'Tools\mingw1310_64\bin'
        $ninjaExe = Join-Path $qtRoot 'Tools\Ninja\ninja.exe'
        $env:Path = $qtBin + ';' + $mingwBin + ';' + (Split-Path $ninjaExe -Parent) + ';' + $env:Path
        $cmakeCmd = Get-Command cmake -ErrorAction SilentlyContinue
        if (-not $cmakeCmd) { Die '找不到 cmake' }
        $uiBuild = Join-Path $serverUi 'build'
        $qtPrefix = $QtDir -replace '\\','/'
        $gxx = (Join-Path $mingwBin 'g++.exe') -replace '\\','/'
        $gcc = (Join-Path $mingwBin 'gcc.exe') -replace '\\','/'
        $ninja = $ninjaExe -replace '\\','/'
        & $cmakeCmd.Source -S $serverUi -B $uiBuild -G Ninja -DCMAKE_BUILD_TYPE=Release "-DCMAKE_PREFIX_PATH=$qtPrefix" "-DCMAKE_CXX_COMPILER=$gxx" "-DCMAKE_C_COMPILER=$gcc" "-DCMAKE_MAKE_PROGRAM=$ninja"
        if ($LASTEXITCODE -ne 0) { Die "cmake 配置失败 ($LASTEXITCODE)" }
        & $cmakeCmd.Source --build $uiBuild
        if ($LASTEXITCODE -ne 0) { Die "桌面控制台构建失败 ($LASTEXITCODE)" }

        $uiDist = $stage
        Copy-Item (Join-Path $uiBuild 'syc-file-gui.exe') $uiDist
        & (Join-Path $qtBin 'windeployqt.exe') --release --no-translations --compiler-runtime --dir $uiDist (Join-Path $uiDist 'syc-file-gui.exe')
        if ($LASTEXITCODE -ne 0) { Die "windeployqt 失败 ($LASTEXITCODE)" }
        Remove-Item (Join-Path $uiDist 'opengl32sw.dll'), (Join-Path $uiDist 'D3Dcompiler_47.dll') -Force -ErrorAction SilentlyContinue

    }
}

function Install-Backend {
    Assert-ServiceTarget
    $null = Test-BackendOwner
    $wasRunning = (Get-Service -Name $serviceName).Status -eq 'Running'
    $stageRoot = (Get-Item -LiteralPath $stage).FullName + '\'
    $files = @(Get-ChildItem -LiteralPath $stage -Recurse -File -Force)
    foreach ($file in $files) {
        if (!$file.FullName.StartsWith($stageRoot, [StringComparison]::OrdinalIgnoreCase)) { throw '临时文件路径异常' }
    }
    $changes = [System.Collections.Stack]::new()
    $backup = Join-Path $InstallDir ('backup-' + [guid]::NewGuid().ToString('N'))
    Step "停止 $serviceName"
    Stop-Backend
    try {
        foreach ($file in $files) {
            $rel = $file.FullName.Substring($stageRoot.Length)
            $target = Join-Path $InstallDir $rel
            $old = $null
            if (Test-Path -LiteralPath $target -PathType Leaf) {
                $old = Join-Path $backup $rel
                $null = [IO.Directory]::CreateDirectory((Split-Path $old))
                [IO.File]::Replace($file.FullName, $target, $old)
            } else {
                $null = [IO.Directory]::CreateDirectory((Split-Path $target))
                [IO.File]::Move($file.FullName, $target)
            }
            $changes.Push(@{Target=$target; Old=$old; Source=$file.FullName})
        }
        Start-Backend
    } catch {
        $failure = $_
        Write-Warning "部署失败，恢复原文件。备份位置 $backup"
        Stop-Backend
        while ($changes.Count) {
            $item = $changes.Pop()
            if ($item.Old) {
                [IO.File]::Replace($item.Old, $item.Target, $item.Source)
            } else {
                [IO.File]::Move($item.Target, $item.Source)
            }
        }
        if ($wasRunning) { Start-Backend }
        throw $failure
    }
    if (Test-Path -LiteralPath $backup) { Ok "旧文件备份 $backup" }
    Ok "$serviceName 已运行，$pingUrl 正常"
}

Assert-ServiceTarget
if (!$ConfigPath -and !(Test-Path -LiteralPath $configFile -PathType Leaf)) {
    throw '安装目录缺少 config\config.yaml，请用 -ConfigPath 指定完整的 Windows 配置'
}
if ($SkipBuild -and !(Test-Path -LiteralPath $exe -PathType Leaf)) { throw '缺少已安装的 syc-file.exe' }
$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' +
            [Environment]::GetEnvironmentVariable('Path','User') + ';' + $env:Path + ';' +
            (Join-Path $env:USERPROFILE '.cargo\bin')
$stage = Join-Path $InstallDir ('.deploy-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $stage
try {
    if (!$SkipBuild) { Build-Backend }
    if ($ConfigPath) {
        $null = New-Item -ItemType Directory -Path (Join-Path $stage 'config')
        $candidate = Join-Path $stage 'config\config.yaml'
        Copy-Item -LiteralPath $ConfigPath -Destination $candidate
        Push-Location $PSScriptRoot
        try {
            & go run ./tools/checkconfig $candidate $Port
            if ($LASTEXITCODE -ne 0) { throw '配置校验失败，请检查 YAML、必需字段和端口' }
        } finally { Pop-Location }
    } else {
        Ok '保留安装目录现有配置'
    }
    Install-Backend
} finally {
    if ((Split-Path $stage) -eq $InstallDir -and (Split-Path $stage -Leaf) -match '^\.deploy-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
