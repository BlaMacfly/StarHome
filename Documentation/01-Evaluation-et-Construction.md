# StarHome — évaluation du travail initial et construction (2026-12-13)

## 1. Évaluation du travail de l'agent local
État trouvé dans `H:\Wilds Star` :

| Élément | État | Appréciation |
|---|---|---|
| Client `WildStar/` | 1.7.8.16042, `Patch/ClientData.archive` + `ClientDataFR` | correct : c'est la version attendue par NexusForever ; français uniquement |
| Sources `nexusforever/NexusForever` | clone propre, branche `game_rework`, commit 65773cff (2026-12-04) | bon choix : branche active du projet (.NET 11) |
| Base monde `nexusforever/worlddb` | NexusForever.WorldDatabase, commit 1873ef8 (2026-12-06) | correct |
| Données extraites `nexusforever/output` | 115 cartes `.nfmap` (3,37 Go), 384 tables `.tbl` + `fr-FR.bin` | extraction complète et réussie (MapGenerator) |
| Compilation, base de données, messagerie, configuration, launcher, documentation | absents | travail arrêté juste après l'extraction |

Points relevés : l'extraction avait été faite dans `C:\nexusforever` puis déplacée (chemins de `mapgen.log` périmés, sans
conséquence) ; seule la langue française existe côté client, ce que le serveur ne gère pas tel quel (voir 2.3) ; rien
n'avait été prévu pour RabbitMQ, indispensable aux serveurs `game_rework`. Bilan : les étapes longues (téléchargement du
client, extraction des cartes) sont faites et justes, il restait toute la mise en service.

## 2. Décisions
1. **Messagerie sur dossiers** (patch `0001-broker-filesystem.patch`) : `game_rework` relie ses 9 serveurs par Rebus
   avec RabbitMQ ou Azure Service Bus. Pour un serveur personnel, RabbitMQ (+ Erlang, service Windows) est lourd : le
   patch ajoute `Broker = FileSystem` (transport `Rebus.Transport.FileSystem`) et un stockage des abonnements par
   dossiers (`DirectorySubscriptionStorage`). Files dans `UserData/broker`, purgées à chaque démarrage.
2. **Tables de texte** (patch `0002-text-table-fallback.patch`) : le serveur charge `en-US.bin` ; le client français ne
   fournit que `fr-FR.bin`. Les tables manquantes reprennent la première disponible (avertissement dans le journal).
   Effet : noms et textes côté serveur (commandes, recherches) en français.
3. **MariaDB 11.8 portable** sur le port **3317** (HomeCraft utilise 3315, un autre projet 3306), données dans
   `UserData/mariadb-data`, mots de passe aléatoires générés au premier lancement. Tous les services écoutent sur
   127.0.0.1 uniquement.
4. **Branche `game_rework` conservée** : 28 des 33 fichiers de la base monde s'appliquent (77 036 entités). Les 5 autres
   (Shades Eve, Winterfest, Evil from the Ether, New Player Experience, Protostar Supermall) demandent des tables
   (`event_schedule`, `entity_script`) et une colonne (`Offset`) qui n'existent que sur la branche
   `expedition-evil-from-the-ether` (99 commits d'avance, 11 de retard sur `game_rework`). Le launcher les signale
   comme « contenus incompatibles (ignorés) ». Passer sur cette branche est une décision à prendre avec l'utilisateur.
5. **Runtime .NET portable** (`Build/Copy-DotnetRuntime.ps1`, 112 Mo dans `Server/dotnet`) : le launcher définit
   `DOTNET_ROOT` ; vérifié, les 9 serveurs chargent `Server\dotnet\shared\Microsoft.NETCore.App\11.0.1\coreclr.dll`.
6. **Launcher StarHome** en Rust/egui, même architecture que HomeCraft (orchestrateur à états, configuration générée,
   sauvegardes vérifiées, options de test). Comptes créés directement en base avec le SRP6 de NexusForever.

## 3. Construction
| Étape | Commande | Résultat |
|---|---|---|
| Sources | `Build/Get-Sources.ps1` | commits du `Build/manifest.json` |
| Serveurs | `Build/Build-Server.ps1` | 10 projets publiés dans `Server/bin` (193 Mo), 7 DLL de scripts copiées, 0 erreur |
| Runtime | `Build/Copy-DotnetRuntime.ps1` | `Server/dotnet` (NETCore.App + AspNetCore.App 11.0.1) |
| Images | `Build/New-LauncherAssets.ps1 -Background … -Logo …` | `Launcher/assets` (fond, logos, icône multi-tailles) |
| Launcher | `cargo build --release` dans `Launcher/` | `StarHome.exe` (9,6 Mo, autonome) |

## 4. Tests (2026-12-13)
- Tests unitaires du launcher : 12/12 (SRP6 contre vecteurs du code C#, analyse du journal des migrations, configuration
  en 127.0.0.1 seulement, noms de sauvegarde, arguments du client…).
- Migrations : schémas des 7 bases créés, 28 fichiers monde appliqués, 5 refusés (voir 2.4) ; réexécution forcée
  serveur en marche : arrêt, migrations, redémarrage automatique (23 s), bilan juste (28 à jour, 5 ignorés).
- Démarrage complet par le launcher : 9 serveurs prêts en 44 à 47 s (étape 3, le monde, ≈ 12 s de chargement des tables).
- Console du monde (WebSocket) : `help`, `account create …` → « created successfully ».
- Comptes par le launcher : création (rôle Administrateur), liste, suppression (après correction d'une requête
  multi-tables refusée par MariaDB, erreur 1046).
- Sauvegarde : zip de 19 Ko (6 bases + réglages + manifeste SHA-256) ; vérification de l'installation complète.
- Arrêt : les 9 serveurs s'arrêtent proprement par Ctrl+C (aucun arrêt forcé), puis MariaDB ; aucun processus résiduel.
- Interface : captures des onglets Accueil, Services (pastilles d'état), Console ; fermeture de la fenêtre = arrêt complet.
- Restauration : sauvegarde de sécurité « avant restauration » créée, 6 bases réimportées (28 s), comptes retrouvés.
  Comptes et sauvegardes de test supprimés ensuite : la base est livrée sans compte.
- Connexion du client jusqu'en jeu (2026-12-15, client français, STS et Auth de NexusForever) : compte, écran des
  personnages, création d'un personnage et entrée en jeu, fermeture normale du client. Il a fallu corriger le lancement du
  client et ajouter le message d'accueil français (voir `Launcher/README.md`).