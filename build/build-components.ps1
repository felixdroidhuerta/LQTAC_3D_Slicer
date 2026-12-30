# Empaqueta la IA de Slicy para una publicación de GitHub (etiqueta components-v<Version>).
# Sigue el esquema de build\build-components.ps1 de VS Voxi.
#
#   build\build-components.ps1 -Version 1.0.0 [-Slicy <carpeta slicy>] [-MinAppVersion 0.1.0]
#
# Salida (output\components-<Version>):
#   slicy-<Version>.zip.001, .002…  el componente en partes de 1 GB (GitHub limita cada archivo a 2 GiB)
#   components.json                 versión, tamaño, SHA-256, rutas y partes
param([Parameter(Mandatory)][string]$Version, [string]$Slicy, [string]$MinAppVersion = '0.1.0', [string]$OutputDirectory, [long]$PartSize = 1GB)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (!$Slicy) { $Slicy = Join-Path $projectRoot 'slicy' }
if (!$OutputDirectory) { $OutputDirectory = Join-Path $projectRoot ('output\components-' + $Version) }
if (Test-Path -LiteralPath $OutputDirectory) { throw "La carpeta de salida ya existe: $OutputDirectory. Elige otra para no sobrescribirla." }
$Slicy = (Resolve-Path -LiteralPath $Slicy).Path.TrimEnd('\')
if ((Split-Path -Leaf $Slicy) -ne 'slicy') { throw 'La carpeta del módulo tiene que llamarse «slicy»: así queda dentro del ZIP.' }
$info = Get-Content -LiteralPath (Join-Path $Slicy 'slicy.json') -Raw -Encoding UTF8 | ConvertFrom-Json
foreach ($required in @($info.runtime, $info.model)) { if (!(Test-Path -LiteralPath (Join-Path $Slicy $required))) { throw "slicy.json apunta a $required, que no existe en $Slicy" } }
$licenses = Get-ChildItem -LiteralPath (Join-Path $Slicy 'licenses') -File -ErrorAction SilentlyContinue
if (!($licenses | Where-Object Name -match 'llama') -or !($licenses | Where-Object Name -match 'qwen|model')) { throw 'Faltan en slicy\licenses la licencia de llama.cpp o la del modelo. Los nombres tienen que contener «llama» y «qwen» (o «model»).' }
$ErrorActionPreference = 'Continue'; & (Join-Path $Slicy $info.runtime) --version 2>$null | Out-Null; $code = $LASTEXITCODE; $ErrorActionPreference = 'Stop'
if ($code -ne 0) { throw 'llama-server no arranca; revisa que estén todas sus DLL en slicy\runtime.' }

New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
$zip = Join-Path $OutputDirectory "slicy-$Version.zip"
& (Join-Path $env:SystemRoot 'System32\tar.exe') -a -cf $zip -C (Split-Path -Parent $Slicy) 'slicy'
if ($LASTEXITCODE -ne 0) { throw 'No se pudo crear el ZIP.' }
$total = (Get-Item -LiteralPath $zip).Length
$sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
$parts = @(); $reader = [IO.File]::OpenRead($zip); $buffer = New-Object byte[] (8MB); $index = 0
try {
  while ($reader.Position -lt $total) {
    $index++; $name = ('slicy-{0}.zip.{1:000}' -f $Version, $index); $path = Join-Path $OutputDirectory $name
    $out = [IO.File]::Create($path); $written = 0L
    try { while ($written -lt $PartSize -and $reader.Position -lt $total) { $n = $reader.Read($buffer, 0, [int][Math]::Min($buffer.Length, $PartSize - $written)); $out.Write($buffer, 0, $n); $written += $n } } finally { $out.Dispose() }
    $parts += [ordered]@{ name = $name; size = $written; sha256 = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant() }
  }
} finally { $reader.Dispose() }
Remove-Item -LiteralPath $zip
$installed = (Get-ChildItem -LiteralPath $Slicy -Recurse -File | Measure-Object -Property Length -Sum).Sum
$manifest = [ordered]@{ schema = 'slicer3d.components.v1'; version = $Version; minAppVersion = $MinAppVersion; components = @([ordered]@{ id = 'slicy'; version = $Version; size = $total; installedSize = $installed; sha256 = $sha; paths = @('slicy'); parts = @($parts) }) }
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'components.json'), ($manifest | ConvertTo-Json -Depth 6), [Text.UTF8Encoding]::new($false))
Write-Host ('Listo: {0} ({1:N1} GB en {2} partes)' -f $OutputDirectory, ($total / 1GB), $parts.Count) -ForegroundColor Green
Write-Host "Publícalo en GitHub como una publicación con la etiqueta components-v$Version."
