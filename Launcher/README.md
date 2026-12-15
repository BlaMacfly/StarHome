# StarHome — launcher

Launcher Windows du serveur WildStar personnel (NexusForever + MariaDB portable), sur le modèle du launcher HomeCraft.
Rust 2024, egui/eframe 0.32, crate `mysql` pur Rust (pas de bibliothèque C), exécutable autonome (`+crt-static`).

## Compiler
```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo test --release
cargo build --release
Copy-Item target\release\starhome-launcher.exe ..\StarHome.exe
```
L'icône (`assets/starhome.ico`) est intégrée par `build.rs` (winresource). Images : `assets/fond.jpg`, `logo-256.png`,
`logo-512.png`, produites depuis les fichiers de l'utilisateur par `Build/New-LauncherAssets.ps1` (voir `assets/SOURCES.md`).

## Modules
| Fichier | Rôle |
|---|---|
| `main.rs` | verrou d'instance unique, options de ligne de commande, mode sans fenêtre, fenêtre egui |
| `ui.rs` | onglets Accueil, Comptes, Services, Console, Sauvegardes, Paramètres, Journaux ; confirmations |
| `orchestrator.rs` | machine à états (thread dédié) : `Command` en entrée, `Snapshot` en sortie |
| `services.rs` | définition des 9 serveurs, configuration générée (`<Service>.json`, `nlog.config`), lancement, journaux, migrations |
| `db.rs` | MariaDB : initialisation, démarrage/arrêt propre, schémas et droits, comptes, export/import |
| `srp6.rs` | vérificateur SRP6 identique à NexusForever (tests sur vecteurs produits par le code C#) |
| `extract.rs` | extraction des tables, langues et cartes depuis le client (NexusForever.MapGenerator) dans `Server\Data`, au premier démarrage ou sur demande |
| `backup.rs` | sauvegardes zip vérifiées (SHA-256) des bases utilisateur + réglages, rotation, restauration |
| `client.rs` | détection du client (version 16042, archives de langue), lancement sur 127.0.0.1 (`CreateProcessW`), suivi du processus du jeu |
| `console.rs` | console du serveur de monde (WebSocket `ws://127.0.0.1:5000/ws/commands`) |
| `process.rs` | recherche de processus par chemin, Ctrl+C vers une console cachée (arrêt propre .NET), job « fermeture = arrêt », ports TCP en écoute et leur processus (table de Windows) |
| `paths.rs`, `settings.rs`, `util.rs` | disposition des dossiers, ports, réglages, identifiants, journal, utilitaires |

## Démarrage du serveur
Contrôle des composants → données du jeu (extraites du client si `Server\Data` est vide, ≈ 5 min, dossier de travail `Server\Data.extraction` remplacé seulement en cas de succès) → MariaDB (créée au premier lancement, mots de passe aléatoires dans `UserData/db-credentials.json`)
→ bases et utilisateur → migrations si le commit du serveur ou les fichiers de `worlddb` ont changé (`UserData/install-state.json`)
→ royaume (nom, 127.0.0.1:24000), message d'accueil français ajouté s'il manque → arrêt des processus orphelins, contrôle des ports, purge des files de messages
→ étape 1 (STS, Auth, API comptes/personnages), étape 2 (Personnages, Discussion, Amis, Groupes), étape 3 (Monde).
Un service est « prêt » quand il a écrit `Application started` et que son port répond. Arrêt dans l'ordre inverse par
Ctrl+C (le monde enregistre les joueurs), puis MariaDB par `SHUTDOWN`. Fermer la fenêtre arrête tout d'abord.

## Lancement du jeu (JOUER)
Comme `NexusForever.ClientConnector` : `CreateProcessW` avec l'exécutable à part (`Client64\WildStar64.exe`, dossier de
travail `Client64`) et pour ligne de commande **les arguments seuls** : `/auth 127.0.0.1 /authNc 127.0.0.1 /lang fr
/patcher 127.0.0.1 /SettingsKey WildStar /realmDataCenterId 9`. Ne pas passer par `std::process::Command`, qui met le chemin
de l'exécutable en tête : le client refuse alors ses arguments et relance son launcher d'origine (`WildStar.exe`), qui
cherche son serveur de mise à jour sur Internet (« Échec de la mise à jour… a02f0067 / Accès refusé 80070005 »).
Le jeu est suivi par sa poignée de processus jusqu'à sa fermeture (sauvegarde automatique ensuite). S'il se ferme dans
les 20 s, StarHome le signale comme un échec de lancement, ferme un `WildStar.exe` relancé et ne fait pas de sauvegarde.
Les rapports de plantage du client sont dans `WildStar\Errors`. Essai avec le vrai client, jeu fermé :
`cargo test --release real_client -- --ignored --nocapture`.

