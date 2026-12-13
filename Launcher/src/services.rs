//! Serveurs NexusForever : définitions, configuration générée (JSON à côté de chaque exécutable, à partir du modèle
//! `.example.json` livré), lancement sans fenêtre avec capture du journal, santé, arrêt propre.

use crate::paths::{self, Layout};
use crate::settings::{DbCredentials, Settings};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct ServiceDef {
    /// Dossier dans Server\bin, nom du journal et de la file de messages.
    pub key: &'static str,
    pub label: &'static str,
    pub exe: &'static str,
    pub json: &'static str,
    pub port: Option<u16>,
    /// Ordre de démarrage : 1 authentification et API, 2 serveurs abonnés aux messages, 3 monde.
    pub stage: u8,
}

pub const SERVICES: [ServiceDef; 9] = [
    ServiceDef { key: "StsServer", label: "Connexion (STS)", exe: "NexusForever.StsServer.exe", json: "StsServer.json", port: Some(paths::STS_PORT), stage: 1 },
    ServiceDef { key: "AuthServer", label: "Authentification", exe: "NexusForever.AuthServer.exe", json: "AuthServer.json", port: Some(paths::AUTH_PORT), stage: 1 },
    ServiceDef { key: "AccountAPI", label: "API des comptes", exe: "NexusForever.API.Account.exe", json: "AccountAPI.json", port: Some(paths::ACCOUNT_API_PORT), stage: 1 },
    ServiceDef {
        key: "CharacterAPI",
        label: "API des personnages",
        exe: "NexusForever.API.Character.exe",
        json: "CharacterAPI.json",
        port: Some(paths::CHARACTER_API_PORT),
        stage: 1,
    },
    ServiceDef { key: "CharacterServer", label: "Personnages (/qui)", exe: "NexusForever.Server.Character.exe", json: "CharacterServer.json", port: None, stage: 2 },
    ServiceDef { key: "ChatServer", label: "Discussion", exe: "NexusForever.Server.ChatServer.exe", json: "ChatServer.json", port: None, stage: 2 },
    ServiceDef { key: "FriendshipServer", label: "Amis", exe: "NexusForever.Server.Friendship.exe", json: "FriendshipServer.json", port: None, stage: 2 },
    ServiceDef { key: "GroupServer", label: "Groupes", exe: "NexusForever.Server.GroupServer.exe", json: "GroupServer.json", port: None, stage: 2 },
    ServiceDef { key: "WorldServer", label: "Monde", exe: "NexusForever.WorldServer.exe", json: "WorldServer.json", port: Some(paths::WORLD_PORT), stage: 3 },
];

pub const MIGRATIONS_DIR: &str = "DatabaseMigrations";
pub const MIGRATIONS_EXE: &str = "NexusForever.Aspire.Database.Migrations.exe";

pub fn def(key: &str) -> Option<&'static ServiceDef> {
    SERVICES.iter().find(|d| d.key == key)
}

/// Serveurs de connexion que le réglage « connexion externe » laisse arrêtés (remplacés par StarCore).
pub fn is_login(key: &str) -> bool {
    matches!(key, "StsServer" | "AuthServer")
}

pub fn exe_path(layout: &Layout, d: &ServiceDef) -> PathBuf {
    layout.service_dir(d.key).join(d.exe)
}

// ------------------------------------------------------------------ configuration

fn merge(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                // les clés du modèle n'ont pas toujours la même casse (« urls » / « Urls ») : on remplace l'existante
                let existing = b.keys().find(|bk| bk.eq_ignore_ascii_case(&k)).cloned();
                match existing {
                    Some(ek) => merge(b.get_mut(&ek).unwrap(), v),
                    None => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (b, o) => *b = o,
    }
}

fn database(creds: &DbCredentials, short: &str) -> Value {
    json!({ "ConnectionString": creds.connection_string(short), "Provider": "MySql" })
}

fn broker(layout: &Layout, queue: &str) -> Value {
    json!({ "Broker": "FileSystem", "ConnectionString": layout.broker().display().to_string(), "InputQueue": queue })
}

