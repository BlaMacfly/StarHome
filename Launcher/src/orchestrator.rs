//! Orchestrateur : machine à états et thread de pilotage. L'interface envoie des `Command`, lit un `Snapshot`.
//!
//! Démarrage : contrôle de l'installation → données du jeu (extraites du client au premier lancement) →
//! MariaDB (initialisée au premier lancement) → bases et droits →
//! migrations si le serveur ou la base monde ont changé → royaume → configurations → étape 1 (STS, Auth, API),
//! étape 2 (Personnages, Discussion, Amis, Groupes : abonnés aux messages), étape 3 (Monde).

use crate::backup::{self, BackupInfo};
use crate::client::{self, ClientInfo};
use crate::console::ConsoleLine;
use crate::db::{self, Account, CharacterRow, MariaDb};
use crate::extract::{self, DataStatus};
use crate::paths::{self, Layout};
use crate::services::{self, LogBook, Running, SERVICES};
use crate::settings::{DbCredentials, InstallState, Settings};
use crate::util::log;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum State {
    NotInstalled,
    #[default]
    Stopped,
    Starting,
    Ready,
    Playing,
    Stopping,
    Busy,
    Error,
}

impl State {
    pub fn label(&self) -> &'static str {
        match self {
            State::NotInstalled => "INSTALLATION INCOMPLÈTE",
            State::Stopped => "SERVEUR ARRÊTÉ",
            State::Starting => "DÉMARRAGE…",
            State::Ready => "SERVEUR PRÊT",
            State::Playing => "JEU EN COURS",
            State::Stopping => "ARRÊT…",
            State::Busy => "OPÉRATION EN COURS…",
            State::Error => "ERREUR",
        }
    }
    pub fn is_busy(&self) -> bool {
        matches!(self, State::Starting | State::Stopping | State::Busy)
    }
    pub fn services_up(&self) -> bool {
        matches!(self, State::Ready | State::Playing)
    }
}

pub enum Command {
    StartAll,
    StopAll,
    Play,
    KillGame,
    RestartService(String),
    CreateAccount { email: String, password: String, role: u32 },
    DeleteAccount(u32),
    DeleteAccountByEmail(String),
    SetPassword(u32, String),
    SetRole(u32, u32),
    Refresh,
    Backup(String),
    Restore(PathBuf),
    DeleteBackup(PathBuf),
    Console(String),
    RunMigrations,
    /// Réextrait les tables et cartes depuis le client (serveur arrêté).
    ExtractData,
    /// Active ou non la connexion externe (STS et Auth remplacés par un autre programme, comme StarCore).
    SetExternalLogin(bool),
    Verify,
    SettingsChanged(Settings),
    /// Répond quand toutes les commandes envoyées avant elle sont traitées (mode sans fenêtre, tests).
    Barrier(Sender<()>),
    Shutdown,
}

#[derive(Clone, Debug, Default)]
pub struct ServiceStatus {
    pub key: &'static str,
    pub label: &'static str,
    pub port: Option<u16>,
    pub running: bool,
    pub ready: bool,
    pub pid: u32,
    pub uptime: u64,
    pub exit_code: Option<i32>,
    /// Remplacé par un serveur externe (connexion externe) : `ready` indique alors qu'un programme écoute sur son
    /// port (`pid`, `owner`).
    pub external: bool,
    /// Connexion externe : exécutable du programme à l'écoute (par exemple « starcore.exe »).
    pub owner: String,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub state: State,
    pub message: String,
    pub progress: f32,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub db_up: bool,
    pub services: Vec<ServiceStatus>,
    pub accounts: Vec<Account>,
    pub characters: Vec<CharacterRow>,
    pub client: ClientInfo,
    pub backups: Vec<BackupInfo>,
    pub console: Vec<ConsoleLine>,
    pub report: Option<String>,
    pub report_fresh: bool,
    pub components: Vec<(String, bool)>,
    pub world_info: String,
    pub data_ready: bool,
    pub data_info: String,
    pub online: u32,
    pub build: String,
    pub finished: bool,
}

pub struct Handles {
    pub shared: Arc<Mutex<Snapshot>>,
    pub book: Arc<LogBook>,
    pub tx: Sender<Command>,
    pub cancel: Arc<AtomicBool>,
    pub thread: std::thread::JoinHandle<()>,
}

