# Builds the Windows installer and opens it: shared by release.yml and nightly.yml.
# Run from the repository root: auris-setup-x64.exe and its checksum are written there.
param(
    [Parameter(Mandatory)] [string] $Version,
    # Folder of auris.exe.
    [Parameter(Mandatory)] [string] $AppDir
)
$ErrorActionPreference = "Stop"
# It installs Auris (Program Files entry, registry), so it stays off developer machines.
if (-not $env:RUNNER_TEMP) { throw "build-installer.ps1 installs what it builds: run it on a CI runner" }
$Version = $Version.TrimStart("v")
$AppDir = (Resolve-Path $AppDir).Path

# #1088: a new Windows has no Visual C++ runtime and the installer copies auris.exe only, so it
# must import none of its DLLs (.cargo/config.toml). Opening the installed program cannot tell:
# the runner has them. Imported DLL names are plain text in the executable.
$exe = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$AppDir\auris.exe"))
if ($exe -match '(vcruntime|msvcp)\d\w*\.dll') { throw "auris.exe needs $($Matches[0]), which a new Windows does not have" }

python3 packaging/windows/update-iss.py $Version
if ($LASTEXITCODE -ne 0) { throw "update-iss.py ended with code $LASTEXITCODE" }
# Inno Setup 6 comes with the runner image: choco refuses an older version.
# /O: without it the installer goes to packaging\windows\Output.
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /Q /O"$PWD" /DAppDir="$AppDir" packaging\windows\auris.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC ended with code $LASTEXITCODE" }

$dir = "$env:RUNNER_TEMP\auris"
$setup = Start-Process .\auris-setup-x64.exe "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR=`"$dir`"" -Wait -PassThru
if ($setup.ExitCode -ne 0) { throw "the installer ended with code $($setup.ExitCode)" }
$entry = Get-ItemProperty "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*_is1" | Where-Object DisplayName -eq "Auris"
if ($entry.DisplayVersion -ne $Version) { throw "installed version: '$($entry.DisplayVersion)', expected $Version" }
$answer = "$(& "$dir\auris.exe" version)"
if (-not $answer.StartsWith("auris $Version (")) { throw "auris version: '$answer'" }
$answer

# No `*` and an LF ending, like the sha256sum lines of the other checksum files.
$hash = (Get-FileHash auris-setup-x64.exe -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$PWD\checksums-installer-win.txt", "$hash  auris-setup-x64.exe`n")
