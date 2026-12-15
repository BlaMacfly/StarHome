//! MariaDB portable : my.ini, initialisation du datadir, démarrage, santé réelle, arrêt propre, schémas,
//! comptes (SRP6 en direct), royaume, export et import SQL.

use crate::paths::{self, Layout, DB_PORT};
use crate::settings::DbCredentials;
use mysql::prelude::*;
use mysql::{Conn, OptsBuilder};
use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn port_open(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

#[derive(Clone, Debug, Default)]
pub struct Account {
    pub id: u32,
    pub email: String,
    pub created: String,
    pub role: String,
    pub characters: u32,
}

#[derive(Clone, Debug, Default)]
pub struct CharacterRow {
    #[allow(dead_code)] // identifiant NexusForever, utile au débogage
    pub id: u64,
    pub account_id: u32,
    pub name: String,
    pub level: u32,
    pub class: u32,
    pub race: u32,
    pub online: bool,
    pub last_online: String,
}

/// Rôles RBAC de NexusForever (table auth.role).
pub const ROLES: [(u32, &str, &str); 3] = [(1, "Player", "Joueur"), (2, "GameMaster", "Maître de jeu"), (3, "Administrator", "Administrateur")];

pub fn role_id(name: &str) -> u32 {
    ROLES.iter().find(|(_, n, _)| n.eq_ignore_ascii_case(name)).map(|(id, _, _)| *id).unwrap_or(1)
}

pub fn role_label(id: u32) -> &'static str {
    ROLES.iter().find(|(i, _, _)| *i == id).map(|(_, _, l)| *l).unwrap_or("Joueur")
}

pub fn class_label(id: u32) -> &'static str {
    match id {
        1 => "Guerrier",
        2 => "Ingénieur",
        3 => "Arcanero",
        4 => "Toubib",
        5 => "Rôdeur",
        7 => "Spirituelle",
        _ => "?",
    }
}

pub fn race_label(id: u32) -> &'static str {
    match id {
        1 => "Humain",
        3 => "Granok",
        4 => "Aurin",
        5 => "Draken",
        12 => "Mechari",
        13 => "Chua",
        16 => "Mordesh",
        _ => "?",
    }
}

#[derive(Clone)]
pub struct MariaDb {
    layout: Layout,
    creds: DbCredentials,
}

impl MariaDb {
    pub fn new(layout: Layout, creds: DbCredentials) -> MariaDb {
        MariaDb { layout, creds }
    }

    pub fn creds(&self) -> &DbCredentials {
        &self.creds
    }

    /// my.ini géré : régénéré à chaque démarrage, aucune donnée personnelle dedans.
    pub fn write_my_ini(&self) -> Result<(), String> {
        let l = &self.layout;
        for d in [l.db_data(), l.logs(), l.server_config()] {
            std::fs::create_dir_all(&d).map_err(|e| format!("{} : {e}", d.display()))?;
        }
        let fwd = |p: &Path| p.display().to_string().replace('\\', "/");
        let ini = format!(
            "# Généré par StarHome à chaque démarrage : ne pas modifier.\n[mysqld]\nbasedir={base}\ndatadir={data}\nport={port}\nbind-address=127.0.0.1\nskip-name-resolve\n\
max_allowed_packet=256M\ncharacter-set-server=utf8mb4\ncollation-server=utf8mb4_general_ci\ninnodb_buffer_pool_size=512M\n\
innodb_flush_log_at_trx_commit=2\nlog_error={log}\npid-file={pid}\n\n[client]\nport={port}\ndefault-character-set=utf8mb4\n",
            base = fwd(&l.mariadb_dir()),
            data = fwd(&l.db_data()),
            port = DB_PORT,
            log = fwd(&l.logs().join("mariadb-error.log")),
            pid = fwd(&l.db_data().join("mariadb.pid")),
        );
        std::fs::write(l.my_ini(), ini).map_err(|e| e.to_string())
    }

    pub fn is_initialized(&self) -> bool {
        self.layout.db_data().join("mysql").is_dir()
    }

