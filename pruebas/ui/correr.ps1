# Pasa una prueba sobre la aplicación compilada, con sus propios datos y sin tocar los de la persona.
#   .\correr.ps1 principiante.py          usa la interfaz incluida en el ejecutable
#   .\correr.ps1 principiante.py -Fresco  usa la carpeta ui/ del disco, sin recompilar
param([string]$Prueba = "principiante.py", [switch]$Fresco)
$dir = Split-Path $MyInvocation.MyCommand.Path
$tmp = Join-Path $env:TEMP "lqtac-3d-slicer-pruebas"
New-Item -ItemType Directory -Force "$tmp\datos" | Out-Null
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
$env:WEBVIEW2_USER_DATA_FOLDER = "$tmp\web"
$env:LQTAC_SLICER_DATA = "$tmp\datos"
$env:PRUEBAS_TMP = $tmp
$env:PYTHONIOENCODING = "utf-8"
$env:FRESCOS = if ($Fresco) { "1" } else { "" }
$p = Start-Process (Join-Path $dir "..\..\target\release\lqtac-3d-slicer.exe") -PassThru
Start-Sleep 5
try { python "$dir\$Prueba"; $code = $LASTEXITCODE } finally { $p.CloseMainWindow() | Out-Null; Start-Sleep 2; Stop-Process -Id $p.Id -ErrorAction SilentlyContinue }
exit $code
