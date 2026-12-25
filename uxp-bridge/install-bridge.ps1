$ErrorActionPreference = 'Stop'
$Src = $PSScriptRoot
$ManifestPath = Join-Path $Src 'manifest.json'
if (-not (Test-Path -LiteralPath $ManifestPath)) { throw "未找到 manifest.json: $ManifestPath" }
$Manifest = Get-Content -LiteralPath $ManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$Id = $Manifest.id
$Version = $Manifest.version
$Name = $Manifest.name
$Folder = "${Id}_${Version}"

# 确保 uxp-bridge 根目录有原创新图标
$IconSrc = Join-Path (Split-Path -Parent $Src) 'src-tauri\icons\icon.png'
$IconDst = Join-Path $Src 'icon.png'
if ((Test-Path -LiteralPath $IconSrc) -and -not (Test-Path -LiteralPath $IconDst)) {
  Copy-Item -LiteralPath $IconSrc -Destination $IconDst -Force
}

$targets = @(
  (Join-Path $env:APPDATA "Adobe\UXP\Plugins\External\$Folder")
)
$portableRoot = 'D:\Software\Photoshop\App\Roaming\Adobe\UXP\Plugins\External'
if (Test-Path -LiteralPath $portableRoot) {
  $targets += (Join-Path $portableRoot $Folder)
}

foreach ($dir in $targets) {
  $parent = Split-Path -Parent $dir
  if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
  New-Item -ItemType Directory -Force -Path $parent | Out-Null
  New-Item -ItemType Directory -Force -Path $dir | Out-Null
  foreach ($f in @('manifest.json', 'index.html', 'style.css', 'bridge.js', 'icon.png')) {
    $fp = Join-Path $Src $f
    if (Test-Path -LiteralPath $fp) {
      Copy-Item -LiteralPath $fp -Destination (Join-Path $dir $f) -Force
    }
  }
  $iconsSrc = Join-Path $Src 'icons'
  if (Test-Path -LiteralPath $iconsSrc) {
    Copy-Item -LiteralPath $iconsSrc -Destination (Join-Path $dir 'icons') -Recurse -Force
  }
  Write-Output "installed bridge: $dir"
}

$utf8NoBom = New-Object System.Text.UTF8Encoding $false
$psjTargets = @(
  (Join-Path $env:APPDATA 'Adobe\UXP\PluginsInfo\v1\PS.json')
)
$dPsj = 'D:\Software\Photoshop\App\Roaming\Adobe\UXP\PluginsInfo\v1\PS.json'
if (Test-Path -LiteralPath (Split-Path -Parent $dPsj)) {
  $psjTargets += $dPsj
}

foreach ($psj in $psjTargets) {
  if (Test-Path -LiteralPath $psj) {
    Copy-Item -LiteralPath $psj -Destination "$psj.bak-$(Get-Date -Format 'yyyyMMdd-HHmmss')" -Force
    $raw = [System.IO.File]::ReadAllText($psj, [System.Text.Encoding]::UTF8)
    $data = $raw | ConvertFrom-Json
  } else {
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $psj) | Out-Null
    $data = [pscustomobject]@{ plugins = @() }
  }
  if (-not $data.plugins) { $data.plugins = @() }
  $entry = $data.plugins | Where-Object { $_.pluginId -eq $Id } | Select-Object -First 1
  if (-not $entry) {
    $entry = [pscustomobject]@{
      hostMinVersion = '26.0.0'
      name = $Name
      path = ''
      pluginId = $Id
      status = 'enabled'
      type = 'uxp'
      versionString = $Version
    }
    $data.plugins = @($data.plugins) + $entry
  }
  $entry.name = $Name
  $entry.path = '$localPlugins\External\' + $Folder
  $entry.versionString = $Version
  $entry.status = 'enabled'
  $json = $data | ConvertTo-Json -Depth 10
  [System.IO.File]::WriteAllText($psj, $json + "`n", $utf8NoBom)
  Write-Output "PS.json updated (UTF-8 no BOM): $psj"
}
