<#
.SYNOPSIS
  Récupère les sources NexusForever et la base monde aux commits figés de Build\manifest.json.
.DESCRIPTION
  Clone ce qui manque ; pour un dossier déjà présent, vérifie seulement le commit (avec -Update : fetch puis
  checkout du commit du manifeste, refusé si le dossier contient des modifications autres que les correctifs
  StarHome, qui sont réappliqués par Build-Server.ps1).
#>
param([switch]$Update)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$manifest = Get-Content (Join-Path $PSScriptRoot 'manifest.json') -Raw -Encoding UTF8 | ConvertFrom-Json

foreach ($name in @('nexusforever', 'worlddb')) {
    $c = $manifest.$name
    $dir = Join-Path $Root ($c.path -replace '/', '\')
    if (-not (Test-Path (Join-Path $dir '.git'))) {
        Write-Host "clonage de $($c.url) dans $dir"
        New-Item -ItemType Directory -Force (Split-Path -Parent $dir) | Out-Null
        git clone --branch $c.branch $c.url $dir
        if ($LASTEXITCODE -ne 0) { throw "échec du clonage de $name" }
        git -C $dir -c advice.detachedHead=false checkout $c.commit
        if ($LASTEXITCODE -ne 0) { throw "commit $($c.commit) introuvable dans $name" }
        continue
    }
    $head = (git -C $dir rev-parse HEAD).Trim()
    if ($head -eq $c.commit) { Write-Host "$name : au commit du manifeste ($($c.commit.Substring(0, 8)))"; continue }
    if (-not $Update) {
        Write-Warning "$name est au commit $($head.Substring(0, 8)), le manifeste demande $($c.commit.Substring(0, 8)) : relancer avec -Update"
        continue
    }
    if ($name -eq 'nexusforever') {
        # retire les correctifs StarHome avant de changer de commit (Build-Server.ps1 les réapplique)
        foreach ($patch in Get-ChildItem (Join-Path $PSScriptRoot 'nexusforever-patches') -Filter *.patch | Sort-Object Name -Descending) {
            cmd /c "git -C `"$dir`" apply --check --reverse `"$($patch.FullName)`" >nul 2>&1"
            if ($LASTEXITCODE -eq 0) { git -C $dir apply --reverse $patch.FullName }
        }
    }
    if (git -C $dir status --porcelain) { throw "$name contient des modifications locales : les enregistrer ou les annuler avant -Update" }
    git -C $dir fetch origin
    git -C $dir -c advice.detachedHead=false checkout $c.commit
    if ($LASTEXITCODE -ne 0) { throw "commit $($c.commit) introuvable dans $name" }
    Write-Host "$name : passé au commit $($c.commit.Substring(0, 8))"
}