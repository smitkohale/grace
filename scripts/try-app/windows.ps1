# Tries Grace's Windows installer the way a person uses it, on a computer that's
# thrown away afterwards.
#
#   scripts/try-app/windows.ps1 NEW-setup.exe
#
# First the public Grace, with a made-up person's projects and chats
# (made-up.mjs). Then the new installer over it, while she waits in the tray,
# with what it offers on every page: is everything still there, does she start,
# stay, refuse what the rules say, and tell when her window can't open? Then
# she's uninstalled the way Windows' settings do it. Each page that comes up is
# shown here.
param([Parameter(Mandatory)] [string] $New)
$ErrorActionPreference = 'Stop'

if (-not $env:GITHUB_ACTIONS -and $env:GRACE_THROWAWAY -ne 'yes') {
    Write-Host 'This installs and removes programs. Only on a computer you throw away: set GRACE_THROWAWAY=yes.'
    exit 2
}
$New = (Resolve-Path $New).Path
$installed = "$env:LOCALAPPDATA\Grace"
$app = "$installed\grace-app.exe"
$cli = "$installed\grace.exe"
$graceHome = "$HOME\.grace"
$uninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Grace'
$wrong = 0
$closing = $null

Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public class Window {
    public IntPtr Handle;
    public uint Process;
    public int Id;
    public string Class, Text, Mark = "";
    public bool Enabled;

    delegate bool Each(IntPtr window, IntPtr more);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr more);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Each each, IntPtr more);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr window);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr window);
    [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr window, int what);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern int GetClassName(IntPtr window, StringBuilder name, int size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr w, StringBuilder l, uint how, uint wait, out IntPtr answer);

    static Window Read(IntPtr handle) {
        var window = new Window { Handle = handle, Id = GetDlgCtrlID(handle), Enabled = IsWindowEnabled(handle) };
        GetWindowThreadProcessId(handle, out window.Process);
        var text = new StringBuilder(1024);
        GetClassName(handle, text, text.Capacity);
        window.Class = text.ToString();
        IntPtr answer;
        text.Clear();
        SendMessageTimeout(handle, 0x0D, (IntPtr)text.Capacity, text, 2, 1000, out answer);
        window.Text = text.ToString();
        // A box or a round button that can be ticked.
        int kind = window.Class == "Button" ? GetWindowLong(handle, -16) & 0xF : 0;
        if (kind == 2 || kind == 3 || kind == 4 || kind == 9) {
            SendMessageTimeout(handle, 0xF0, IntPtr.Zero, null, 2, 1000, out answer);
            window.Mark = answer == (IntPtr)1 ? "[x] " : "[ ] ";
        }
        return window;
    }
    static bool Keep(List<Window> found, IntPtr handle) {
        if (IsWindowVisible(handle)) found.Add(Read(handle));
        return true;
    }
    /// Every window that can be seen.
    public static List<Window> All() {
        var found = new List<Window>();
        EnumWindows((handle, more) => Keep(found, handle), IntPtr.Zero);
        return found;
    }
    /// What can be seen in this one.
    public List<Window> Inside() {
        var found = new List<Window>();
        EnumChildWindows(Handle, (handle, more) => Keep(found, handle), IntPtr.Zero);
        return found;
    }
    public void Press(int button) { PostMessage(Handle, 0x111, (IntPtr)button, IntPtr.Zero); }
    public void Close() { PostMessage(Handle, 0x10, IntPtr.Zero, IntPtr.Zero); }
}
'@

