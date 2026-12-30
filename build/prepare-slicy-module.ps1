# Prepara la carpeta slicy (la IA de Slicy) que luego empaqueta build-components.ps1.
# Sigue el esquema de build\prepare-voxi-module.ps1 de VS Voxi.
#
# Opción A, copiar el módulo de otra aplicación LQTAC:
#   build\prepare-slicy-module.ps1 -FromModule "$env:LOCALAPPDATA\Programs\VS Voxi\voxi"
#
# Opción B, un modelo GGUF propio y el ZIP oficial de llama.cpp ya descargado:
#   build\prepare-slicy-module.ps1 -Model C:\modelos\Qwen3-1.7B-Q8_0.gguf -LlamaZip llama-bXXXX-bin-win-cpu-x64.zip
#
# Resultado: slicy\slicy.json, runtime\ (llama-server y DLL), models\ y licenses\.
param([string]$FromModule, [string]$Model, [string]$LlamaZip, [int]$Context = 8192, [string]$Version = '1.0.0', [string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
if (!$OutputDirectory) { $OutputDirectory = Join-Path $projectRoot 'slicy' }
if (Test-Path -LiteralPath $OutputDirectory) { throw "Ya existe $OutputDirectory. Bórrala o indica otra con -OutputDirectory." }
if (!$FromModule -and (!$Model -or !$LlamaZip)) { throw 'Indica -FromModule, o bien -Model y -LlamaZip.' }
foreach ($path in @($FromModule, $Model, $LlamaZip)) { if ($path -and !(Test-Path -LiteralPath $path)) { throw "No existe $path" } }
$runtime = Join-Path $OutputDirectory 'runtime'; $models = Join-Path $OutputDirectory 'models'; $licenses = Join-Path $OutputDirectory 'licenses'

if ($FromModule) {
  $source = @('slicy.json', 'voxi.json', 'qbit.json') | ForEach-Object { Join-Path $FromModule $_ } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
  if (!$source) { throw "$FromModule no contiene slicy.json, voxi.json ni qbit.json." }
  $info = Get-Content -LiteralPath $source -Raw -Encoding UTF8 | ConvertFrom-Json
  $Model = Join-Path $FromModule $info.model
  $runtimeName = Split-Path -Leaf $info.runtime
  New-Item -ItemType Directory -Path $runtime, $models, $licenses -Force | Out-Null
  Copy-Item -Path (Join-Path (Split-Path -Parent (Join-Path $FromModule $info.runtime)) '*') -Destination $runtime -Recurse
  if (Test-Path -LiteralPath (Join-Path $FromModule 'licenses')) { Copy-Item -Path (Join-Path $FromModule 'licenses\*') -Destination $licenses -Recurse }
} else {
  $runtimeName = 'llama-server.exe'
  New-Item -ItemType Directory -Path $runtime, $models, $licenses -Force | Out-Null
  $unpacked = Join-Path $env:TEMP ('slicy-llama-' + [guid]::NewGuid())
  Expand-Archive -LiteralPath $LlamaZip -DestinationPath $unpacked
  $server = Get-ChildItem -LiteralPath $unpacked -Recurse -Filter 'llama-server.exe' | Select-Object -First 1
  if (!$server) { throw 'El ZIP de llama.cpp no contiene llama-server.exe.' }
  # Solo el servidor y sus bibliotecas: el resto de ejecutables de llama.cpp no hacen falta.
  Copy-Item -LiteralPath $server.FullName -Destination $runtime
  Get-ChildItem -LiteralPath $server.DirectoryName -Filter '*.dll' | Copy-Item -Destination $runtime
  Get-ChildItem -LiteralPath $unpacked -Recurse -File | Where-Object { $_.Name -like 'LICENSE*' } | Copy-Item -Destination $licenses
  Remove-Item -LiteralPath $unpacked -Recurse -Force
}
Copy-Item -LiteralPath $Model -Destination $models
$modelName = Split-Path -Leaf $Model
$engine = 'llama.cpp + ' + [IO.Path]::GetFileNameWithoutExtension($modelName)
$info = [ordered]@{ version = $Version; engine = $engine; runtime = "runtime/$runtimeName"; model = "models/$modelName"; context = $Context }
[IO.File]::WriteAllText((Join-Path $OutputDirectory 'slicy.json'), ($info | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
$ErrorActionPreference = 'Continue'; & (Join-Path $runtime $runtimeName) --version 2>$null | Out-Null; $code = $LASTEXITCODE; $ErrorActionPreference = 'Stop'
if ($code -ne 0) { throw 'llama-server no arranca en esta carpeta: faltan DLL.' }
Write-Host "Módulo de Slicy listo en $OutputDirectory ($engine)." -ForegroundColor Green
Write-Host 'Antes de publicarlo, comprueba que licenses\ lleva las licencias de llama.cpp (MIT) y del modelo (Qwen3: Apache 2.0).'
