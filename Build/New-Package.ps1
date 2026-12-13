<#
.SYNOPSIS
  Construit le package portable StarHome dans Build\package\StarHome-v<version>\ : launcher, serveurs NexusForever
  publiés, extracteur des données du client, runtime .NET portable, MariaDB allégée, base monde, documentation,
  licences et sources, empreintes SHA256SUMS.txt. Avec -Zip, produit aussi l'archive .zip et son empreinte.
.DESCRIPTION
  Jamais inclus : le client (WildStar\), les données qui en dérivent (Server\Data\ : cartes, tables, langues),
  UserData\ (base, identifiants, réglages), Logs\, configurations générées. Un contrôle final refuse le package si
  un fichier de ce type s'y trouve.
  Prérequis : Build\Build-Server.ps1, Build\Copy-DotnetRuntime.ps1, launcher compilé (cargo build --release).
#>
[CmdletBinding()]
param([switch]$Zip)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$cargo = Get-Content (Join-Path $root 'Launcher\Cargo.toml') -Raw -Encoding UTF8
$version = [regex]::Match($cargo, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
$name = "StarHome-v$version"
$pkgRoot = Join-Path $PSScriptRoot 'package'
$out = Join-Path $pkgRoot $name
$launcher = Join-Path $root 'Launcher\target\release\starhome-launcher.exe'
$manifest = Get-Content (Join-Path $PSScriptRoot 'manifest.json') -Raw -Encoding UTF8 | ConvertFrom-Json

function Step { param($m) Write-Host "[$(Get-Date -Format HH:mm:ss)] $m" }
function Require { param($path, $hint) if (-not (Test-Path $path)) { throw "$path absent : $hint" } }
function CopyTree { param($src, $dst, [string[]]$Exclude = @())
    New-Item -ItemType Directory -Force $dst | Out-Null
    Get-ChildItem $src -Recurse -File -Force | ForEach-Object {
        $rel = $_.FullName.Substring($src.Length + 1)
        if ($Exclude | Where-Object { $rel -like $_ }) { return }
        $to = Join-Path $dst $rel
        New-Item -ItemType Directory -Force (Split-Path $to) | Out-Null
        Copy-Item $_.FullName $to
    }
}

Require $launcher 'compiler le launcher (cargo build --release dans Launcher)'
Require (Join-Path $root 'Server\bin\build-info.json') 'lancer Build\Build-Server.ps1'
Require (Join-Path $root 'Server\Tools\MapGenerator\NexusForever.MapGenerator.exe') 'lancer Build\Build-Server.ps1'
Require (Join-Path $root 'Server\dotnet\dotnet.exe') 'lancer Build\Copy-DotnetRuntime.ps1'
Require (Join-Path $root 'Server\Database\mariadb\bin\mariadbd.exe') 'copier MariaDB 11.8 portable'
$worlddb = Join-Path $root ($manifest.worlddb.path -replace '/', '\')
Require (Join-Path $worlddb 'LICENSE') 'lancer Build\Get-Sources.ps1'

if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null

Step "Launcher"
Copy-Item $launcher (Join-Path $out 'StarHome.exe')
Copy-Item (Join-Path $PSScriptRoot 'package-files\LISEZMOI.txt') (Join-Path $out 'LISEZMOI.txt')

Step "Serveurs NexusForever (sans configurations générées ni symboles)"
# <Service>.json, AspireMigrations.json et nlog.config sont écrits par le launcher à chaque démarrage.
$generated = @('*.pdb', '*\nlog.config', '*\AspireMigrations.json') + (Get-ChildItem (Join-Path $root 'Server\bin') -Directory | ForEach-Object { "$($_.Name)\$($_.Name).json" })
CopyTree (Join-Path $root 'Server\bin') (Join-Path $out 'Server\bin') -Exclude $generated
CopyTree (Join-Path $root 'Server\Tools\MapGenerator') (Join-Path $out 'Server\Tools\MapGenerator') -Exclude @('*.pdb', 'nlog.config')

Step "Runtime .NET portable"
CopyTree (Join-Path $root 'Server\dotnet') (Join-Path $out 'Server\dotnet')

Step "MariaDB allégée (sans symboles, en-têtes ni bibliothèques de liaison)"
CopyTree (Join-Path $root 'Server\Database\mariadb') (Join-Path $out 'Server\Database\mariadb') -Exclude @('*.pdb', '*.lib', 'include\*', 'mysql-test\*', 'sql-bench\*', 'bin\mariadb-test*.exe', 'bin\mysqltest*.exe')

Step "Base monde (NexusForever.WorldDatabase)"
CopyTree $worlddb (Join-Path $out 'Server\Database\worlddb') -Exclude @('.git\*', '.git*', '.github\*')

Step "Documentation"
New-Item -ItemType Directory -Force (Join-Path $out 'Documentation') | Out-Null
Copy-Item (Join-Path $root 'Documentation\Manuel-Utilisateur.md') (Join-Path $out 'Documentation\Manuel-Utilisateur.md')

Step "Licences et sources"
$lic = Join-Path $out 'LICENCES'
New-Item -ItemType Directory -Force $lic | Out-Null
$nf = Join-Path $root ($manifest.nexusforever.path -replace '/', '\')
Copy-Item (Join-Path $nf 'LICENSE') (Join-Path $lic 'NexusForever-AGPL-3.0.txt')
Copy-Item (Join-Path $worlddb 'LICENSE') (Join-Path $lic 'NexusForever.WorldDatabase-AGPL-3.0.txt')
foreach ($f in 'COPYING', 'THIRDPARTY', 'CREDITS') { Copy-Item (Join-Path $root "Server\Database\mariadb\$f") (Join-Path $lic "MariaDB-$f.txt") }
Copy-Item (Join-Path $root 'Server\dotnet\LICENSE.txt') (Join-Path $lic 'dotnet-MIT.txt')
Copy-Item (Join-Path $root 'Server\dotnet\ThirdPartyNotices.txt') (Join-Path $lic 'dotnet-ThirdPartyNotices.txt')

$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
$metaFile = Join-Path $env:TEMP 'starhome-cargo-metadata.json'
Push-Location (Join-Path $root 'Launcher')
cmd /c "cargo metadata --format-version 1 --locked > `"$metaFile`" 2>nul"
if ($LASTEXITCODE -ne 0) { Pop-Location; throw "cargo metadata a échoué" }
Pop-Location
$meta = Get-Content $metaFile -Raw -Encoding UTF8 | ConvertFrom-Json
Remove-Item $metaFile
$crates = $meta.packages | Where-Object { $_.name -ne 'starhome-launcher' } | Sort-Object name | ForEach-Object { "| $($_.name) | $($_.version) | $($_.license) |" }
$build = Get-Content (Join-Path $root 'Server\bin\build-info.json') -Raw | ConvertFrom-Json
$mdb = $manifest.mariadb.version
$rt = (Get-ChildItem (Join-Path $root 'Server\dotnet\shared\Microsoft.NETCore.App') -Directory | Select-Object -First 1).Name
$sources = @(
    "# Sources et licences", "",
    "Package StarHome v$version généré le $(Get-Date -Format 'yyyy-MM-dd HH:mm').", "",
    "## Composants", "",
    "| Composant | Version / commit | Source | Licence |", "|---|---|---|---|",
    "| NexusForever (Server\bin, Server\Tools\MapGenerator) | branche $($build.branch), commit $($build.commit) | $($manifest.nexusforever.url -replace '\.git$','') | AGPL-3.0 (LICENCES\NexusForever-AGPL-3.0.txt) |",
    "| NexusForever.WorldDatabase (Server\Database\worlddb) | commit $($manifest.worlddb.commit) | $($manifest.worlddb.url -replace '\.git$','') | AGPL-3.0 (LICENCES\NexusForever.WorldDatabase-AGPL-3.0.txt) |",
    "| MariaDB Server (Server\Database\mariadb) | $mdb | https://mariadb.org/download/ (sources : https://github.com/MariaDB/server/tree/mariadb-$mdb) | GPL-2.0 (LICENCES\MariaDB-COPYING.txt, MariaDB-THIRDPARTY.txt) |",
    "| Runtime .NET et ASP.NET Core (Server\dotnet) | $rt | https://dotnet.microsoft.com, https://github.com/dotnet/runtime | MIT (LICENCES\dotnet-MIT.txt, dotnet-ThirdPartyNotices.txt) |",
    "| StarHome (launcher, scripts, correctifs, documentation) | v$version | Sources\ dans ce package, https://github.com/BlaMacfly/StarHome | voir le dépôt |", "",
    "## Modifications apportées à NexusForever", "",
    "Les serveurs de ``Server\bin`` et l'extracteur de ``Server\Tools\MapGenerator`` sont compilés par StarHome depuis le commit indiqué, auquel s'ajoutent les correctifs suivants (AGPL-3.0, comme NexusForever ; texte complet dans ``Sources\Build\nexusforever-patches``) :", "")
foreach ($p in $build.patches) { $sources += "- ``$p``" }
$sources += @("",
    "Source correspondante complète : le dépôt NexusForever au commit indiqué plus ces correctifs, appliqués et compilés par ``Sources\Build\Get-Sources.ps1`` puis ``Sources\Build\Build-Server.ps1``. Sur demande, l'éditeur de ce package en fournit une copie.", "",
    "## Données du jeu", "",
    "Le client WildStar et les données qui en dérivent (cartes ``.nfmap``, tables ``.tbl``, fichiers de langue ``.bin``) ne sont pas inclus : le launcher les extrait du client de l'utilisateur, sur son PC, au premier démarrage.", "",
    "## Bibliothèques Rust du launcher (licences déclarées par leurs auteurs)", "",
    "| Crate | Version | Licence |", "|---|---|---|") + $crates
[IO.File]::WriteAllText((Join-Path $lic 'SOURCES.md'), ($sources -join "`r`n"), (New-Object Text.UTF8Encoding $false))

$src = Join-Path $out 'Sources'
CopyTree (Join-Path $root 'Launcher\src') (Join-Path $src 'Launcher\src')
CopyTree (Join-Path $root 'Launcher\assets') (Join-Path $src 'Launcher\assets')
CopyTree (Join-Path $root 'Launcher\.cargo') (Join-Path $src 'Launcher\.cargo')
foreach ($f in 'Cargo.toml', 'Cargo.lock', 'README.md', 'build.rs') { Copy-Item (Join-Path $root "Launcher\$f") (Join-Path $src "Launcher\$f") }
CopyTree $PSScriptRoot (Join-Path $src 'Build') -Exclude @('package\*', '*.log')
Copy-Item (Join-Path $root 'README.md') (Join-Path $src 'README.md')

Step "Contrôle : aucune donnée du client ni donnée personnelle"
$forbidden = Get-ChildItem $out -Recurse -File -Force | Where-Object {
    $_.Extension -in '.nfmap', '.tbl', '.archive' -or $_.Name -match '^[a-z]{2}-[A-Z]{2}\.bin$' -or $_.Name -like 'ClientData*' -or
    $_.Name -in 'WildStar64.exe', 'db-credentials.json', 'settings.json', 'install-state.json', '.launcher.lock'
}
if ($forbidden) { throw "fichiers interdits dans le package : $(($forbidden | ForEach-Object { $_.FullName.Substring($out.Length + 1) }) -join ', ')" }
foreach ($d in 'WildStar', 'UserData', 'Logs', 'Server\Data', 'Server\Config') { if (Test-Path (Join-Path $out $d)) { throw "dossier interdit dans le package : $d" } }

Step "Empreintes (SHA256SUMS.txt)"
$sums = Get-ChildItem $out -Recurse -File -Force | Sort-Object FullName | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.FullName.Substring($out.Length + 1).Replace('\', '/')
}
[IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), (($sums -join "`n") + "`n"), (New-Object Text.UTF8Encoding $false))
$files = (Get-ChildItem $out -Recurse -File -Force | Measure-Object Length -Sum)
Step ("{0} : {1} fichiers, {2:N0} Mo" -f $name, $files.Count, ($files.Sum / 1MB))

if ($Zip) {
    Step "Archive $name.zip"
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zipPath = Join-Path $pkgRoot "$name.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    [IO.Compression.ZipFile]::CreateFromDirectory($out, $zipPath, [IO.Compression.CompressionLevel]::Optimal, $true)
    $h = (Get-FileHash $zipPath -Algorithm SHA256).Hash.ToLower()
    [IO.File]::WriteAllText((Join-Path $pkgRoot 'SHA256SUMS-release.txt'), "$h  $name.zip`n", (New-Object Text.UTF8Encoding $false))
    Step ("{0}.zip : {1:N0} Mo, SHA-256 {2}" -f $name, ((Get-Item $zipPath).Length / 1MB), $h)
}