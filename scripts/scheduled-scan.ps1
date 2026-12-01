# Scheduled scan for the G-RaveON website, run on a home PC by Windows Task Scheduler (06:00 and 18:00).
#
# Why: urbanbug.net and onlyclubbing.com refuse GitHub's cloud servers, so the website's own CI scan
# can't refresh them. This scans every source from a home connection and pushes the feed; the push
# redeploys the website. It works in its own clone (%LOCALAPPDATA%\G-RaveON\repo), never in your
# working copy, and only ever commits ui/public/events.json.
#
# Install / remove the schedule:   scripts\scheduled-scan.ps1 -Install   |   -Uninstall
# Log:                             %LOCALAPPDATA%\G-RaveON\scan.log
param([switch]$Install, [switch]$Uninstall)

$TaskName = 'G-RaveON scan'
$Base = Join-Path $env:LOCALAPPDATA 'G-RaveON'
$Repo = Join-Path $Base 'repo'
$Log = Join-Path $Base 'scan.log'
$RepoUrl = 'https://github.com/DakaGoa/G-RaveON.git'
$LiveFeed = 'https://dakagoa.github.io/G-RaveON/events.json'

New-Item -ItemType Directory -Force $Base | Out-Null

function Write-Log([string]$Message) {
    "$(Get-Date -Format s)  $Message" | Add-Content -Encoding utf8 $Log
    # Keep the log short.
    $lines = Get-Content $Log
    if ($lines.Count -gt 500) { $lines | Select-Object -Last 300 | Set-Content -Encoding utf8 $Log }
}

if ($Uninstall) {
    Unregister-ScheduledTask -TaskName $TaskName -Confirm:$false
    "Removed scheduled task '$TaskName'. The clone in $Base is left in place; delete that folder to free its disk space."
    return
}

if ($Install) {
    $script = Join-Path $Repo 'scripts\scheduled-scan.ps1'
    if (-not (Test-Path $script)) { throw "Run this script once without -Install first, so it creates $Repo." }
    # conhost --headless keeps a console window from flashing up twice a day.
    $action = New-ScheduledTaskAction -Execute 'conhost.exe' `
        -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$script`""
    $triggers = @((New-ScheduledTaskTrigger -Daily -At 06:00), (New-ScheduledTaskTrigger -Daily -At 18:00))
    $settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
        -ExecutionTimeLimit (New-TimeSpan -Hours 1) -MultipleInstances IgnoreNew
    Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger $triggers -Settings $settings -Force `
        -Description 'Scans all G-RaveON event sources from this PC and pushes the feed, which redeploys the website.' | Out-Null
    "Scheduled task '$TaskName' runs daily at 06:00 and 18:00 (or at the next logon if the PC was off)."
    return
}

# --- The scan itself ---
try {
    if (-not (Test-Path (Join-Path $Repo '.git'))) {
        git clone --quiet $RepoUrl $Repo
        if ($LASTEXITCODE -ne 0) { throw 'git clone failed' }
    }
    Set-Location $Repo
    # This clone belongs to the scanner alone, so it simply follows GitHub.
    git fetch --quiet origin main
    if ($LASTEXITCODE -ne 0) { throw 'git fetch failed' }
    git reset --quiet --hard origin/main

    $live = Join-Path $Base 'live.json'
    try { Invoke-WebRequest $LiveFeed -OutFile $live -UseBasicParsing -TimeoutSec 60 }
    catch { Write-Log "live feed unavailable: $($_.Exception.Message)" }

    $env:CARGO_TARGET_DIR = Join-Path $Base 'target'
    $output = cmd /c "cargo run --quiet --release -p rave-core --features scan --bin scan -- ui/public/events.json `"$live`" 2>&1"
    $code = $LASTEXITCODE
    $output | Where-Object { $_ -match 'events|failed' } | ForEach-Object { Write-Log $_ }
    if ($code -ne 0) { throw "scanner exited with $code" }

    git add ui/public/events.json
    git diff --cached --quiet
    if ($LASTEXITCODE -eq 0) { Write-Log 'no changes'; return }
    $summary = ($output | Where-Object { $_ -match '^\d+ events' } | Select-Object -Last 1) -replace ' ->.*', ''
    git commit --quiet -m "Scheduled scan: $summary" -- ui/public/events.json
    $pushed = cmd /c "git push --quiet origin HEAD:main 2>&1"
    if ($LASTEXITCODE -ne 0) {
        # Someone pushed meanwhile: replay the feed commit on top and try once more.
        cmd /c "git pull --quiet --rebase origin main 2>&1" | Out-Null
        $pushed = cmd /c "git push --quiet origin HEAD:main 2>&1"
        if ($LASTEXITCODE -ne 0) { throw "git push failed: $($pushed -join ' ')" }
    }
    Write-Log "pushed: $summary"
}
catch {
    Write-Log "ERROR: $($_.Exception.Message)"
    exit 1
}
