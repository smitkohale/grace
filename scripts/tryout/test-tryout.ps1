# Checks the tryout scripts, in a temporary folder with a space and an & in its
# name, and with a made-up user folder. Starts no AI and no Grace, unless
# -Cli names a grace.exe to read the practice chats with.
param([string]$Cli)
$ErrorActionPreference = 'Stop'
$script:failed = 0
function Assert([string]$what, $ok) {
    if ($ok) { Write-Host "ok    $what" }
    else { Write-Host "WRONG $what" -ForegroundColor Red; $script:failed++ }
}
# The message of an error, or nothing.
function Get-Failure([scriptblock]$run) {
    try { & $run 6>$null | Out-Null; return $null } catch { return $_.Exception.Message }
}

$make = Join-Path $PSScriptRoot 'new-tryout.ps1'
$remove = Join-Path $PSScriptRoot 'remove-tryout.ps1'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('tryout test & ' + [guid]::NewGuid().ToString('N').Substring(0, 8))
$person = Join-Path $temp 'Person'
New-Item -ItemType Directory -Path $person | Out-Null
$temp = (Get-Item -LiteralPath $temp).FullName
$kept = @{}
foreach ($name in 'CLAUDE_CONFIG_DIR', 'CODEX_HOME', 'GRACE_HOME', 'GRACE_DISCOVERY_HOME', 'PATH') { $kept[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    $env:CLAUDE_CONFIG_DIR = Join-Path $person '.claude'
    $env:CODEX_HOME = Join-Path $person '.codex'
    $beside = Join-Path $temp 'keep me.txt'
    [IO.File]::WriteAllText($beside, 'mine')

    # Stand-ins for the programs, to see that they're copied.
    $built = Join-Path $temp 'built'
    New-Item -ItemType Directory -Path $built | Out-Null
    foreach ($name in 'grace-app.exe', 'grace.exe') { [IO.File]::WriteAllText((Join-Path $built $name), $name) }

    $root = @(& $make -Parent $temp -Grace $built 6>$null)
    Assert 'making one gives its folder and nothing else' ($root.Count -eq 1 -and (Test-Path -LiteralPath $root[0]))
    $root = $root[0]
    Assert 'both programs are copied' ((Test-Path -LiteralPath (Join-Path $root 'Grace/grace.exe')) -and (Test-Path -LiteralPath (Join-Path $root 'Grace/grace-app.exe')))
    Assert 'nothing was made in the person''s folder' (@(Get-ChildItem -LiteralPath $person -Force).Count -eq 0)
    Assert 'nothing else was made beside it' (@(Get-ChildItem -LiteralPath $temp -Force).Count -eq 4)

    $projects = @(Get-ChildItem -LiteralPath (Join-Path $root 'Practice/Projects'), (Join-Path $root 'Real/Projects') -Directory)
    Assert 'there are six projects' ($projects.Count -eq 6)
    foreach ($project in $projects) {
        $commits = @(& git -C $project.FullName log --format=%ae).Count
        $changed = @(& git -C $project.FullName status --porcelain)
        $expected = 3
        if ($project.Name -eq 'Empty Shelf') { $expected = 2 }
        Assert "$($project.Name) has $expected commits" ($commits -eq $expected)
        if ($project.Name -ne 'Empty Shelf') { Assert "$($project.Name) has nothing uncommitted" ($changed.Count -eq 0) }
        $menu = [IO.File]::ReadAllText((Join-Path $project.FullName 'menu.txt'))
        Assert "$($project.Name) keeps Windows line endings in menu.txt" ($menu.Contains("scones`r`n"))
    }
    $shelf = Join-Path $root 'Real/Projects/Empty Shelf'
    Assert 'no file tells an AI the rule in Empty Shelf' (-not (Test-Path -LiteralPath (Join-Path $shelf 'AGENTS.md')) -and -not (Test-Path -LiteralPath (Join-Path $shelf 'CLAUDE.md')))

    $home2 = Join-Path $root 'Practice/Made-up person/.claude/projects'
    $news = Join-Path $root 'Kit/news.ps1'
    foreach ($what in 'lost', 'broken', 'memory') { & $news -What $what 6>$null }
    $bad = 0
    $chats = @(Get-ChildItem -LiteralPath $home2 -Recurse -Filter '*.jsonl')
    foreach ($chat in $chats) {
        foreach ($line in [IO.File]::ReadAllLines($chat.FullName)) { try { ConvertFrom-Json $line | Out-Null } catch { $bad++ } }
    }
    Assert 'every line of the five chats is JSON' ($chats.Count -eq 5 -and $bad -eq 0)
    $odd = @(Get-ChildItem -LiteralPath $root -Recurse -Force -File | Where-Object { $_.FullName -notmatch '[\\/]\.git[\\/]' } |
            Where-Object { $head = [IO.File]::ReadAllBytes($_.FullName); $head.Length -gt 2 -and $head[0] -eq 0xEF -and $head[1] -eq 0xBB })
    Assert 'no file starts with a byte order mark' ($odd.Count -eq 0)

    if ($Cli) {
        $Cli = (Get-Item -LiteralPath $Cli).FullName
        $env:GRACE_DISCOVERY_HOME = Join-Path $root 'Practice/Made-up person'
        $env:CLAUDE_CONFIG_DIR = Join-Path $env:GRACE_DISCOVERY_HOME '.claude'
        $env:CODEX_HOME = Join-Path $env:GRACE_DISCOVERY_HOME '.codex'
        $env:GRACE_HOME = Join-Path $root 'Practice/Grace data'
        $seen = (& $Cli sessions --json) -join "`n" | ConvertFrom-Json
        Assert 'Grace reads all five chats' (@($seen).Count -eq 5)
        $maple = Join-Path $root 'Practice/Projects/Maple & Moss'
        $lost = (& $Cli manifest --project $maple) -join "`n"
        Assert 'she says that R2 was lost in Maple & Moss' ($LASTEXITCODE -eq 1 -and $lost -match 'R2')
        $broken = (& $Cli incidents --json) -join "`n" | ConvertFrom-Json
        Assert 'she found one broken rule, R1' (@($broken).Count -eq 1 -and @($broken)[0].rule_id -eq 'R1')
        Push-Location -LiteralPath (Join-Path $root 'Practice/Projects/Juniper & Jam')
        $memory = (& $Cli memory) -join "`n"
        Assert 'she found the memory that goes against R1' ($LASTEXITCODE -eq 1 -and $memory -match 'R1')
        Pop-Location
        & $Cli keep sync --project $maple | Out-Null
        Assert 'her rules are in AGENTS.md just as she writes them' (((& $Cli keep sync --project $maple) -join ' ') -match 'up to date|already|nothing')
        foreach ($name in 'GRACE_DISCOVERY_HOME', 'GRACE_HOME') { [Environment]::SetEnvironmentVariable($name, $null) }
        $env:CLAUDE_CONFIG_DIR = Join-Path $person '.claude'
        $env:CODEX_HOME = Join-Path $person '.codex'
    }

    # ---- Refusing ----
    Assert 'not inside a git project' ((Get-Failure { & $make -Parent $shelf }) -match 'inside the git project')
    Assert 'not without the programs it was told about' ((Get-Failure { & $make -Parent $temp -Grace $person }) -match 'no grace-app.exe')
    Assert 'not removing another folder' ((Get-Failure { & $remove -Folder $person -Yes }) -match 'Nothing was removed')
    $moved = Join-Path $temp 'Grace tryout copy'
    New-Item -ItemType Directory -Path $moved | Out-Null
    Copy-Item -LiteralPath (Join-Path $root 'grace-tryout.json') -Destination $moved
    Assert 'not removing a folder with another one''s note' ((Get-Failure { & $remove -Folder $moved -Yes }) -match 'Nothing was removed')
    Assert 'and it''s still there' (Test-Path -LiteralPath (Join-Path $moved 'grace-tryout.json'))

    New-Item -ItemType Directory -Path $env:CODEX_HOME | Out-Null
    $hooks = Join-Path $env:CODEX_HOME 'hooks.json'
    [IO.File]::WriteAllText($hooks, (ConvertTo-Json @{ command = (Join-Path $root 'Real/Grace data/bin/grace.exe') }))
    Assert 'not while Codex''s settings name it' ((Get-Failure { & $remove -Folder $root -Yes }) -match 'Nothing was removed')
    Assert 'and everything is still there' (Test-Path -LiteralPath (Join-Path $shelf 'hello.txt'))
    [IO.File]::Delete($hooks)

    # ---- Showing, then removing, with a link that leads out of it ----
    $outside = Join-Path $temp 'outside'
    New-Item -ItemType Directory -Path $outside | Out-Null
    [IO.File]::WriteAllText((Join-Path $outside 'precious.txt'), 'mine')
    $kind = 'SymbolicLink'
    if ($env:OS -eq 'Windows_NT') { $kind = 'Junction' }
    New-Item -ItemType $kind -Path (Join-Path $root 'a link') -Target $outside | Out-Null
    $real = Join-Path (Join-Path $env:CLAUDE_CONFIG_DIR 'projects') ([regex]::Replace($shelf, '[^A-Za-z0-9]', '-'))
    New-Item -ItemType Directory -Path $real -Force | Out-Null

    $shown = (& $remove -Folder $root -Look 6>&1) -join "`n"
    Assert 'looking names the projects' ($shown -match 'Projects: Jam Shop: \d+ files')
    Assert 'looking names the link' ($shown -match 'A link.*a link')
    Assert 'looking names the chats that stay' ($shown.Contains($real))
    Assert 'looking removes nothing' (Test-Path -LiteralPath (Join-Path $shelf 'hello.txt'))

    Set-Location -LiteralPath $shelf
    & $remove -Folder $root -Yes 6>$null
    Assert 'the folder is gone' (-not (Test-Path -LiteralPath $root))
    Assert 'what the link led to is still there' (Test-Path -LiteralPath (Join-Path $outside 'precious.txt'))
    Assert 'the file beside it is still there' ([IO.File]::ReadAllText($beside) -eq 'mine')
    Assert 'the chats in Claude Code''s folder are still there' (Test-Path -LiteralPath $real)
}
finally {
    foreach ($name in $kept.Keys) { [Environment]::SetEnvironmentVariable($name, $kept[$name]) }
    Set-Location -LiteralPath $PSScriptRoot
    # Made by this test, a few lines up.
    if ($temp -like '*tryout test & *') { Remove-Item -LiteralPath $temp -Recurse -Force -ErrorAction SilentlyContinue }
}
if ($script:failed) { Write-Host "$($script:failed) wrong." -ForegroundColor Red; exit 1 }
Write-Host 'All fine.' -ForegroundColor Green
