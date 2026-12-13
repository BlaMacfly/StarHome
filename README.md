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

## Installer (package portable)
Télécharge `StarHome-v<version>.zip` dans les [releases](https://github.com/BlaMacfly/StarHome/releases), décompresse-le
(5 Go libres), place ton client WildStar 1.7.8.16042 dans `WildStar\` (ou indique son dossier au premier lancement), ouvre
`StarHome.exe`, crée ton compte, clique sur JOUER. Le premier démarrage extrait les cartes et les tables depuis ton client
(≈ 5 min, une seule fois). Mode d'emploi : `Documentation/Manuel-Utilisateur.md`.

## Construire
Prérequis : Windows 10/11 x64, Git, SDK .NET 11, Rust (rustup, Build Tools Visual Studio), MariaDB 11.8 portable dans
`Server/Database/mariadb`, client WildStar 1.7.8.16042 dans `WildStar/` (le launcher en extrait les cartes et les tables
au premier démarrage, avec NexusForever.MapGenerator).

```powershell
Build\Get-Sources.ps1          # NexusForever + base monde aux commits de Build\manifest.json
Build\Build-Server.ps1         # applique Build\nexusforever-patches, publie les serveurs dans Server\bin
Build\Copy-DotnetRuntime.ps1   # facultatif : runtime .NET portable dans Server\dotnet
cd Launcher; cargo build --release; Copy-Item target\release\starhome-launcher.exe ..\StarHome.exe
cd ..; Build\New-Package.ps1 -Zip   # package portable dans Build\package
```

Au premier lancement, `StarHome.exe` extrait les données du client, crée la base de données, applique les migrations
et la base monde, puis démarre les serveurs. Détails : `Launcher/README.md` et `Documentation/`.

## Correctifs appliqués à NexusForever
- `0001-broker-filesystem.patch` : messagerie Rebus sur dossiers locaux (plus besoin de RabbitMQ).
- `0002-text-table-fallback.patch` : utilise la langue disponible quand les tables de texte anglaises manquent
  (client français seul).