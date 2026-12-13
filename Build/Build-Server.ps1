<#
.SYNOPSIS
  Compile et publie les serveurs NexusForever dans Server\bin\<Service> (StarHome).
.DESCRIPTION
  Sources : nexusforever\NexusForever (branche game_rework, commit figé dans Build\manifest.json, récupéré par
  Build\Get-Sources.ps1),
  correctifs Build\nexusforever-patches\*.patch appliqués avant la compilation (une seule fois).
  Publication « dépendante du framework » : le runtime .NET 11 est fourni par Server\dotnet
  (Build\Copy-DotnetRuntime.ps1) ou, à défaut, par l'installation de Windows.
#>
param(
    [string]$Configuration = 'Release',
    [switch]$SkipPatches
)

$ErrorActionPreference = 'Stop'
$Root    = Split-Path -Parent $PSScriptRoot
$Repo    = Join-Path $Root 'nexusforever\NexusForever'
$Source  = Join-Path $Repo 'Source'
$BinRoot = Join-Path $Root 'Server\bin'
$Patches = Join-Path $PSScriptRoot 'nexusforever-patches'

if (-not (Test-Path (Join-Path $Source 'NexusForever.slnx'))) { throw "Sources NexusForever introuvables : $Source" }

# --- correctifs ---------------------------------------------------------------
if (-not $SkipPatches -and (Test-Path $Patches)) {
    foreach ($patch in Get-ChildItem $Patches -Filter *.patch | Sort-Object Name) {
        cmd /c "git -C `"$Repo`" apply --check --reverse `"$($patch.FullName)`" >nul 2>&1"
        if ($LASTEXITCODE -eq 0) { Write-Host "correctif déjà appliqué : $($patch.Name)"; continue }
        git -C $Repo apply --whitespace=nowarn $patch.FullName
        if ($LASTEXITCODE -ne 0) { throw "échec du correctif $($patch.Name)" }
        Write-Host "correctif appliqué : $($patch.Name)"
    }
}

# --- services -----------------------------------------------------------------
$services = [ordered]@{
    'DatabaseMigrations' = 'NexusForever.Aspire.Database.Migrations'
    'AuthServer'         = 'NexusForever.AuthServer'
    'StsServer'          = 'NexusForever.StsServer'
    'AccountAPI'         = 'NexusForever.API.Account'
    'CharacterAPI'       = 'NexusForever.API.Character'
    'WorldServer'        = 'NexusForever.WorldServer'
    'CharacterServer'    = 'NexusForever.Server.Character'
    'ChatServer'         = 'NexusForever.Server.ChatServer'
    'FriendshipServer'   = 'NexusForever.Server.Friendship'
    'GroupServer'        = 'NexusForever.Server.GroupServer'
}

New-Item -ItemType Directory -Force $BinRoot | Out-Null
$solutionDir = $Source + '\'

foreach ($name in $services.Keys) {
    $project = Join-Path $Source "$($services[$name])\$($services[$name]).csproj"
    $out     = Join-Path $BinRoot $name
    Write-Host "=== publication $name"
    dotnet publish $project -c $Configuration -o $out --nologo -v minimal "-p:SolutionDir=$solutionDir" -p:UseAppHost=true
    if ($LASTEXITCODE -ne 0) { throw "échec de la publication de $name" }
}

# --- extracteur des données du client (lancé par le launcher au premier démarrage) ---
$tools = Join-Path $Root 'Server\Tools\MapGenerator'
Write-Host "=== publication MapGenerator"
dotnet publish (Join-Path $Source 'NexusForever.MapGenerator\NexusForever.MapGenerator.csproj') -c $Configuration -o $tools --nologo -v minimal "-p:SolutionDir=$solutionDir" -p:UseAppHost=true
if ($LASTEXITCODE -ne 0) { throw "échec de la publication de MapGenerator" }

# --- scripts du serveur de monde (assemblages chargés depuis son dossier) -----
$world = Join-Path $BinRoot 'WorldServer'
foreach ($script in Get-ChildItem $Source -Directory -Filter 'NexusForever.Script.*') {
    $project = Join-Path $script.FullName "$($script.Name).csproj"
    Write-Host "=== scripts $($script.Name)"
    dotnet build $project -c $Configuration --nologo -v minimal "-p:SolutionDir=$solutionDir"
    if ($LASTEXITCODE -ne 0) { throw "échec de la compilation de $($script.Name)" }
}
$scriptOut = Join-Path $Source "NexusForever.WorldServer\bin\$Configuration"
Get-ChildItem $scriptOut -Recurse -Filter 'NexusForever.Script.*.dll' |
    Where-Object { $_.Name -ne 'NexusForever.Script.dll' } |
    ForEach-Object { Copy-Item $_.FullName $world -Force; Write-Host "script : $($_.Name)" }

# --- empreinte de build ---------------------------------------------------------
$commit = (git -C $Repo rev-parse HEAD).Trim()
$info = [ordered]@{
    commit        = $commit
    branch        = (git -C $Repo rev-parse --abbrev-ref HEAD).Trim()
    configuration = $Configuration
    built         = (Get-Date).ToString('s')
    sdk           = (dotnet --version).Trim()
    patches       = @(Get-ChildItem $Patches -Filter *.patch -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
}
$info | ConvertTo-Json | Set-Content -Encoding UTF8 (Join-Path $BinRoot 'build-info.json')
Write-Host "Serveurs publiés dans $BinRoot (commit $commit)."