    /// Premier lancement : création du datadir avec le mot de passe root généré.
    pub fn initialize(&self) -> Result<(), String> {
        let exe = self.layout.mariadb_bin().join("mariadb-install-db.exe");
        let out = Command::new(&exe)
            .arg(format!("--datadir={}", self.layout.db_data().display()))
            .arg(format!("--password={}", self.creds.root_password))
            .arg(format!("--port={DB_PORT}"))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| crate::util::spawn_error("mariadb-install-db", &e))?;
        if !out.status.success() {
            return Err(format!("mariadb-install-db a échoué : {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(())
    }

    fn opts(&self, root: bool, db: Option<&str>) -> OptsBuilder {
        let (u, p) = if root { ("root", self.creds.root_password.as_str()) } else { (self.creds.user.as_str(), self.creds.password.as_str()) };
        OptsBuilder::new()
            .ip_or_hostname(Some("127.0.0.1"))
            .tcp_port(DB_PORT)
            .prefer_socket(false)
            .user(Some(u))
            .pass(Some(p))
            .db_name(db)
            .tcp_connect_timeout(Some(Duration::from_secs(3)))
    }

    pub fn conn(&self) -> Result<Conn, String> {
        Conn::new(self.opts(false, None)).map_err(|e| format!("connexion SQL : {e}"))
    }

    pub fn root_conn(&self) -> Result<Conn, String> {
        Conn::new(self.opts(true, None)).map_err(|e| format!("connexion SQL (root) : {e}"))
    }

    /// Santé réelle : port ouvert ET requête aboutie.
    pub fn ping(&self) -> bool {
        if !port_open(DB_PORT) {
            return false;
        }
        self.root_conn().and_then(|mut c| c.query_first::<u64, _>("SELECT 1").map_err(|e| e.to_string())).map(|v| v == Some(1)).unwrap_or(false)
    }

    /// Démarre mariadbd (sans fenêtre) et attend la santé réelle.
    /// `Ok(true)` : lancé ici ; `Ok(false)` : déjà en service (repris).
    pub fn start(&self, timeout: Duration) -> Result<bool, String> {
        if self.ping() {
            return Ok(false);
        }
        if port_open(DB_PORT) {
            return Err(format!("le port {DB_PORT} est occupé par un autre programme que la base StarHome"));
        }
        self.write_my_ini()?;
        let exe = self.layout.mariadb_bin().join("mariadbd.exe");
        let mut child = Command::new(&exe)
            .arg(format!("--defaults-file={}", self.layout.my_ini().display()))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| crate::util::spawn_error("mariadbd", &e))?;
        let start = Instant::now();
        while start.elapsed() < timeout {
            if self.ping() {
                return Ok(true);
            }
            if let Ok(Some(st)) = child.try_wait() {
                return Err(format!("mariadbd s'est arrêté (code {:?}), voir Logs\\mariadb-error.log", st.code()));
            }
            std::thread::sleep(Duration::from_millis(400));
        }
        Err("la base de données ne répond pas dans le délai imparti".into())
    }

    /// Arrêt propre (SHUTDOWN SQL), puis attente de la fermeture du port ; arrêt forcé en dernier recours.
    pub fn stop(&self, timeout: Duration) -> Result<(), String> {
        if !port_open(DB_PORT) {
            return Ok(());
        }
        if let Ok(mut c) = self.root_conn() {
            let _ = c.query_drop("SHUTDOWN");
        }
        let start = Instant::now();
        while start.elapsed() < timeout {
            if !port_open(DB_PORT) && crate::process::find_by_path(&self.layout.mariadb_bin().join("mariadbd.exe")).is_empty() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        for pid in crate::process::find_by_path(&self.layout.mariadb_bin().join("mariadbd.exe")) {
            crate::process::kill_pid(pid);
        }
        Err("la base ne s'est pas arrêtée proprement : arrêt forcé".into())
    }

    /// Bases, utilisateur applicatif et droits (idempotent).
    pub fn ensure_schema(&self) -> Result<(), String> {
        let mut c = self.root_conn()?;
        let u = &self.creds.user;
        let p = self.creds.password.replace('\'', "''");
        let mut sql = Vec::new();
        for d in paths::DATABASES {
            sql.push(format!("CREATE DATABASE IF NOT EXISTS `{}` CHARACTER SET utf8mb4 COLLATE utf8mb4_general_ci", paths::db_name(d)));
        }
        for host in ["127.0.0.1", "localhost"] {
            sql.push(format!("CREATE USER IF NOT EXISTS '{u}'@'{host}' IDENTIFIED BY '{p}'"));
            sql.push(format!("ALTER USER '{u}'@'{host}' IDENTIFIED BY '{p}'"));
            for d in paths::DATABASES {
                sql.push(format!("GRANT ALL PRIVILEGES ON `{}`.* TO '{u}'@'{host}'", paths::db_name(d)));
            }
        }
        sql.push("FLUSH PRIVILEGES".into());
        for s in sql {
            c.query_drop(&s).map_err(|e| format!("{e} ({})", s.replace(&p, "***")))?;
        }
        Ok(())
    }

    pub fn table_count(&self, short_db: &str) -> u64 {
        self.root_conn()
            .ok()
            .and_then(|mut c| c.exec_first::<u64, _, _>("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = ?", (paths::db_name(short_db),)).ok().flatten())
            .unwrap_or(0)
    }

    pub fn world_entity_count(&self) -> u64 {
        self.conn().ok().and_then(|mut c| c.query_first::<u64, _>("SELECT COUNT(*) FROM nexus_forever_world.entity").ok().flatten()).unwrap_or(0)
    }

    // ---------------------------------------------------------------- comptes

    pub fn list_accounts(&self) -> Result<Vec<Account>, String> {
        let mut c = self.conn()?;
        let rows: Vec<(u32, String, String, Option<u32>, u32)> = c
            .query(
                "SELECT a.id, a.email, DATE_FORMAT(a.createTime, '%Y-%m-%d %H:%i'), \
                 (SELECT MAX(r.roleId) FROM nexus_forever_auth.account_role r WHERE r.id = a.id), \
                 (SELECT COUNT(*) FROM nexus_forever_character.`character` ch WHERE ch.accountId = a.id AND ch.deleteTime IS NULL) \
                 FROM nexus_forever_auth.account a ORDER BY a.id",
            )
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|(id, email, created, role, characters)| Account { id, email, created, role: role_label(role.unwrap_or(1)).into(), characters })
            .collect())
    }

