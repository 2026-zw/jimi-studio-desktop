param([switch]$Offline, [string]$TargetDirectory = (Join-Path $PSScriptRoot 'target/desktop'))

$ErrorActionPreference = 'Stop'
$targetDirectory = [System.IO.Path]::GetFullPath($TargetDirectory)
$cargoFlags = @('--locked')
if ($Offline) { $cargoFlags += '--offline' }

Push-Location $PSScriptRoot
try {
    $hostLine = rustc -vV | Where-Object { $_ -like 'host: *' }
    if ($LASTEXITCODE -ne 0 -or !$hostLine) { throw '无法读取 Rust 工具链信息' }
    $platform = $hostLine.Substring(6)
    cargo build --release --target-dir $targetDirectory @cargoFlags
    if ($LASTEXITCODE -ne 0) { throw '桌面版构建失败' }
    node (Join-Path $PSScriptRoot 'design/focus-preview/build.cjs') --desktop (Join-Path $targetDirectory 'release/studio-ui/index.html')
    if ($LASTEXITCODE -ne 0) { throw '桌面界面构建失败' }

    $release = Join-Path $targetDirectory 'release'
    if ($platform -like '*-windows-gnu') {
        $architecture = if ($platform -like 'x86_64-*') { 'x64' }
            elseif ($platform -like 'i686-*') { 'x86' } else { throw "不支持的 Windows GNU 架构 $platform" }
        $metadata = cargo metadata --format-version 1 --filter-platform $platform @cargoFlags |
            ConvertFrom-Json -Depth 100
        if ($LASTEXITCODE -ne 0) { throw '无法定位 WebView2 加载器' }
        $loaderPackage = $metadata.packages | Where-Object name -eq 'webview2-com-sys' | Select-Object -First 1
        $loaderSource = Join-Path (Split-Path $loaderPackage.manifest_path) "$architecture/WebView2Loader.dll"
        Copy-Item -LiteralPath $loaderSource -Destination $release -Force
    }
    $application = Join-Path $release '芯工坊.exe'
    Copy-Item -LiteralPath (Join-Path $release 'jimi-serial-prototype.exe') -Destination $application -Force
    Get-Item -LiteralPath $application, (Join-Path $release 'jimi-serial-logs.exe'), (Join-Path $release 'jimi-studio-agent.exe')
} finally {
    Pop-Location
}
