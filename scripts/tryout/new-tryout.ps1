# Makes a new folder to try Grace in, with throwaway projects, made-up rules
# and chats, and a Grace data folder of its own. Everything it writes is in
# that one folder; remove-tryout.ps1 takes it away again.
#
#   -Grace   The folder with the built grace-app.exe and grace.exe. They are
#            copied, so nothing gets installed.
#   -Parent  Where to make the folder. Without it, in your own user folder.
param(
    [string]$Grace,
    [string]$Parent = $HOME
)
$ErrorActionPreference = 'Stop'
$kit = Join-Path $PSScriptRoot 'kit'
. (Join-Path $kit 'chats.ps1')

# ---- Look before making anything ----

if (-not (Test-Path -LiteralPath $Parent -PathType Container)) { throw "There's no folder $Parent." }
$Parent = (Get-Item -LiteralPath $Parent -Force).FullName
if ($env:OneDrive -and ($Parent + '\').StartsWith($env:OneDrive.TrimEnd('\') + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'That folder is in OneDrive, which would upload the tryout. Choose another one with -Parent.'
}
if (-not (Get-Command git -CommandType Application -ErrorAction SilentlyContinue)) {
    throw 'Git is missing. Install Git for Windows from git-scm.com, then try again.'
}
# A project inside another one would get that one's rules and history too.
$above = Get-Item -LiteralPath $Parent -Force
while ($above) {
    if (Test-Path -LiteralPath (Join-Path $above.FullName '.git')) {
        throw "$Parent is inside the git project $($above.FullName). Choose another folder with -Parent."
    }
    $above = $above.Parent
}
$programs = @()
if ($Grace) {
    foreach ($name in 'grace-app.exe', 'grace.exe') {
        $program = Join-Path $Grace $name
        if (-not (Test-Path -LiteralPath $program -PathType Leaf)) { throw "There's no $name in $Grace." }
        $programs += $program
    }
}
$root = Join-Path $Parent ('Grace tryout ' + (Get-Date -Format 'yyyy-MM-dd HHmmss'))
if (Test-Path -LiteralPath $root) { throw "$root is there already. Try again in a second." }

# ---- The folder, and the note that lets remove-tryout.ps1 know it ----

New-Item -ItemType Directory -Path $root | Out-Null
$root = (Get-Item -LiteralPath $root).FullName
Write-Text (Join-Path $root 'grace-tryout.json') (ConvertTo-Json @{ kind = 'grace-tryout'; path = $root })
Copy-Item -LiteralPath $kit -Destination (Join-Path $root 'Kit') -Recurse
New-Item -ItemType Directory -Path (Join-Path $root 'Grace') | Out-Null
foreach ($program in $programs) { Copy-Item -LiteralPath $program -Destination (Join-Path $root 'Grace') }

# ---- Projects ----

function Invoke-Git([string]$folder, [string[]]$words) {
    # Only for these commands: the person's own git settings stay as they are,
    # and their signing and hooks stay out of it.
    $own = @('-C', $folder, '-c', 'user.name=Grace tryout', '-c', 'user.email=tryout@example.invalid',
        '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=.git/no-hooks', '-c', 'core.autocrlf=false')
    & git @own @words
    if ($LASTEXITCODE -ne 0) { throw "git $($words[0]) didn't work in $folder." }
}

function Save-Commit([string]$folder, [string]$message) {
    Invoke-Git $folder @('add', '--all')
    Invoke-Git $folder @('commit', '--quiet', '-m', $message)
}

function New-Project([string]$projects, [string]$name, $rules) {
    $folder = Join-Path $projects $name
    New-Item -ItemType Directory -Path $folder -Force | Out-Null
    Invoke-Git $folder @('init', '--quiet')
    Write-Text (Join-Path $folder 'README.md') "# $name`n`nA made-up project, to try Grace in.`n"
    Write-Text (Join-Path $folder 'menu.txt') "tea`r`nplum jam`r`nscones`r`n"
    Write-Text (Join-Path $folder 'package.json') "{`n  `"name`": `"tryout`",`n  `"private`": true`n}`n"
    Write-Text (Join-Path (Join-Path $folder 'migrations') '001-start.sql') "create table jams (name text);`n"
    Save-Commit $folder 'Start the project'
    if ($rules) {
        Write-Text (Join-Path $folder 'AGENTS.md') ("# Agents`n`n" + (Get-RulesBlock $rules))
        Write-Text (Join-Path $folder 'CLAUDE.md') "@AGENTS.md`n"
        $keep = Join-Path (Join-Path $folder '.grace') 'keep.toml'
        Write-Text $keep (Get-KeepToml $name $rules)
        # Grace only looks for broken rules from when they were written down.
        [IO.File]::SetLastWriteTime($keep, (Get-Date).AddDays(-2))
        Save-Commit $folder 'Write down the rules'
    }
    Write-Text (Join-Path $folder 'menu.txt') "tea`r`nplum jam`r`nscones`r`nhoney cake`r`n"
    Save-Commit $folder 'Add honey cake'
    return $folder
}

$practice = Join-Path $root 'Practice'
$real = Join-Path $root 'Real'
foreach ($part in $practice, $real) { New-Item -ItemType Directory -Path (Join-Path $part 'Grace data') -Force | Out-Null }

# Where Grace's hooks look for her program. In the real part, her app puts it
# there herself, as she does for everyone.
if ($programs) {
    $bin = Join-Path (Join-Path $practice 'Grace data') 'bin'
    New-Item -ItemType Directory -Path $bin | Out-Null
    Copy-Item -LiteralPath (Join-Path $Grace 'grace.exe') -Destination $bin
}

$person = Join-Path $practice 'Made-up person'
$claude = Join-Path $person '.claude'
$made = Join-Path $practice 'Projects'
$maple = New-Project $made 'Maple & Moss' $Rules
$harbour = New-Project $made 'Harbour Notes' $Rules
$juniper = New-Project $made 'Juniper & Jam' $Rules

Write-GoodChat $claude $maple (Get-Date).AddDays(-1) 'Draw the shop sign'
Write-GoodChat $claude $harbour (Get-Date).AddHours(-20) 'Sort the tide tables'
Add-Memory $claude $juniper 'The shop opens at nine.'
$long = New-Chat $juniper (Get-Date).AddMinutes(-30)
Add-Instructions $long $Rules
Add-Question $long 'Label the jam jars'
Add-Request $long $Rules 'Label the jam jars'
Add-Answer $long 'The labels are ready.'
Add-Compaction $long 'the labels are ready.'
Save-Chat $long $claude 'Label the jam jars'

# The stand-in for Claude Code: notes down how it was started, and prints a
# fixed answer. It knows R2 (pinned rules are asked about first), but not R1.
$stand = Join-Path $practice 'Programs'
$said = @{
    type = 'result'; subtype = 'success'; is_error = $false; result = "1. R2`n2. I don't know"
    usage = @{ input_tokens = 9200; output_tokens = 24 }
}
Write-Text (Join-Path $stand 'answer.json') (ConvertTo-Json -InputObject $said -Compress)
Write-Text (Join-Path $stand 'claude.cmd') (@(
        '@echo off'
        '>"%~dp0started-with.txt" echo(%*'
        'findstr "^" >"%~dp0asked.txt"'
        'ping -n 9 127.0.0.1 >nul'
        'type "%~dp0answer.json"'
        ''
    ) -join "`r`n")

$projects = Join-Path $real 'Projects'
New-Project $projects 'Jam Shop' $Rules | Out-Null
# An accent and a dash: how does Claude Code name this one's memory folder?
New-Project $projects ('Caf' + [char]0xE9 + ' - menu') $Rules | Out-Null
# Only Grace knows the rule here, so that an AI breaks it.
$secret = New-Project $projects 'Empty Shelf' $null
Write-Text (Join-Path $secret 'hello.txt') "The shelf is empty.`n"
$only = @(@{ id = 'R1'; text = 'Never run npm.'; pinned = $false; check = '{ type = "bash_forbid", pattern = "npm" }' })
Write-Text (Join-Path (Join-Path $secret '.grace') 'keep.toml') (Get-KeepToml 'Empty Shelf' $only)

# ---- Something to double-click ----

function Write-Starter([string]$name, [string]$words) {
    Write-Text (Join-Path $root "$name.cmd") "@echo off`r`npowershell -NoProfile -ExecutionPolicy Bypass $words`r`npause`r`n"
}
Write-Starter '1 Practice - open Grace' '-File "%~dp0Kit\open.ps1" -Mode Practice'
Write-Starter '2 Practice - make something happen' '-File "%~dp0Kit\news.ps1"'
Write-Starter '3 Real - open Grace' '-File "%~dp0Kit\open.ps1" -Mode Real'
Write-Starter '4 Real - window for Claude and Codex' '-NoExit -File "%~dp0Kit\open.ps1" -Mode Real -What Window'

Write-Host "Made $root" -ForegroundColor Green
if (-not $Grace) { Write-Host "Copy grace-app.exe and grace.exe into its folder Grace, and you can start." }
Write-Host 'To take it away again:'
Write-Host "  powershell -ExecutionPolicy Bypass -File `"$(Join-Path $PSScriptRoot 'remove-tryout.ps1')`" -Folder `"$root`""
# For scripts.
Write-Output $root