    pub fn list_characters(&self) -> Result<Vec<CharacterRow>, String> {
        let mut c = self.conn()?;
        let rows: Vec<(u64, u32, String, u32, u32, u32, u32, Option<String>)> = c
            .query(
                "SELECT id, accountId, name, level, class, race, isOnline, DATE_FORMAT(lastOnline, '%Y-%m-%d %H:%i') \
                 FROM nexus_forever_character.`character` WHERE deleteTime IS NULL ORDER BY accountId, name",
            )
            .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|(id, account_id, name, level, class, race, online, last)| CharacterRow { id, account_id, name, level, class, race, online: online != 0, last_online: last.unwrap_or_default() })
            .collect())
    }

    pub fn create_account(&self, email: &str, password: &str, role: u32) -> Result<(), String> {
        let email = email.trim().to_lowercase();
        if email.is_empty() || password.is_empty() {
            return Err("adresse et mot de passe obligatoires".into());
        }
        if email.chars().any(char::is_whitespace) {
            return Err("l'adresse ne doit pas contenir d'espace".into());
        }
        let mut c = self.conn()?;
        let exists: Option<u32> = c.exec_first("SELECT id FROM nexus_forever_auth.account WHERE email = ?", (&email,)).map_err(|e| e.to_string())?;
        if exists.is_some() {
            return Err(format!("le compte {email} existe déjà"));
        }
        let (s, v) = crate::srp6::salt_and_verifier(&email, password);
        let mut tx = c.start_transaction(mysql::TxOpts::default()).map_err(|e| e.to_string())?;
        tx.exec_drop("INSERT INTO nexus_forever_auth.account (email, s, v, gameToken, sessionKey, createTime) VALUES (?, ?, ?, '', '', NOW())", (&email, &s, &v))
            .map_err(|e| e.to_string())?;
        let id = tx.last_insert_id().ok_or("identifiant du compte introuvable")?;
        tx.exec_drop("INSERT INTO nexus_forever_auth.account_role (id, roleId) VALUES (?, ?)", (id, role)).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        crate::util::log(format!("compte créé : {email} (rôle {})", role_label(role)));
        Ok(())
    }

    pub fn set_password(&self, id: u32, password: &str) -> Result<(), String> {
        if password.is_empty() {
            return Err("mot de passe vide".into());
        }
        let mut c = self.conn()?;
        let email: String = c.exec_first("SELECT email FROM nexus_forever_auth.account WHERE id = ?", (id,)).map_err(|e| e.to_string())?.ok_or("compte introuvable")?;
        let (s, v) = crate::srp6::salt_and_verifier(&email, password);
        // les jetons de session sont effacés : le client devra se reconnecter avec le nouveau mot de passe
        c.exec_drop("UPDATE nexus_forever_auth.account SET s = ?, v = ?, gameToken = '', sessionKey = '' WHERE id = ?", (&s, &v, id)).map_err(|e| e.to_string())?;
        crate::util::log(format!("mot de passe changé : {email}"));
        Ok(())
    }

    pub fn set_role(&self, id: u32, role: u32) -> Result<(), String> {
        let mut c = self.conn()?;
        c.exec_drop("DELETE FROM nexus_forever_auth.account_role WHERE id = ?", (id,)).map_err(|e| e.to_string())?;
        c.exec_drop("INSERT INTO nexus_forever_auth.account_role (id, roleId) VALUES (?, ?)", (id, role)).map_err(|e| e.to_string())?;
        crate::util::log(format!("rôle du compte {id} : {}", role_label(role)));
        Ok(())
    }

    /// Supprime le compte et tous ses personnages (les tables liées sont en cascade, sauf les résidences).
    pub fn delete_account(&self, id: u32) -> Result<(), String> {
        let mut c = self.conn()?;
        let email: String = c.exec_first("SELECT email FROM nexus_forever_auth.account WHERE id = ?", (id,)).map_err(|e| e.to_string())?.ok_or("compte introuvable")?;
        let online: u32 = c
            .exec_first("SELECT COUNT(*) FROM nexus_forever_character.`character` WHERE accountId = ? AND isOnline <> 0", (id,))
            .map_err(|e| e.to_string())?
            .unwrap_or(0);
        if online > 0 {
            return Err("un personnage de ce compte est connecté : déconnecte-le d'abord".into());
        }
        let mut tx = c.start_transaction(mysql::TxOpts::default()).map_err(|e| e.to_string())?;
        // pas de DELETE multi-tables avec alias : MariaDB exige alors une base par défaut (erreur 1046)
        tx.exec_drop(
            "DELETE FROM nexus_forever_character.residence WHERE ownerId IN (SELECT id FROM nexus_forever_character.`character` WHERE accountId = ?)",
            (id,),
        )
        .map_err(|e| e.to_string())?;
        tx.exec_drop("DELETE FROM nexus_forever_character.`character` WHERE accountId = ?", (id,)).map_err(|e| e.to_string())?;
        tx.exec_drop("DELETE FROM nexus_forever_auth.account WHERE id = ?", (id,)).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        crate::util::log(format!("compte supprimé : {email} (et ses personnages)"));
        Ok(())
    }

    /// Nom du royaume affiché par le client, adresse locale et port du serveur de monde.
    pub fn update_realm(&self, name: &str) -> Result<(), String> {
        let mut c = self.conn()?;
        c.exec_drop(
            "UPDATE nexus_forever_auth.server SET name = ?, host = '127.0.0.1', port = ? WHERE id = 1",
            (name.chars().take(64).collect::<String>(), paths::WORLD_PORT),
        )
        .map_err(|e| e.to_string())
    }

    /// Complète les messages d'accueil du royaume (`server_message`) pour le client français, sans toucher aux textes
    /// existants. Renvoie le nombre de lignes ajoutées. Voir `missing_french_messages`.
    pub fn ensure_realm_messages(&self) -> Result<usize, String> {
        let mut c = self.conn()?;
        let rows: Vec<(u8, u8, String)> =
            c.query("SELECT `index`, language, message FROM nexus_forever_auth.server_message").map_err(|e| e.to_string())?;
        let missing = missing_french_messages(&rows);
        for (index, message) in &missing {
            c.exec_drop(
                "INSERT IGNORE INTO nexus_forever_auth.server_message (`index`, language, message) VALUES (?, ?, ?)",
                (index, LANGUAGE_FRENCH, message),
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(missing.len())
    }
    // ---------------------------------------------------------------- export / import

    /// Export cohérent d'une base (--single-transaction : tables InnoDB).
    pub fn dump(&self, short_db: &str, out: &Path) -> Result<(), String> {
        let file = std::fs::File::create(out).map_err(|e| format!("{} : {e}", out.display()))?;
        let res = Command::new(self.layout.mariadb_bin().join("mariadb-dump.exe"))
            .args(["--host=127.0.0.1", &format!("--port={DB_PORT}"), "--user=root"])
            .arg(format!("--password={}", self.creds.root_password))
            .args(["--single-transaction", "--routines", "--triggers", "--hex-blob", "--default-character-set=utf8mb4", "--databases"])
            .arg(paths::db_name(short_db))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(file)
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| crate::util::spawn_error("mariadb-dump", &e))?;
        if !res.status.success() {
            return Err(format!("mariadb-dump {short_db} : {}", String::from_utf8_lossy(&res.stderr).trim()));
        }
        Ok(())
    }

    /// Recrée une base depuis un export de `dump` (qui contient CREATE DATABASE / USE).
    pub fn import(&self, short_db: &str, file: &Path) -> Result<(), String> {
        let name = paths::db_name(short_db);
        {
            let mut c = self.root_conn()?;
            c.query_drop(format!("DROP DATABASE IF EXISTS `{name}`")).map_err(|e| e.to_string())?;
        }
        let input = std::fs::File::open(file).map_err(|e| format!("{} : {e}", file.display()))?;
        let res = Command::new(self.layout.mariadb_bin().join("mariadb.exe"))
            .args(["--host=127.0.0.1", &format!("--port={DB_PORT}"), "--user=root", "--default-character-set=utf8mb4"])
            .arg(format!("--password={}", self.creds.root_password))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(input)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| crate::util::spawn_error("mariadb", &e))?;
        if !res.status.success() {
            return Err(format!("import {short_db} : {}", String::from_utf8_lossy(&res.stderr).trim()));
        }
        self.ensure_schema()?;
        Ok(())
    }
}