pub fn spawn(layout: Layout, settings: Settings) -> Handles {
    let shared = Arc::new(Mutex::new(Snapshot::default()));
    let book = Arc::new(LogBook::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();
    let external_login = settings.external_login;
    let mut o = Orchestrator {
        layout,
        settings,
        external_login,
        external_up: Vec::new(),
        shared: shared.clone(),
        book: book.clone(),
        cancel: cancel.clone(),
        db: None,
        running: Vec::new(),
        job: crate::process::Job::new(),
        game: None,
        game_started: Instant::now(),
        state: State::Stopped,
        last_slow: Instant::now() - Duration::from_secs(60),
        last_external: Instant::now() - Duration::from_secs(60),
    };
    let thread = std::thread::Builder::new().name("orchestrateur".into()).spawn(move || o.run(rx)).expect("thread orchestrateur");
    Handles { shared, book, tx, cancel, thread }
}

struct Orchestrator {
    layout: Layout,
    settings: Settings,
    shared: Arc<Mutex<Snapshot>>,
    book: Arc<LogBook>,
    cancel: Arc<AtomicBool>,
    db: Option<MariaDb>,
    running: Vec<Running>,
    job: Option<crate::process::Job>,
    game: Option<client::GameProcess>,
    /// Lancement du jeu : une fermeture dans les secondes qui suivent signale un client qui a refusé ses arguments.
    game_started: Instant,
    state: State,
    last_slow: Instant,
    /// Connexion externe en vigueur : celle du dernier démarrage tant que les serveurs tournent, sinon le réglage.
    external_login: bool,
    /// Serveurs de connexion externes à l'écoute : clé du service remplacé, pid et exécutable du programme.
    external_up: Vec<(&'static str, u32, String)>,
    last_external: Instant,
}

impl Orchestrator {
    fn run(&mut self, rx: Receiver<Command>) {
        log(format!("launcher StarHome {} — racine {}", Layout::version(), self.layout.root.display()));
        self.initial_scan();
        loop {
            match rx.recv_timeout(Duration::from_millis(1500)) {
                Ok(Command::Shutdown) => {
                    self.shutdown();
                    break;
                }
                Ok(cmd) => self.handle(cmd),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    self.shutdown();
                    break;
                }
            }
            self.tick();
        }
        self.shared.lock().unwrap().finished = true;
    }

    // ------------------------------------------------------------ état publié

    fn set(&mut self, state: State, message: impl Into<String>, progress: f32) {
        self.state = state;
        let message = message.into();
        if !message.is_empty() {
            log(&message);
        }
        let mut s = self.shared.lock().unwrap();
        s.state = state;
        s.message = message;
        s.progress = progress;
        if !matches!(state, State::Error) {
            s.error = None;
        }
    }

    fn fail(&mut self, message: impl Into<String>) {
        let message = message.into();
        log(format!("ERREUR : {message}"));
        self.state = State::Error;
        let mut s = self.shared.lock().unwrap();
        s.state = State::Error;
        s.error = Some(message);
        s.progress = 0.0;
    }

    /// Erreur d'une opération ponctuelle : l'état (serveur prêt, arrêté…) ne change pas.
    fn op_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        log(format!("ERREUR : {message}"));
        self.shared.lock().unwrap().error = Some(message);
    }

    fn notice(&self, message: impl Into<String>) {
        let m = message.into();
        log(&m);
        self.shared.lock().unwrap().notice = Some(m);
    }

    fn report(&self, text: String) {
        let mut s = self.shared.lock().unwrap();
        s.report = Some(text);
        s.report_fresh = true;
    }

    fn publish_services(&mut self) {
        let mut list = Vec::new();
        for d in SERVICES.iter() {
            let mut st = ServiceStatus { key: d.key, label: d.label, port: d.port, ..Default::default() };
            if self.skipped(d.key) {
                st.external = true;
                if let Some((_, pid, owner)) = self.external_up.iter().find(|(k, _, _)| *k == d.key) {
                    st.ready = true;
                    st.pid = *pid;
                    st.owner = owner.clone();
                }
                list.push(st);
                continue;
            }
            if let Some(r) = self.running.iter_mut().find(|r| r.key == d.key) {
                st.running = r.alive();
                st.exit_code = if st.running { None } else { r.exit_code() };
                st.ready = st.running && r.ready.load(Ordering::SeqCst) && d.port.map(db::port_open).unwrap_or(true);
                st.pid = r.pid;
                st.uptime = r.started.elapsed().as_secs();
            }
            list.push(st);
        }
        self.shared.lock().unwrap().services = list;
    }

    /// Service laissé arrêté car remplacé par un serveur externe.
    fn skipped(&self, key: &str) -> bool {
        self.external_login && services::is_login(key)
    }

    /// Connexion externe : quels programmes écoutent sur les ports des serveurs remplacés, d'après la table TCP de
    /// Windows (aucune connexion vers StarCore, donc rien dans ses journaux : appelé toutes les 2 s par `tick`).
    /// Si la table est illisible, repli sur une connexion d'essai. Renvoie les serveurs absents.
    fn check_external(&mut self) -> Vec<&'static services::ServiceDef> {
        let listeners = crate::process::tcp_listeners();
        let mut up = Vec::new();
        let mut missing = Vec::new();
        for d in SERVICES.iter().filter(|d| self.skipped(d.key)) {
            let Some(port) = d.port else { continue };
            let found = match &listeners {
                Some(l) => l.iter().find(|(p, _)| *p == port).map(|(_, pid)| *pid),
                None => db::port_open(port).then_some(0),
            };
            match found {
                Some(pid) => {
                    // nom de l'exécutable gardé tant que le même processus écoute
                    let owner = match self.external_up.iter().find(|(k, p, _)| *k == d.key && *p == pid) {
                        Some((_, _, n)) => n.clone(),
                        None => crate::process::process_name(pid).unwrap_or_default(),
                    };
                    up.push((d.key, pid, owner));
                }
                None => missing.push(d),
            }
        }
        if up != self.external_up {
            self.external_up = up;
            self.publish_services();
        }
        missing
    }

    /// Suivi en direct de la connexion externe : journalise les changements et prévient quand StarCore arrive ou
    /// disparaît pendant que le serveur tourne.
    fn watch_external(&mut self) {
        let expected = SERVICES.iter().filter(|d| self.skipped(d.key)).count();
        if expected == 0 {
            return;
        }
        let before: Vec<(&'static str, u32)> = self.external_up.iter().map(|(k, p, _)| (*k, *p)).collect();
        let missing = self.check_external();
        let after: Vec<(&'static str, u32)> = self.external_up.iter().map(|(k, p, _)| (*k, *p)).collect();
        if before == after {
            return;
        }
        let who: Vec<String> = self.external_up.iter().map(|(k, p, n)| format!("{k} : {} (pid {p})", if n.is_empty() { "?" } else { n })).collect();
        log(format!("connexion externe : {}", if who.is_empty() { "plus aucun programme à l'écoute".to_string() } else { who.join(", ") }));
        if !self.state.services_up() {
            return;
        }
        if missing.is_empty() {
            let owner = self.external_up.first().map(|(_, _, n)| n.clone()).unwrap_or_default();
            self.notice(format!("Connexion externe : {} écoute sur 6600 et 23115, tu peux jouer.", if owner.is_empty() { "le serveur externe" } else { &owner }));
        } else if before.len() == expected {
            self.notice(format!("Connexion externe : plus rien n'écoute sur {} (StarCore arrêté ?).", Self::external_missing_text(&missing)));
        }
    }

    fn external_missing_text(missing: &[&services::ServiceDef]) -> String {
        missing.iter().map(|d| format!("{} ({})", d.port.unwrap_or(0), d.label)).collect::<Vec<_>>().join(", ")
    }

    fn refresh_accounts(&mut self) {
        let Some(db) = self.db.clone() else { return };
        if !db::port_open(paths::DB_PORT) {
            self.shared.lock().unwrap().db_up = false;
            return;
        }
        let accounts = db.list_accounts();
        let characters = db.list_characters().unwrap_or_default();
        let online = characters.iter().filter(|c| c.online).count() as u32;
        let mut s = self.shared.lock().unwrap();
        s.db_up = true;
        match accounts {
            Ok(a) => s.accounts = a,
            Err(e) => log(format!("liste des comptes : {e}")),
        }
        s.characters = characters;
        s.online = online;
    }

    fn refresh_backups(&self) {
        let list = backup::list(&self.layout);
        self.shared.lock().unwrap().backups = list;
    }

    fn refresh_client(&self) {
        let info = client::probe(&client::client_dir(&self.layout, &self.settings));
        self.shared.lock().unwrap().client = info;
        self.refresh_data();
    }

    fn refresh_data(&self) {
        let st = DataStatus::read(&self.layout);
        let info = if st.ready() {
            st.describe()
        } else if extract::mapgen_exe(&self.layout).is_file() {
            "à extraire du client au premier démarrage (≈ 5 min, une seule fois)".into()
        } else {
            "absentes (Server\\Data)".into()
        };
        let mut s = self.shared.lock().unwrap();
        s.data_ready = st.ready();
        s.data_info = info;
    }

    /// État au repos : installation incomplète si un composant manque, sinon arrêté.
    fn idle_state(&self) -> State {
        if self.components().iter().any(|(_, ok)| !ok) { State::NotInstalled } else { State::Stopped }
    }

    /// Extraction des tables et cartes depuis le client (NexusForever.MapGenerator), progression entre p0 et p1.
    fn extract_data(&mut self, state: State, p0: f32, p1: f32) -> Result<(), String> {
        let info = client::probe(&client::client_dir(&self.layout, &self.settings));
        self.shared.lock().unwrap().client = info.clone();
        self.set(state, "Extraction des données du client (une seule fois, ≈ 5 min)…", p0);
        let shared = self.shared.clone();
        let r = extract::run(&self.layout, &info, &self.book, self.job.as_ref(), &self.cancel, |f, msg| {
            let mut s = shared.lock().unwrap();
            s.state = state;
            s.message = msg;
            s.progress = p0 + (p1 - p0) * f;
        });
        self.refresh_data();
        let st = r?;
        self.notice(format!("Données du jeu extraites du client : {}.", st.describe()));
        Ok(())
    }

    // ------------------------------------------------------------ installation

    fn components(&self) -> Vec<(String, bool)> {
        let l = &self.layout;
        let mut c = Vec::new();
        for d in SERVICES.iter() {
            c.push((format!("Serveur {} ({})", d.label, d.key), services::exe_path(l, d).is_file()));
        }
        c.push(("Outil de migration des bases".into(), l.service_dir(services::MIGRATIONS_DIR).join(services::MIGRATIONS_EXE).is_file()));
        c.push(("MariaDB portable".into(), l.mariadb_bin().join("mariadbd.exe").is_file()));
        let data = DataStatus::read(l);
        let mapgen = extract::mapgen_exe(l).is_file();
        c.push(if data.ready() {
            (format!("Données du jeu ({})", data.describe()), true)
        } else if mapgen {
            ("Données du jeu : extraites du client au premier démarrage (≈ 5 min, 3,4 Go)".into(), true)
        } else {
            ("Données du jeu (Server\\Data) ou extracteur (Server\\Tools\\MapGenerator)".into(), false)
        });
        c.push(("Base monde (worlddb)".into(), l.worlddb().is_dir()));
        c
    }

    fn initial_scan(&mut self) {
        let comps = self.components();
        let missing = comps.iter().any(|(_, ok)| !ok);
        let build = backup::server_commit(&self.layout);
        {
            let mut s = self.shared.lock().unwrap();
            s.components = comps;
            s.build = build.chars().take(8).collect();
        }
        self.refresh_client();
        self.refresh_backups();
        self.publish_services();
        // base restée en marche (fermeture forcée du launcher) : on la reprend
        if self.layout.credentials_file().is_file() {
            if let Ok(creds) = DbCredentials::load_or_create(&self.layout.credentials_file()) {
                let db = MariaDb::new(self.layout.clone(), creds);
                if db.ping() {
                    log("base de données déjà en service : reprise");
                    self.db = Some(db);
                    self.refresh_accounts();
                    self.update_world_info();
                }
            }
        }
        // serveurs restés en marche d'une session précédente (le job les arrête normalement avec le launcher)
        let orphans: usize = SERVICES.iter().map(|d| crate::process::find_by_path(&services::exe_path(&self.layout, d)).len()).sum();
        if orphans > 0 {
            self.notice(format!("{orphans} serveur(s) d'une session précédente encore en marche : ils seront arrêtés au démarrage."));
        }
        if missing {
            self.set(State::NotInstalled, "Installation incomplète : voir les composants manquants sur l'accueil.", 0.0);
        } else {
            self.set(State::Stopped, "Prêt à démarrer.", 0.0);
            if self.settings.start_on_open {
                self.handle(Command::StartAll);
            }
        }
    }

    fn ensure_db(&mut self) -> Result<MariaDb, String> {
        if let Some(db) = &self.db {
            if db.ping() {
                return Ok(db.clone());
            }
        }
        let creds = DbCredentials::load_or_create(&self.layout.credentials_file())?;
        let db = MariaDb::new(self.layout.clone(), creds);
        if !db.is_initialized() {
            self.set(self.state, "Premier lancement : création de la base de données…", 0.06);
            db.write_my_ini()?;
            db.initialize()?;
        }
        db.start(Duration::from_secs(60))?;
        db.ensure_schema()?;
        self.db = Some(db.clone());
        self.shared.lock().unwrap().db_up = true;
        self.update_world_info();
        Ok(db)
    }

    /// Empreinte des fichiers de la base monde (chemin, taille, date) : un changement relance les migrations.
    fn worlddb_fingerprint(&self) -> String {
        fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        if e.file_name() != ".git" {
                            walk(&p, base, out);
                        }
                    } else if p.extension().map(|x| x.eq_ignore_ascii_case("sql")).unwrap_or(false) {
                        let m = e.metadata().ok();
                        let mtime = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                        out.push(format!("{}|{}|{mtime}", p.strip_prefix(base).unwrap_or(&p).display(), m.map(|m| m.len()).unwrap_or(0)));
                    }
                }
            }
        }
        let base = self.layout.worlddb();
        let mut items = Vec::new();
        walk(&base, &base, &mut items);
        items.sort();
        crate::util::sha256_hex(items.join("\n").as_bytes())
    }

    fn migrate(&mut self, db: &MariaDb, force: bool) -> Result<(), String> {
        let commit = backup::server_commit(&self.layout);
        let fp = self.worlddb_fingerprint();
        let st = InstallState::load(&self.layout.state_file());
        if !force && st.migrated_commit == commit && st.worlddb_fingerprint == fp && db.table_count("auth") > 0 {
            return Ok(());
        }
        self.set(self.state, "Mise à jour des bases : schémas et base monde (plusieurs minutes au premier lancement)…", 0.15);
        let report = services::run_migrations(&self.layout, db.creds(), &self.book, Duration::from_secs(1800))?;
        let mut msg = format!("Migrations terminées : {} fichier(s) de la base monde appliqué(s), {} déjà à jour.", report.applied.len(), report.skipped);
        if !report.failed.is_empty() {
            msg.push_str(&format!(
                " Contenus incompatibles avec cette version du serveur (ignorés) : {}.",
                report.failed.iter().map(|f| f.trim_end_matches(".sql")).collect::<Vec<_>>().join(", ")
            ));
        }
        self.notice(msg);
        InstallState { migrated_commit: commit, worlddb_fingerprint: fp, migrated_at: crate::util::datetime_readable() }.save(&self.layout.state_file());
        self.update_world_info();
        Ok(())
    }

    fn update_world_info(&self) {
        if let Some(db) = &self.db {
            let n = db.world_entity_count();
            self.shared.lock().unwrap().world_info = format!("{} entités", group_thousands(n));
        }
    }

    // ------------------------------------------------------------ services

    fn service_ready(&mut self, key: &str) -> Result<bool, String> {
        let def = services::def(key).unwrap();
        let r = self.running.iter_mut().find(|r| r.key == key).ok_or("service non lancé")?;
        if !r.alive() {
            let code = r.exit_code();
            return Err(format!("le service {} s'est arrêté (code {:?}) : voir Logs\\{}.log", def.label, code, def.key));
        }
        Ok(r.ready.load(Ordering::SeqCst) && def.port.map(db::port_open).unwrap_or(true))
    }

    fn spawn_service(&mut self, d: &'static services::ServiceDef) -> Result<(), String> {
        let creds = self.db.as_ref().map(|d| d.creds().clone()).ok_or("base non démarrée")?;
        services::write_config(&self.layout, &creds, &self.settings, d)?;
        self.running.retain(|r| r.key != d.key);
        let r = services::spawn(&self.layout, d, &self.book, self.job.as_ref())?;
        self.running.push(r);
        Ok(())
    }

    fn wait_ready(&mut self, keys: &[&'static str], timeout: Duration, p0: f32, p1: f32, what: &str) -> Result<(), String> {
        let t = Instant::now();
        loop {
            if self.cancel.load(Ordering::SeqCst) {
                return Err("démarrage annulé".into());
            }
            let mut ready = 0;
            for k in keys {
                if self.service_ready(k)? {
                    ready += 1;
                }
            }
            let frac = (t.elapsed().as_secs_f32() / timeout.as_secs_f32()).min(1.0);
            self.set(State::Starting, format!("{what} ({ready}/{} prêts)", keys.len()), p0 + (p1 - p0) * frac.max(ready as f32 / keys.len() as f32));
            self.publish_services();
            if ready == keys.len() {
                return Ok(());
            }
            if t.elapsed() > timeout {
                let late: Vec<&str> = keys.iter().copied().filter(|k| !self.service_ready(k).unwrap_or(false)).collect();
                return Err(format!("délai dépassé pour : {}", late.join(", ")));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn start_all(&mut self) -> Result<(), String> {
        if self.state.services_up() {
            return Ok(());
        }
        self.cancel.store(false, Ordering::SeqCst);
        self.shared.lock().unwrap().notice = None;
        self.external_login = self.settings.external_login;
        self.external_up.clear();
        self.set(State::Starting, "Vérification de l'installation…", 0.02);
        let comps = self.components();
        let missing: Vec<String> = comps.iter().filter(|(_, ok)| !ok).map(|(n, _)| n.clone()).collect();
        self.shared.lock().unwrap().components = comps;
        if !missing.is_empty() {
            return Err(format!("composants manquants : {}", missing.join(" ; ")));
        }
        if !DataStatus::read(&self.layout).ready() {
            // premier démarrage d'un package : phase à part, la progression repart ensuite de zéro
            self.extract_data(State::Starting, 0.0, 1.0)?;
            let comps = self.components();
            self.shared.lock().unwrap().components = comps;
        }
        self.set(State::Starting, "Démarrage de la base de données…", 0.06);
        let db = self.ensure_db()?;
        self.migrate(&db, false)?;
        db.update_realm(&self.settings.realm_name)?;
        // sans texte français, le client plante à l'écran des personnages
        let added = db.ensure_realm_messages()?;
        if added > 0 {
            log(format!("message d'accueil du royaume complété en français ({added})"));
        }
        self.refresh_accounts();

        // serveurs d'une session précédente (mêmes exécutables) : arrêtés avant de relancer
        for d in SERVICES.iter() {
            for pid in crate::process::find_by_path(&services::exe_path(&self.layout, d)) {
                log(format!("ancien processus {} (pid {pid}) arrêté", d.key));
                crate::process::kill_pid(pid);
            }
        }
        std::thread::sleep(Duration::from_millis(300));
        // en connexion externe, 6600 et 23115 appartiennent au serveur externe : pas de contrôle
        for d in SERVICES.iter().filter(|d| !self.skipped(d.key)) {
            if let Some(p) = d.port {
                if db::port_open(p) {
                    let hint = if services::is_login(d.key) { " (StarCore ? active « Connexion externe » dans Paramètres)" } else { "" };
                    return Err(format!("le port {p} ({}) est déjà utilisé par un autre programme{hint}", d.label));
                }
            }
        }
        if db::port_open(paths::WORLD_WEB_PORT) {
            return Err(format!("le port {} (console web du monde) est déjà utilisé par un autre programme", paths::WORLD_WEB_PORT));
        }
        services::purge_broker_queues(&self.layout);

        let stages: [(u8, &str, u64, f32, f32); 3] = [
            (1, "Connexion, authentification et API", 120, 0.25, 0.45),
            (2, "Personnages, discussion, amis, groupes", 120, 0.45, 0.6),
            (3, "Serveur de monde : tables du jeu et cartes", 300, 0.6, 0.98),
        ];
        for (stage, what, secs, p0, p1) in stages {
            let defs: Vec<&'static services::ServiceDef> = SERVICES.iter().filter(|d| d.stage == stage && !self.skipped(d.key)).collect();
            for d in &defs {
                self.spawn_service(d)?;
            }
            let keys: Vec<&'static str> = defs.iter().map(|d| d.key).collect();
            self.wait_ready(&keys, Duration::from_secs(secs), p0, p1, what)?;
        }
        self.publish_services();
        if self.external_login {
            let missing = self.check_external();
            self.set(State::Ready, "Serveur prêt : connexion et authentification par le serveur externe (6600, 23115).", 1.0);
            if !missing.is_empty() {
                self.notice(format!(
                    "Connexion externe : rien n'écoute encore sur {}. Lance StarCore (starcore run) avant de jouer.",
                    Self::external_missing_text(&missing)
                ));
            }
        } else {
            self.set(State::Ready, "Serveur prêt : tu peux jouer.", 1.0);
        }
        Ok(())
    }

    /// Arrête les serveurs .NET dans l'ordre inverse du démarrage (monde d'abord, pour qu'il enregistre les joueurs).
    fn stop_services(&mut self) {
        if self.running.is_empty() {
            return;
        }
        for (stage, timeout) in [(3u8, 45u64), (2, 15), (1, 15)] {
            let keys: Vec<&str> = SERVICES.iter().filter(|d| d.stage == stage).map(|d| d.key).collect();
            for r in self.running.iter_mut().filter(|r| keys.contains(&r.key)) {
                let clean = r.stop(Duration::from_secs(timeout));
                log(format!("service {} arrêté{}", r.key, if clean { "" } else { " (forcé)" }));
                self.book.push(r.key, format!("{} ===== arrêt{} =====", crate::util::time_hms(), if clean { "" } else { " forcé" }));
            }
        }
        self.running.clear();
        self.external_login = self.settings.external_login;
        self.external_up.clear();
        self.publish_services();
    }

    fn stop_all(&mut self) {
        self.set(State::Stopping, "Arrêt des serveurs…", 0.5);
        self.stop_services();
        if let Some(db) = self.db.clone() {
            self.set(State::Stopping, "Arrêt de la base de données…", 0.85);
            if let Err(e) = db.stop(Duration::from_secs(60)) {
                log(e);
            }
            self.shared.lock().unwrap().db_up = false;
        }
        self.set(State::Stopped, "Serveur arrêté.", 0.0);
    }

    fn restart_service(&mut self, key: &str) -> Result<(), String> {
        let d = services::def(key).ok_or("service inconnu")?;
        if !self.state.services_up() {
            return Err("le serveur n'est pas démarré".into());
        }
        if key == "WorldServer" && self.game_running() {
            return Err("ferme d'abord le jeu avant de redémarrer le serveur de monde".into());
        }
        let prev = self.state;
        self.set(State::Busy, format!("Redémarrage : {}…", d.label), 0.3);
        if let Some(r) = self.running.iter_mut().find(|r| r.key == key) {
            r.stop(Duration::from_secs(45));
        }
        self.spawn_service(d)?;
        self.wait_ready(&[d.key], Duration::from_secs(if key == "WorldServer" { 300 } else { 120 }), 0.3, 0.95, &format!("Redémarrage : {}", d.label))?;
        self.shared.lock().unwrap().notice = None;
        self.set(prev, format!("{} redémarré.", d.label), 1.0);
        Ok(())
    }

    fn game_running(&mut self) -> bool {
        match self.game.as_ref() {
            Some(g) => g.try_wait().is_none(),
            None => false,
        }
    }

    fn play(&mut self) -> Result<(), String> {
        if self.game_running() {
            return Err("le jeu est déjà lancé".into());
        }
        let info = client::probe(&client::client_dir(&self.layout, &self.settings));
        if let Some(p) = info.problem() {
            return Err(format!("client WildStar : {p}"));
        }
        if !self.state.services_up() {
            self.start_all()?;
        }
        if self.shared.lock().unwrap().accounts.is_empty() {
            return Err("aucun compte : crée d'abord ton compte dans l'onglet Comptes".into());
        }
        if self.external_login {
            let missing = self.check_external();
            if !missing.is_empty() {
                return Err(format!(
                    "connexion externe activée mais rien n'écoute sur {} : lance StarCore (starcore run) ou désactive « Connexion externe » dans Paramètres",
                    Self::external_missing_text(&missing)
                ));
            }
        }
        let lang = info.language(&self.settings.client_language);
        let child = client::launch(&info, &lang)?;
        log(format!("client lancé (langue {lang}, pid {})", child.id()));
        self.game = Some(child);
        self.game_started = Instant::now();
        self.set(State::Playing, "Jeu lancé : connecte-toi avec l'adresse et le mot de passe de ton compte.", 1.0);
        Ok(())
    }

    // ------------------------------------------------------------ surveillance

    fn tick(&mut self) {
        if !self.running.is_empty() {
            self.publish_services();
            // un serveur s'est arrêté seul pendant le jeu
            if self.state.services_up() {
                let mut dead = Vec::new();
                for r in self.running.iter_mut() {
                    if !r.alive() {
                        dead.push((r.key, r.exit_code()));
                    }
                }
                if !dead.is_empty() {
                    let names: Vec<String> = dead.iter().map(|(k, c)| format!("{} (code {:?})", services::def(k).map(|d| d.label).unwrap_or(k), c)).collect();
                    let critical = dead.iter().any(|(k, _)| matches!(*k, "WorldServer" | "StsServer" | "AuthServer"));
                    self.running.retain_mut(|r| r.alive());
                    let msg = format!("Serveur arrêté de façon inattendue : {}. Voir l'onglet Journaux.", names.join(", "));
                    if critical {
                        self.fail(msg);
                    } else {
                        self.notice(msg + " Redémarre-le depuis l'onglet Services.");
                    }
                }
            }
        }
        if self.state == State::Playing && !self.game_running() {
            let code = self.game.take().and_then(|g| g.try_wait());
            let after = self.game_started.elapsed();
            if after < Duration::from_secs(20) {
                // fermé aussitôt : le client a refusé ses arguments ou n'a pas pu démarrer ; pas de partie, pas de sauvegarde
                let info = client::probe(&client::client_dir(&self.layout, &self.settings));
                let mut relaunched = Vec::new();
                for pid in crate::process::find_by_path(&client::original_launcher(&info)) {
                    if crate::process::kill_pid(pid) {
                        relaunched.push(pid);
                    }
                }
                self.set(State::Ready, "Le jeu s'est fermé aussitôt après son lancement.", 1.0);
                let mut msg = format!("le jeu s'est fermé {} s après son lancement (code {})", after.as_secs(), code.map(|c| c.to_string()).unwrap_or_else(|| "?".into()));
                if !relaunched.is_empty() {
                    msg.push_str(" en relançant son launcher d'origine (WildStar.exe, fermé par StarHome)");
                }
                msg.push_str(&format!(" : voir les rapports du client dans {}", info.dir.join("Errors").display()));
                self.op_error(msg);
                return;
            }
            self.set(State::Ready, "Jeu fermé.", 1.0);
            if self.settings.auto_backup_on_game_exit {
                if let Some(db) = self.db.clone() {
                    match backup::create(&db, &self.layout, backup::AUTO_LABEL) {
                        Ok(_) => backup::rotate(&self.layout, self.settings.auto_backups_kept as usize),
                        Err(e) => self.op_error(format!("sauvegarde automatique : {e}")),
                    }
                    self.refresh_backups();
                }
            }
        }
        if self.external_login && self.last_external.elapsed() >= Duration::from_secs(2) {
            self.last_external = Instant::now();
            self.watch_external();
        }
        if self.last_slow.elapsed() > Duration::from_secs(8) {
            self.last_slow = Instant::now();
            if self.db.is_some() {
                self.refresh_accounts();
            }
        }
    }

    // ------------------------------------------------------------ commandes

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::StartAll => {
                if let Err(e) = self.start_all() {
                    let cancelled = self.cancel.load(Ordering::SeqCst);
                    self.stop_services();
                    if cancelled {
                        self.set(State::Stopped, "Démarrage annulé.", 0.0);
                    } else {
                        self.fail(e);
                    }
                }
            }
            Command::StopAll => {
                if self.game_running() {
                    log("arrêt demandé alors que le jeu tourne : le client sera déconnecté");
                }
                self.stop_all();
            }
            Command::Play => {
                if let Err(e) = self.play() {
                    if self.state.services_up() || self.state == State::Stopped {
                        self.op_error(e);
                    } else {
                        self.stop_services();
                        self.fail(e);
                    }
                }
            }
            Command::KillGame => {
                if let Some(g) = self.game.take() {
                    g.kill();
                    log("client fermé de force");
                }
            }
            Command::RestartService(k) => {
                if self.skipped(&k) {
                    self.op_error(format!("{k} est remplacé par le serveur externe (Paramètres → Connexion externe)"));
                } else if let Err(e) = self.restart_service(&k) {
                    self.fail(format!("redémarrage de {k} : {e}"));
                }
            }
            Command::CreateAccount { email, password, role } => {
                let r = self.ensure_db().and_then(|db| db.create_account(&email, &password, role));
                match r {
                    Ok(()) => {
                        self.settings.last_account = email.trim().to_lowercase();
                        let _ = self.settings.save(&self.layout.settings_file());
                        self.notice(format!("Compte {} créé.", email.trim().to_lowercase()));
                    }
                    Err(e) => self.op_error(format!("création du compte : {e}")),
                }
                self.refresh_accounts();
            }
            Command::DeleteAccount(id) => {
                if self.game_running() {
                    self.op_error("suppression impossible pendant que le jeu tourne");
                } else if let Err(e) = self.ensure_db().and_then(|db| db.delete_account(id)) {
                    self.op_error(format!("suppression du compte : {e}"));
                }
                self.refresh_accounts();
            }
            Command::DeleteAccountByEmail(email) => {
                self.refresh_accounts();
                let id = self.shared.lock().unwrap().accounts.iter().find(|a| a.email.eq_ignore_ascii_case(email.trim())).map(|a| a.id);
                match id {
                    Some(id) => self.handle(Command::DeleteAccount(id)),
                    None => self.op_error(format!("compte {email} introuvable")),
                }
            }
            Command::SetPassword(id, p) => {
                match self.ensure_db().and_then(|db| db.set_password(id, &p)) {
                    Ok(()) => self.notice("Mot de passe changé."),
                    Err(e) => self.op_error(format!("mot de passe : {e}")),
                }
            }
            Command::SetRole(id, role) => {
                match self.ensure_db().and_then(|db| db.set_role(id, role)) {
                    Ok(()) => self.notice(format!("Rôle changé : {} (effectif à la prochaine connexion).", db::role_label(role))),
                    Err(e) => self.op_error(format!("rôle : {e}")),
                }
                self.refresh_accounts();
            }
            Command::Refresh => {
                self.refresh_client();
                self.refresh_backups();
                if self.db.is_some() {
                    self.refresh_accounts();
                }
                let comps = self.components();
                self.shared.lock().unwrap().components = comps;
                if self.external_login {
                    self.check_external();
                }
            }
            Command::Backup(label) => {
                let prev = self.state;
                let prev_msg = self.shared.lock().unwrap().message.clone();
                self.set(State::Busy, "Sauvegarde en cours…", 0.5);
                let r = self.ensure_db().and_then(|db| backup::create(&db, &self.layout, if label.trim().is_empty() { "manuelle" } else { label.trim() }));
                self.set(prev, prev_msg, if prev.services_up() { 1.0 } else { 0.0 });
                match r {
                    Ok(p) => self.notice(format!("Sauvegarde créée : {}", p.file_name().unwrap_or_default().to_string_lossy())),
                    Err(e) => self.op_error(format!("sauvegarde : {e}")),
                }
                self.refresh_backups();
            }
            Command::Restore(path) => {
                if let Err(e) = self.restore(&path) {
                    self.fail(format!("restauration : {e}"));
                }
                self.refresh_backups();
                self.refresh_accounts();
            }
            Command::DeleteBackup(path) => {
                if path.starts_with(self.layout.backups()) {
                    match std::fs::remove_file(&path) {
                        Ok(()) => log(format!("sauvegarde supprimée : {}", path.display())),
                        Err(e) => self.op_error(format!("suppression : {e}")),
                    }
                }
                self.refresh_backups();
            }
            Command::Console(c) => self.console(c),
            Command::RunMigrations => {
                if self.game_running() {
                    self.op_error("ferme d'abord le jeu");
                    return;
                }
                let was_up = self.state.services_up();
                if was_up {
                    self.set(State::Stopping, "Arrêt des serveurs avant la mise à jour des bases…", 0.1);
                    self.stop_services();
                }
                self.set(State::Busy, "Mise à jour des bases…", 0.15);
                let r = self.ensure_db().and_then(|db| self.migrate(&db, true));
                match r {
                    Err(e) => self.fail(e),
                    Ok(()) if was_up => {
                        // le redémarrage efface les messages : on garde le bilan des migrations
                        let summary = self.shared.lock().unwrap().notice.clone();
                        self.handle(Command::StartAll);
                        if self.state.services_up() {
                            self.shared.lock().unwrap().notice = summary;
                        }
                    }
                    Ok(()) => self.set(State::Stopped, "Bases à jour.", 0.0),
                }
            }
            Command::ExtractData => {
                if self.state.services_up() || self.game_running() {
                    self.op_error("arrête d'abord le serveur : les serveurs lisent ces données");
                } else {
                    self.cancel.store(false, Ordering::SeqCst);
                    match self.extract_data(State::Busy, 0.0, 1.0) {
                        Ok(()) => {
                            let idle = self.idle_state();
                            self.set(idle, "Données du jeu extraites.", 0.0);
                        }
                        Err(e) if self.cancel.load(Ordering::SeqCst) => {
                            let idle = self.idle_state();
                            self.set(idle, format!("Extraction interrompue ({e})."), 0.0);
                        }
                        Err(e) => self.fail(format!("extraction des données : {e}")),
                    }
                    let comps = self.components();
                    self.shared.lock().unwrap().components = comps;
                }
            }
            Command::Verify => {
                let text = self.verify();
                self.report(text);
            }
            Command::SettingsChanged(s) => {
                let realm_changed = s.realm_name != self.settings.realm_name;
                let world_changed = s.motd != self.settings.motd
                    || s.max_players != self.settings.max_players
                    || s.cross_faction_chat != self.settings.cross_faction_chat
                    || s.length_of_day != self.settings.length_of_day
                    || s.default_role != self.settings.default_role
                    || s.precache_maps != self.settings.precache_maps;
                let login_changed = s.external_login != self.settings.external_login;
                self.settings = s;
                if let Err(e) = self.settings.save(&self.layout.settings_file()) {
                    self.op_error(format!("enregistrement des réglages : {e}"));
                    return;
                }
                log("réglages enregistrés");
                if realm_changed {
                    if let Some(db) = self.db.clone().filter(|d| d.ping()) {
                        let _ = db.update_realm(&self.settings.realm_name);
                    }
                }
                if world_changed && self.state.services_up() {
                    self.notice("Réglages enregistrés : redémarre le serveur de monde (onglet Services) pour les appliquer.");
                }
                if login_changed {
                    if self.running.is_empty() {
                        self.external_login = self.settings.external_login;
                        self.external_up.clear();
                        self.publish_services();
                    } else {
                        self.notice("Connexion externe : pris en compte au prochain démarrage du serveur (Arrêter puis Démarrer).");
                    }
                }
                self.refresh_client();
            }
            Command::SetExternalLogin(on) => {
                let mut s = self.settings.clone();
                s.external_login = on;
                self.handle(Command::SettingsChanged(s));
                if self.running.is_empty() {
                    self.notice(if on {
                        "Connexion externe activée : STS (6600) et Auth (23115) de NexusForever resteront arrêtés."
                    } else {
                        "Connexion externe désactivée : STS et Auth de NexusForever démarrent avec le serveur."
                    });
                }
            }
            Command::Barrier(tx) => {
                self.publish_services();
                let _ = tx.send(());
            }
            Command::Shutdown => {}
        }
    }

    fn console(&mut self, c: String) {
        let c = c.trim().to_string();
        if c.is_empty() {
            return;
        }
        let mut lines = vec![ConsoleLine { time: crate::util::time_hms(), kind: "cmd".into(), text: c.clone() }];
        let world_ready = self.running.iter_mut().any(|r| r.key == "WorldServer" && r.alive() && r.ready.load(Ordering::SeqCst));
        if !world_ready {
            lines.push(ConsoleLine { time: crate::util::time_hms(), kind: "error".into(), text: "le serveur de monde n'est pas démarré".into() });
        } else {
            log(format!("console : {c}"));
            match crate::console::send(&c, Duration::from_millis(1500), Duration::from_secs(8)) {
                Ok(r) if r.is_empty() => lines.push(ConsoleLine { time: crate::util::time_hms(), kind: "info".into(), text: "(aucune réponse)".into() }),
                Ok(r) => lines.extend(r),
                Err(e) => lines.push(ConsoleLine { time: crate::util::time_hms(), kind: "error".into(), text: e }),
            }
        }
        let mut s = self.shared.lock().unwrap();
        s.console.extend(lines);
        let n = s.console.len();
        if n > 500 {
            s.console.drain(0..n - 500);
        }
    }

    fn restore(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self.game_running() {
            return Err("ferme d'abord le jeu".into());
        }
        backup::read_manifest(path)?;
        let was_up = self.state.services_up();
        if was_up {
            self.set(State::Stopping, "Arrêt des serveurs avant la restauration…", 0.1);
            self.stop_services();
        }
        self.set(State::Busy, "Sauvegarde de sécurité de l'état actuel…", 0.25);
        let db = self.ensure_db()?;
        backup::create(&db, &self.layout, "avant restauration")?;
        self.set(State::Busy, "Restauration des bases…", 0.6);
        backup::restore(&db, &self.layout, path)?;
        self.settings = Settings::load(&self.layout.settings_file());
        self.set(State::Stopped, "Sauvegarde restaurée.", 0.0);
        self.notice(format!("Sauvegarde restaurée : {}", path.file_name().unwrap_or_default().to_string_lossy()));
        if was_up {
            self.handle(Command::StartAll);
        }
        Ok(())
    }

    fn verify(&mut self) -> String {
        let mut out = Vec::new();
        let mark = |ok: bool| if ok { "OK " } else { "!! " };
        out.push(format!("Vérification StarHome {} — {}", Layout::version(), crate::util::datetime_readable()));
        out.push(format!("Racine : {}", self.layout.root.display()));
        out.push(String::new());
        out.push("Composants".into());
        let comps = self.components();
        for (n, ok) in &comps {
            out.push(format!("  {}{n}", mark(*ok)));
        }
        self.shared.lock().unwrap().components = comps;
        let commit = backup::server_commit(&self.layout);
        out.push(format!("  Serveur NexusForever : commit {}", if commit.is_empty() { "inconnu" } else { &commit }));
        out.push(format!(
            "  Connexion : {}",
            if self.settings.external_login { "serveur externe (STS et Auth de NexusForever laissés arrêtés)" } else { "STS et Auth de NexusForever" }
        ));
        out.push(format!(
            "  Runtime .NET : {}",
            if self.layout.dotnet_dir().join("dotnet.exe").is_file() { "portable (Server\\dotnet)" } else { "installation de Windows" }
        ));
        out.push(String::new());
        out.push("Client".into());
        let info = client::probe(&client::client_dir(&self.layout, &self.settings));
        out.push(format!("  {}{} — version {}", mark(info.is_ok()), info.dir.display(), info.version_string()));
        out.push(format!("  langues : {}", if info.languages.is_empty() { "aucune".into() } else { info.languages.join(", ") }));
        if let Some(p) = info.problem() {
            out.push(format!("  problème : {p}"));
        }
        self.shared.lock().unwrap().client = info;
        out.push(String::new());
        out.push("Base de données".into());
        match self.db.clone().filter(|d| d.ping()) {
            Some(db) => {
                for d in paths::DATABASES {
                    let n = db.table_count(d);
                    out.push(format!("  {}{} : {n} tables", mark(n > 0), paths::db_name(d)));
                }
                out.push(format!("  base monde : {} entités", group_thousands(db.world_entity_count())));
                let st = InstallState::load(&self.layout.state_file());
                out.push(format!("  dernières migrations : {} (commit {})", if st.migrated_at.is_empty() { "jamais" } else { &st.migrated_at }, st.migrated_commit.chars().take(8).collect::<String>()));
            }
            None => out.push(format!(
                "  base arrêtée ({}) : démarre le serveur pour vérifier les tables",
                if self.layout.db_data().join("mysql").is_dir() { "initialisée" } else { "pas encore initialisée" }
            )),
        }
        out.push(String::new());
        out.push("Espace disque".into());
        for (what, p) in [("données du serveur (cartes, tables)", self.layout.data()), ("base de données", self.layout.db_data()), ("sauvegardes", self.layout.backups())] {
            out.push(format!("  {what} : {}", crate::util::human_size(crate::util::dir_size(&p))));
        }
        out.push(String::new());
        out.push("Ports (127.0.0.1)".into());
        self.check_external();
        for d in SERVICES.iter() {
            if let (Some(p), true) = (d.port, self.skipped(d.key)) {
                let state = match self.external_up.iter().find(|(k, _, _)| *k == d.key) {
                    Some((_, pid, n)) => format!("serveur externe en écoute ({}, pid {pid})", if n.is_empty() { "?" } else { n }),
                    None => "libre (serveur externe non lancé)".to_string(),
                };
                out.push(format!("  {p} {} : {state}", d.label));
                continue;
            }
            if let Some(p) = d.port {
                let ours = self.running.iter_mut().any(|r| r.key == d.key && r.alive());
                let open = db::port_open(p);
                out.push(format!("  {p} {} : {}", d.label, if open && ours { "en service" } else if open { "OCCUPÉ par un autre programme" } else { "libre" }));
            }
        }
        out.join("\n")
    }

    fn shutdown(&mut self) {
        if !self.running.is_empty() || self.db.is_some() {
            self.stop_all();
        }
        log("launcher fermé");
    }
}

pub fn group_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn thousands_are_grouped() {
        assert_eq!(super::group_thousands(77036), "77\u{202f}036");
        assert_eq!(super::group_thousands(512), "512");
    }
}
