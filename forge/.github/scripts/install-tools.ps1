# Install pinned CI tools into $env:RUNNER_TEMP\tools on Windows.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$nvimVersion = $env:NVIM_VERSION
$luxVersion = if ($env:LUX_VERSION) { $env:LUX_VERSION } else { "0.55.10" }
$styluaVersion = if ($env:STYLUA_VERSION) { $env:STYLUA_VERSION } else { "2.7.0" }
$mcpRev = if ($env:NVIM_PILOT_REV) { $env:NVIM_PILOT_REV } else { "1442a7b50cafbdbaa0bb31f07238ffdfba1756a8" }
$withMcp = $env:WITH_MCP
if (-not $nvimVersion) { throw "NVIM_VERSION is required" }
if (-not $env:RUNNER_TEMP) { throw "RUNNER_TEMP is required" }

$toolsDir = Join-Path $env:RUNNER_TEMP "tools"
$downloads = Join-Path $toolsDir "downloads"
New-Item -ItemType Directory -Force -Path $toolsDir, $downloads | Out-Null

$pathDirs = New-Object System.Collections.Generic.List[string]

function Get-CheckedFile {
    param([string]$Url, [string]$Destination, [string]$Sha256, [string]$Label)
    if (Test-Path $Destination) {
        $existing = (Get-FileHash -Algorithm SHA256 -Path $Destination).Hash.ToLower()
        if ($existing -eq $Sha256.ToLower()) { return }
    }
    Invoke-WebRequest -Uri $Url -OutFile $Destination -UseBasicParsing
    $actual = (Get-FileHash -Algorithm SHA256 -Path $Destination).Hash.ToLower()
    if ($actual -ne $Sha256.ToLower()) {
        throw "checksum mismatch for $Label`: expected $Sha256 got $actual"
    }
}

# --- Neovim ---
$nvimDir = Join-Path $toolsDir "nvim-$nvimVersion"
$nvimExe = Get-ChildItem -Path $nvimDir -Recurse -Filter nvim.exe -ErrorAction SilentlyContinue |
    Select-Object -First 1
if (-not $nvimExe) {
    $nvimAsset = "nvim-win64.zip"
    $nvimSha = switch ($nvimVersion) {
        "0.10.4" { "dceeb8301f64e244e3e2dffaedbb153bd01c0c6ecb5024a90e3172dc8e65555c" }
        "0.12.7" { "c487a2c4fbbe633b62e2c981dbd775c1fd01e11312043d15ca613532565e54ab" }
        "0.13.0" { "9d740f043722c2c400d36d8ca3fd2e56b8b4438c2dc52e4070111a91194537b8" }
        default { throw "no pinned checksum for Neovim $nvimVersion on Windows" }
    }
    $nvimArchive = Join-Path $downloads $nvimAsset
    Get-CheckedFile -Url "https://github.com/neovim/neovim/releases/download/v$nvimVersion/$nvimAsset" `
        -Destination $nvimArchive -Sha256 $nvimSha -Label "neovim $nvimVersion"
    if (Test-Path $nvimDir) { Remove-Item -Recurse -Force $nvimDir }
    New-Item -ItemType Directory -Force -Path $nvimDir | Out-Null
    Expand-Archive -Path $nvimArchive -DestinationPath $nvimDir -Force
    $nvimExe = Get-ChildItem -Path $nvimDir -Recurse -Filter nvim.exe | Select-Object -First 1
    if (-not $nvimExe) { throw "neovim.exe not found in archive" }
}
$pathDirs.Add($nvimExe.DirectoryName)

# --- Lux (pinned crates.io release; no portable archive is published for Windows) ---
$luxDir = Join-Path $toolsDir "lux-cargo"
$luxExe = Join-Path $luxDir "bin\lx.exe"
if (-not (Test-Path $luxExe)) {
    rustup toolchain install 1.88.0 --profile minimal
    cargo +1.88.0 install lux-cli --version $luxVersion --locked --root $luxDir
}
$pathDirs.Add((Join-Path $luxDir "bin"))

# --- StyLua ---
$styluaDir = Join-Path $toolsDir "stylua-$styluaVersion"
$styluaExe = Join-Path $styluaDir "stylua.exe"
if (-not (Test-Path $styluaExe)) {
    $styluaAsset = "stylua-windows-x86_64.zip"
    $styluaSha = "137708771affeb81cafae6f16fdc34c8c180a9948f7fb1782379bc46edc43c50"
    $styluaArchive = Join-Path $downloads $styluaAsset
    Get-CheckedFile -Url "https://github.com/JohnnyMorganz/StyLua/releases/download/v$styluaVersion/$styluaAsset" `
        -Destination $styluaArchive -Sha256 $styluaSha -Label "stylua $styluaVersion"
    if (Test-Path $styluaDir) { Remove-Item -Recurse -Force $styluaDir }
    New-Item -ItemType Directory -Force -Path $styluaDir | Out-Null
    Expand-Archive -Path $styluaArchive -DestinationPath $styluaDir -Force
}
$pathDirs.Add($styluaDir)

# --- nvim-pilot (optional; pinned git revision build) ---
if ($withMcp -eq "true") {
    $mcpDir = Join-Path $toolsDir "nvim-pilot"
    $mcpExe = Join-Path $mcpDir "bin\nvim-pilot.exe"
    if (-not (Test-Path $mcpExe)) {
        rustup toolchain install 1.88.0 --profile minimal
        cargo +1.88.0 install --git https://github.com/pittcat/nvim-pilot `
            --rev $mcpRev --locked --root $mcpDir nvim-pilot
    }
    $pathDirs.Add((Join-Path $mcpDir "bin"))
}

if ($env:GITHUB_PATH) {
    $pathDirs | Out-File -FilePath $env:GITHUB_PATH -Encoding utf8 -Append
}
if ($env:GITHUB_ENV) {
    "NVIM_FORGE_STYLUA=$styluaExe" | Out-File -FilePath $env:GITHUB_ENV -Encoding utf8 -Append
}
Write-Host "installed tools:"
$pathDirs | ForEach-Object { Write-Host $_ }
