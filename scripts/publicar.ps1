# Sube RustifYT a tu GitHub (privado) y publica la versión para Windows y Android.
# La app busca ahí las versiones nuevas. Antes de publicar otra: subir el número en
# Cargo.toml, apuntar los cambios en RELEASE_NOTES.md y guardarlos con git.
#
# Una sola vez, para iniciar sesión:  gh auth login --web -s workflow
param([string]$Nombre = 'RustifYT', [switch]$SoloPC)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
function Invoke-Tool { param($exe) & $exe @args; if ($LASTEXITCODE) { throw "$exe falló ($LASTEXITCODE)" } }

Invoke-Tool gh auth status
$repo = "$(gh api user --jq .login)/$Nombre"
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([\d.]+)"').Groups[1].Value
if (git status --porcelain) { throw 'Hay cambios sin guardar en git: la versión publicada no coincidiría con el código.' }

# La app pregunta en el repositorio con el que se compila.
$env:RUSTIFY_REPO = $repo
Invoke-Tool cargo build --release --locked -p rustify
if (-not $SoloPC) { & "$PSScriptRoot\android.ps1" -For aarch64 }

gh repo view $repo *> $null
# Privado: el programa no se puede repartir (ver README).
if ($LASTEXITCODE) { Invoke-Tool gh repo create $repo --private }
if (-not (git remote | Select-String -SimpleMatch -Quiet 'mio')) { Invoke-Tool git remote add mio "https://github.com/$repo.git" }

# Sube solo el código: ni las notas y guías (.md) ni los instaladores, y sin el historial.
$gh = 'credential.helper=!gh auth git-credential'
$env:GIT_INDEX_FILE = [IO.Path]::GetTempFileName()
Remove-Item $env:GIT_INDEX_FILE
try {
    Invoke-Tool git read-tree HEAD
    Invoke-Tool git rm -r -q --cached --ignore-unmatch CLAUDE.md README.md LINUX.md MACOS.md docs .github flake.nix 'scripts/package-*'
    $tree = git write-tree
    if ($LASTEXITCODE) { throw 'git write-tree falló' }
} finally {
    Remove-Item $env:GIT_INDEX_FILE -ErrorAction SilentlyContinue
    $env:GIT_INDEX_FILE = $null
}
$parent = @()
if (git -c 'credential.helper=' -c $gh ls-remote --heads mio main) {
    Invoke-Tool git -c 'credential.helper=' -c $gh fetch -q mio main
    $parent = '-p', (git rev-parse FETCH_HEAD)
}
$me = gh api user | ConvertFrom-Json
$commit = git -c "user.name=$($me.login)" -c "user.email=$($me.id)+$($me.login)@users.noreply.github.com" commit-tree $tree @parent -m "RustifYT $version"
if ($LASTEXITCODE) { throw 'git commit-tree falló' }
Invoke-Tool git -c 'credential.helper=' -c $gh push mio "${commit}:refs/heads/main"

$out = "$root\dist\$version"
New-Item -ItemType Directory -Force $out | Out-Null
$files = @{ "RustifYT-$version-windows-x86_64.exe" = 'target\release\RustifYT.exe' }
if (-not $SoloPC) { $files["RustifYT-$version-android-arm64.apk"] = 'dist\RustifYT.apk' }
$sums = foreach ($f in $files.GetEnumerator()) {
    Copy-Item $f.Value "$out\$($f.Key)" -Force
    "$((Get-FileHash "$out\$($f.Key)" -Algorithm SHA256).Hash.ToLower())  $($f.Key)"
}
[IO.File]::WriteAllText("$out\SHA256SUMS.txt", ($sums -join "`n") + "`n")
Invoke-Tool gh release create "v$version" (Get-ChildItem $out -File).FullName --repo $repo --title "RustifYT $version" --notes-file RELEASE_NOTES.md --latest
Write-Host "Publicada: https://github.com/$repo/releases/tag/v$version"
