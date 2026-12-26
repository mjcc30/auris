# Builds the Windows installer and opens it: shared by release.yml and nightly.yml.
# Run from the repository root: auris-setup-x64.exe and its checksum are written there.
param(
    [Parameter(Mandatory)] [string] $Version,
    # Folder of auris.exe and auris-launcher.exe.
    [Parameter(Mandatory)] [string] $AppDir
)
$ErrorActionPreference = "Stop"
# It installs Auris (Program Files entry, registry), so it stays off developer machines.
if (-not $env:RUNNER_TEMP) { throw "build-installer.ps1 installs what it builds: run it on a CI runner" }
$Version = $Version.TrimStart("v")
$AppDir = (Resolve-Path $AppDir).Path

# #1088: a new Windows has no Visual C++ runtime and the installer copies these programs only, so
# they must import none of its DLLs (.cargo/config.toml). Opening the installed program cannot tell:
# the runner has them. Imported DLL names are plain text in the executable.
foreach ($name in "auris.exe", "auris-launcher.exe") {
    $exe = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$AppDir\$name"))
    if ($exe -match '(vcruntime|msvcp)\d\w*\.dll') { throw "$name needs $($Matches[0]), which a new Windows does not have" }
}

python3 packaging/windows/update-iss.py $Version
if ($LASTEXITCODE -ne 0) { throw "update-iss.py ended with code $LASTEXITCODE" }
# Inno Setup 6 comes with the runner image: choco refuses an older version.
# /O: without it the installer goes to packaging\windows\Output.
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" /Q /O"$PWD" /DAppDir="$AppDir" packaging\windows\auris.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC ended with code $LASTEXITCODE" }

# Not `-Wait`: it has no limit, and also waits for the server the launcher leaves behind.
function Invoke-Program([string] $File, [string] $Arguments) {
    $program = Start-Process $File $Arguments -PassThru
    $null = $program.Handle # else the exit code is lost
    if (-not $program.WaitForExit(90000)) {
        Get-Content "$env:APPDATA\auris\logs\auris.log" -Tail 20 -ErrorAction SilentlyContinue | Out-Host
        throw "$File $Arguments still runs after 90 s: a window waits for an answer?"
    }
    if ($program.ExitCode -ne 0) { throw "$File $Arguments ended with code $($program.ExitCode)" }
}

$dir = "$env:RUNNER_TEMP\auris"
$launcher = "$dir\auris-launcher.exe"
$silent = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
$run = "Software\Microsoft\Windows\CurrentVersion\Run"
$uninstall = "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*_is1"

function Get-Startup([string] $Root) { (Get-ItemProperty "${Root}:\$run" -ErrorAction SilentlyContinue).Auris }
function Get-Auris { Get-Process auris, auris-launcher -ErrorAction SilentlyContinue }
# Number of clean stops so far: a server that was killed writes nothing.
function Get-CleanStops { @(Select-String "$env:APPDATA\auris\logs\auris.log" -Pattern "(auris stop)" -SimpleMatch).Count }
function Assert-Stopped([int] $CleanStops) {
    if (Get-Auris) { throw "Auris still runs" }
    if ((Get-CleanStops) -ne $CleanStops) { throw "$(Get-CleanStops) clean stops in the log, expected $CleanStops" }
}

# The entry of the installers before #1092 must be replaced, not doubled.
New-Item "HKCU:\$run" -ErrorAction SilentlyContinue | Out-Null
Set-ItemProperty "HKCU:\$run" Auris "`"$dir\auris.exe`" serve --port 3000"
Invoke-Program .\auris-setup-x64.exe "$silent /DIR=`"$dir`""
$entry = Get-ItemProperty $uninstall | Where-Object DisplayName -eq "Auris"
if ($entry.DisplayVersion -ne $Version) { throw "installed version: '$($entry.DisplayVersion)', expected $Version" }
$answer = "$(& "$dir\auris.exe" version)"
if (-not $answer.StartsWith("auris $Version (")) { throw "auris version: '$answer'" }
$answer

# #1092: no console window, a quiet start at login, an entry to stop.
if (Get-Startup HKCU) { throw "the old start at login is still there: $(Get-Startup HKCU)" }
if ((Get-Startup HKLM) -ne "`"$launcher`" start") { throw "start at login: '$(Get-Startup HKLM)'" }
$shell = New-Object -ComObject WScript.Shell
$menu = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\Auris"
$links = Get-ChildItem "$menu\*.lnk" |
    ForEach-Object { $shell.CreateShortcut($_.FullName) } | Where-Object TargetPath -eq $launcher
$arguments = ($links | ForEach-Object { "[$($_.Arguments)]" } | Sort-Object) -join " "
if ($arguments -ne "[] [stop]") { throw "arguments of the shortcuts to the launcher: $arguments" }

# #1098: a clear name and the icon of Auris.
if (-not (Test-Path "$menu\Stop Auris.lnk")) { throw "no 'Stop Auris' in the Start menu: $((Get-ChildItem $menu).Name)" }
foreach ($icon in @($links.IconLocation) + $entry.DisplayIcon) {
    $file = $icon -replace ',\d+$'
    if ($file -notlike "*.ico" -or -not (Test-Path $file)) { throw "not the icon of Auris: '$icon'" }
}

# The start at login. A console window belongs to the program in it, or to its host.
$consoles = "auris", "conhost", "OpenConsole", "WindowsTerminal"
$before = @(Get-Process $consoles -ErrorAction SilentlyContinue).Id
Invoke-Program $launcher "start"
$windows = Get-Process $consoles -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 -and $_.Id -notin $before }
if ($windows) { throw "Auris opened a window: $($windows.Name)" }
$page = Invoke-WebRequest http://127.0.0.1:3000/ -TimeoutSec 10
if ($page.StatusCode -ne 200) { throw "the page of Auris answers $($page.StatusCode)" }

# A new version over a running Auris, with the shortcuts of the installers before #1098.
foreach ($old in "Quit Auris", "Quitter Auris") { Copy-Item "$menu\Stop Auris.lnk" "$menu\$old.lnk" }
Invoke-Program .\auris-setup-x64.exe "$silent /DIR=`"$dir`""
Assert-Stopped 1
if (Test-Path "$menu\Quit*.lnk") { throw "old shortcuts left: $((Get-ChildItem "$menu\Quit*.lnk").Name)" }

# "Stop Auris" in the Start menu.
Invoke-Program $launcher "start"
Invoke-Program $launcher "stop"
Assert-Stopped 2

# The removal of a running Auris. The uninstaller goes on from a copy of itself.
Invoke-Program $launcher "start"
Invoke-Program "$dir\unins000.exe" $silent
$deadline = (Get-Date).AddSeconds(60)
while ((Test-Path $dir) -or (Get-ItemProperty $uninstall | Where-Object DisplayName -eq "Auris")) {
    if ((Get-Date) -gt $deadline) { throw "not removed after 60 s: $(Get-ChildItem $dir -ErrorAction SilentlyContinue)" }
    Start-Sleep -Milliseconds 500
}
Assert-Stopped 3
if (Get-Startup HKLM) { throw "the uninstaller left the start at login" }

# No `*` and an LF ending, like the sha256sum lines of the other checksum files.
$hash = (Get-FileHash auris-setup-x64.exe -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$PWD\checksums-installer-win.txt", "$hash  auris-setup-x64.exe`n")
