# Verifies that neither the repository nor bundled outputs contain forbidden kernel drivers.
# Enforces Caliber's Zero-Kernel-Driver invariant (ADR-0001).
param(
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
)

$ErrorActionPreference = "Stop"

$forbiddenPatterns = @(
    "WinRing0*.sys",
    "WinRing0*.dll",
    "PawnIO*.sys",
    "PawnIO*.exe",
    "inpoutx64*.dll",
    "inpout32*.dll",
    "RTCore64*.sys",
    "DBUtil_*.sys"
)

$searchRoots = @(
    [System.IO.Path]::Combine($Root, "src-tauri", "vendor"),
    [System.IO.Path]::Combine($Root, "src-tauri", "binaries"),
    [System.IO.Path]::Combine($Root, "src-tauri", "target", "release", "bundle"),
    [System.IO.Path]::Combine($Root, "src-tauri", "target", "debug", "bundle")
)

$violations = @()

foreach ($dir in $searchRoots) {
    if (-not (Test-Path $dir)) {
        continue
    }

    foreach ($pattern in $forbiddenPatterns) {
        $matches = Get-ChildItem -Path $dir -Recurse -File -Filter $pattern -ErrorAction SilentlyContinue
        foreach ($m in $matches) {
            $violations += $m.FullName
        }
    }
}

if ($violations.Count -gt 0) {
    Write-Error "Forbidden kernel-driver artifacts detected:`n$($violations -join "`n")"
    exit 1
}

Write-Output "Safe bundle check passed: zero forbidden kernel drivers found."
exit 0