fn game_table(layout: &Layout) -> Value {
    json!({ "GameTablePath": layout.tbl_dir().display().to_string(), "Cache": { "UseCache": true, "CachePath": layout.cache_dir().display().to_string() } })
}

fn api(port: u16) -> Value {
    json!({ "Host": format!("http://127.0.0.1:{port}") })
}

/// Valeurs gérées par le launcher pour un service (adresses locales, bases, chemins, réglages du royaume).
pub fn managed_config(layout: &Layout, creds: &DbCredentials, settings: &Settings, d: &ServiceDef) -> Value {
    match d.key {
        "AuthServer" | "StsServer" => json!({
            "Network": { "Host": "127.0.0.1", "Port": d.port.unwrap() },
            "Database": { "Auth": database(creds, "auth") }
        }),
        "AccountAPI" => json!({
            "urls": format!("http://127.0.0.1:{}", paths::ACCOUNT_API_PORT),
            "Database": { "Auth": database(creds, "auth") }
        }),
        "CharacterAPI" => json!({
            "urls": format!("http://127.0.0.1:{}", paths::CHARACTER_API_PORT),
            "Database": {
                "Auth": database(creds, "auth"),
                "Character": [ { "RealmId": 1, "ConnectionString": creds.connection_string("character"), "Provider": "MySql" } ]
            }
        }),
        "CharacterServer" => json!({
            "Network": { "Internal": broker(layout, d.key) },
            "Database": { "Query": database(creds, "query") },
            "API": { "Character": api(paths::CHARACTER_API_PORT) }
        }),
        "ChatServer" => json!({
            "Network": { "Internal": broker(layout, d.key) },
            "Database": { "Chat": database(creds, "chat") },
            "API": { "Character": api(paths::CHARACTER_API_PORT) },
            "GameTable": game_table(layout)
        }),
        "FriendshipServer" => json!({
            "Network": { "Internal": broker(layout, d.key) },
            "Database": { "Friendship": database(creds, "friendship") },
            "API": { "Account": api(paths::ACCOUNT_API_PORT), "Character": api(paths::CHARACTER_API_PORT) },
            "GameTable": game_table(layout)
        }),
        "GroupServer" => json!({
            "Network": { "Internal": broker(layout, d.key) },
            "Database": { "Group": database(creds, "group") },
            "API": { "Character": api(paths::CHARACTER_API_PORT) }
        }),
        "WorldServer" => {
            let precache: Vec<u32> = if settings.precache_maps { vec![22, 51, 1061] } else { vec![] };
            json!({
                "Urls": format!("http://127.0.0.1:{}", paths::WORLD_WEB_PORT),
                "Network": { "Host": "127.0.0.1", "Port": paths::WORLD_PORT, "Internal": broker(layout, "WorldServer_1") },
                "Database": { "Auth": database(creds, "auth"), "Character": database(creds, "character"), "World": database(creds, "world") },
                "GameTable": game_table(layout),
                "Realm": {
                    "Map": { "MapPath": layout.map_dir().display().to_string(), "PrecacheBaseMaps": precache.clone(), "PrecacheMapSpawns": precache },
                    "RealmId": 1,
                    "MessageOfTheDay": settings.motd,
                    "LengthOfInGameDay": settings.length_of_day.max(600),
                    "CrossFactionChat": settings.cross_faction_chat,
                    "MaxPlayers": settings.max_players.max(1),
                    "DefaultRole": settings.default_role
                },
                // scripts compilés (assemblages NexusForever.Script.*.dll du dossier) : pas de compilation à chaud
                "Script": { "Enable": true, "Directory": "", "Dynamic": { "Enable": false, "Directory": "" } }
            })
        }
        _ => json!({}),
    }
}

pub(crate) const NLOG_CONFIG: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<!-- Généré par StarHome à chaque démarrage : ne pas modifier. -->
<nlog xmlns="http://www.nlog-project.org/schemas/NLog.xsd" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
    <targets>
        <target name="console" xsi:type="Console" layout="[${uppercase:${level}}][${logger:shortName=true}] ${message} ${exception:format=tostring}"/>
    </targets>
    <rules>
        <logger name="*" minlevel="Info" writeTo="console"/>
    </rules>
</nlog>
"#;

