# Run from a Windows desktop after cargo build --release.
param(
    [string]$Binary = (Join-Path $PSScriptRoot '..\target\release\ChibiCompanion.exe'),
    [ValidateRange(3,3600)][int]$Seconds = 30
)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ("chibi-ram-" + [guid]::NewGuid())
$exe = Join-Path $root 'ChibiCompanion.exe'
$profiles = [ordered]@{
    balanced = @{}
    optimized = @{preset='optimized'; max_sprite_px=224; sprite_cache_slots=4}
    eco = @{preset='eco'; max_sprite_px=256; sprite_cache_slots=4}
    ultra_eco = @{preset='ultra_eco'; max_sprite_px=192; sprite_cache_slots=3}
}
try {
    New-Item -ItemType Directory -Path $root | Out-Null
    Copy-Item -LiteralPath $Binary -Destination $exe
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\characters') -Destination $root -Recurse
    foreach ($name in $profiles.Keys) {
        $perf = $profiles[$name]
        if ($name -in 'eco', 'ultra_eco') {
            $perf += @{active_fps=30; idle_fps=12; sleep_fps=8; particles_enabled=$false
                       animations_enabled=$false; activity_poll_ms=3000}
        }
        $config = @{active_character='mochi-cat'; size=190; auto_check_updates=$false
                    action_pace='VeryFast'; performance=$perf; language='es'}
        [IO.File]::WriteAllText((Join-Path $root 'settings.json'), ($config | ConvertTo-Json))
        $child = Start-Process -FilePath $exe -ArgumentList '--companion' -WorkingDirectory $root -PassThru
        try {
            Start-Sleep -Seconds $Seconds
            $child.Refresh()
            if ($child.HasExited) { throw "Companion exited during $name (code $($child.ExitCode))" }
            [pscustomobject]@{
                Profile = $name
                Seconds = $Seconds
                WorkingSetMiB = [Math]::Round($child.WorkingSet64 / 1MB, 2)
                PrivateBytesMiB = [Math]::Round($child.PrivateMemorySize64 / 1MB, 2)
                PeakWorkingSetMiB = [Math]::Round($child.PeakWorkingSet64 / 1MB, 2)
            }
        } finally {
            if (-not $child.HasExited) {
                if (-not $child.CloseMainWindow() -or -not $child.WaitForExit(5000)) {
                    $child.Kill()
                    $child.WaitForExit()
                }
            }
            $child.Dispose()
        }
    }
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
