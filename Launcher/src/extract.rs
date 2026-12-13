//! Extraction des données du jeu depuis le client avec NexusForever.MapGenerator : tables (.tbl), fichiers de langue
//! (.bin) et cartes (.nfmap) dans `Server\Data`. Ces données dérivent du client : elles ne sont jamais distribuées,
//! chaque installation les produit depuis son propre client (≈ 5 min, 3,4 Go pour le client 16042).

use crate::client::ClientInfo;
use crate::paths::Layout;
use crate::services::LogBook;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAPGEN_EXE: &str = "NexusForever.MapGenerator.exe";
/// Cartes produites depuis le client 1.7.8.16042 (référence pour la barre de progression).
pub const EXPECTED_MAPS: usize = 115;
/// Espace libre exigé avant d'extraire (cartes ≈ 3,4 Go, plus une marge).
pub const REQUIRED_SPACE: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataStatus {
    pub maps: usize,
    pub tables: usize,
    pub languages: usize,
}

impl DataStatus {
    pub fn read_dir(data: &Path) -> DataStatus {
        DataStatus {
            maps: crate::util::dir_file_count(&data.join("map"), "nfmap"),
            tables: crate::util::dir_file_count(&data.join("tbl"), "tbl"),
            languages: crate::util::dir_file_count(&data.join("tbl"), "bin"),
        }
    }
    pub fn read(layout: &Layout) -> DataStatus {
        DataStatus::read_dir(&layout.data())
    }
    pub fn ready(&self) -> bool {
        self.maps > 0 && self.tables > 0 && self.languages > 0
    }
    pub fn describe(&self) -> String {
        format!("{} cartes, {} tables, {} langue(s)", self.maps, self.tables, self.languages)
    }
}

pub fn mapgen_exe(layout: &Layout) -> PathBuf {
    layout.mapgen_dir().join(MAPGEN_EXE)
}

/// Octets libres pour l'utilisateur sur le volume de `path` (le dossier doit exister).
pub fn free_space(path: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok != 0 { Some(free) } else { None }
}

/// Part de l'extraction accomplie : les tables sortent en quelques secondes, les cartes font l'essentiel.
pub fn progress_fraction(st: &DataStatus) -> f32 {
    let tables = if st.tables > 0 { 0.05 } else { 0.0 };
    tables + 0.95 * (st.maps as f32 / EXPECTED_MAPS as f32).min(1.0)
}