/// Langue française dans les listes de textes du serveur (0 anglais, 1 allemand, 2 français).
const LANGUAGE_FRENCH: u8 = 2;

/// Messages d'accueil à ajouter en français : (index, texte).
///
/// NexusForever ne fournit que l'anglais et l'allemand et envoie une liste de textes qui s'arrête à la plus grande langue
/// présente. Le client français lit la 3e case sans contrôler la longueur (`GetLastRealmMessages`, écran des
/// personnages) : avec deux textes, il lit hors de la liste et plante de façon aléatoire (Access violation, `OnLoad`).
/// Un texte vide suffit : le client affiche alors celui de la première langue.
fn missing_french_messages(rows: &[(u8, u8, String)]) -> Vec<(u8, String)> {
    let mut indexes: Vec<u8> = rows.iter().map(|r| r.0).collect();
    indexes.sort_unstable();
    indexes.dedup();
    indexes
        .into_iter()
        .filter(|i| !rows.iter().any(|r| r.0 == *i && r.1 >= LANGUAGE_FRENCH))
        .map(|i| {
            let stock = rows.iter().any(|r| r.0 == i && r.1 == 0 && r.2.starts_with("Welcome to this NexusForever server!"));
            let text = if stock { "Bienvenue sur ce serveur NexusForever !\r\nSite : https://github.com/NexusForever/NexusForever" } else { "" };
            (i, text.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn french_realm_message_is_added_only_when_the_list_is_too_short() {
        let row = |i: u8, l: u8, m: &str| (i, l, m.to_string());
        // base d'origine de NexusForever : anglais et allemand seulement
        let stock = [row(0, 0, "Welcome to this NexusForever server!\r\nVisit: x"), row(0, 1, "Willkommen")];
        let added = super::missing_french_messages(&stock);
        assert_eq!(added.len(), 1);
        assert!(added[0].0 == 0 && added[0].1.starts_with("Bienvenue"));
        // texte personnalisé : case vide, le client reprend la première langue
        assert_eq!(super::missing_french_messages(&[row(3, 0, "Hello")]), [(3, String::new())]);
        // déjà complet, ou aucun message : rien à faire
        assert!(super::missing_french_messages(&[row(0, 0, "Hello"), row(0, 2, "Salut")]).is_empty());
        assert!(super::missing_french_messages(&[]).is_empty());
    }

    #[test]
    fn roles_round_trip() {
        assert_eq!(super::role_id("administrator"), 3);
        assert_eq!(super::role_label(2), "Maître de jeu");
        assert_eq!(super::role_id("inconnu"), 1);
    }
}
