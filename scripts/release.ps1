# Builds a signed installer and publishes it as a GitHub release that installed docks
# pick up as an update.
#
#   1. Bump "version" in src-tauri/tauri.conf.json and commit/push.
#   2. Write the release notes to a Markdown file.
#   3. .\scripts\release.ps1 -NotesFile notes.md
#
# Needs: Rust, Node, the GitHub CLI (gh) signed in, and the update-signing key at
# %USERPROFILE%\.tauri\islands-dock.key (keep a backup: without it, installed docks can't
# be updated automatically and people would have to reinstall by hand).
param(
    [Parameter(Mandatory = $true)][string]$NotesFile,
    [string]$Repo = "vProxxy/islands-dock",
    [string]$KeyPath = "$env:USERPROFILE\.tauri\islands-dock.key"
)
# Not "Stop": Windows PowerShell treats anything a build tool prints to stderr as fatal.
# Each step checks its exit code instead.
$ErrorActionPreference = "Continue"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

if (-not (Test-Path $KeyPath)) { throw "Signing key not found at $KeyPath" }
if (git status --porcelain) { throw "Commit or stash your changes first, so the release matches GitHub." }

$version = (Get-Content src-tauri\tauri.conf.json -Raw | ConvertFrom-Json).version
$tag = "v$version"
Write-Host "Releasing $tag"

# Build, signing the installer for the updater.
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content $KeyPath -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
npm run tauri build
if ($LASTEXITCODE -ne 0) { throw "Build failed" }

# Ask from inside src-tauri so a local .cargo/config.toml (custom build folder) is honoured.
Push-Location src-tauri
$targetDir = (cargo metadata --format-version 1 --no-deps 2>$null | ConvertFrom-Json).target_directory
Pop-Location
$bundle = Join-Path $targetDir "release\bundle\nsis"
$built = Join-Path $bundle "Islands Dock_${version}_x64-setup.exe"
if (-not (Test-Path "$built.sig")) { throw "No signature next to the installer; is createUpdaterArtifacts on?" }

# Release assets with web-friendly names.
$out = Join-Path ([IO.Path]::GetTempPath()) "islands-dock-release-$version"
New-Item -ItemType Directory -Force $out | Out-Null
$assetName = "IslandsDock_${version}_x64-setup.exe"
$asset = Join-Path $out $assetName
Copy-Item $built $asset -Force

# latest.json: what installed docks read to find (and verify) the new version.
# Plain strings (Get-Content would attach file metadata that ends up inside the JSON).
$notes = [IO.File]::ReadAllText((Resolve-Path $NotesFile)).Trim()
$latest = [ordered]@{
    version   = $version
    notes     = $notes
    pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    platforms = [ordered]@{
        "windows-x86_64" = [ordered]@{
            signature = [IO.File]::ReadAllText("$built.sig").Trim()
            url       = "https://github.com/$Repo/releases/download/$tag/$assetName"
        }
    }
}
$latestPath = Join-Path $out "latest.json"
[IO.File]::WriteAllText($latestPath, ($latest | ConvertTo-Json -Depth 5), (New-Object Text.UTF8Encoding $false))

$hash = (Get-FileHash $asset -Algorithm SHA256).Hash.ToLower()
$fullNotes = Join-Path $out "notes.md"
[IO.File]::WriteAllText($fullNotes, "$notes`n`nSHA-256: ``$hash``", (New-Object Text.UTF8Encoding $false))

gh release create $tag $asset $latestPath --repo $Repo --title "Islands Dock $version" --notes-file $fullNotes --target main --latest
if ($LASTEXITCODE -ne 0) { throw "Creating the GitHub release failed" }
Write-Host "Done: https://github.com/$Repo/releases/tag/$tag"
