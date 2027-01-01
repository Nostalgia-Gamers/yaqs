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
# 0.1.3 looks for updates 3 s after it opens and would replace itself with the
# latest release in the middle of this, so it can't reach GitHub for now.
$hosts = "$env:SystemRoot\System32\drivers\etc\hosts"
$hostsBefore = [IO.File]::ReadAllBytes($hosts)
Add-Content $hosts "`r`n127.0.0.1 github.com"
ipconfig /flushdns | Out-Null
function Open-Old {
  $p = Start-Process "$dir\yaqs.exe" -PassThru
  Start-Sleep 15
  $p.Refresh()
  if ($p.HasExited) { throw '0.1.3 did not stay open' }
  $p
}
function Close-Old($p) {
  $null = $p.CloseMainWindow()
  if (-not $p.WaitForExit(15000)) { $p.Kill() }
  Start-Sleep 5 # its webview processes finish on their own
}
Close-Old (Open-Old) # makes the webview's profile
node "$PSScriptRoot\windows_smoke.mjs" "$env:LOCALAPPDATA\ar.nostalgia.yaqs\EBWebView"
if ($LASTEXITCODE) { throw 'could not write the list' }

# The title counts servers that are down: both, as nothing listens there.
$app = Open-Old
Screenshot ($Shot -replace '\.png$', '-before.png')
Write-Host "0.1.3 window title: $($app.MainWindowTitle)"
if ($app.MainWindowTitle -notmatch '2 \(0\)') { throw 'the old version does not see the list' }
Close-Old $app
[IO.File]::WriteAllBytes($hosts, $hostsBefore)
ipconfig /flushdns | Out-Null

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
Write-Host "$Version window title: $($new.MainWindowTitle)"
if ($new.MainWindowTitle -notmatch '2 \(0\)') { throw 'YAQS has no window, or not the list' }

Add-Type -Namespace Win -Name Api -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
public struct RECT { public int Left, Top, Right, Bottom; }
'@
$r = New-Object Win.Api+RECT
$null = [Win.Api]::GetWindowRect($new.MainWindowHandle, [ref]$r)
Write-Host "window: $($r.Left),$($r.Top) to $($r.Right),$($r.Bottom)"
if ($r.Top -lt 0) { throw 'the title bar is off the screen' }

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
