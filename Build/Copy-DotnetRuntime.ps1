<#
.SYNOPSIS
  Copie le runtime .NET (Microsoft.NETCore.App + Microsoft.AspNetCore.App) dans Server\dotnet pour que les
  serveurs NexusForever fonctionnent sans .NET installé dans Windows.
.DESCRIPTION
  Le launcher StarHome définit DOTNET_ROOT=Server\dotnet quand Server\dotnet\dotnet.exe existe ; sinon les
  exécutables utilisent l'installation de Windows. Version par défaut : celle du runtime ciblé par la publication
  (lue dans Server\bin\WorldServer\NexusForever.WorldServer.runtimeconfig.json).
.PARAMETER Source
  Dossier d'une installation .NET (défaut : celui de dotnet.exe trouvé dans le PATH).
#>
param([string]$Source = "")

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Dest = Join-Path $Root "Server\dotnet"

if (-not $Source) {
    $cmd = Get-Command dotnet -ErrorAction SilentlyContinue
    if (-not $cmd) { throw "dotnet.exe introuvable : installer le runtime .NET ou passer -Source <dossier>." }
    $Source = Split-Path -Parent $cmd.Source
}
$rc = Join-Path $Root "Server\bin\WorldServer\NexusForever.WorldServer.runtimeconfig.json"
if (-not (Test-Path $rc)) { throw "Serveurs non publiés : lancer d'abord Build\Build-Server.ps1." }
$cfg = Get-Content $rc -Raw | ConvertFrom-Json
$frameworks = @($cfg.runtimeOptions.frameworks) + @($cfg.runtimeOptions.framework) | Where-Object { $_ }
$wanted = @{}
foreach ($f in $frameworks) { $wanted[$f.name] = $f.version }
if (-not $wanted.ContainsKey("Microsoft.NETCore.App")) { $wanted["Microsoft.NETCore.App"] = $wanted["Microsoft.AspNetCore.App"] }

# Version la plus récente installée de même majeure que celle demandée (règle de « roll forward » par défaut).
function Find-Framework([string]$name, [string]$version) {
    $major = $version.Split('.')[0]
    $dirs = Get-ChildItem (Join-Path $Source "shared\$name") -Directory -ErrorAction SilentlyContinue |
        Where-Object { $_.Name.Split('.')[0] -eq $major -and $_.Name -notmatch '-' } |
        Sort-Object { [version]$_.Name } -Descending
    if (-not $dirs) { throw "$name $major.x absent de $Source" }
    return $dirs[0]
}

$copies = @()
foreach ($name in @("Microsoft.NETCore.App", "Microsoft.AspNetCore.App")) {
    $d = Find-Framework $name $wanted[$name]
    $copies += [pscustomobject]@{ Name = $name; Version = $d.Name; From = $d.FullName; To = Join-Path $Dest "shared\$name\$($d.Name)" }
}
$fxr = Get-ChildItem (Join-Path $Source "host\fxr") -Directory | Where-Object { $_.Name -notmatch '-' } | Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1

if (Test-Path $Dest) { Remove-Item $Dest -Recurse -Force }
New-Item -ItemType Directory -Force $Dest | Out-Null
Copy-Item (Join-Path $Source "dotnet.exe") $Dest
foreach ($f in @("LICENSE.txt", "ThirdPartyNotices.txt")) { if (Test-Path (Join-Path $Source $f)) { Copy-Item (Join-Path $Source $f) $Dest } }
New-Item -ItemType Directory -Force (Join-Path $Dest "host\fxr") | Out-Null
Copy-Item $fxr.FullName (Join-Path $Dest "host\fxr") -Recurse
foreach ($c in $copies) {
    New-Item -ItemType Directory -Force (Split-Path -Parent $c.To) | Out-Null
    Copy-Item $c.From $c.To -Recurse
    Write-Host ("{0} {1}" -f $c.Name, $c.Version)
}
Write-Host ("hostfxr {0}" -f $fxr.Name)
$size = (Get-ChildItem $Dest -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
Write-Host ("Runtime copié dans {0} ({1:N0} Mo)" -f $Dest, $size)