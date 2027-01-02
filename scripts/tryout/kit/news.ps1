# Makes something happen in the practice part, as if an AI had just worked
# there, so that Grace has something to tell. It only writes made-up files
# inside the tryout's folder.
param([ValidateSet('lost', 'broken', 'memory')][string]$What)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'chats.ps1')

while (-not $What) {
    Write-Host '1  A chat loses a pinned rule'
    Write-Host '2  The AI breaks a rule'
    Write-Host '3  The AI writes down something that goes against a rule'
    switch (Read-Host 'Which one? Type 1, 2 or 3') {
        '1' { $What = 'lost' }
        '2' { $What = 'broken' }
        '3' { $What = 'memory' }
    }
}

$practice = Join-Path (Split-Path -Parent $PSScriptRoot) 'Practice'
$claude = Join-Path (Join-Path $practice 'Made-up person') '.claude'
$projects = Join-Path $practice 'Projects'
$start = (Get-Date).AddMinutes(-2)
switch ($What) {
    'lost' { Write-LostRule $claude (Join-Path $projects 'Maple & Moss') $start }
    'broken' { Write-BrokenRule $claude (Join-Path $projects 'Harbour Notes') $start }
    'memory' { Add-Memory $claude (Join-Path $projects 'Juniper & Jam') 'Use npm.' }
}
Write-Host 'Done. Grace should tell you within a few seconds.'
