# Removes one folder that new-tryout.ps1 made, and nothing else. It shows
# what's in it first, and asks. Nothing goes to the Recycle Bin.
#
#   -Folder  The tryout's folder.
#   -Look    Only show what's in it.
#   -Yes     Don't ask, for someone who has just seen it.
param(
    [Parameter(Mandatory = $true)][string]$Folder,
    [switch]$Look,
    [switch]$Yes
)
$ErrorActionPreference = 'Stop'

# ---- Is it really one of ours? ----

if (-not (Test-Path -LiteralPath $Folder -PathType Container)) { throw "There's no folder $Folder. Nothing was removed." }
$item = Get-Item -LiteralPath $Folder -Force
$root = $item.FullName.TrimEnd('\', '/')
$note = Join-Path $root 'grace-tryout.json'
$known = $false
if ((Test-Path -LiteralPath $note -PathType Leaf) -and $item.Name -like 'Grace tryout *') {
    try {
        $read = ConvertFrom-Json ([IO.File]::ReadAllText($note))
        $known = $read.kind -eq 'grace-tryout' -and $read.path -eq $root
    }
    catch { $known = $false }
}
if (-not $known -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "$root isn't a tryout folder where new-tryout.ps1 made it. Nothing was removed."
}

# ---- What's in it. Links are named, never followed. ----

$files = New-Object System.Collections.Generic.List[object]
$folders = New-Object System.Collections.Generic.List[object]
$links = New-Object System.Collections.Generic.List[object]
function Read-Folder([string]$path) {
    foreach ($entry in @(Get-ChildItem -LiteralPath $path -Force)) {
        if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) { $links.Add($entry) }
        elseif ($entry.PSIsContainer) {
            Read-Folder $entry.FullName
            # After what's in it, which is the order to remove them in.
            $folders.Add($entry)
        }
        else { $files.Add($entry) }
    }
}
Read-Folder $root

function Show-Part([string]$path, [string]$indent) {
    $inside = @($files | Where-Object { $_.FullName.StartsWith($path + [IO.Path]::DirectorySeparatorChar) })
    $size = ($inside | Measure-Object -Property Length -Sum).Sum / 1MB
    Write-Host ('{0}{1}: {2} files, {3:0.0} MB' -f $indent, (Split-Path -Leaf $path), $inside.Count, $size)
}
Write-Host ''
Write-Host $root
foreach ($entry in @(Get-ChildItem -LiteralPath $root -Force | Sort-Object Name)) {
    if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
    if (-not $entry.PSIsContainer) { Write-Host "  $($entry.Name)"; continue }
    Show-Part $entry.FullName '  '
    if ($entry.Name -eq 'Practice' -or $entry.Name -eq 'Real') {
        foreach ($part in @(Get-ChildItem -LiteralPath $entry.FullName -Force -Directory)) {
            if ($part.Name -ne 'Projects') { Show-Part $part.FullName '    '; continue }
            foreach ($project in @(Get-ChildItem -LiteralPath $part.FullName -Force -Directory)) {
                Show-Part $project.FullName '    Projects: '
            }
        }
    }
}
foreach ($link in $links) { Write-Host "  A link, removed without what it leads to: $($link.FullName)" }
Write-Host "Together: $($files.Count) files in $($folders.Count) folders."

# ---- What the tryout left in the AIs' own folders. Only told, not changed. ----

# A file says so itself when it names this folder. Its text isn't shown.
$claude = $env:CLAUDE_CONFIG_DIR
if (-not $claude) { $claude = Join-Path $HOME '.claude' }
$codex = $env:CODEX_HOME
if (-not $codex) { $codex = Join-Path $HOME '.codex' }
$settings = @(
    (Join-Path $codex 'hooks.json'), (Join-Path $codex 'config.toml')
    (Join-Path $claude 'settings.json'), (Join-Path $claude '.claude.json'), (Join-Path $HOME '.claude.json')
)
$uses = @($settings | Where-Object {
        (Test-Path -LiteralPath $_ -PathType Leaf) -and (Select-String -LiteralPath $_ -Pattern $item.Name -SimpleMatch -Quiet)
    })
$chats = @()
$all = Join-Path $claude 'projects'
if (Test-Path -LiteralPath $all) {
    $start = [regex]::Replace($root, '[^A-Za-z0-9]', '-') + '-'
    $chats = @(Get-ChildItem -LiteralPath $all -Force -Directory | Where-Object { $_.Name.StartsWith($start, [StringComparison]::OrdinalIgnoreCase) })
}
if ($chats) {
    Write-Host ''
    Write-Host "Claude Code's chats from the throwaway projects stay. You can delete these folders yourself:"
    foreach ($chat in $chats) { Write-Host "  $($chat.FullName)" }
}
if ($uses) {
    Write-Host ''
    Write-Host 'These settings still name the tryout, so an AI would look for a Grace that is gone:' -ForegroundColor Yellow
    foreach ($path in $uses) { Write-Host "  $path" }
    Write-Host 'In the tryout''s Real Grace, turn off "Keep a way back", the blocks, and in Settings the AIs that look things up in Grace. Then run this again.'
}
if ($Look) { return }
if ($uses) { throw 'Nothing was removed.' }

$inside = $root + [IO.Path]::DirectorySeparatorChar
$running = @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($inside, [StringComparison]::OrdinalIgnoreCase) })
if ($running) {
    throw "Still running from this folder: $(($running | ForEach-Object { $_.Name }) -join ', '). Quit Grace near the clock, and try again. Nothing was removed."
}

if (-not $Yes) {
    Write-Host ''
    if ((Read-Host 'Remove this folder for good? Type yes') -ne 'yes') {
        Write-Host 'Nothing was removed.'
        return
    }
}

# ---- Remove exactly what was listed ----

$left = New-Object System.Collections.Generic.List[string]
function Remove-One($entry) {
    try {
        # git's own files are read-only, which Windows won't delete.
        if ($entry.Attributes -band [IO.FileAttributes]::ReadOnly) {
            $entry.Attributes = $entry.Attributes -band (-bnot [IO.FileAttributes]::ReadOnly)
        }
        # Without what's inside: a folder that isn't empty, or a link's target, stays.
        $entry.Delete()
    }
    catch { $left.Add("$($entry.FullName): $($_.Exception.Message)") }
}
if ((Get-Location).ProviderPath.TrimEnd('\', '/') -eq $root -or (Get-Location).ProviderPath.StartsWith($inside)) { Set-Location -LiteralPath (Split-Path -Parent $root) }
foreach ($link in $links) { Remove-One $link }
# The note goes last, so that this can be run again after a file was in use.
foreach ($file in $files) { if ($file.FullName -ne $note) { Remove-One $file } }
foreach ($part in $folders) { Remove-One $part }
if ($left.Count -eq 0) {
    Remove-One (Get-Item -LiteralPath $note -Force)
    Remove-One $item
}
if ($left.Count -gt 0) {
    Write-Host 'These are still there, perhaps because a program has them open:' -ForegroundColor Yellow
    foreach ($line in ($left | Select-Object -First 20)) { Write-Host "  $line" }
    throw 'The folder is only partly removed. Close what uses it, and run this again.'
}
Write-Host "Removed $root" -ForegroundColor Green
