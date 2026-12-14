# StarHome — serveur WildStar personnel (NexusForever) : instructions de session

Répondre en français. Projet de l'utilisateur, sur le modèle de son launcher HomeCraft (WoW vanilla, dossier voisin sur le
bureau) : **ne jamais modifier HomeCraft** (lecture seule ; ses binaires MariaDB ont été copiés ici).
Dépôt : https://github.com/BlaMacfly/StarHome (public) — sources, scripts, patchs et documentation uniquement (voir `.gitignore`).

## Lire d'abord
1. `Documentation/01-Evaluation-et-Construction.md` — évaluation du travail initial, décisions (broker fichiers, langue, ports, branche), composants figés, résultats vérifiés.
2. `Documentation/02-Package-Portable.md` — package portable (contenu, licences, extraction des données au premier démarrage, test d'installation vierge).
3. `Launcher/README.md` — launcher StarHome (Rust/egui) : modules, options de ligne de commande, tests.

## Disposition
- `WildStar/` : client 1.7.8.16042 (français uniquement : ClientDataFR) de l'utilisateur.
- `nexusforever/NexusForever` : sources du serveur (branche `game_rework`, commit 65773cff, patchs de `Build/nexusforever-patches` appliqués) ; `nexusforever/worlddb` : NexusForever.WorldDatabase (commit 1873ef8).
- `Server/bin/<Service>` : serveurs publiés (`Build/Build-Server.ps1`), `build-info.json` ; `Server/Data/{map,tbl}` : cartes et tables extraites du client (par le launcher, `extract.rs`, avec `Server/Tools/MapGenerator`) ; `Server/Database/mariadb` : MariaDB 11.8 portable ; `Server/Config/my.ini` ; `Server/dotnet` (facultatif, `Build/Copy-DotnetRuntime.ps1`).
- `UserData/` : base MariaDB (`mariadb-data`), identifiants (`db-credentials.json`), `settings.json`, `install-state.json`, files de messages (`broker`), `Sauvegardes/`.
- `Logs/` : `launcher.log`, un journal par service (`<Service>.log`, précédent en `.prev.log`), `Migrations.log`, `mariadb-error.log`.
- `StarHome.exe` : launcher compilé (copie de `Launcher/target/release/starhome-launcher.exe`).

## Règles
- `WildStar/` et `Server/Data/` (dérivé du client) : **jamais redistribués, jamais dans une archive** (les sauvegardes du launcher ne contiennent que les bases utilisateur et les réglages).
- `UserData/` : ne jamais supprimer ni réimporter les bases (comptes, personnages) sans sauvegarde et accord explicite de l'utilisateur.
- Sources serveur : modifier dans `nexusforever/NexusForever`, puis réexporter le patch (`git -C nexusforever/NexusForever diff --output=<fichier>`, UTF-8), jamais les binaires. `Build-Server.ps1` réapplique les patchs absents.
- Scripts PowerShell : **UTF-8 avec BOM**, pas de chemins absolus codés en dur (racine = dossier parent de `Build/`).
- Les `<Service>.json` et `nlog.config` de `Server/bin/*` sont **générés par le launcher** à chaque démarrage (`services::managed_config`, fusion dans `<Service>.example.json`) : modifier le code, pas les fichiers.
- **Ne jamais** lancer un test qui démarre ou arrête des services pendant que le launcher de l'utilisateur tourne (fenêtre « StarHome », verrou `UserData/.launcher.lock`).

## Serveur
- 9 services + outil de migration ; démarrage en 3 étapes : (1) StsServer 6600, AuthServer 23115, API.Account 4001, API.Character 4000 ; (2) Server.Character, ChatServer, Friendship, GroupServer ; (3) WorldServer 24000 (console web/WebSocket 5000). MariaDB 3317. Tout sur 127.0.0.1.
- Messagerie Rebus sur **dossiers** (`UserData/broker`, patch 0001) : pas de RabbitMQ.
- Patch 0002 : le client n'ayant que le français, `fr-FR.bin` remplace les tables de texte anglaises/allemandes manquantes.
- Base monde : 28 fichiers sur 33 s'appliquent sur `game_rework` ; Shades Eve, Winterfest, Evil from the Ether, New Player Experience, Protostar Supermall exigent la branche `expedition-evil-from-the-ether` (tables `event_schedule`, `entity_script`, colonne `Offset`).
- Construction : `Build/Get-Sources.ps1` (commits de `Build/manifest.json`), `Build/Build-Server.ps1` (SDK .NET 11 ; serveurs + MapGenerator dans `Server/Tools`), `Build/Copy-DotnetRuntime.ps1`, images : `Build/New-LauncherAssets.ps1`.
- Package portable : `Build/New-Package.ps1 -Zip` → `Build/package/StarHome-v<version>[.zip]` (sans client ni `Server/Data` : contrôle intégré) ; à tester par une installation vierge hors de `H:\Wilds Star` (voir `Documentation/02-Package-Portable.md`).

## Launcher
- `Launcher/` en Rust 2024, egui/eframe 0.32, crate `mysql` pur Rust, `+crt-static`, icône via `build.rs` (winresource). Compiler : `cargo build --release` (`~/.cargo/bin` à ajouter au PATH de la session), puis copier vers `StarHome.exe` à la racine.
- Options : `--start`, `--quit-after N`, `--tab <onglet>`, `--do <action> [args]` (répétable), `--headless` (exécute les `--do` sans fenêtre, affiche le résultat, arrête tout, code 1 si échec). Actions : `start`, `stop`, `status`, `verify`, `migrate`, `backup [libellé]`, `restore <zip>`, `acccreate <adresse> <mdp> [Player|GameMaster|Administrator]`, `accdel <adresse>`, `console <commande…>`, `restart <service>`, `extract` (réextraction des données du client), `login external|nexusforever`, `play`, `wait <s>`. Ne jamais couper la sortie d'un `--headless` (`Select-Object -First`) : MariaDB resterait en marche.
- Connexion externe (`external_login`, Paramètres → Développement) : STS et Auth de NexusForever restent arrêtés, ports 6600/23115 laissés à StarCore (`StarCore/`, autre session), suivis en direct par la table TCP de Windows sans s'y connecter ; voir `Launcher/README.md`.
- Comptes : SRP6 identique à NexusForever (`srp6.rs`, testé contre des vecteurs produits par le code C#).