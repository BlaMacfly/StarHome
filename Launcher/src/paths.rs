//! Disposition des dossiers de l'installation StarHome et ports réseau (tous sur 127.0.0.1).

use std::path::{Path, PathBuf};

pub const DB_PORT: u16 = 3317;
pub const STS_PORT: u16 = 6600;
pub const AUTH_PORT: u16 = 23115;
pub const WORLD_PORT: u16 = 24000;
pub const WORLD_WEB_PORT: u16 = 5000;
pub const CHARACTER_API_PORT: u16 = 4000;
pub const ACCOUNT_API_PORT: u16 = 4001;

/// Les sept bases NexusForever. `world` est reconstituée depuis le dépôt worlddb ; les autres sont sauvegardées.
pub const DATABASES: [&str; 7] = ["auth", "character", "world", "chat", "friendship", "group", "query"];
pub const USER_DATABASES: [&str; 6] = ["auth", "character", "chat", "friendship", "group", "query"];

pub fn db_name(short: &str) -> String {
    format!("nexus_forever_{short}")
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    /// Racine : variable STARHOME_ROOT, sinon premier dossier parent de l'exécutable contenant `Server\bin`
    /// (le launcher peut être à la racine ou dans `Launcher\target\…` pendant le développement).
    pub fn detect() -> Layout {
        if let Ok(r) = std::env::var("STARHOME_ROOT") {
            return Layout { root: PathBuf::from(r) };
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let mut dir = exe.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d.join("Server").join("bin").is_dir() || d.join("Server").join("Database").is_dir() {
                return Layout { root: d };
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Layout { root: std::env::current_dir().unwrap_or_default() }
    }

    pub fn version() -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    pub fn server(&self) -> PathBuf {
        self.root.join("Server")
    }
    pub fn bin(&self) -> PathBuf {
        self.server().join("bin")
    }
    pub fn service_dir(&self, folder: &str) -> PathBuf {
        self.bin().join(folder)
    }
    pub fn build_info(&self) -> PathBuf {
        self.bin().join("build-info.json")
    }
    pub fn data(&self) -> PathBuf {
        self.server().join("Data")
    }
    pub fn map_dir(&self) -> PathBuf {
        self.data().join("map")
    }
    pub fn tbl_dir(&self) -> PathBuf {
        self.data().join("tbl")
    }
    pub fn cache_dir(&self) -> PathBuf {
        self.data().join("cache")
    }
    /// Dossier de travail de l'extraction : remplace `map` et `tbl` seulement une fois l'extraction réussie.
    pub fn data_staging(&self) -> PathBuf {
        self.server().join("Data.extraction")
    }
    /// Extracteur NexusForever.MapGenerator (tables, langues, cartes depuis les archives du client).
    pub fn mapgen_dir(&self) -> PathBuf {
        self.server().join("Tools").join("MapGenerator")
    }
    pub fn mariadb_dir(&self) -> PathBuf {
        self.server().join("Database").join("mariadb")
    }
    pub fn mariadb_bin(&self) -> PathBuf {
        self.mariadb_dir().join("bin")
    }
    /// Données de la base monde (dépôt NexusForever.WorldDatabase) : copie du package, sinon dossier de construction.
    pub fn worlddb(&self) -> PathBuf {
        let packaged = self.server().join("Database").join("worlddb");
        if packaged.is_dir() {
            return packaged;
        }
        self.root.join("nexusforever").join("worlddb")
    }
    pub fn server_config(&self) -> PathBuf {
        self.server().join("Config")
    }
    pub fn my_ini(&self) -> PathBuf {
        self.server_config().join("my.ini")
    }
    /// Runtime .NET portable facultatif (Server\dotnet\dotnet.exe) ; sinon celui de Windows.
    pub fn dotnet_dir(&self) -> PathBuf {
        self.server().join("dotnet")
    }
    pub fn user_data(&self) -> PathBuf {
        self.root.join("UserData")
    }
    pub fn db_data(&self) -> PathBuf {
        self.user_data().join("mariadb-data")
    }
    pub fn credentials_file(&self) -> PathBuf {
        self.user_data().join("db-credentials.json")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.user_data().join("settings.json")
    }
    pub fn state_file(&self) -> PathBuf {
        self.user_data().join("install-state.json")
    }
    pub fn backups(&self) -> PathBuf {
        self.user_data().join("Sauvegardes")
    }
    /// Files de messages internes (transport Rebus « système de fichiers », correctif 0001).
    pub fn broker(&self) -> PathBuf {
        self.user_data().join("broker")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("Logs")
    }
    pub fn launcher_log(&self) -> PathBuf {
        self.logs().join("launcher.log")
    }
    pub fn default_client_dir(&self) -> PathBuf {
        self.root.join("WildStar")
    }
}
