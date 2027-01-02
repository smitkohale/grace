# Opens the tryout's own Grace, or a PowerShell window that belongs to her.
#
#   Practice: everything is made up. Grace can't see your real chats, and the
#             only AI she finds is a stand-in that costs nothing.
#   Real:     Grace's own data is the tryout's, but she reads your real Claude
#             Code and Codex folders, because the real AIs work there.
param(
    [Parameter(Mandatory = $true)][ValidateSet('Practice', 'Real')][string]$Mode,
    [ValidateSet('Grace', 'Window')][string]$What = 'Grace'
)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$app = Join-Path $root 'Grace'
$part = Join-Path $root $Mode
$exe = Join-Path $app 'grace-app.exe'

# Only one Grace runs at a time: a second start would just show the first.
if ($What -eq 'Grace') {
    if (-not (Test-Path -LiteralPath $exe)) {
        Write-Host "There's no grace-app.exe in $app. Ask the agent to copy it there." -ForegroundColor Yellow
        exit 1
    }
    if (Get-Process -Name 'grace-app' -ErrorAction SilentlyContinue) {
        Write-Host 'Grace is already running. Right-click her icon near the clock, choose Quit Grace, and try again.' -ForegroundColor Yellow
        exit 1
    }
}

$set = @{ GRACE_HOME = Join-Path $part 'Grace data' }
if ($Mode -eq 'Practice') {
    $person = Join-Path $part 'Made-up person'
    $git = Split-Path -Parent (Get-Command git -CommandType Application | Select-Object -First 1).Source
    $set.GRACE_DISCOVERY_HOME = $person
    $set.CLAUDE_CONFIG_DIR = Join-Path $person '.claude'
    $set.CODEX_HOME = Join-Path $person '.codex'
    # Nothing listens there, so a real Ollama stays out of it.
    $set.GRACE_OLLAMA_ADDR = '127.0.0.1:9'
    # Without the real claude, codex and ollama: only the stand-in, git and Windows.
    $places = @($app, (Join-Path $part 'Programs'), $git)
    if ($env:SystemRoot) {
        $system = Join-Path $env:SystemRoot 'System32'
        $places += @($system, $env:SystemRoot, (Join-Path $system 'WindowsPowerShell\v1.0'))
    }
    $set.PATH = $places -join [IO.Path]::PathSeparator
}
else {
    $set.PATH = $app + [IO.Path]::PathSeparator + $env:PATH
    # Left from a practice window, these would hide the real AIs.
    foreach ($name in 'GRACE_DISCOVERY_HOME', 'GRACE_OLLAMA_ADDR') { $set[$name] = $null }
}

$before = @{}
foreach ($name in $set.Keys) {
    $before[$name] = [Environment]::GetEnvironmentVariable($name)
    [Environment]::SetEnvironmentVariable($name, $set[$name])
}

if ($What -eq 'Window') {
    $project = 'Jam Shop'
    if ($Mode -eq 'Practice') { $project = 'Maple & Moss' }
    Set-Location -LiteralPath (Join-Path (Join-Path $part 'Projects') $project)
    Write-Host "This window belongs to the $Mode part of the tryout." -ForegroundColor Cyan
    Write-Host "Grace's data is in $($set.GRACE_HOME)."
    if ($Mode -eq 'Real') {
        Write-Host 'Start claude and codex only from this window. Started elsewhere, they would use your real Grace.'
    }
    return
}
try {
    Start-Process -FilePath $exe -WorkingDirectory $app
    Write-Host "Grace is starting, with the $Mode data. This window can be closed."
}
finally {
    foreach ($name in $before.Keys) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
}