/// Écrit `<Service>.json` (modèle .example.json + valeurs gérées) et `nlog.config` dans le dossier du service.
pub fn write_config(layout: &Layout, creds: &DbCredentials, settings: &Settings, d: &ServiceDef) -> Result<(), String> {
    let dir = layout.service_dir(d.key);
    let example = dir.join(d.json.replace(".json", ".example.json"));
    let mut cfg: Value = std::fs::read_to_string(&example)
        .ok()
        .and_then(|s| serde_json::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_else(|| json!({}));
    merge(&mut cfg, managed_config(layout, creds, settings, d));
    let text = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(d.json), text).map_err(|e| format!("{} : {e}", dir.join(d.json).display()))?;
    std::fs::write(dir.join("nlog.config"), NLOG_CONFIG).map_err(|e| e.to_string())
}

pub fn write_migrations_config(layout: &Layout) -> Result<(), String> {
    let dir = layout.service_dir(MIGRATIONS_DIR);
    let cfg = json!({ "WorldDatabase": { "Path": layout.worlddb().display().to_string() } });
    std::fs::write(dir.join("AspireMigrations.json"), serde_json::to_string_pretty(&cfg).unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("nlog.config"), NLOG_CONFIG).map_err(|e| e.to_string())
}

/// Vide les files de messages laissées par une session précédente (personne n'est connecté au démarrage) ;
/// les abonnements (`_subscriptions`) sont conservés, comme les liaisons durables d'un courtier.
pub fn purge_broker_queues(layout: &Layout) {
    if let Ok(rd) = std::fs::read_dir(layout.broker()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && e.file_name() != "_subscriptions" {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
    }
}

// ------------------------------------------------------------------ journaux

pub const LOG_CAPACITY: usize = 4000;

/// Dernières lignes de chaque service, pour l'onglet Journaux (les fichiers Logs\<service>.log gardent tout).
#[derive(Default)]
pub struct LogBook {
    pub lines: Mutex<BTreeMap<String, VecDeque<String>>>,
}

impl LogBook {
    pub fn push(&self, key: &str, line: String) {
        let mut m = self.lines.lock().unwrap();
        let q = m.entry(key.to_string()).or_default();
        if q.len() >= LOG_CAPACITY {
            q.pop_front();
        }
        q.push_back(line);
    }

    pub fn clear(&self, key: &str) {
        self.lines.lock().unwrap().remove(key);
    }

    pub fn snapshot(&self, key: &str) -> Vec<String> {
        self.lines.lock().unwrap().get(key).map(|q| q.iter().cloned().collect()).unwrap_or_default()
    }
}

/// Lit un flux du processus ligne à ligne : fichier journal, mémoire, et détection de « Application started ».
pub(crate) fn pump<R: std::io::Read + Send + 'static>(stream: R, key: String, file: Arc<Mutex<Option<std::fs::File>>>, book: Arc<LogBook>, ready: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let raw = String::from_utf8_lossy(&buf);
                    let line = crate::util::strip_ansi(raw.trim_end());
                    if line.trim().is_empty() {
                        continue;
                    }
                    if line.contains("Application started") {
                        ready.store(true, Ordering::SeqCst);
                    }
                    let stamped = format!("{} {line}", crate::util::time_hms());
                    if let Some(f) = file.lock().unwrap().as_mut() {
                        let _ = writeln!(f, "{} {line}", crate::util::datetime_readable());
                    }
                    book.push(&key, stamped);
                }
            }
        }
    })
}

// ------------------------------------------------------------------ processus

pub struct Running {
    pub key: &'static str,
    child: Child,
    pub pid: u32,
    pub started: Instant,
    pub ready: Arc<AtomicBool>,
}

impl Running {
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn exit_code(&mut self) -> Option<i32> {
        self.child.try_wait().ok().flatten().and_then(|s| s.code())
    }

