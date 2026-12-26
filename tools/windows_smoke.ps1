# Updates a real install of the last Tauri version (0.1.3) with the new
# installer, the way its updater does, and checks that YAQS opens, stays open
# and kept the server list. A version that can't start can't update itself out
# of trouble, so this has to pass before a release.
# Usage: tools/windows_smoke.ps1 <setup.exe> <version> <screenshot.png>
param([string]$Setup, [string]$Version, [string]$Shot)
$ErrorActionPreference = 'Stop'
$dir = "$env:LOCALAPPDATA\YAQS"
$data = "$env:APPDATA\ar.nostalgia.yaqs"

function Screenshot([string]$path) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
  [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
  $bmp.Save($path)
}

Write-Host '== install 0.1.3 and give it a list'
$old = "$env:RUNNER_TEMP\yaqs-0.1.3-setup.exe"
Invoke-WebRequest 'https://github.com/Nostalgia-Gamers/yaqs/releases/download/v0.1.3/YAQS_0.1.3_x64-setup.exe' -OutFile $old
Start-Process $old -ArgumentList '/S' -Wait
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222'
$app = Start-Process "$dir\yaqs.exe" -PassThru
node "$PSScriptRoot\windows_smoke.mjs"
if ($LASTEXITCODE) { Screenshot $Shot; throw 'could not give the old version a list' }
$null = $app.CloseMainWindow()
if (-not $app.WaitForExit(15000)) { $app.Kill() }
Remove-Item Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS

Write-Host '== update it the way the updater does'
Start-Process $Setup -ArgumentList '/P', '/R', '/UPDATE'
$new = $null
foreach ($i in 1..60) {
  Start-Sleep 1
  $new = Get-Process yaqs -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($new) { break }
}
if (-not $new) { Screenshot $Shot; throw 'YAQS did not start after the update' }

Write-Host '== it stays open'
Start-Sleep 25
Screenshot $Shot
$new.Refresh()
if ($new.HasExited) { throw "YAQS closed by itself, exit code $($new.ExitCode)" }
if (-not $new.Responding) { throw 'YAQS is not responding' }
Write-Host "window title: $($new.MainWindowTitle)"
if ($new.MainWindowTitle -notmatch 'YAQS') { throw 'YAQS has no window' }

Write-Host '== right version, and the list came along'
Start-Process "$dir\yaqs.exe" -ArgumentList '--version' -Wait -RedirectStandardOutput "$env:RUNNER_TEMP\version.txt"
$got = (Get-Content "$env:RUNNER_TEMP\version.txt" -Raw).Trim()
if ($got -ne "YAQS $Version") { throw "installed version is '$got', expected 'YAQS $Version'" }
$s = Get-Content "$data\state.json" -Raw -Encoding utf8 | ConvertFrom-Json
if ($s.servers.Count -ne 2 -or $s.servers[0].alias -ne "$([char]0xD1)and$([char]0xFA)" -or $s.settings.density -ne 'comfortable') {
  Get-Content "$data\state.json" -Raw
  throw 'the server list did not survive the update'
}

Write-Host '== it closes cleanly'
$null = $new.CloseMainWindow()
if (-not $new.WaitForExit(15000)) { throw 'YAQS did not close' }
Write-Host 'all good'
