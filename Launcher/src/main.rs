//! StarHome — launcher du serveur WildStar personnel (NexusForever), en Rust/egui.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backup;
mod client;
mod console;
mod db;
mod extract;
mod orchestrator;
mod paths;
mod process;
mod services;
mod settings;
mod srp6;
mod ui;
mod util;

use orchestrator::Command;
use std::time::{Duration, Instant};

const TITLE: &str = "StarHome — serveur WildStar";

/// Actions `--do` : chaque `--do` est suivi du nom de l'action et de ses arguments (jusqu'à l'option suivante).
fn parse_actions(args: &[String]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--do" {
            let mut a = Vec::new();
            i += 1;
            while i < args.len() && !args[i].starts_with("--") {
                a.push(args[i].clone());
                i += 1;
            }
            if !a.is_empty() {
                out.push(a);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn to_command(a: &[String]) -> Option<Command> {
    let arg = |n: usize| a.get(n).cloned();
    Some(match a.first()?.as_str() {
        "start" => Command::StartAll,
        "stop" => Command::StopAll,
        "play" => Command::Play,
        "backup" => Command::Backup(arg(1).unwrap_or_else(|| "test automatique".into())),
        "restore" => Command::Restore(arg(1)?.into()),
        "verify" => Command::Verify,
        "migrate" => Command::RunMigrations,
        "extract" => Command::ExtractData,
        "login" => match arg(1)?.as_str() {
            "external" | "externe" | "starcore" => Command::SetExternalLogin(true),
            "nexusforever" | "internal" | "interne" => Command::SetExternalLogin(false),
            _ => return None,
        },
        "refresh" | "status" => Command::Refresh,
        "acccreate" => Command::CreateAccount { email: arg(1)?, password: arg(2)?, role: db::role_id(&arg(3).unwrap_or_else(|| "Administrator".into())) },
        "accdel" => Command::DeleteAccountByEmail(arg(1)?),
        "console" => Command::Console(a[1..].join(" ")),
        "restart" => Command::RestartService(arg(1)?),
        _ => return None,
    })
}

fn out(line: impl AsRef<str>) {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{}", line.as_ref());
    let _ = o.flush();
}

/// Mode sans fenêtre (`--headless`) : exécute les actions `--do` dans l'ordre, affiche le résultat de chacune sur la
/// sortie standard, puis arrête tout ce qui a été démarré. Code de sortie 1 si une action a échoué.
fn headless(h: orchestrator::Handles, actions: Vec<Vec<String>>) -> i32 {
    let barrier = |tx: &std::sync::mpsc::Sender<Command>| {
        let (btx, brx) = std::sync::mpsc::channel();
        let _ = tx.send(Command::Barrier(btx));
        brx.recv_timeout(Duration::from_secs(3600)).is_ok()
    };
    barrier(&h.tx);
    let mut failed = false;
    {
        let s = h.shared.lock().unwrap();
        out(format!("[{}] {}", s.state.label(), s.message));
    }
    for a in actions {
        if a[0] == "wait" {
            let secs = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(5);
            out(format!("> wait {secs}"));
            std::thread::sleep(Duration::from_secs(secs));
            continue;
        }
        let Some(cmd) = to_command(&a) else {
            out(format!("action inconnue ou incomplète : {}", a.join(" ")));
            failed = true;
            continue;
        };
        let console_before = {
            let mut s = h.shared.lock().unwrap();
            s.notice = None;
            s.error = None;
            s.report_fresh = false;
            s.console.len()
        };
        out(format!("> {}", a.join(" ")));
        let t = Instant::now();
        let _ = h.tx.send(cmd);
        barrier(&h.tx);
        let s = h.shared.lock().unwrap().clone();
        out(format!("  [{}] {} ({:.1} s)", s.state.label(), s.message, t.elapsed().as_secs_f32()));
        if let Some(n) = &s.notice {
            out(format!("  info : {n}"));
        }
        if let Some(e) = &s.error {
            out(format!("  ERREUR : {e}"));
            failed = true;
        }
        if s.report_fresh {
            if let Some(r) = &s.report {
                for l in r.lines() {
                    out(format!("  | {l}"));
                }
            }
        }
        for l in s.console.iter().skip(console_before) {
            out(format!("  {} [{}] {}", l.time, l.kind, l.text));
        }
        match a[0].as_str() {
            "start" | "status" => {
                for sv in &s.services {
                    out(format!("  {:<16} {:<10} pid {:<6} port {}", sv.key, if sv.external { if sv.ready { "externe" } else { "ext.absent" } } else if sv.ready { "prêt" } else if sv.running { "démarrage" } else { "arrêté" }, sv.pid, sv.port.map(|p| p.to_string()).unwrap_or_else(|| "-".into())) + &if sv.external && !sv.owner.is_empty() { format!(" ({})", sv.owner) } else { String::new() });
                }
                if a[0] == "status" {
                    out(format!("  base : {} ; comptes : {} ; personnages : {} ; monde : {}", if s.db_up { "en service" } else { "arrêtée" }, s.accounts.len(), s.characters.len(), s.world_info));
                    for acc in &s.accounts {
                        out(format!("  compte {} {} ({}, {} perso.)", acc.id, acc.email, acc.role, acc.characters));
                    }
                }
            }
            "backup" => {
                if let Some(b) = s.backups.first() {
                    out(format!("  dernière sauvegarde : {} ({})", b.name, util::human_size(b.size)));
                }
            }
            _ => {}
        }
    }
    out("> arrêt");
    let t = Instant::now();
    let _ = h.tx.send(Command::Shutdown);
    let _ = h.thread.join();
    out(format!("  terminé ({:.1} s)", t.elapsed().as_secs_f32()));
    if failed { 1 } else { 0 }
}

fn main() {
    let layout = paths::Layout::detect();
    util::init_log(&layout.launcher_log());
    let args: Vec<String> = std::env::args().collect();
    let is_headless = args.iter().any(|a| a == "--headless");

    // Un seul launcher par installation : un second arrêterait les serveurs du premier. Verrou exclusif tenu
    // jusqu'à la sortie (ERROR_SHARING_VIOLATION = un autre StarHome est ouvert).
    let _instance_lock = {
        use std::os::windows::fs::OpenOptionsExt;
        let _ = std::fs::create_dir_all(layout.user_data());
        match std::fs::OpenOptions::new().create(true).write(true).share_mode(0).open(layout.user_data().join(".launcher.lock")) {
            Ok(f) => Some(f),
            Err(e) if e.raw_os_error() == Some(32) => {
                if is_headless {
                    out("StarHome est déjà ouvert pour cette installation.");
                    std::process::exit(2);
                }
                rfd::MessageDialog::new()
                    .set_title(TITLE)
                    .set_description("StarHome est déjà ouvert pour cette installation.")
                    .set_level(rfd::MessageLevel::Warning)
                    .show();
                return;
            }
            Err(_) => None,
        }
    };

    let settings = settings::Settings::load(&layout.settings_file());
    let actions = parse_actions(&args);
    let handles = orchestrator::spawn(layout.clone(), settings.clone());

    if is_headless {
        let code = headless(handles, actions);
        std::process::exit(code);
    }

    // Options de test : --start démarre le serveur, --quit-after N ferme après N secondes, --tab <onglet>,
    // --do <action> … (envoyées dans l'ordre à l'ouverture).
    let quit_after = args.iter().position(|a| a == "--quit-after").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<u64>().ok());
    let tab = args.iter().position(|a| a == "--tab").and_then(|i| args.get(i + 1)).map(|t| ui::Tab::from_arg(t)).unwrap_or(ui::Tab::Home);
    if args.iter().any(|a| a == "--start") {
        let _ = handles.tx.send(Command::StartAll);
    }
    for a in &actions {
        if let Some(c) = to_command(a) {
            let _ = handles.tx.send(c);
        }
    }

    let mut viewport = eframe::egui::ViewportBuilder::default().with_inner_size([1040.0, 720.0]).with_min_inner_size([800.0, 560.0]).with_title(TITLE);
    if let Ok(img) = image::load_from_memory(include_bytes!("../assets/logo-256.png")) {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        viewport = viewport.with_icon(std::sync::Arc::new(eframe::egui::IconData { rgba: rgba.into_raw(), width, height }));
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    let orchestrator::Handles { shared, book, tx, cancel, thread } = handles;
    let tx_exit = tx.clone();
    let result = eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, layout, settings, shared, book, tx, cancel, quit_after, tab)))),
    );
    if let Err(e) = &result {
        util::log(format!("interface : {e}"));
    }
    // Fermeture : l'orchestrateur arrête ce qu'il a démarré (serveurs puis MariaDB, arrêt propre) ; on l'attend,
    // sans quoi la fin du processus interromprait l'arrêt en cours.
    let _ = tx_exit.send(Command::Shutdown);
    let deadline = Instant::now() + Duration::from_secs(120);
    while !thread.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
}
