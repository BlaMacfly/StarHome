# Package portable StarHome

`Build/New-Package.ps1 [-Zip]` assemble une installation complète, utilisable sans outil de développement, dans
`Build/package/StarHome-v<version>/` (version lue dans `Launcher/Cargo.toml`) et, avec `-Zip`, l'archive
`StarHome-v<version>.zip` plus `SHA256SUMS-release.txt`. `Build/package/` n'est pas versionné.

Prérequis : `Build/Build-Server.ps1` (serveurs et MapGenerator), `Build/Copy-DotnetRuntime.ps1`, `cargo build --release`
dans `Launcher`, MariaDB dans `Server/Database/mariadb`, base monde dans `nexusforever/worlddb`.

## Contenu (v0.2.1 : 1 220 fichiers, 540 Mo ; zip 184 Mo)
| Élément | Origine | Taille |
|---|---|---|
| `StarHome.exe`, `LISEZMOI.txt` | launcher compilé, `Build/package-files/LISEZMOI.txt` | 10 Mo |
| `Server/bin/<Service>` | serveurs publiés, **sans** `<Service>.json`, `nlog.config`, `AspireMigrations.json` (générés par le launcher) ni `*.pdb` | 188 Mo |
| `Server/Tools/MapGenerator` | NexusForever.MapGenerator publié par `Build-Server.ps1` | 4 Mo |
| `Server/dotnet` | runtimes .NET et ASP.NET Core 11.0.1 | 112 Mo |
| `Server/Database/mariadb` | MariaDB 11.8.9 sans `*.pdb`, `*.lib`, `include`, `mysql-test`, `sql-bench` | 202 Mo |
| `Server/Database/worlddb` | NexusForever.WorldDatabase (SQL, sans `.git`) | 22 Mo |
| `Documentation/Manuel-Utilisateur.md` | mode d'emploi joueur | |
| `LICENCES/` | AGPL-3.0 (NexusForever, WorldDatabase), MariaDB (COPYING, THIRDPARTY, CREDITS), .NET (MIT, ThirdPartyNotices), `SOURCES.md` | |
| `Sources/` | launcher (src, assets, Cargo.*), `Build/` (scripts, manifeste, correctifs), README | |
| `SHA256SUMS.txt` | empreinte de chaque fichier du package | |

`LICENCES/SOURCES.md` indique pour chaque composant la version ou le commit, l'adresse des sources et la licence, la liste
des correctifs appliqués à NexusForever (texte complet dans `Sources/Build/nexusforever-patches`, AGPL-3.0) et les
crates Rust du launcher avec leurs licences (`cargo metadata --locked`).

## Ce qui n'est jamais dans le package
Le client WildStar, les données qui en dérivent (`Server/Data` : `.nfmap`, `.tbl`, `xx-XX.bin`), `UserData`
(base, `db-credentials.json`, `settings.json`), `Logs`, `Server/Config/my.ini`. Le script s'arrête en erreur si un
fichier de ce type (extension, nom ou dossier) se trouve dans le package.

## Premier démarrage chez l'utilisateur
1. Le launcher cherche le client dans `WildStar/` à côté de `StarHome.exe`, sinon il affiche un encadré
   « Où se trouve ton client WildStar ? » avec un sélecteur de dossier (Accueil).
2. Au premier « Démarrer le serveur » ou « JOUER », si `Server/Data` est incomplet (`extract.rs`) :
   - contrôle du client (1.7.8.16042) et de l'espace libre (4 Go) ;
   - `NexusForever.MapGenerator -i <client>/Patch -e -g -o Server/Data.extraction` (sans fenêtre, dans le job du
     launcher, `nlog.config` écrit à côté de l'outil, sortie dans `Logs/MapGenerator.log`) ;
   - progression d'après le nombre de tables et de cartes produites, bouton « Interrompre » ;
   - en cas de succès seulement (115 cartes, tables et au moins un fichier de langue), `Server/Data/map` et
     `Server/Data/tbl` sont remplacés et `Server/Data/cache` supprimé ; sinon les données précédentes restent.
3. Puis, comme pour une installation de développement : `my.ini`, initialisation de MariaDB, identifiants aléatoires,
   migrations et base monde, démarrage des 9 serveurs.

Réextraction : Paramètres → Maintenance → « Réextraire les données du client… » (serveur arrêté), ou
`StarHome.exe --headless --do extract`.

## Test d'installation vierge (2026-12-13)
Archive décompressée dans un dossier isolé hors de `H:\Wilds Star`, `UserData/settings.json` pointant le client de
développement, puis `StarHome.exe --headless --do status --do verify --do start --do acccreate … --do console help
--do backup … --do status` :

| Étape | Résultat |
|---|---|
| `verify` avant démarrage | tous les composants OK, client 1.7.8.16042 (fr), ports libres |
| extraction des données | 310 s : 115 cartes (3 215 Mo), 384 tables + `fr-FR.bin` ; contenu identique à `H:\Wilds Star\Server\Data` (empreintes comparées) |
| base + migrations | 29 s d'initialisation, 86 s de migrations : 28 fichiers de la base monde appliqués, 5 ignorés (connus) |
| démarrage | 9 serveurs prêts, total 466 s depuis le clic ; monde : 77 036 entités |
| compte, console, sauvegarde | compte créé (Administrateur), `help` répond, sauvegarde de 19 Ko |
| arrêt | propre en 8,9 s |

Second passage : `--do extract` (295 s, données remplacées), `--do start` sans migration (27 s), suppression du
compte, arrêt en 3,8 s. Capture de l'Accueil sans client configuré : encadré de choix du dossier affiché.
Le dossier de test (dont les 3,4 Go extraits) a été supprimé après le test.

Connexion du client au serveur : non testée pour la 0.2.0 (voir 0.2.1).

## 0.2.1 (2026-12-15)
Par rapport à la 0.2.0, seuls changent `StarHome.exe`, ses sources, le mode d'emploi et `LICENCES/SOURCES.md` (empreintes
comparées) : serveurs, MariaDB, .NET et base monde sont identiques. Connexion et entrée en jeu réussies avec ces
corrections sur l'installation de développement.

Test d'installation vierge depuis le zip (2026-12-15) : extraction (115 cartes, 385 fichiers de tables, mêmes noms et tailles
que la référence), base neuve, 28 fichiers de la base monde, message d'accueil français ajouté, 9 serveurs prêts ; compte, console,
sauvegarde et arrêt propre ; 577 s en tout. Second démarrage avec `--do play` : 20 s, client resté ouvert et relié au STS,
pas de launcher d'origine relancé. Connexion à un compte non refaite depuis le package.