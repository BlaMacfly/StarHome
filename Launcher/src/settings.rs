//! Réglages utilisateur (UserData\settings.json) et identifiants SQL locaux (UserData\db-credentials.json).

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Dossier du client WildStar (contient Client64 et Patch) ; vide = dossier WildStar de l'installation.
    pub client_dir: String,
    /// Langue du client : auto (selon les archives présentes), fr, en, de.
    pub client_language: String,
    pub realm_name: String,
    pub motd: String,
    pub max_players: u32,
    pub cross_faction_chat: bool,
    /// Durée d'une journée en jeu, en secondes (12600 = 3 h 30 comme sur les serveurs officiels).
    pub length_of_day: u32,
    /// Rôle des comptes créés par le launcher : Player, GameMaster, Administrator.
    pub default_role: String,
    /// Cartes chargées dès le démarrage (démarrage plus long, premières connexions plus rapides).
    pub precache_maps: bool,
    pub last_account: String,
    pub auto_backup_on_game_exit: bool,
    pub auto_backups_kept: u32,
    /// Démarrer les services à l'ouverture du launcher.
    pub start_on_open: bool,
    /// Connexion externe : STS (6600) et Auth (23115) de NexusForever restent arrêtés, un autre programme
    /// (StarCore) les remplace sur les mêmes ports et la même base.
    pub external_login: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            client_dir: String::new(),
            client_language: "auto".into(),
            realm_name: "StarHome".into(),
            motd: "Bienvenue sur StarHome, ton serveur WildStar personnel !".into(),
            max_players: 50,
            cross_faction_chat: true,
            length_of_day: 12600,
            default_role: "Administrator".into(),
            precache_maps: false,
            last_account: String::new(),
            auto_backup_on_game_exit: true,
            auto_backups_kept: 10,
            start_on_open: false,
            external_login: false,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Settings {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("{} : {e}", path.display()))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DbCredentials {
    pub root_password: String,
    pub user: String,
    pub password: String,
}

impl DbCredentials {
    /// Identifiants existants, sinon générés (premier lancement) et enregistrés.
    pub fn load_or_create(path: &Path) -> Result<DbCredentials, String> {
        if let Ok(s) = std::fs::read_to_string(path) {
            // le fichier peut avoir été écrit par PowerShell avec une marque d'ordre des octets
            let s = s.trim_start_matches('\u{feff}');
            return serde_json::from_str(s).map_err(|e| format!("{} illisible : {e}", path.display()));
        }
        let creds = DbCredentials { root_password: crate::util::random_password(24), user: "nexusforever".into(), password: crate::util::random_password(24) };
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, serde_json::to_string_pretty(&creds).unwrap()).map_err(|e| e.to_string())?;
        Ok(creds)
    }

    pub fn connection_string(&self, short_db: &str) -> String {
        format!(
            "server=127.0.0.1;port={};user={};password={};database={}",
            crate::paths::DB_PORT,
            self.user,
            self.password,
            crate::paths::db_name(short_db)
        )
    }
}

/// État de l'installation : dernières migrations appliquées (commit du serveur, empreinte de la base monde).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallState {
    pub migrated_commit: String,
    pub worlddb_fingerprint: String,
    pub migrated_at: String,
}

impl InstallState {
    pub fn load(path: &Path) -> InstallState {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, path: &Path) {
        let _ = std::fs::write(path, serde_json::to_string_pretty(self).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_without_external_login_keep_nexusforever_login() {
        let s: Settings = serde_json::from_str(r#"{"realm_name":"Test","start_on_open":true}"#).unwrap();
        assert!(!s.external_login);
        assert_eq!(s.realm_name, "Test");
        assert!(s.start_on_open);
        let on: Settings = serde_json::from_str(r#"{"external_login":true}"#).unwrap();
        assert!(on.external_login);
    }
}