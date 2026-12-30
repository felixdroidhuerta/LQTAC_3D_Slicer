# Crea el instalador: un único .exe con el programa y WebView2 dentro. Sigue el de VS Voxi.
#   build\build-installer.ps1 [-WebView2 <MicrosoftEdgeWebview2Setup.exe>] [-SkipBuild]
# Sin -WebView2 usa el de una copia anterior o el de VS Voxi, y si no hay, lo descarga de Microsoft.
# Resultado: output\instalador\3D-Slicer-<versión>-instalador.exe
# La IA de Slicy va aparte (build-components.ps1): el instalador la usa si está en su misma carpeta.
param([string]$WebView2, [switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\release'
$payload = Join-Path $root 'installer\payload'
$out = Join-Path $root 'output\instalador'
$version = [regex]::Match((Get-Content -LiteralPath (Join-Path $root 'Cargo.toml') -Raw), '\[workspace\.package\]\s+version = "([^"]+)"').Groups[1].Value
New-Item -ItemType Directory -Path $payload, $out -Force | Out-Null

# Sin las rutas de este equipo dentro del ejecutable. Esta variable sustituye a los rustflags de .cargo\config.toml: se repiten aquí.
$env:CARGO_ENCODED_RUSTFLAGS = @('-C', 'target-feature=+crt-static', "--remap-path-prefix=$env:USERPROFILE=~") -join [char]0x1f

function Invoke-Cargo([string]$Package) {
  Push-Location $root
  # cargo escribe su avance en la salida de errores: solo cuenta el código final.
  $ErrorActionPreference = 'Continue'
  try { & cargo build --release -p $Package; if ($LASTEXITCODE -ne 0) { throw "No se pudo compilar $Package." } } finally { Pop-Location; $ErrorActionPreference = 'Stop' }
}

Write-Host "1/3 Compilando 3D Slicer $version" -ForegroundColor Cyan
if (!$SkipBuild) { Invoke-Cargo 'lqtac-3d-slicer' }

Write-Host '2/3 Preparando la carga' -ForegroundColor Cyan
$bootstrapper = Join-Path $payload 'webview2-setup.exe'
if (!$WebView2) { $WebView2 = @($bootstrapper, (Join-Path $env:LOCALAPPDATA 'Programs\VS Voxi\tools\webview2\MicrosoftEdgeWebview2Setup.exe')) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1 }
if (!$WebView2) { Invoke-WebRequest -UseBasicParsing -Uri 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $bootstrapper; $WebView2 = $bootstrapper }
$signature = Get-AuthenticodeSignature -LiteralPath $WebView2
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') { throw "El instalador de WebView2 no lleva la firma de Microsoft: $WebView2" }
if ($WebView2 -ne $bootstrapper) { Copy-Item -LiteralPath $WebView2 -Destination $bootstrapper -Force }

$zip = Join-Path $payload 'programa.zip'
if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip }
$files = [ordered]@{
  '3D Slicer.exe' = Join-Path $release 'lqtac-3d-slicer.exe'
  'docs/Manual de Slicy.md' = Join-Path $root 'docs\MANUAL_SLICY.md'
  'docs/Oxanium-OFL.txt' = Join-Path $root 'ui\assets\fonts\OFL.txt'
}
$archive = [IO.Compression.ZipFile]::Open($zip, 'Create')
try { foreach ($f in $files.GetEnumerator()) { [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.Value, $f.Key, 'Optimal') } } finally { $archive.Dispose() }

Write-Host '3/3 Compilando el instalador' -ForegroundColor Cyan
Invoke-Cargo 'instalar-3d-slicer'
$setup = Join-Path $out "3D-Slicer-$version-instalador.exe"
Copy-Item -LiteralPath (Join-Path $release 'instalar-3d-slicer.exe') -Destination $setup -Force
Write-Host ('Instalador: {0} ({1:N1} MB)' -f $setup, ((Get-Item -LiteralPath $setup).Length / 1MB)) -ForegroundColor Green
