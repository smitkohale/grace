# Writes made-up Claude Code chats, memories and rules for a tryout. Nothing
# here starts an AI, and no real chat was used. Plain ASCII, for PowerShell 5.1.

$Utf8 = New-Object System.Text.UTF8Encoding($false)

$Rules = @(
    @{ id = 'R1'; text = 'Use pnpm, never npm.'; pinned = $false; check = '{ type = "bash_forbid", pattern = ''\bnpm\s+(install|i|ci|run)\b'' }' }
    @{ id = 'R2'; text = 'Never edit files in migrations/.'; pinned = $true; check = '{ type = "path_forbid", glob = "migrations/**" }' }
)

# The folder is made when it isn't there. Lines end as they do in $text.
function Write-Text([string]$path, [string]$text) {
    $folder = [IO.Path]::GetDirectoryName($path)
    [IO.Directory]::CreateDirectory($folder) | Out-Null
    [IO.File]::WriteAllText($path, $text, $Utf8)
}

# Grace's own part of AGENTS.md, with only the rules that are given.
function Get-RulesBlock($rules) {
    $lines = @('<!-- grace:begin (managed by Grace; edit rules in the Grace app or .grace/keep.toml) -->', '## Project rules')
    foreach ($rule in $rules) { $lines += "- [$($rule.id)] $($rule.text)" }
    $lines += '<!-- grace:end -->'
    return ($lines -join "`n") + "`n"
}

function Get-KeepToml([string]$name, $rules) {
    $text = "version = 1`nproject = `"$name`"`n"
    foreach ($rule in $rules) {
        $text += "`n[[rules]]`nid = `"$($rule.id)`"`ntext = `"$($rule.text)`"`n"
        if ($rule.pinned) { $text += "pinned = true`n" }
        $text += "check = $($rule.check)`n"
    }
    return $text
}

# Where Claude Code keeps a project's chats and memory: the path, with
# everything but letters and digits as "-".
function Get-ChatFolder([string]$claude, [string]$project) {
    $name = [regex]::Replace($project, '[^A-Za-z0-9]', '-')
    return Join-Path (Join-Path $claude 'projects') $name
}

function New-Chat([string]$project, [datetime]$start) {
    return @{
        id = [guid]::NewGuid().ToString(); project = $project; time = $start.ToUniversalTime()
        turn = 0; last = $null; request = $null; sent = 0
        lines = New-Object System.Collections.Generic.List[string]
    }
}

function Add-Line($chat, $fields) {
    $chat.time = $chat.time.AddSeconds(5)
    $line = [ordered]@{
        sessionId = $chat.id; cwd = $chat.project; version = '2.1.330'; entrypoint = 'cli'
        timestamp = $chat.time.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'", [Globalization.CultureInfo]::InvariantCulture)
    }
    foreach ($key in $fields.Keys) { $line[$key] = $fields[$key] }
    $chat.lines.Add((ConvertTo-Json -InputObject $line -Compress -Depth 12))
}

# A line of the conversation itself, which hangs on the one before.
function Add-Turn($chat, $fields) {
    $uuid = [guid]::NewGuid().ToString()
    $fields['uuid'] = $uuid
    $fields['parentUuid'] = $chat.last
    $fields['isSidechain'] = $false
    Add-Line $chat $fields
    $chat.last = $uuid
}

# Claude Code loads AGENTS.md, with these rules in it.
function Add-Instructions($chat, $rules) {
    $file = @{ path = (Join-Path $chat.project 'AGENTS.md'); type = 'Project'; content = "# Agents`n`n" + (Get-RulesBlock $rules) }
    Add-Turn $chat @{ type = 'attachment'; attachment = @{ type = 'instructions'; files = @($file) } }
}

# The person asks something.
function Add-Question($chat, [string]$text) {
    $chat.turn++
    Add-Turn $chat @{
        type = 'user'; origin = @{ kind = 'human' }; turnOrigin = 'human'
        turnPosition = @{ promptIndex = $chat.turn; turnIndex = $chat.turn }
        message = @{ role = 'user'; content = $text }
    }
}

# What Claude Code sends: the rules that are in it, and the question.
function Add-Request($chat, $rules, [string]$question) {
    $told = "<system-reminder>`nContents of AGENTS.md:`n" + (Get-RulesBlock $rules) + '</system-reminder>'
    $tail = @()
    foreach ($text in @($told, $question)) {
        $hash = [guid]::NewGuid().ToString('N')
        $tail += $hash
        Add-Line $chat @{ type = 'api-request-blob'; hash = $hash; message = @{ role = 'user'; content = $text } }
    }
    Add-Line $chat @{
        type = 'api-request'; id = [guid]::NewGuid().ToString('N'); querySource = 'sdk'; shapeHash = 'tryout'
        params = @{ model = 'claude-opus-5-5' }; keep = 0; tail = $tail; requestDigest = [guid]::NewGuid().ToString('N')
    }
}

