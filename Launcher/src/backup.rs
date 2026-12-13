//! Sauvegardes : export des bases joueurs (auth, personnages, discussion, amis, groupes, requêtes) et des réglages
//! dans un zip horodaté de UserData\Sauvegardes, avec manifeste et empreintes SHA-256 ; restauration vérifiée.
//! La base monde n'est pas sauvegardée : elle est reconstituée depuis le dépôt worlddb.

use crate::db::MariaDb;
use crate::paths::{Layout, USER_DATABASES};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const AUTO_LABEL: &str = "automatique";
const MANIFEST: &str = "backup.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestFile {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub created: String,
    pub label: String,
    pub launcher: String,
    pub server_commit: String,
    pub files: Vec<ManifestFile>,
}

#[derive(Clone, Debug)]
pub struct BackupInfo {
    pub path: PathBuf,
    pub name: String,
    pub label: String,
    pub created: String,
    pub size: u64,
}

fn sanitize(label: &str) -> String {
    let s: String = label.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect();
    s.trim_matches('_').chars().take(40).collect()
}

pub fn server_commit(layout: &Layout) -> String {
    std::fs::read_to_string(layout.build_info())
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s.trim_start_matches('\u{feff}')).ok())
        .and_then(|v| v["commit"].as_str().map(str::to_string))
        .unwrap_or_default()
}

pub fn create(db: &MariaDb, layout: &Layout, label: &str) -> Result<PathBuf, String> {
    let dir = layout.backups();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = layout.user_data().join(".backup-tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;

    let mut files = Vec::new();
    for d in USER_DATABASES {
        let name = format!("{}.sql", crate::paths::db_name(d));
        db.dump(d, &tmp.join(&name))?;
        files.push(name);
    }
    if layout.settings_file().is_file() {
        std::fs::copy(layout.settings_file(), tmp.join("settings.json")).map_err(|e| e.to_string())?;
        files.push("settings.json".into());
    }
    let mut manifest = Manifest {
        created: crate::util::datetime_readable(),
        label: label.to_string(),
        launcher: Layout::version().into(),
        server_commit: server_commit(layout),
        files: Vec::new(),
    };
    for f in &files {
        let p = tmp.join(f);
        manifest.files.push(ManifestFile { name: f.clone(), sha256: crate::util::sha256_file(&p)?, size: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0) });
    }

    let zip_path = dir.join(format!("StarHome-{}-{}.zip", crate::util::datetime_compact(), sanitize(label)));
    let out = std::fs::File::create(&zip_path).map_err(|e| format!("{} : {e}", zip_path.display()))?;
    let mut zip = zip::ZipWriter::new(out);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    for f in &files {
        zip.start_file(f.as_str(), opts).map_err(|e| e.to_string())?;
        let mut src = std::fs::File::open(tmp.join(f)).map_err(|e| e.to_string())?;
        std::io::copy(&mut src, &mut zip).map_err(|e| e.to_string())?;
    }
    zip.start_file(MANIFEST, opts).map_err(|e| e.to_string())?;
    zip.write_all(serde_json::to_string_pretty(&manifest).unwrap().as_bytes()).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    crate::util::log(format!("sauvegarde créée : {}", zip_path.display()));
    Ok(zip_path)
}

pub fn read_manifest(zip_path: &Path) -> Result<Manifest, String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("archive illisible : {e}"))?;
    let mut s = String::new();
    z.by_name(MANIFEST).map_err(|_| "manifeste backup.json absent".to_string())?.read_to_string(&mut s).map_err(|e| e.to_string())?;
    serde_json::from_str(&s).map_err(|e| format!("manifeste illisible : {e}"))
}

pub fn list(layout: &Layout) -> Vec<BackupInfo> {
    let mut out: Vec<BackupInfo> = std::fs::read_dir(layout.backups())
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().map(|x| x.eq_ignore_ascii_case("zip")).unwrap_or(false))
                .map(|e| {
                    let path = e.path();
                    let (label, created) = read_manifest(&path).map(|m| (m.label, m.created)).unwrap_or_else(|_| ("(illisible)".into(), String::new()));
                    BackupInfo { name: e.file_name().to_string_lossy().into_owned(), size: e.metadata().map(|m| m.len()).unwrap_or(0), path, label, created }
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

/// Ne garde que les `keep` sauvegardes automatiques les plus récentes (les autres ne sont jamais supprimées).
pub fn rotate(layout: &Layout, keep: usize) {
    let autos: Vec<BackupInfo> = list(layout).into_iter().filter(|b| b.label == AUTO_LABEL).collect();
    for old in autos.iter().skip(keep.max(1)) {
        if std::fs::remove_file(&old.path).is_ok() {
            crate::util::log(format!("rotation : sauvegarde automatique supprimée {}", old.name));
        }
    }
}

/// Restaure une sauvegarde (services de jeu arrêtés par l'appelant, base démarrée). Empreintes vérifiées avant
/// toute modification.
pub fn restore(db: &MariaDb, layout: &Layout, zip_path: &Path) -> Result<(), String> {
    let manifest = read_manifest(zip_path)?;
    let tmp = layout.user_data().join(".restore-tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    for mf in &manifest.files {
        let mut entry = z.by_name(&mf.name).map_err(|_| format!("{} absent de l'archive", mf.name))?;
        let mut out = std::fs::File::create(tmp.join(&mf.name)).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
        drop(out);
        let h = crate::util::sha256_file(&tmp.join(&mf.name))?;
        if h != mf.sha256 {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(format!("empreinte incorrecte pour {} : archive altérée, rien n'a été modifié", mf.name));
        }
    }
    for d in USER_DATABASES {
        let name = format!("{}.sql", crate::paths::db_name(d));
        if manifest.files.iter().any(|f| f.name == name) {
            db.import(d, &tmp.join(&name))?;
            crate::util::log(format!("restauration : {name}"));
        }
    }
    if manifest.files.iter().any(|f| f.name == "settings.json") {
        let _ = std::fs::copy(tmp.join("settings.json"), layout.settings_file());
    }
    let _ = std::fs::remove_dir_all(&tmp);
    crate::util::log(format!("sauvegarde restaurée : {}", zip_path.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_become_safe_file_names() {
        assert_eq!(super::sanitize("avant raid / test"), "avant_raid___test");
        assert_eq!(super::sanitize("automatique"), "automatique");
    }
}
