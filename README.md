<p align="center">
  <img src="Launcher/assets/logo-256.png" alt="Logo StarHome" width="200">
</p>

# StarHome

Launcher Windows pour héberger **son propre serveur WildStar** sur son PC, en un clic, à partir de
[NexusForever](https://github.com/NexusForever/NexusForever) (émulateur open source, client 1.7.8.16042).

- Démarre et arrête proprement MariaDB et les 9 serveurs NexusForever (connexion, authentification, API, personnages,
  discussion, amis, groupes, monde), tout en local sur 127.0.0.1, sans RabbitMQ.
- Crée et gère les comptes de jeu, lance le client connecté au serveur, console d'administration du monde.
- Sauvegardes vérifiées (comptes, personnages, réglages) avec rotation automatique et restauration.
- Interface en français (Rust, egui).

**Le client WildStar n'est pas fourni** et ne doit jamais être ajouté à ce dépôt, pas plus que les données qui en sont
extraites (cartes, tables).

## Construire
Prérequis : Windows 10/11 x64, Git, SDK .NET 11, Rust (rustup, Build Tools Visual Studio), MariaDB 11.8 portable dans
`Server/Database/mariadb`, client WildStar 1.7.8.16042 dans `WildStar/`, cartes et tables extraites par
NexusForever.MapGenerator dans `Server/Data/{map,tbl}`.

```powershell
Build\Get-Sources.ps1          # NexusForever + base monde aux commits de Build\manifest.json
Build\Build-Server.ps1         # applique Build\nexusforever-patches, publie les serveurs dans Server\bin
Build\Copy-DotnetRuntime.ps1   # facultatif : runtime .NET portable dans Server\dotnet
cd Launcher; cargo build --release; Copy-Item target\release\starhome-launcher.exe ..\StarHome.exe
```

Au premier lancement, `StarHome.exe` crée la base de données, applique les migrations et la base monde, puis démarre
les serveurs. Détails : `Launcher/README.md` et `Documentation/`.

## Correctifs appliqués à NexusForever
- `0001-broker-filesystem.patch` : messagerie Rebus sur dossiers locaux (plus besoin de RabbitMQ).
- `0002-text-table-fallback.patch` : utilise la langue disponible quand les tables de texte anglaises manquent
  (client français seul).