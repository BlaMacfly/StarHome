# StarHome — mode d'emploi

StarHome fait tourner sur ton PC un serveur WildStar complet (NexusForever) et lance le jeu connecté dessus.
Tout reste en local : le serveur n'écoute que sur 127.0.0.1.

## Installation
1. Décompresse le package dans un dossier de ton disque (pas dans `Program Files`), avec 5 Go libres.
2. Mets ton client WildStar **1.7.8.16042** dans `WildStar\` à côté de `StarHome.exe` (dossier contenant
   `Client64\` et `Patch\`), ou garde-le où il est : StarHome te demandera son emplacement.
3. Ouvre `StarHome.exe`.

Le client n'est ni copié ni modifié. Seule une version française, anglaise ou allemande du client 16042 convient.

## Premier démarrage
Clique sur **Démarrer le serveur** (ou directement sur **JOUER**). La première fois, StarHome :
1. extrait les cartes et les tables du jeu depuis ton client (≈ 5 minutes, 3,4 Go, dans `Server\Data`) ;
2. crée la base de données (mots de passe aléatoires, propres à ton installation) ;
3. importe le monde (créatures, objets, quêtes : ≈ 1 minute) ;
4. démarre les 9 serveurs (≈ 45 secondes).

Les démarrages suivants ne prennent que la dernière étape.

## Compte et jeu
- Onglet **Comptes** : choisis une adresse (n'importe laquelle, elle ne sert que d'identifiant) et un mot de passe.
  Le rôle **Administrateur** donne accès à toutes les commandes du jeu.
- **JOUER** lance WildStar connecté à ton serveur : saisis la même adresse et le même mot de passe.
- À la création d'un personnage, préfère le départ **Vétéran** (en anglais, « Veteran ») : il commence dans une vraie zone
  de départ. Le mode **Novice** commence dans la zone d'initiation, presque vide sur ce serveur.
- Laisse StarHome ouvert pendant que tu joues : le fermer arrête le serveur.
- En jeu, les commandes s'écrivent dans la discussion avec `!` : `!help` liste les catégories
  (téléportation, objets, niveaux, monnaies…). Elles sont aussi disponibles dans l'onglet **Console** sans le `!`.

## Sauvegardes
- Une sauvegarde est faite automatiquement à chaque fermeture du jeu (les 10 dernières sont gardées).
- Onglet **Sauvegardes** : sauvegarde manuelle, restauration (une sauvegarde de sécurité de l'état actuel est faite
  avant), ouverture du dossier `UserData\Sauvegardes`.
- Une sauvegarde contient les comptes, personnages, amis, groupes, discussions et réglages. Le monde, lui, est
  reconstruit à partir des fichiers fournis.

## Réglages
Onglet **Paramètres** : dossier et langue du client, nom du royaume, message du jour, nombre de joueurs, durée d'une
journée, discussion entre factions, rôle des nouveaux comptes. Les réglages du monde s'appliquent au prochain
redémarrage du serveur de monde (onglet **Services**).

Maintenance : vérification de l'installation, mise à jour des bases, réextraction des données du client (après un
changement de client, ou si une zone semble abîmée).

## En cas de problème
- Onglet **Journaux** : journal de chaque serveur, de l'extraction et du launcher (fichiers dans `Logs\`).
- **Vérifier l'installation** (Accueil) produit un rapport à copier.
- Le jeu se ferme tout seul : ses rapports de plantage sont dans le dossier `Errors` de ton client WildStar.
- « Port déjà utilisé » : un autre programme occupe un port de StarHome (3317, 6600, 23115, 24000, 5000, 4000, 4001).
- Fermer StarHome arrête proprement le serveur et la base de données.

## Désinstallation
Supprime le dossier. Tes comptes et personnages sont dans `UserData\` : garde ce dossier (ou une sauvegarde)
pour les retrouver dans une nouvelle version.