function Say($what) { Write-Host "`n== $what" }
function Check($what, $ok, $more = '') {
    if ($ok) { Write-Host "ok    $what"; return }
    Write-Host "WRONG $what $more"
    $script:wrong++
}
function Soon([int] $seconds, [scriptblock] $so) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $so)) {
        if ((Get-Date) -gt $until) { return $false }
        Start-Sleep -Milliseconds 300
    }
    $true
}
function MadeUp {
    node "$PSScriptRoot\made-up.mjs" @args
    if ($LASTEXITCODE) { $script:wrong++ }
}
function Graces { @(Get-Process grace-app -ErrorAction Ignore) }
function GracesWindow { [Window]::All() | Where-Object { $_.Text -eq 'Grace' -and $_.Process -in (Graces).Id } }
# The window's page writes light or dark here, once it runs.
function ForgetPage { New-Item -Force $graceHome -ItemType Directory | Out-Null; Set-Content "$graceHome\window-theme" 'unknown' }
function PageRan { (Get-Content "$graceHome\window-theme" -ErrorAction Ignore) -in 'light', 'dark' }
function CheckStarted {
    Check 'she starts, with a window called Grace' (Soon 60 { GracesWindow })
    Check 'the page in it runs' (Soon 30 { PageRan })
}

# Setup programs, the uninstaller, and the copy of it that Windows' settings end
# up with: it copies itself to the temporary folder, to delete the original.
function Setups {
    @(Get-Process | Where-Object { $_.Path -in $New, "$installed\uninstall.exe" -or $_.Path -like '*\~nsu*' })
}
# Goes through them as a person does who takes what each page offers, until all
# of them have ended. Shows each page, and returns them.
function TakeWhatItOffers([int] $seconds = 180) {
    $until = (Get-Date).AddSeconds($seconds)
    $pages = @()
    $seen = ''
    $pressed = ''
    while ($running = Setups) {
        if ((Get-Date) -gt $until) { throw "Still there after $seconds seconds: $($running.ProcessName), at $seen" }
        $dialogs = [Window]::All() | Where-Object { $_.Class -eq '#32770' -and $_.Enabled -and $_.Process -in $running.Id }
        foreach ($dialog in $dialogs) {
            $inside = $dialog.Inside()
            # 1 is Next, Install, OK and Close alike. A message with one button has 2.
            $button = @($inside | Where-Object { $_.Class -eq 'Button' -and $_.Id -in 1, 2 } | Sort-Object Id)[0]
            if (-not $button.Enabled) { continue }
            $words = $inside | Where-Object Text | ForEach-Object { $_.Mark + ($_.Text -replace '\s+', ' ') }
            $page = "$($dialog.Text): $($words -join ' | ')"
            # Only once a page stands still, and once for each.
            if ($page -ne $seen) { $seen = $page; continue }
            if ($page -eq $pressed) { continue }
            Write-Host "      $page  ->  $($button.Text -replace '&')"
            $pages += $page
            $pressed = $page
            $dialog.Press($button.Id)
            if ($page -match 'Grace is running') {
                $asked = Get-Date
                $null = Soon 60 { -not (Graces) }
                $script:closing = [int]((Get-Date) - $asked).TotalSeconds
                Write-Host "      She ended after $closing seconds."
            }
        }
        Start-Sleep -Milliseconds 300
    }
    $pages
}

Say 'The public Grace, in use'
$old = node "$PSScriptRoot\released.mjs" get $env:TEMP
Start-Process $old -ArgumentList '/S' -Wait
Check "installed: $(& $cli --version)" (Test-Path $app)
$startMenu = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Grace.lnk"
MadeUp make $cli
ForgetPage
Start-Process $startMenu
CheckStarted
MadeUp refuses
MadeUp remember $cli
(GracesWindow).Close()
Check 'closing her window leaves her in the tray' ((Soon 10 { -not (GracesWindow) }) -and (Graces).Count -eq 1)

Say 'The new one over it'
ForgetPage
Start-Process $New
$null = Soon 20 { Setups }
$pages = TakeWhatItOffers
Check 'it offers to uninstall the old one first' ($pages -match '\[x\] Uninstall before installing')
Check 'it offers to close her' ($pages -match 'Grace is running')
CheckStarted
Start-Sleep 10
Check 'she stays running' ((Graces).Count -eq 1)
Check 'and keeps her window' (GracesWindow)
$second = Start-Process $app -PassThru
$null = $second.Handle
$ended = $second.WaitForExit(20000)
Check "a second start ends by itself (exit $($second.ExitCode))" ($ended -and $second.ExitCode -eq 0)
Check 'and leaves one Grace, with her window' ((Graces).Count -eq 1 -and (GracesWindow))
$version = (Get-Item $New).VersionInfo.ProductVersion
Check "her command line works: $(& $cli --version)" ((& $cli --version) -eq "grace $version")
Check "Windows' settings show version $version" ((Get-ItemProperty "HKCU:\$uninstallKey").DisplayVersion -eq $version)
Check 'she is in the Start menu' (Test-Path $startMenu)
Check 'her hooks run the new one too' (Soon 20 { (Get-FileHash $cli).Hash -eq (Get-FileHash "$graceHome\bin\grace.exe").Hash })
MadeUp same $cli
MadeUp refuses