/// Lance l'extraction et remplace `Server\Data\{map,tbl}` si elle réussit. `progress(fraction, message)` est appelé
/// chaque seconde ; `cancel` interrompt l'extracteur.
pub fn run(
    layout: &Layout,
    client: &ClientInfo,
    book: &Arc<LogBook>,
    job: Option<&crate::process::Job>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32, String),
) -> Result<DataStatus, String> {
    let exe = mapgen_exe(layout);
    if !exe.is_file() {
        return Err(format!("extracteur introuvable : {}", exe.display()));
    }
    if let Some(p) = client.problem() {
        return Err(format!("client WildStar : {p} — indique son dossier dans Paramètres"));
    }
    std::fs::create_dir_all(layout.server()).map_err(|e| e.to_string())?;
    if let Some(free) = free_space(&layout.server()) {
        if free < REQUIRED_SPACE {
            return Err(format!(
                "espace disque insuffisant : {} libres, {} nécessaires pour les données du jeu",
                crate::util::human_size(free),
                crate::util::human_size(REQUIRED_SPACE)
            ));
        }
    }
    let staging = layout.data_staging();
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| format!("nettoyage de {} : {e}", staging.display()))?;
    }
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    // l'extracteur n'a pas de configuration de journal : sans elle, il n'écrit rien
    std::fs::write(layout.mapgen_dir().join("nlog.config"), crate::services::NLOG_CONFIG).map_err(|e| e.to_string())?;

    let patch = client.dir.join("Patch");
    crate::util::log(format!("extraction des données : {} → {}", patch.display(), staging.display()));
    let mut cmd = Command::new(&exe);
    cmd.args(["-i".as_ref(), patch.as_os_str(), "-e".as_ref(), "-g".as_ref(), "-o".as_ref(), staging.as_os_str()])
        .current_dir(layout.mapgen_dir())
        .creation_flags(crate::db::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::services::dotnet_env(&mut cmd, layout);
    book.clear("MapGenerator");
    let mut child = cmd.spawn().map_err(|e| crate::util::spawn_error(MAPGEN_EXE, &e))?;
    if let Some(j) = job {
        j.assign(&child);
    }
    let file = Arc::new(Mutex::new(crate::services::open_log(layout, "MapGenerator")));
    let unused = Arc::new(AtomicBool::new(false));
    let readers = [
        crate::services::pump(child.stdout.take().unwrap(), "MapGenerator".into(), file.clone(), book.clone(), unused.clone()),
        crate::services::pump(child.stderr.take().unwrap(), "MapGenerator".into(), file, book.clone(), unused),
    ];
    let t = Instant::now();
    let status = loop {
        if let Ok(Some(s)) = child.try_wait() {
            break s;
        }
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_dir_all(&staging);
            return Err("extraction annulée".into());
        }
        if t.elapsed() > Duration::from_secs(90 * 60) {
            let _ = child.kill();
            return Err("l'extraction n'a pas abouti en 90 minutes : voir Logs\\MapGenerator.log".into());
        }
        let st = DataStatus::read_dir(&staging);
        progress(
            progress_fraction(&st),
            format!("Extraction des données du client (une seule fois) : {} / ≈{} cartes, {} tables…", st.maps, EXPECTED_MAPS, st.tables),
        );
        std::thread::sleep(Duration::from_secs(1));
    };
    for r in readers {
        let _ = r.join();
    }
    let st = DataStatus::read_dir(&staging);
    if !status.success() || !st.ready() {
        return Err(format!(
            "échec de l'extraction (code {:?}, {}) : voir Logs\\MapGenerator.log",
            status.code(),
            st.describe()
        ));
    }
    let grid_errors = book.snapshot("MapGenerator").iter().filter(|l| l.contains("[ERROR]")).count();

    // remplacement : anciennes données retirées seulement maintenant ; le cache des tables du serveur est périmé
    let data = layout.data();
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    for sub in ["map", "tbl"] {
        let dest = data.join(sub);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| format!("remplacement de {} : {e}", dest.display()))?;
        }
        std::fs::rename(staging.join(sub), &dest).map_err(|e| format!("déplacement vers {} : {e}", dest.display()))?;
    }
    let _ = std::fs::remove_dir_all(layout.cache_dir());
    let _ = std::fs::remove_dir_all(&staging);
    let done = DataStatus::read(layout);
    crate::util::log(format!(
        "données extraites en {} s : {}{}",
        t.elapsed().as_secs(),
        done.describe(),
        if grid_errors > 0 { format!(" ({grid_errors} cases de carte illisibles ignorées)") } else { String::new() }
    ));
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_follows_maps() {
        assert_eq!(progress_fraction(&DataStatus::default()), 0.0);
        let half = progress_fraction(&DataStatus { maps: EXPECTED_MAPS / 2, tables: 384, languages: 1 });
        assert!(half > 0.5 && half < 0.6, "{half}");
        assert_eq!(progress_fraction(&DataStatus { maps: EXPECTED_MAPS + 10, tables: 384, languages: 1 }), 1.0);
    }

    #[test]
    fn data_needs_maps_tables_and_a_language() {
        assert!(!DataStatus { maps: 115, tables: 384, languages: 0 }.ready());
        assert!(DataStatus { maps: 115, tables: 384, languages: 1 }.ready());
    }

    #[test]
    fn free_space_of_current_volume_is_known() {
        assert!(free_space(&std::env::current_dir().unwrap()).unwrap_or(0) > 0);
    }
}
