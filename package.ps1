param(
    [string]$TargetDirectory = (Join-Path $PSScriptRoot 'target/desktop'),
    [string]$MakeNsis
)

$ErrorActionPreference = 'Stop'
$release = Join-Path ([System.IO.Path]::GetFullPath($TargetDirectory)) 'release'
$output = Join-Path $PSScriptRoot 'dist'
$null = New-Item -ItemType Directory -Path $output -Force
$versionLine = Select-String -LiteralPath (Join-Path $PSScriptRoot 'Cargo.toml') -Pattern '^version = "([0-9]+\.[0-9]+\.[0-9]+)"$' | Select-Object -First 1
if (!$versionLine) { throw 'Cargo.toml 中没有正式版本号' }
$version = $versionLine.Matches[0].Groups[1].Value
$files = @('芯工坊.exe', 'jimi-serial-logs.exe', 'jimi-studio-agent.exe', 'studio-ui') | ForEach-Object { Join-Path $release $_ }
$loader = Join-Path $release 'WebView2Loader.dll'
if (Test-Path -LiteralPath $loader) { $files += $loader }
$files += @((Join-Path $PSScriptRoot 'README.md'), (Join-Path $PSScriptRoot 'LICENSE'))
foreach ($path in $files) { if (!(Test-Path -LiteralPath $path)) { throw "构建产物缺失：$path" } }
$archive = Join-Path $output "JimiStudio-v$version-Windows.zip"
Compress-Archive -LiteralPath $files -DestinationPath $archive -Force
$artifacts = @($archive)
if ($MakeNsis) {
    & $MakeNsis /INPUTCHARSET UTF8 "/DVERSION=$version" "/DBUILD_DIR=$release" "/DOUTPUT_DIR=$output" (Join-Path $PSScriptRoot 'installer/JimiStudio.nsi')
    if ($LASTEXITCODE -ne 0) { throw 'Windows 安装程序构建失败' }
    $artifacts += Join-Path $output "JimiStudio-v$version-Windows-Setup.exe"
}
foreach ($artifact in $artifacts) {
    $hash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
    $hash + '  ' + (Split-Path -Leaf $artifact) | Set-Content -LiteralPath ($artifact + '.sha256') -Encoding ascii
    Get-Item -LiteralPath $artifact, ($artifact + '.sha256')
}
