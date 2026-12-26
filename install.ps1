# Installs spotbugs-rs for Windows.
#   irm https://raw.githubusercontent.com/Hexay/spotbugs-rs/master/install.ps1 | iex
# $env:VERSION = 'v0.1.0' selects a release, $env:INSTALL_DIR another directory.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$name = 'spotbugs-rs-x86_64-pc-windows-msvc'
$directory = if ($env:INSTALL_DIR) { $env:INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA 'Programs\spotbugs-rs' }
$from = 'https://github.com/Hexay/spotbugs-rs/releases/latest/download'
if ($env:VERSION) { $from = "https://github.com/Hexay/spotbugs-rs/releases/download/$env:VERSION" }

$work = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
try {
    foreach ($file in "$name.zip", 'SHA256SUMS') {
        Invoke-WebRequest -UseBasicParsing "$from/$file" -OutFile (Join-Path $work $file)
    }
    $line = Get-Content (Join-Path $work 'SHA256SUMS') | Where-Object { $_ -like "*$name.zip" }
    $actual = (Get-FileHash (Join-Path $work "$name.zip") -Algorithm SHA256).Hash
    if (-not $line -or ($line -split ' ')[0] -ne $actual) { throw "The checksum of $name.zip is wrong." }
    Expand-Archive (Join-Path $work "$name.zip") $work
    New-Item -ItemType Directory -Force $directory | Out-Null
    Copy-Item (Join-Path $work "$name\spotbugs.exe") $directory -Force
}
finally {
    Remove-Item -Recurse -Force $work
}
Write-Output "Installed $directory\spotbugs.exe"

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($path -split ';') -notcontains $directory) {
    [Environment]::SetEnvironmentVariable('Path', "$path;$directory".TrimStart(';'), 'User')
    $env:Path += ";$directory"
    Write-Output 'Added it to PATH; other open terminals need a restart.'
}
if (-not $env:JAVA_HOME -and -not (Get-Command java -ErrorAction SilentlyContinue)) {
    Write-Output 'Install a JDK too: the analysis reads its classes.'
}