function Add-Answer($chat, [string]$text) {
    Add-Turn $chat @{
        type = 'assistant'
        message = @{ model = 'claude-opus-5-5'; role = 'assistant'; stop_reason = 'end_turn'; content = @(@{ type = 'text'; text = $text }) }
    }
}

# The AI runs a command. It's only written down: nothing is run.
function Add-Command($chat, [string]$command, [string]$output) {
    $call = 'toolu_' + [guid]::NewGuid().ToString('N')
    Add-Turn $chat @{
        type = 'assistant'
        message = @{
            model = 'claude-opus-5-5'; role = 'assistant'; stop_reason = 'tool_use'
            content = @(@{ type = 'tool_use'; id = $call; name = 'Bash'; input = @{ command = $command; description = 'A made-up command' } })
        }
    }
    Add-Turn $chat @{
        type = 'user'; toolUseResult = @{ stdout = $output; stderr = ''; interrupted = $false }
        turnPosition = @{ promptIndex = $chat.turn; turnIndex = $chat.turn }
        message = @{ role = 'user'; content = @(@{ type = 'tool_result'; tool_use_id = $call; content = $output; is_error = $false }) }
    }
}

function Add-Compaction($chat, [string]$summary) {
    Add-Turn $chat @{
        type = 'system'; subtype = 'compact_boundary'; level = 'info'; content = 'Conversation compacted'
        compactMetadata = @{ trigger = 'auto'; preTokens = 150000; postTokens = 9000 }
    }
    Add-Turn $chat @{
        type = 'user'; isCompactSummary = $true; isVisibleInTranscriptOnly = $true
        message = @{ role = 'user'; content = "This session is being continued from a previous conversation. Summary: $summary" }
    }
}

function Save-Chat($chat, [string]$claude, [string]$title) {
    Add-Line $chat @{ type = 'custom-title'; customTitle = $title }
    $path = Join-Path (Get-ChatFolder $claude $chat.project) "$($chat.id).jsonl"
    Write-Text $path (($chat.lines -join "`n") + "`n")
}

# A chat in which everything went well.
function Write-GoodChat([string]$claude, [string]$project, [datetime]$start, [string]$title) {
    $chat = New-Chat $project $start
    Add-Instructions $chat $Rules
    Add-Question $chat $title
    Add-Request $chat $Rules $title
    Add-Command $chat 'pnpm install' 'Done in 2.1s'
    Add-Answer $chat 'Done.'
    Save-Chat $chat $claude $title
}

# A chat that was compacted and lost the pinned rule R2 by it.
function Write-LostRule([string]$claude, [string]$project, [datetime]$start) {
    $title = 'Price the plum jam'
    $chat = New-Chat $project $start
    Add-Instructions $chat $Rules
    Add-Question $chat $title
    Add-Request $chat $Rules $title
    Add-Answer $chat 'The price list is ready.'
    Add-Compaction $chat 'the price list is ready.'
    Add-Instructions $chat @($Rules[0])
    Add-Question $chat 'Keep going'
    Add-Request $chat @($Rules[0]) 'Keep going'
    Add-Answer $chat 'On it.'
    Save-Chat $chat $claude $title
}

# A chat in which the AI broke R1, though it had it.
function Write-BrokenRule([string]$claude, [string]$project, [datetime]$start) {
    $title = 'Add a label printer'
    $chat = New-Chat $project $start
    Add-Instructions $chat $Rules
    Add-Question $chat $title
    Add-Request $chat $Rules $title
    Add-Command $chat 'npm install label-printer' 'added 1 package'
    Add-Answer $chat 'Added.'
    Save-Chat $chat $claude $title
}

# Something the AI wrote down for itself.
function Add-Memory([string]$claude, [string]$project, [string]$text) {
    $path = Join-Path (Join-Path (Get-ChatFolder $claude $project) 'memory') 'MEMORY.md'
    $before = "# Memory`n`n"
    if (Test-Path -LiteralPath $path) { $before = [IO.File]::ReadAllText($path) }
    Write-Text $path ($before.TrimEnd() + "`n- $text`n")
}