    /// Arrêt propre (Ctrl+C), puis arrêt forcé passé le délai. Renvoie `true` si l'arrêt a été propre.
    pub fn stop(&mut self, timeout: Duration) -> bool {
        if !self.alive() {
            return true;
        }
        if crate::process::send_ctrl_c(self.pid) {
            let t = Instant::now();
            while t.elapsed() < timeout {
                if !self.alive() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        false
    }
}

pub(crate) fn dotnet_env(cmd: &mut Command, layout: &Layout) {
    let portable = layout.dotnet_dir();
    if portable.join("dotnet.exe").is_file() {
        cmd.env("DOTNET_ROOT", &portable);
    }
    cmd.env("DOTNET_CLI_TELEMETRY_OPTOUT", "1").env("DOTNET_NOLOGO", "1");
}

pub(crate) fn open_log(layout: &Layout, key: &str) -> Option<std::fs::File> {
    let _ = std::fs::create_dir_all(layout.logs());
    let path = layout.logs().join(format!("{key}.log"));
    if path.exists() {
        let _ = std::fs::rename(&path, layout.logs().join(format!("{key}.prev.log")));
    }
    std::fs::File::create(path).ok()
}

pub fn spawn(layout: &Layout, d: &'static ServiceDef, book: &Arc<LogBook>, job: Option<&crate::process::Job>) -> Result<Running, String> {
    let dir = layout.service_dir(d.key);
    let exe = dir.join(d.exe);
    if !exe.is_file() {
        return Err(format!("{} introuvable", exe.display()));
    }
    let mut cmd = Command::new(&exe);
    cmd.current_dir(&dir).creation_flags(crate::db::CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    dotnet_env(&mut cmd, layout);
    let mut child = cmd.spawn().map_err(|e| crate::util::spawn_error(d.exe, &e))?;
    if let Some(j) = job {
        j.assign(&child);
    }
    let ready = Arc::new(AtomicBool::new(false));
    let file = Arc::new(Mutex::new(open_log(layout, d.key)));
    book.push(d.key, format!("{} ===== démarrage de {} =====", crate::util::time_hms(), d.label));
    pump(child.stdout.take().unwrap(), d.key.to_string(), file.clone(), book.clone(), ready.clone());
    pump(child.stderr.take().unwrap(), d.key.to_string(), file, book.clone(), ready.clone());
    let pid = child.id();
    crate::util::log(format!("service {} lancé (pid {pid})", d.key));
    Ok(Running { key: d.key, child, pid, started: Instant::now(), ready })
}

/// Résultat des migrations : nombre de fichiers de la base monde appliqués et fichiers refusés.
#[derive(Clone, Debug, Default)]
pub struct MigrationReport {
    pub applied: Vec<String>,
    pub skipped: usize,
    pub failed: Vec<String>,
    pub errors: Vec<String>,
}

/// Lance l'outil de migration (schémas EF + fichiers de la base monde) et attend sa fin.
pub fn run_migrations(layout: &Layout, creds: &DbCredentials, book: &Arc<LogBook>, timeout: Duration) -> Result<MigrationReport, String> {
    write_migrations_config(layout)?;
    let dir = layout.service_dir(MIGRATIONS_DIR);
    let mut cmd = Command::new(dir.join(MIGRATIONS_EXE));
    cmd.current_dir(&dir).creation_flags(crate::db::CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    dotnet_env(&mut cmd, layout);
    for d in paths::DATABASES {
        cmd.env(format!("ConnectionStrings__{d}db"), creds.connection_string(d));
    }
    book.clear("Migrations");
    let mut child = cmd.spawn().map_err(|e| crate::util::spawn_error(MIGRATIONS_EXE, &e))?;
    let ready = Arc::new(AtomicBool::new(false));
    let file = Arc::new(Mutex::new(open_log(layout, "Migrations")));
    let readers = [
        pump(child.stdout.take().unwrap(), "Migrations".into(), file.clone(), book.clone(), ready.clone()),
        pump(child.stderr.take().unwrap(), "Migrations".into(), file, book.clone(), ready),
    ];
    let t = Instant::now();
    let status = loop {
        if let Ok(Some(s)) = child.try_wait() {
            break s;
        }
        if t.elapsed() > timeout {
            let _ = child.kill();
            return Err("les migrations n'ont pas abouti dans le délai imparti".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    for r in readers {
        let _ = r.join(); // fin de lecture des flux (fermés à la sortie du processus)
    }
    // le fichier complet, pas les lignes gardées en mémoire : EF Core y recopie le SQL des fichiers refusés
    // (des milliers de lignes) et le début du journal sortirait du tampon
    let text = std::fs::read(layout.logs().join("Migrations.log")).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let lines: Vec<String> = if text.is_empty() { book.snapshot("Migrations") } else { text.lines().map(str::to_string).collect() };
    let report = parse_migration_log(&lines);
    if !status.success() || !report.errors.is_empty() {
        return Err(format!(
            "échec des migrations (code {:?}) : {}",
            status.code(),
            report.errors.first().cloned().unwrap_or_else(|| "voir Logs\\Migrations.log".into())
        ));
    }
    Ok(report)
}

/// Un fichier de la base monde refusé (table absente de cette version du serveur…) n'est pas une erreur fatale :
/// l'outil le signale (« Failed executing DbCommand » d'EF Core, puis « Failed to apply … ») et continue avec les
/// suivants. Toute autre erreur l'est.
fn parse_migration_log(lines: &[String]) -> MigrationReport {
    let mut report = MigrationReport::default();
    let mut in_world_file = false;
    for l in lines {
        if l.contains("Applying world database migration: ") {
            in_world_file = true;
        } else if let Some(i) = l.find("Applied world database migration: ") {
            report.applied.push(l[i + 34..].trim().to_string());
            in_world_file = false;
        } else if l.contains("Skipping already applied world database migration") {
            report.skipped += 1;
        } else if let Some(i) = l.find("Failed to apply world database migration: ") {
            let rest = &l[i + 42..];
            report.failed.push(rest.split(" MySqlConnector").next().unwrap_or(rest).trim().to_string());
            in_world_file = false;
        } else if l.contains("[FATAL]") || (l.contains("[ERROR]") && !in_world_file) {
            report.errors.push(l.clone());
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_world_files_are_not_fatal() {
        let log: Vec<String> = [
            "[INFO][WorldDatabaseHostedService] Skipping already applied world database migration: Thayd.sql",
            "[INFO][WorldDatabaseHostedService] Applying world database migration: Shades Eve.sql",
            "[ERROR][Command] Failed executing DbCommand (63ms) [Parameters=[], CommandType='Text', CommandTimeout='30']",
            "[ERROR][WorldDatabaseHostedService] Failed to apply world database migration: Shades Eve.sql MySqlConnector.MySqlException (0x80004005): Table 'x' doesn't exist",
            "[INFO][WorldDatabaseHostedService] Applying world database migration: Algoroc.sql",
            "[INFO][WorldDatabaseHostedService] Applied world database migration: Algoroc.sql",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let r = parse_migration_log(&log);
        assert_eq!(r.skipped, 1);
        assert_eq!(r.applied, vec!["Algoroc.sql"]);
        assert_eq!(r.failed, vec!["Shades Eve.sql"]);
        assert!(r.errors.is_empty());
        let mut bad = log.clone();
        bad.push("[ERROR][Migrations] Connection refused".into());
        assert_eq!(parse_migration_log(&bad).errors.len(), 1);
    }

    #[test]
    fn managed_values_override_example_keys_case_insensitively() {
        let mut base = json!({ "urls": "http://localhost:4001", "Database": { "Auth": { "ConnectionString": "x", "Provider": "MySql" } }, "Other": 1 });
        merge(&mut base, json!({ "Urls": "http://127.0.0.1:4001", "Database": { "Auth": { "ConnectionString": "y" } } }));
        assert_eq!(base["urls"], "http://127.0.0.1:4001");
        assert_eq!(base["Database"]["Auth"]["ConnectionString"], "y");
        assert_eq!(base["Database"]["Auth"]["Provider"], "MySql");
        assert_eq!(base["Other"], 1);
    }

    #[test]
    fn every_service_listens_on_loopback_only() {
        let layout = Layout { root: PathBuf::from("C:\\StarHome") };
        let creds = DbCredentials { root_password: "r".into(), user: "u".into(), password: "p".into() };
        for d in &SERVICES {
            let text = managed_config(&layout, &creds, &Settings::default(), d).to_string();
            assert!(!text.contains("0.0.0.0") && !text.contains("localhost"), "{}: {text}", d.key);
        }
    }
}
