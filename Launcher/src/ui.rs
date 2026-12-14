//! Interface egui de StarHome : Accueil, Comptes, Services, Console, Sauvegardes, Paramètres, Journaux.

use crate::db;
use crate::orchestrator::{Command, Snapshot, State};
use crate::paths::Layout;
use crate::services::{LogBook, SERVICES};
use crate::settings::Settings;
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GOLD: Color32 = Color32::from_rgb(255, 204, 51);
const CYAN: Color32 = Color32::from_rgb(90, 220, 255);
const OK_COLOR: Color32 = Color32::from_rgb(90, 210, 110);
const WARN: Color32 = Color32::from_rgb(235, 185, 60);
const ERR: Color32 = Color32::from_rgb(240, 110, 110);
const DIM: Color32 = Color32::from_rgb(170, 170, 190);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Accounts,
    Services,
    Console,
    Backups,
    Settings,
    Logs,
}

impl Tab {
    pub fn from_arg(s: &str) -> Tab {
        match s {
            "accounts" | "comptes" => Tab::Accounts,
            "services" => Tab::Services,
            "console" => Tab::Console,
            "backups" | "sauvegardes" => Tab::Backups,
            "settings" | "parametres" => Tab::Settings,
            "logs" | "journaux" => Tab::Logs,
            _ => Tab::Home,
        }
    }
}

enum Pending {
    DeleteAccount(u32, String, u32),
    Restore(PathBuf, String),
    DeleteBackup(PathBuf, String),
    Migrations,
    Extract,
    CloseWhilePlaying,
}

pub struct App {
    layout: Layout,
    shared: Arc<Mutex<Snapshot>>,
    book: Arc<LogBook>,
    tx: Sender<Command>,
    cancel: Arc<AtomicBool>,
    tab: Tab,
    settings: Settings,
    closing: bool,
    close_confirmed: bool,
    quit_at: Option<Instant>,
    pending: Option<Pending>,
    show_report: bool,
    acc_email: String,
    acc_pass: String,
    acc_pass2: String,
    acc_role: u32,
    pwd_edit: Option<(u32, String, String)>,
    backup_label: String,
    console_input: String,
    log_key: String,
    log_cache: (String, Option<Instant>, Vec<String>),
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        layout: Layout,
        settings: Settings,
        shared: Arc<Mutex<Snapshot>>,
        book: Arc<LogBook>,
        tx: Sender<Command>,
        cancel: Arc<AtomicBool>,
        quit_after: Option<u64>,
        tab: Tab,
    ) -> App {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = Color32::from_rgba_unmultiplied(18, 14, 34, 245);
        visuals.extreme_bg_color = Color32::from_black_alpha(170);
        visuals.faint_bg_color = Color32::from_white_alpha(10);
        visuals.selection.bg_fill = Color32::from_rgb(70, 50, 140);
        visuals.hyperlink_color = CYAN;
        cc.egui_ctx.set_visuals(visuals);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        cc.egui_ctx.set_style(style);
        let acc_role = db::role_id(&settings.default_role);
        App {
            layout,
            shared,
            book,
            tx,
            cancel,
            tab,
            settings,
            closing: false,
            close_confirmed: false,
            quit_at: quit_after.map(|s| Instant::now() + Duration::from_secs(s)),
            pending: None,
            show_report: false,
            acc_email: String::new(),
            acc_pass: String::new(),
            acc_pass2: String::new(),
            acc_role,
            pwd_edit: None,
            backup_label: String::new(),
            console_input: String::new(),
            log_key: "WorldServer".into(),
            log_cache: (String::new(), None, Vec::new()),
        }
    }

    fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}

fn status_color(ok: bool, busy: bool) -> Color32 {
    if ok {
        OK_COLOR
    } else if busy {
        WARN
    } else {
        ERR
    }
}

/// Pastille d'état dessinée (la police d'egui n'a pas le caractère « ● »).
fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 5.0, color);
}

fn open_path(p: &std::path::Path) {
    let _ = std::process::Command::new("explorer").arg(p).spawn();
}

