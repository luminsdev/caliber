# Verifies that neither the repository nor bundled outputs contain forbidden kernel drivers
# and that vendored Intel PresentMon matches its recorded SHA-256 in THIRD_PARTY_NOTICES.md.
# Enforces Caliber's Zero-Kernel-Driver invariant (ADR-0001).
param(
    [string]$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
)

$ErrorActionPreference = "Stop"

$forbiddenPatterns = @(
    "*.sys",
    "WinRing0*.dll",
    "PawnIO*.exe",
    "inpoutx64*.dll",
    "inpout32*.dll"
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
            if ($violations -notcontains $m.FullName) {
                $violations += $m.FullName
            }
        }
    }
}

if ($violations.Count -gt 0) {
    Write-Error "Forbidden kernel-driver artifacts detected:`n$($violations -join "`n")"
    exit 1
}

$noticesPath = [System.IO.Path]::Combine($Root, "THIRD_PARTY_NOTICES.md")
if (-not (Test-Path $noticesPath -PathType Leaf)) {
    Write-Error "Missing THIRD_PARTY_NOTICES.md at $noticesPath"
    exit 1
}

$noticesText = Get-Content -Path $noticesPath -Raw
$shaMatch = [regex]::Match($noticesText, '\*\*SHA-256:\*\*\s*`([0-9A-Fa-f]{64})`')
if (-not $shaMatch.Success) {
    Write-Error "Could not locate PresentMon SHA-256 checksum in $noticesPath"
    exit 1
}
$expectedHash = $shaMatch.Groups[1].Value.ToUpperInvariant()

$presentMonPath = [System.IO.Path]::Combine($Root, "src-tauri", "vendor", "presentmon", "PresentMon-2.4.1-x64.exe")
if (-not (Test-Path $presentMonPath -PathType Leaf)) {
    Write-Error "Missing vendored PresentMon binary at $presentMonPath"
    exit 1
}

$actualHash = (Get-FileHash -Algorithm SHA256 -Path $presentMonPath).Hash.ToUpperInvariant()
if ($actualHash -ne $expectedHash) {
    Write-Error "PresentMon SHA-256 mismatch for ${presentMonPath}: expected $expectedHash, got $actualHash"
    exit 1
}

$bundleRoots = @(
    [System.IO.Path]::Combine($Root, "src-tauri", "target", "release", "bundle"),
    [System.IO.Path]::Combine($Root, "src-tauri", "target", "debug", "bundle")
)
foreach ($bundleDir in $bundleRoots) {
    if (-not (Test-Path $bundleDir)) {
        continue
    }
    $bundledPresentMons = Get-ChildItem -Path $bundleDir -Recurse -File -Filter "PresentMon*.exe" -ErrorAction SilentlyContinue
    foreach ($bundled in $bundledPresentMons) {
        $bundledHash = (Get-FileHash -Algorithm SHA256 -Path $bundled.FullName).Hash.ToUpperInvariant()
        if ($bundledHash -ne $expectedHash) {
            Write-Error "Bundled PresentMon SHA-256 mismatch for $($bundled.FullName): expected $expectedHash, got $bundledHash"
            exit 1
        }
    }
}

Write-Output "Safe bundle check passed: zero kernel drivers found and PresentMon SHA-256 verified ($expectedHash)."
exit 0