Say "When her window can't open"
function Told { @(Get-Content $said -ErrorAction Ignore | Where-Object { $_ -match "^Grace notified: Grace couldn't open her window" }).Count }
$said = "$env:TEMP\grace-said.txt"
Graces | Stop-Process -Force
$null = Soon 10 { -not (Graces) }
# As on a computer without WebView2, which shows it.
$env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = "$env:TEMP\no-webview2"
Start-Process $app -RedirectStandardError $said
$env:WEBVIEW2_BROWSER_EXECUTABLE_FOLDER = $null
Check 'she says so' (Soon 20 { (Told) -eq 1 })
Start-Process $startMenu
Check "and says it again when she's opened again" (Soon 20 { (Told) -eq 2 })
Get-Content $said | ForEach-Object { Write-Host "      $_" }
# Only Windows' own PowerShell can ask which notifications there are.
$shown = powershell.exe -NoProfile -Command @'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('app.grace.desktop') | ForEach-Object { $_.Content.InnerText }
'@
$shown | ForEach-Object { Write-Host "      $_" }
Check 'and what to do' ("$shown" -match 'Install Grace again')
Graces | Stop-Process -Force
$null = Soon 10 { -not (Graces) }
ForgetPage
Start-Process $startMenu
CheckStarted

Say "Uninstalling her, as Windows' settings do"
MadeUp more $cli
MadeUp refuses
(GracesWindow).Close()
$null = Soon 10 { -not (GracesWindow) }
$uninstall = (Get-ItemProperty "HKCU:\$uninstallKey").UninstallString
Write-Host "      $uninstall"
Start-Process ($uninstall -replace '"')
$null = Soon 20 { Setups }
$pages = TakeWhatItOffers
Check 'it offers to close her' ($pages -match 'Grace is running')
# Windows stops a program by force after 30 seconds.
Check 'she ends when Windows asks her to' ($closing -lt 15)
$left = @(Get-Process | Where-Object { $_.ProcessName -like 'grace*' })
Check 'nothing of her still runs' (-not $left) "$($left.ProcessName)"
Check 'her program is gone' (-not (Test-Path $installed)) "$(Get-ChildItem $installed -ErrorAction Ignore)"
$places = 'StartMenu', 'CommonStartMenu', 'Startup', 'CommonStartup', 'Desktop', 'CommonDesktopDirectory'
$links = $places | ForEach-Object { [Environment]::GetFolderPath($_) } | Where-Object { $_ } |
    ForEach-Object { Get-ChildItem $_ -Recurse -Filter '*grace*' -ErrorAction Ignore }
Check 'nothing of her is in the Start menu, on the desktop or in autostart' (-not $links) "$($links.FullName)"
$run = 'HKCU:', 'HKLM:' | ForEach-Object { Get-ItemProperty "$_\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction Ignore }
Check 'nor among the programs that start with Windows' (-not ("$run" -match 'grace')) "$run"
Check "nor in Windows' list of apps" (-not (Test-Path "HKCU:\$uninstallKey"))
MadeUp gone
Write-Host 'Left behind:'
foreach ($path in $graceHome, "$env:LOCALAPPDATA\app.grace.desktop", "$env:APPDATA\app.grace.desktop", 'HKCU:\Software\grace') {
    if (Test-Path $path) { Write-Host "      $path" }
}
if ($wrong) { Write-Host "`n$wrong wrong"; exit 1 }