fn big_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).size(20.0).strong()).min_size(egui::vec2(190.0, 46.0))
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(400));
        let snap = self.shared.lock().unwrap().clone();
        if snap.report_fresh {
            self.shared.lock().unwrap().report_fresh = false;
            self.show_report = true;
        }
        if let Some(t) = self.quit_at {
            if Instant::now() >= t && !self.closing {
                self.close_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        // Fermeture : services et base arrêtés d'abord ; confirmation si le jeu tourne.
        let active = snap.state.services_up() || snap.state.is_busy() || snap.db_up;
        if ctx.input(|i| i.viewport().close_requested()) && active {
            if snap.state == State::Playing && !self.close_confirmed {
                self.pending = Some(Pending::CloseWhilePlaying);
            } else if !self.closing {
                self.closing = true;
                if snap.state == State::Starting {
                    self.cancel.store(true, Ordering::SeqCst);
                }
                self.send(Command::StopAll);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.closing && !active {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        self.paint_background(ctx);
        let panel_frame = egui::Frame::new().inner_margin(8.0).fill(Color32::from_rgba_unmultiplied(10, 6, 24, 150));

        egui::TopBottomPanel::top("titre").frame(panel_frame).show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(egui::include_image!("../assets/logo-256.png")).fit_to_exact_size(egui::vec2(60.0, 60.0)));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("STARHOME").size(30.0).strong().color(GOLD));
                    ui.label(RichText::new("Ton serveur WildStar personnel · NexusForever").color(CYAN));
                });
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (t, label) in [
                    (Tab::Home, "Accueil"),
                    (Tab::Accounts, "Comptes"),
                    (Tab::Services, "Services"),
                    (Tab::Console, "Console"),
                    (Tab::Backups, "Sauvegardes"),
                    (Tab::Settings, "Paramètres"),
                    (Tab::Logs, "Journaux"),
                ] {
                    ui.selectable_value(&mut self.tab, t, RichText::new(label).size(15.0));
                }
            });
            ui.add_space(2.0);
        });

        egui::TopBottomPanel::bottom("etat").frame(panel_frame).show(ctx, |ui| {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(snap.state.label()).strong().color(status_color(snap.state.services_up(), snap.state.is_busy())));
                ui.separator();
                ui.label(if self.closing { "Fermeture : arrêt des serveurs et de la base…" } else { snap.message.as_str() });
            });
            if snap.state.is_busy() {
                ui.horizontal(|ui| {
                    let extracting = snap.message.starts_with("Extraction");
                    let width = ui.available_width() - if extracting { 110.0 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(snap.progress).animate(true).desired_width(width));
                    if extracting && ui.button("Interrompre").clicked() {
                        self.cancel.store(true, Ordering::SeqCst);
                    }
                });
            }
            ui.add_space(3.0);
        });

        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(14.0).fill(Color32::from_rgba_unmultiplied(8, 4, 20, 120))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.tab {
                Tab::Home => self.home(ui, &snap),
                Tab::Accounts => self.accounts(ui, &snap),
                Tab::Services => self.services(ui, &snap),
                Tab::Console => self.console(ui, &snap),
                Tab::Backups => self.backups(ui, &snap),
                Tab::Settings => self.settings_tab(ui, &snap),
                Tab::Logs => self.logs(ui),
            });
        });

        self.confirm_window(ctx, &snap);
        self.password_window(ctx);
        self.report_window(ctx, &snap);
    }
}

impl App {
    fn paint_background(&self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let (iw, ih) = (1661.0_f32, 947.0_f32);
        let scale = (screen.width() / iw).max(screen.height() / ih);
        let rect = egui::Rect::from_center_size(screen.center(), egui::vec2(iw * scale, ih * scale));
        let img = egui::Image::new(egui::include_image!("../assets/fond.jpg"));
        if let Ok(egui::load::TexturePoll::Ready { texture }) = img.load_for_size(ctx, rect.size()) {
            painter.image(texture.id, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        painter.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 2, 18, 140));
    }

