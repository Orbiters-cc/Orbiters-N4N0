# Builds film-probe.exe into the sandbox root (beside motion-probe.exe and openvr_api.dll). Run: powershell -File build-film.ps1
$ErrorActionPreference='Stop'
$sandbox='C:\Users\Enzo\.t3\worktrees\Orbiters-N4N0\t3-216c70a0-67feda7583215d77\bridge\vr-sandbox'
$vs=& "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
if(!$vs){throw 'Visual Studio C++ tools not found'}
$out=Join-Path $env:USERPROFILE '.orbiters-build\vr-sandbox'
$obj=Join-Path $PSScriptRoot 'film_probe.obj'
$command=Join-Path $PSScriptRoot 'compile-film.cmd'
@"
@call "$vs\VC\Auxiliary\Build\vcvars64.bat" >nul
@cl /nologo /std:c++17 /EHsc /MD /O2 /I"$sandbox" "$PSScriptRoot\film_probe.cpp" /Fo"$obj" /link "$out\openvr_api.lib" d3d11.lib ole32.lib oleaut32.lib windowscodecs.lib /OUT:"$out\film-probe.exe"
"@ | Set-Content -LiteralPath $command
& $env:ComSpec /d /c $command
if($LASTEXITCODE -ne 0){throw "film probe build failed: $LASTEXITCODE"}