### Message d'accueil et client français
`nexus_forever_auth.server_message` n'a d'origine que l'anglais (0) et l'allemand (1), et NexusForever (comme StarCore) envoie
une liste arrêtée à la plus grande langue présente. Le client français lit la case 2 sans contrôler la longueur
(`GetLastRealmMessages`, écran des personnages) : lecture hors de la liste et plantage aléatoire (Access violation,
« Function: OnLoad »). `db::ensure_realm_messages` ajoute donc la ligne française à chaque démarrage si elle manque, sans
modifier les textes existants ; pour un texte anglais personnalisé, elle est vide et le client affiche la case 0.
## Connexion externe (StarCore)
Réglage `external_login` (Paramètres → Développement → « Connexion externe », ou `--do login external|nexusforever`) :
au démarrage suivant, StsServer et AuthServer de NexusForever restent arrêtés et leurs ports (6600, 23115) ne sont pas
contrôlés, pour qu'un autre programme sur la même base (StarCore, `starcore run`) les prenne. Les 7 autres serveurs
démarrent normalement. L'état des serveurs externes est suivi en direct, toutes les 2 s, en lisant la table des ports TCP
en écoute de Windows (`process::tcp_listeners`, `GetExtendedTcpTable`, IPv4 et IPv6) : **aucune connexion** n'est ouverte vers
StarCore. Services affiche « externe : <programme> » avec son PID (ou « externe : absent »), l'Accueil « <programme> à l'écoute »
ou « en attente de StarCore » ; l'arrivée et le départ du programme sont écrits dans `Logs\launcher.log` et, serveur
démarré, signalés par un message. JOUER est refusé si rien n'écoute. Changer le réglage pendant que le serveur tourne
s'applique au prochain démarrage.
Sans le réglage, un port 6600 ou 23115 occupé bloque le démarrage avec un message qui le mentionne.

## Ligne de commande
- `--start` : démarre le serveur à l'ouverture ; `--quit-after N` : ferme la fenêtre après N secondes ; `--tab <onglet>`
  (`comptes`, `services`, `console`, `sauvegardes`, `parametres`, `journaux`).
- `--do <action> [arguments]`, répétable, exécuté dans l'ordre : `start`, `stop`, `status`, `verify`, `migrate`,
  `backup [libellé]`, `restore <zip>`, `acccreate <adresse> <mdp> [Player|GameMaster|Administrator]`, `accdel <adresse>`,
  `console <commande…>`, `restart <service>`, `extract`, `login external|nexusforever` (réglage enregistré), `play`,
  `wait <secondes>` (sans fenêtre uniquement).
- `--headless` : pas de fenêtre ; chaque action affiche son résultat sur la sortie standard (à rediriger :
  `StarHome.exe --headless --do start --do status | Out-String`), tout est arrêté à la fin, code de sortie 1 si une action a échoué.
  Ne jamais couper la sortie (`Select-Object -First`…) : PowerShell interromprait le launcher pendant l'arrêt et laisserait
  MariaDB en marche (`--headless --do stop` la reprend puis l'arrête).

Exemple de test d'intégration complet :
```powershell
.\StarHome.exe --headless --do start --do console help --do acccreate test@starhome.local Test1234 --do backup test --do accdel test@starhome.local --do verify | Out-String
```
Ne pas lancer de test pendant que le launcher de l'utilisateur est ouvert (le verrou `UserData/.launcher.lock` l'empêche).