    fn messages(&self, ui: &mut egui::Ui, snap: &Snapshot) {
        if let Some(e) = &snap.error {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ERR, RichText::new("Erreur :").strong());
                ui.colored_label(ERR, e);
            });
        }
        if let Some(n) = &snap.notice {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(CYAN, RichText::new("Info :").strong());
                ui.label(n);
                if ui.small_button("OK").clicked() {
                    self.shared.lock().unwrap().notice = None;
                }
            });
        }
    }

    // ------------------------------------------------------------ Accueil

    fn home(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let busy = snap.state.is_busy();
        let own = snap.services.iter().filter(|s| !s.external).count();
        let ready = snap.services.iter().filter(|s| s.ready && !s.external).count();
        let external = snap.services.iter().any(|s| s.external);
        egui::Grid::new("composants").num_columns(2).spacing([28.0, 8.0]).show(ui, |ui| {
            ui.label(RichText::new("Client WildStar").strong());
            let ct = if snap.client.is_ok() {
                format!("prêt — {} ({})", snap.client.version_string(), snap.client.languages.join(", "))
            } else {
                snap.client.problem().unwrap_or_else(|| "non vérifié".into())
            };
            ui.label(RichText::new(ct).color(status_color(snap.client.is_ok(), false)));
            ui.end_row();
            ui.label(RichText::new("Données du jeu").strong());
            ui.label(RichText::new(&snap.data_info).color(if snap.data_ready { OK_COLOR } else { WARN }));
            ui.end_row();
            ui.label(RichText::new("Base de données").strong());
            ui.label(RichText::new(if snap.db_up { "en service" } else { "arrêtée" }).color(status_color(snap.db_up, busy)));
            ui.end_row();
            ui.label(RichText::new("Serveurs").strong());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{ready} / {own} prêts")).color(status_color(ready == own, busy || ready > 0)));
                if external {
                    let ext: Vec<_> = snap.services.iter().filter(|s| s.external).collect();
                    if ext.iter().all(|s| s.ready) {
                        let owner = ext.first().map(|s| s.owner.as_str()).filter(|o| !o.is_empty()).unwrap_or("serveur externe");
                        ui.label(RichText::new(format!("· connexion externe : {owner} à l'écoute")).color(CYAN));
                    } else {
                        ui.label(RichText::new("· connexion externe : en attente de StarCore (6600, 23115)").color(WARN));
                    }
                }
            });
            ui.end_row();
            ui.label(RichText::new("Monde").strong());
            ui.label(if snap.world_info.is_empty() { "—".to_string() } else { snap.world_info.clone() });
            ui.end_row();
            ui.label(RichText::new("Comptes").strong());
            ui.label(format!("{} compte(s), {} personnage(s), {} en ligne", snap.accounts.len(), snap.characters.len(), snap.online));
            ui.end_row();
        });
        ui.add_space(12.0);

        let can_start = matches!(snap.state, State::Stopped | State::Error);
        ui.horizontal_wrapped(|ui| {
            let can_play = snap.client.is_ok() && (snap.state == State::Ready || can_start);
            if ui.add_enabled(can_play, big_button("JOUER")).on_hover_text("Démarre le serveur si besoin, puis lance WildStar connecté à StarHome").clicked() {
                self.send(Command::Play);
            }
            if ui.add_enabled(can_start, egui::Button::new("Démarrer le serveur").min_size(egui::vec2(0.0, 46.0))).clicked() {
                self.send(Command::StartAll);
            }
            let can_stop = snap.state.services_up() || snap.state == State::Starting || (snap.db_up && !busy);
            if ui.add_enabled(can_stop, egui::Button::new("Arrêter le serveur").min_size(egui::vec2(0.0, 46.0))).clicked() {
                if snap.state == State::Starting {
                    self.cancel.store(true, Ordering::SeqCst);
                }
                self.send(Command::StopAll);
            }
            if snap.state == State::Playing && ui.add(egui::Button::new("Fermer le jeu").min_size(egui::vec2(0.0, 46.0))).on_hover_text("Ferme WildStar de force").clicked() {
                self.send(Command::KillGame);
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Vérifier l'installation")).clicked() {
                self.send(Command::Verify);
            }
            if ui.add_enabled(!busy, egui::Button::new("Sauvegarder")).clicked() {
                self.send(Command::Backup("manuelle".into()));
                self.tab = Tab::Backups;
            }
            if ui.button("Paramètres").clicked() {
                self.tab = Tab::Settings;
            }
            if ui.button("Journaux").clicked() {
                self.tab = Tab::Logs;
            }
        });
        self.messages(ui, snap);

        if snap.db_up && snap.accounts.is_empty() {
            ui.add_space(10.0);
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(60, 40, 120, 160)).inner_margin(10.0).corner_radius(6.0).show(ui, |ui| {
                ui.label(RichText::new("Aucun compte pour l'instant").strong().color(GOLD));
                ui.label("Crée ton compte de jeu (adresse et mot de passe) : c'est avec lui que tu te connecteras dans WildStar.");
                if ui.button("Créer mon compte…").clicked() {
                    self.tab = Tab::Accounts;
                }
            });
        }
        if !snap.client.is_ok() && !busy {
            ui.add_space(10.0);
            egui::Frame::new().fill(Color32::from_rgba_unmultiplied(60, 40, 120, 160)).inner_margin(10.0).corner_radius(6.0).show(ui, |ui| {
                ui.label(RichText::new("Où se trouve ton client WildStar ?").strong().color(GOLD));
                ui.label(
                    "StarHome a besoin de ton client WildStar 1.7.8.16042 (dossier contenant Client64 et Patch) : pour lancer le jeu, \
                     et au premier démarrage pour en extraire les cartes et les tables du serveur. Le client n'est jamais copié ni modifié.",
                );
                if ui.button("Choisir le dossier du client…").clicked() {
                    if let Some(d) = rfd::FileDialog::new().set_title("Dossier du client WildStar (contient Client64 et Patch)").pick_folder() {
                        self.settings.client_dir = d.display().to_string();
                        self.send(Command::SettingsChanged(self.settings.clone()));
                    }
                }
            });
        }
        if snap.state == State::NotInstalled {
            ui.add_space(10.0);
            ui.colored_label(WARN, RichText::new("Composants manquants").strong());
            for (n, ok) in &snap.components {
                if !ok {
                    ui.colored_label(ERR, format!("• {n}"));
                }
            }
            ui.label("Construction depuis les sources : Build\\Get-Sources.ps1 puis Build\\Build-Server.ps1 (voir le README).");
        }

        ui.add_space(14.0);
        ui.separator();
        ui.label(RichText::new("Informations").strong().color(GOLD));
        egui::Grid::new("infos").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
            ui.label("Dossier d'installation");
            ui.label(self.layout.root.display().to_string());
            ui.end_row();
            ui.label("Version du launcher");
            ui.label(Layout::version());
            ui.end_row();
            ui.label("Serveur NexusForever");
            ui.label(if snap.build.is_empty() { "?".into() } else { format!("game_rework @ {}", snap.build) });
            ui.end_row();
            ui.label("Client");
            ui.label(snap.client.dir.display().to_string());
            ui.end_row();
            ui.label("Connexion du client");
            ui.label(if external {
                "127.0.0.1 (STS 6600 et authentification 23115 : serveur externe ; monde 24000)"
            } else {
                "127.0.0.1 (STS 6600, authentification 23115, monde 24000)"
            });
            ui.end_row();
        });
    }

    // ------------------------------------------------------------ Comptes

    fn accounts(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.label(RichText::new("Créer un compte").strong().color(GOLD));
        ui.label(
            RichText::new("Le compte sert à se connecter dans WildStar : saisis la même adresse et le même mot de passe sur l'écran de connexion du jeu.").color(DIM),
        );
        egui::Grid::new("creation").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Adresse (identifiant)");
            ui.add(egui::TextEdit::singleline(&mut self.acc_email).hint_text("moi@starhome.local").desired_width(260.0));
            ui.end_row();
            ui.label("Mot de passe");
            ui.add(egui::TextEdit::singleline(&mut self.acc_pass).password(true).desired_width(260.0));
            ui.end_row();
            ui.label("Confirmation");
            ui.add(egui::TextEdit::singleline(&mut self.acc_pass2).password(true).desired_width(260.0));
            ui.end_row();
            ui.label("Rôle");
            role_combo(ui, "role_creation", &mut self.acc_role);
            ui.end_row();
        });
        let email_ok = !self.acc_email.trim().is_empty() && !self.acc_email.trim().contains(' ');
        let pass_ok = !self.acc_pass.is_empty() && self.acc_pass == self.acc_pass2;
        ui.horizontal(|ui| {
            if ui.add_enabled(email_ok && pass_ok && !snap.state.is_busy(), egui::Button::new("Créer le compte")).clicked() {
                self.send(Command::CreateAccount { email: self.acc_email.trim().to_string(), password: self.acc_pass.clone(), role: self.acc_role });
                self.acc_pass.clear();
                self.acc_pass2.clear();
            }
            if !self.acc_pass2.is_empty() && self.acc_pass != self.acc_pass2 {
                ui.colored_label(WARN, "les mots de passe diffèrent");
            }
        });
        ui.label(RichText::new("Administrateur : toutes les commandes du jeu (!help dans la discussion). La base de données démarre si besoin.").color(DIM).small());
        self.messages(ui, snap);

        ui.add_space(10.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Comptes ({})", snap.accounts.len())).strong().color(GOLD));
            if ui.small_button("Actualiser").clicked() {
                self.send(Command::Refresh);
            }
        });
        if !snap.db_up {
            ui.colored_label(DIM, "Base de données arrêtée : démarre le serveur (ou crée un compte) pour voir la liste.");
        }
        egui::Grid::new("comptes").num_columns(6).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
            for h in ["N°", "Adresse", "Rôle", "Personnages", "Créé le", ""] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for a in &snap.accounts {
                ui.label(a.id.to_string());
                ui.label(&a.email);
                let mut r = db::role_id(match a.role.as_str() {
                    "Administrateur" => "Administrator",
                    "Maître de jeu" => "GameMaster",
                    _ => "Player",
                });
                let before = r;
                role_combo(ui, &format!("role_{}", a.id), &mut r);
                if r != before {
                    self.send(Command::SetRole(a.id, r));
                }
                ui.label(a.characters.to_string());
                ui.label(&a.created);
                ui.horizontal(|ui| {
                    if ui.small_button("Mot de passe…").clicked() {
                        self.pwd_edit = Some((a.id, a.email.clone(), String::new()));
                    }
                    if ui.add_enabled(snap.state != State::Playing, egui::Button::new("Supprimer").small()).clicked() {
                        self.pending = Some(Pending::DeleteAccount(a.id, a.email.clone(), a.characters));
                    }
                });
                ui.end_row();
            }
        });

        if !snap.characters.is_empty() {
            ui.add_space(10.0);
            ui.label(RichText::new(format!("Personnages ({})", snap.characters.len())).strong().color(GOLD));
            egui::Grid::new("persos").num_columns(6).striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for h in ["Nom", "Niveau", "Classe", "Race", "Compte", "Dernière connexion"] {
                    ui.label(RichText::new(h).strong());
                }
                ui.end_row();
                for c in &snap.characters {
                    ui.label(RichText::new(&c.name).color(if c.online { OK_COLOR } else { Color32::WHITE }));
                    ui.label(c.level.to_string());
                    ui.label(db::class_label(c.class));
                    ui.label(db::race_label(c.race));
                    ui.label(snap.accounts.iter().find(|a| a.id == c.account_id).map(|a| a.email.as_str()).unwrap_or("?"));
                    ui.label(if c.online { "en ligne".to_string() } else { c.last_online.clone() });
                    ui.end_row();
                }
            });
        }
    }

    // ------------------------------------------------------------ Services

    fn services(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.label(RichText::new("Serveurs NexusForever").strong().color(GOLD));
        ui.label(
            RichText::new("Neuf programmes .NET, démarrés en trois étapes et reliés par des files de messages locales (UserData\\broker). Tout écoute sur 127.0.0.1 uniquement.")
                .color(DIM),
        );
        ui.add_space(6.0);
        egui::Grid::new("services").num_columns(7).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
            for h in ["", "Service", "État", "Port", "PID", "Depuis", ""] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for s in &snap.services {
                let (txt, col): (String, Color32) = if s.external {
                    if s.ready {
                        (format!("externe : {}", if s.owner.is_empty() { "en écoute" } else { &s.owner }), CYAN)
                    } else if snap.state.services_up() {
                        ("externe : absent".into(), WARN)
                    } else {
                        ("externe : absent".into(), DIM)
                    }
                } else if s.ready {
                    ("prêt".into(), OK_COLOR)
                } else if s.running {
                    ("démarrage…".into(), WARN)
                } else if s.exit_code.is_some() {
                    ("arrêté (erreur)".into(), ERR)
                } else {
                    ("arrêté".into(), DIM)
                };
                status_dot(ui, col);
                ui.label(RichText::new(s.label).strong()).on_hover_text(s.key);
                ui.colored_label(col, txt);
                ui.label(s.port.map(|p| p.to_string()).unwrap_or_else(|| "—".into()));
                ui.label(if s.running || (s.external && s.ready && s.pid != 0) { s.pid.to_string() } else { "—".into() });
                ui.label(if s.running { format!("{} min", s.uptime / 60) } else { "—".into() });
                ui.horizontal(|ui| {
                    if ui.add_enabled(snap.state.services_up() && !s.external, egui::Button::new("Redémarrer").small()).clicked() {
                        self.send(Command::RestartService(s.key.to_string()));
                    }
                    if ui.small_button("Journal").clicked() {
                        self.log_key = s.key.to_string();
                        self.tab = Tab::Logs;
                    }
                });
                ui.end_row();
            }
        });
        self.messages(ui, snap);
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(matches!(snap.state, State::Stopped | State::Error), egui::Button::new("Démarrer tout")).clicked() {
                self.send(Command::StartAll);
            }
            if ui.add_enabled(snap.state.services_up() || snap.db_up, egui::Button::new("Arrêter tout")).clicked() {
                self.send(Command::StopAll);
            }
            if snap.state.services_up() {
                ui.hyperlink_to("Console web du serveur de monde", format!("http://127.0.0.1:{}/console.html", crate::paths::WORLD_WEB_PORT));
            }
        });
    }

    // ------------------------------------------------------------ Console

    fn console(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.label(RichText::new("Console du serveur de monde").strong().color(GOLD));
        ui.label(RichText::new("Commandes NexusForever (droits « WebSocket ») : help, account create <adresse> <mot de passe>, broadcast message <texte>, …").color(DIM));
        ui.add_space(4.0);
        let height = (ui.available_height() - 70.0).max(220.0);
        egui::Frame::new().fill(Color32::from_black_alpha(150)).inner_margin(8.0).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("console_scroll").max_height(height).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                for l in &snap.console {
                    let (prefix, col) = match l.kind.as_str() {
                        "cmd" => ("> ", CYAN),
                        "error" => ("", ERR),
                        _ => ("", Color32::WHITE),
                    };
                    ui.label(RichText::new(format!("{} {prefix}{}", l.time, l.text)).monospace().color(col));
                }
            });
        });
        ui.add_space(4.0);
        let world_up = snap.services.iter().any(|s| s.key == "WorldServer" && s.ready);
        ui.horizontal(|ui| {
            let r = ui.add_enabled(world_up, egui::TextEdit::singleline(&mut self.console_input).hint_text("commande…").desired_width(ui.available_width() - 200.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add_enabled(world_up, egui::Button::new("Envoyer")).clicked() || enter) && !self.console_input.trim().is_empty() {
                self.send(Command::Console(self.console_input.trim().to_string()));
                self.console_input.clear();
                r.request_focus();
            }
            if ui.add_enabled(world_up, egui::Button::new("help")).clicked() {
                self.send(Command::Console("help".into()));
            }
        });
        if !world_up {
            ui.colored_label(DIM, "Le serveur de monde doit être démarré.");
        }
    }

    // ------------------------------------------------------------ Sauvegardes

    fn backups(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.label(RichText::new("Sauvegardes").strong().color(GOLD));
        ui.label(
            RichText::new("Comptes, personnages, discussion, amis, groupes et réglages, dans un zip vérifié par empreintes (UserData\\Sauvegardes). La base monde est reconstruite depuis worlddb.")
                .color(DIM),
        );
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.backup_label).hint_text("libellé (facultatif)").desired_width(220.0));
            if ui.add_enabled(!snap.state.is_busy(), egui::Button::new("Sauvegarder maintenant")).clicked() {
                let label = if self.backup_label.trim().is_empty() { "manuelle".to_string() } else { self.backup_label.trim().to_string() };
                self.send(Command::Backup(label));
                self.backup_label.clear();
            }
            if ui.button("Ouvrir le dossier").clicked() {
                let _ = std::fs::create_dir_all(self.layout.backups());
                open_path(&self.layout.backups());
            }
        });
        self.messages(ui, snap);
        ui.add_space(8.0);
        if snap.backups.is_empty() {
            ui.colored_label(DIM, "Aucune sauvegarde.");
            return;
        }
        egui::Grid::new("sauvegardes").num_columns(5).striped(true).spacing([16.0, 6.0]).show(ui, |ui| {
            for h in ["Date", "Libellé", "Taille", "Fichier", ""] {
                ui.label(RichText::new(h).strong());
            }
            ui.end_row();
            for b in &snap.backups {
                ui.label(&b.created);
                ui.label(&b.label);
                ui.label(crate::util::human_size(b.size));
                ui.label(RichText::new(&b.name).small().color(DIM));
                ui.horizontal(|ui| {
                    let idle = !snap.state.is_busy() && snap.state != State::Playing;
                    if ui.add_enabled(idle, egui::Button::new("Restaurer").small()).clicked() {
                        self.pending = Some(Pending::Restore(b.path.clone(), b.name.clone()));
                    }
                    if ui.add_enabled(idle, egui::Button::new("Supprimer").small()).clicked() {
                        self.pending = Some(Pending::DeleteBackup(b.path.clone(), b.name.clone()));
                    }
                });
                ui.end_row();
            }
        });
    }

    // ------------------------------------------------------------ Paramètres

    fn settings_tab(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let saved = Settings::load(&self.layout.settings_file());
        let s = &mut self.settings;
        ui.label(RichText::new("Client").strong().color(GOLD));
        egui::Grid::new("p_client").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Dossier de WildStar");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut s.client_dir).hint_text(self.layout.default_client_dir().display().to_string()).desired_width(360.0));
                if ui.button("Parcourir…").clicked() {
                    if let Some(d) = rfd::FileDialog::new().set_title("Dossier du client WildStar (contient Client64 et Patch)").pick_folder() {
                        s.client_dir = d.display().to_string();
                    }
                }
            });
            ui.end_row();
            ui.label("Langue du jeu");
            egui::ComboBox::from_id_salt("langue").selected_text(lang_label(&s.client_language)).show_ui(ui, |ui| {
                for l in ["auto", "fr", "en", "de"] {
                    ui.selectable_value(&mut s.client_language, l.to_string(), lang_label(l));
                }
            });
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.label(RichText::new("Royaume").strong().color(GOLD));
        egui::Grid::new("p_royaume").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Nom du royaume");
            ui.add(egui::TextEdit::singleline(&mut s.realm_name).desired_width(260.0));
            ui.end_row();
            ui.label("Message du jour");
            ui.add(egui::TextEdit::singleline(&mut s.motd).desired_width(460.0));
            ui.end_row();
            ui.label("Joueurs maximum");
            ui.add(egui::DragValue::new(&mut s.max_players).range(1..=500));
            ui.end_row();
            ui.label("Durée d'une journée (minutes)");
            let mut minutes = s.length_of_day / 60;
            if ui.add(egui::DragValue::new(&mut minutes).range(10..=1440)).changed() {
                s.length_of_day = minutes * 60;
            }
            ui.end_row();
            ui.label("Discussion entre factions");
            ui.checkbox(&mut s.cross_faction_chat, "");
            ui.end_row();
            ui.label("Rôle des nouveaux comptes");
            let mut r = db::role_id(&s.default_role);
            role_combo(ui, "role_defaut", &mut r);
            s.default_role = db::ROLES.iter().find(|(id, _, _)| *id == r).map(|(_, n, _)| n.to_string()).unwrap_or_else(|| "Player".into());
            ui.end_row();
            ui.label("Précharger les capitales");
            ui.checkbox(&mut s.precache_maps, "Thayd, Illium… chargées au démarrage (plus long, mais connexion plus rapide)");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.label(RichText::new("Launcher").strong().color(GOLD));
        egui::Grid::new("p_launcher").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Démarrer le serveur à l'ouverture");
            ui.checkbox(&mut s.start_on_open, "");
            ui.end_row();
            ui.label("Sauvegarde à la fermeture du jeu");
            ui.checkbox(&mut s.auto_backup_on_game_exit, "");
            ui.end_row();
            ui.label("Sauvegardes automatiques conservées");
            ui.add(egui::DragValue::new(&mut s.auto_backups_kept).range(1..=100));
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.label(RichText::new("Développement").strong().color(GOLD));
        egui::Grid::new("p_dev").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Connexion externe");
            ui.checkbox(&mut s.external_login, "STS (6600) et Auth (23115) de NexusForever laissés arrêtés")
                .on_hover_text("Pour essayer StarCore : lance « starcore run », il prend ces deux ports sur la même base. StarHome démarre le reste du serveur et lance le jeu comme d'habitude.");
            ui.end_row();
        });
        if s.external_login != saved.external_login && snap.state.services_up() {
            ui.colored_label(DIM, "Pris en compte au prochain démarrage du serveur.");
        }
        let dirty = *s != saved;
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(dirty, egui::Button::new(RichText::new("Enregistrer").strong())).clicked() {
                self.send(Command::SettingsChanged(self.settings.clone()));
            }
            if ui.add_enabled(dirty, egui::Button::new("Annuler les modifications")).clicked() {
                self.settings = saved.clone();
            }
            if dirty {
                ui.colored_label(WARN, "modifications non enregistrées");
            }
        });
        self.messages(ui, snap);

        ui.add_space(12.0);
        ui.separator();
        ui.label(RichText::new("Maintenance").strong().color(GOLD));
        ui.horizontal_wrapped(|ui| {
            let busy = snap.state.is_busy();
            if ui.add_enabled(!busy, egui::Button::new("Vérifier l'installation")).clicked() {
                self.send(Command::Verify);
            }
            if ui.add_enabled(!busy && snap.state != State::Playing, egui::Button::new("Mettre à jour les bases / réimporter le monde…")).clicked() {
                self.pending = Some(Pending::Migrations);
            }
            let stopped = matches!(snap.state, State::Stopped | State::Error | State::NotInstalled);
            if ui
                .add_enabled(stopped && snap.client.is_ok(), egui::Button::new("Réextraire les données du client…"))
                .on_disabled_hover_text("Serveur arrêté et client WildStar valide nécessaires")
                .clicked()
            {
                self.pending = Some(Pending::Extract);
            }
            if ui.button("Dossier d'installation").clicked() {
                open_path(&self.layout.root);
            }
            if ui.button("Dossier des journaux").clicked() {
                open_path(&self.layout.logs());
            }
        });
    }

    // ------------------------------------------------------------ Journaux

    fn logs(&mut self, ui: &mut egui::Ui) {
        let mut keys: Vec<(String, String)> = vec![("launcher".into(), "Launcher".into())];
        keys.extend(SERVICES.iter().map(|d| (d.key.to_string(), d.label.to_string())));
        keys.push(("Migrations".into(), "Migrations des bases".into()));
        keys.push(("MapGenerator".into(), "Extraction des données du client".into()));
        keys.push(("mariadb-error".into(), "MariaDB".into()));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Journal").strong().color(GOLD));
            let current = keys.iter().find(|(k, _)| *k == self.log_key).map(|(_, l)| l.clone()).unwrap_or_default();
            egui::ComboBox::from_id_salt("journal").selected_text(current).width(240.0).show_ui(ui, |ui| {
                for (k, l) in &keys {
                    ui.selectable_value(&mut self.log_key, k.clone(), l);
                }
            });
            if ui.button("Copier").clicked() {
                ui.ctx().copy_text(self.log_cache.2.join("\n"));
            }
            if ui.button("Ouvrir le fichier").clicked() {
                let _ = std::process::Command::new("notepad").arg(self.layout.logs().join(format!("{}.log", self.log_key))).spawn();
            }
        });
        // les services ont leurs dernières lignes en mémoire ; sinon lecture du fichier (au plus une fois par seconde)
        let stale = self.log_cache.0 != self.log_key || self.log_cache.1.map(|t| t.elapsed() > Duration::from_millis(900)).unwrap_or(true);
        if stale {
            let mut lines = self.book.snapshot(&self.log_key);
            if lines.is_empty() {
                let path = self.layout.logs().join(format!("{}.log", self.log_key));
                let text = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_else(|_| format!("({} absent)", path.display()));
                let all: Vec<&str> = text.lines().collect();
                lines = all[all.len().saturating_sub(1500)..].iter().map(|s| s.to_string()).collect();
            }
            self.log_cache = (self.log_key.clone(), Some(Instant::now()), lines);
        }
        let height = (ui.available_height() - 10.0).max(240.0);
        egui::Frame::new().fill(Color32::from_black_alpha(160)).inner_margin(8.0).show(ui, |ui| {
            egui::ScrollArea::both().id_salt("journal_scroll").max_height(height).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                for l in &self.log_cache.2 {
                    let col = if l.contains("[ERROR]") || l.contains("[FATAL]") || l.contains("ERREUR") {
                        ERR
                    } else if l.contains("[WARN]") {
                        WARN
                    } else {
                        Color32::from_rgb(220, 220, 230)
                    };
                    ui.label(RichText::new(l).monospace().size(12.0).color(col));
                }
            });
        });
    }

    // ------------------------------------------------------------ fenêtres

    fn confirm_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        let Some(p) = &self.pending else { return };
        let (title, text, action) = match p {
            Pending::DeleteAccount(id, email, n) => (
                "Supprimer le compte",
                format!("Supprimer définitivement le compte {email} et ses {n} personnage(s) (objets, quêtes, maison…) ? Cette action est irréversible : pense à sauvegarder avant."),
                "Supprimer",
            )
            .clone_with(Some(Command::DeleteAccount(*id))),
            Pending::Restore(path, name) => (
                "Restaurer une sauvegarde",
                format!(
                    "Restaurer {name} ? Les comptes et personnages actuels seront remplacés. Une sauvegarde de sécurité de l'état actuel est faite avant, et les serveurs sont redémarrés si besoin."
                ),
                "Restaurer",
            )
            .clone_with(Some(Command::Restore(path.clone()))),
            Pending::DeleteBackup(path, name) => {
                ("Supprimer la sauvegarde", format!("Supprimer définitivement {name} ?"), "Supprimer").clone_with(Some(Command::DeleteBackup(path.clone())))
            }
            Pending::Migrations => (
                "Mettre à jour les bases",
                "Relancer les migrations et réappliquer les fichiers de la base monde ? Les serveurs sont arrêtés pendant l'opération puis redémarrés. Les comptes et personnages ne sont pas touchés."
                    .to_string(),
                "Lancer",
            )
                .clone_with(Some(Command::RunMigrations)),
            Pending::Extract => (
                "Réextraire les données du jeu",
                "Extraire à nouveau les tables et les cartes depuis ton client WildStar (≈ 5 min, 3,4 Go) ? Les données actuelles ne sont remplacées qu'une fois l'extraction réussie. À faire après un changement de client ou si des cartes sont abîmées."
                    .to_string(),
                "Extraire",
            )
                .clone_with(Some(Command::ExtractData)),
            Pending::CloseWhilePlaying => (
                "Fermer StarHome",
                "WildStar est lancé : fermer StarHome arrête le serveur et déconnecte ton personnage. Continuer ?".to_string(),
                "Fermer",
            )
                .clone_with(None),
        };
        let mut decision = None;
        egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_max_width(460.0);
            ui.label(&text);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new(action.0).strong().color(ERR)).clicked() {
                    decision = Some(true);
                }
                if ui.button("Annuler").clicked() {
                    decision = Some(false);
                }
            });
        });
        match decision {
            Some(true) => {
                let p = self.pending.take();
                if let Some(c) = action.1 {
                    self.send(c);
                }
                if matches!(p, Some(Pending::CloseWhilePlaying)) {
                    self.close_confirmed = true;
                    let _ = snap;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Some(false) => self.pending = None,
            None => {}
        }
    }

    fn password_window(&mut self, ctx: &egui::Context) {
        let Some((id, email, pwd)) = &mut self.pwd_edit else { return };
        let mut close = false;
        let mut send = None;
        egui::Window::new("Changer le mot de passe").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("Compte {email}"));
            ui.add(egui::TextEdit::singleline(pwd).password(true).hint_text("nouveau mot de passe").desired_width(260.0));
            ui.horizontal(|ui| {
                if ui.add_enabled(!pwd.is_empty(), egui::Button::new("Enregistrer")).clicked() {
                    send = Some(Command::SetPassword(*id, pwd.clone()));
                    close = true;
                }
                if ui.button("Annuler").clicked() {
                    close = true;
                }
            });
        });
        if let Some(c) = send {
            self.send(c);
        }
        if close {
            self.pwd_edit = None;
        }
    }

    fn report_window(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.show_report {
            return;
        }
        let Some(text) = &snap.report else { return };
        let mut open = true;
        egui::Window::new("Vérification de l'installation").open(&mut open).default_width(640.0).default_height(460.0).show(ctx, |ui| {
            if ui.button("Copier").clicked() {
                ui.ctx().copy_text(text.clone());
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for l in text.lines() {
                    let col = if l.trim_start().starts_with("!!") || l.contains("OCCUPÉ") {
                        ERR
                    } else if l.trim_start().starts_with("OK") {
                        OK_COLOR
                    } else {
                        Color32::WHITE
                    };
                    ui.label(RichText::new(l).monospace().color(col));
                }
            });
        });
        if !open {
            self.show_report = false;
        }
    }
}

trait CloneWith {
    fn clone_with(self, c: Option<Command>) -> (&'static str, String, (&'static str, Option<Command>));
}

impl CloneWith for (&'static str, String, &'static str) {
    fn clone_with(self, c: Option<Command>) -> (&'static str, String, (&'static str, Option<Command>)) {
        (self.0, self.1, (self.2, c))
    }
}

fn role_combo(ui: &mut egui::Ui, id: &str, role: &mut u32) {
    egui::ComboBox::from_id_salt(id).selected_text(db::role_label(*role)).width(150.0).show_ui(ui, |ui| {
        for (rid, _, label) in db::ROLES {
            ui.selectable_value(role, rid, label);
        }
    });
}

fn lang_label(l: &str) -> &'static str {
    match l {
        "fr" => "Français",
        "en" => "Anglais",
        "de" => "Allemand",
        _ => "Automatique (archives présentes)",
    }
}
