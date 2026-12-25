<#
.SYNOPSIS
  Builds dist\RustifYT.apk: the program in Rust as a library, and the little Java around it.
.EXAMPLE
  scripts\android.ps1                    For phones (arm64).
  scripts\android.ps1 -For x86_64        For the emulator.
  scripts\android.ps1 -Install           And puts it on the phone that is plugged in.
#>
param(
    [ValidateSet('aarch64', 'x86_64')][string[]]$For = @('aarch64'),
    [switch]$Install,
    [switch]$SkipRust
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
function Get-Newest($dir) { (Get-ChildItem $dir -Directory | Sort-Object { [version]($_.Name -replace '[^\d.]', '' -replace '^(\d+)$', '$1.0') } | Select-Object -Last 1).FullName }
$tools = Get-Newest "$sdk\build-tools"
$ndk = Get-Newest "$sdk\ndk"
$jar = "$sdk\platforms\android-36\android.jar"
$java = if ($env:JAVA_HOME) { "$env:JAVA_HOME\bin" } else { Split-Path (Get-Command javac).Source }
$bin = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin"
$out = "$root\target\android\apk"
$level = 29
function Invoke-Tool { param($exe) & $exe @args; if ($LASTEXITCODE) { throw "$exe failed ($LASTEXITCODE)" } }

$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?m)^version = "(\d+)\.(\d+)\.(\d+)').Groups[1..3].Value
$code = [int]$version[0] * 10000 + [int]$version[1] * 100 + [int]$version[2]

if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force "$out\gen", "$out\classes", "$out\dex", "$out\pack", "$root\dist" | Out-Null

# The program.
$env:CARGO_TARGET_DIR = "$root\target\android"
foreach ($cpu in $For) {
    $triple = "$cpu-linux-android"
    $low = $triple -replace '-', '_'
    Set-Item "env:CARGO_TARGET_$($low.ToUpper())_LINKER" "$bin\$cpu-linux-android$level-clang.cmd"
    Set-Item "env:CC_$low" "$bin\$cpu-linux-android$level-clang.cmd"
    Set-Item "env:CXX_$low" "$bin\$cpu-linux-android$level-clang++.cmd"
    Set-Item "env:AR_$low" "$bin\llvm-ar.exe"
    if (-not $SkipRust) {
        Push-Location $root
        try { Invoke-Tool cargo build --release --locked --target $triple -p rustify --example rustifyt --features android } finally { Pop-Location }
    }
    $abi = @{ aarch64 = 'arm64-v8a'; x86_64 = 'x86_64' }[$cpu]
    New-Item -ItemType Directory -Force "$out\pack\lib\$abi" | Out-Null
    Invoke-Tool "$bin\llvm-strip.exe" --strip-unneeded -o "$out\pack\lib\$abi\librustifyt.so" "$root\target\android\$triple\release\examples\librustifyt.so"
    $runtime = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\sysroot\usr\lib\$triple\libc++_shared.so"
    $needs = & "$bin\llvm-readelf.exe" -d "$out\pack\lib\$abi\librustifyt.so"
    if ($needs -match 'libc\+\+_shared') { Copy-Item $runtime "$out\pack\lib\$abi\" }
}

# What Android reads: names, icons, and the Java.
Invoke-Tool "$tools\aapt2.exe" compile --dir "$root\android\res" -o "$out\res.zip"
Invoke-Tool "$tools\aapt2.exe" link -o "$out\base.apk" -I $jar --manifest "$root\android\AndroidManifest.xml" --java "$out\gen" --min-sdk-version $level --target-sdk-version 36 --version-code $code --version-name ($version -join '.') "$out\res.zip"
$sources = (Get-ChildItem "$root\android\java", "$out\gen" -Recurse -Filter *.java).FullName
Invoke-Tool "$java\javac.exe" -nowarn -encoding UTF-8 --release 17 -classpath $jar -d "$out\classes" @sources
$classes = (Get-ChildItem "$out\classes" -Recurse -Filter *.class).FullName
Invoke-Tool "$java\java.exe" -cp "$tools\lib\d8.jar" com.android.tools.r8.D8 --release --min-api $level --lib $jar --output "$out\pack" @classes
Push-Location "$out\pack"
try { Invoke-Tool "$java\jar.exe" uf "$out\base.apk" classes.dex lib } finally { Pop-Location }
Invoke-Tool "$tools\zipalign.exe" -P 16 -f 4 "$out\base.apk" "$out\aligned.apk"

# Android only updates an app signed with the same key: it stays in android\key, outside git.
$key = "$root\android\key\rustifyt.p12"
if (-not (Test-Path $key)) {
    New-Item -ItemType Directory -Force (Split-Path $key) | Out-Null
    $secret = -join ((1..32) | ForEach-Object { '{0:x}' -f (Get-Random -Maximum 16) })
    Set-Content "$root\android\key\secret.txt" $secret -NoNewline
    Invoke-Tool "$java\keytool.exe" -genkeypair -keystore $key -storetype PKCS12 -storepass $secret -alias rustifyt -keyalg RSA -keysize 3072 -validity 20000 -dname 'CN=RustifYT'
}
$apk = "$root\dist\RustifYT.apk"
Invoke-Tool "$java\java.exe" -jar "$tools\lib\apksigner.jar" sign --ks $key --ks-pass "file:$root\android\key\secret.txt" --out $apk "$out\aligned.apk"
Remove-Item "$apk.idsig" -ErrorAction Ignore
Get-Item $apk | Select-Object FullName, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } }
if ($Install) { Invoke-Tool "$sdk\platform-tools\adb.exe" install -r $apk }
