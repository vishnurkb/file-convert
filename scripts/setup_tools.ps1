# Downloads the conversion engines pinned in scripts/tools.lock.json into tools/,
# verifying each archive's SHA-256. Idempotent: skips engines already installed
# at the pinned version. "TOFU" hashes are recorded on first download.
$ErrorActionPreference = 'Stop'
$root  = Split-Path -Parent $PSScriptRoot
$lockPath = Join-Path $PSScriptRoot 'tools.lock.json'
$tools = Join-Path $root 'tools'
New-Item -ItemType Directory -Force $tools | Out-Null
$lock  = Get-Content $lockPath -Raw | ConvertFrom-Json
$tmp   = Join-Path $env:TEMP ('fc-tools-' + [guid]::NewGuid().ToString('N').Substring(0,8))
New-Item -ItemType Directory -Force $tmp | Out-Null
$changedLock = $false
try {
  foreach ($t in $lock) {
    $dest   = Join-Path $tools $t.name
    $marker = Join-Path $dest '.version'
    if ((Test-Path $marker) -and ((Get-Content $marker -Raw).Trim() -eq $t.version)) {
      Write-Host "[skip] $($t.name) $($t.version) already installed"; continue
    }
    $file = Join-Path $tmp ([IO.Path]::GetFileName(([uri]$t.url).AbsolutePath))
    Write-Host "[get ] $($t.name) $($t.version) <- $($t.url)"
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $t.url -OutFile $file -UseBasicParsing
    $hash = (Get-FileHash -Algorithm SHA256 $file).Hash.ToLower()
    if ($t.sha256 -eq 'TOFU') {
      Write-Host "[tofu] $($t.name) sha256 $hash recorded"; $t.sha256 = $hash; $changedLock = $true
    } elseif ($hash -ne $t.sha256.ToLower()) {
      Remove-Item $file -Force
      throw "SHA-256 mismatch for $($t.name): expected $($t.sha256), got $hash"
    }
    if (Test-Path $dest) { Remove-Item -Recurse -Force $dest }
    $x = Join-Path $tmp ($t.name + '-x'); New-Item -ItemType Directory -Force $x | Out-Null
    # Windows' built-in bsdtar extracts both .zip and .7z
    & "$env:SystemRoot\System32\tar.exe" -xf $file -C $x
    if ($LASTEXITCODE -ne 0) { throw "extract failed for $($t.name)" }
    $items = @(Get-ChildItem $x)
    $src = if ($items.Count -eq 1 -and $items[0].PSIsContainer) { $items[0].FullName } else { $x }
    Move-Item $src $dest
    Set-Content -Path $marker -Value $t.version -Encoding ascii
    foreach ($p in $t.exes.PSObject.Properties) {
      if (-not (Test-Path (Join-Path $tools $p.Value))) { throw "$($t.name): expected $($p.Value) after extract" }
    }
    Write-Host "[ ok ] $($t.name)"
  }
  if ($changedLock) {
    $json = $lock | ConvertTo-Json -Depth 5
    [IO.File]::WriteAllText($lockPath, $json, (New-Object Text.UTF8Encoding($false)))  # no BOM
  }
  Copy-Item $lockPath (Join-Path $tools 'tools.lock.json') -Force
} finally {
  Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
