//! Client WildStar : contrôle (WildStar64.exe 1.7.8.16042, archives ClientData), langue, lancement vers le
//! serveur local (mêmes arguments que NexusForever.ClientConnector).

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub const EXPECTED_BUILD: u16 = 16042;

#[derive(Clone, Debug, Default)]
pub struct ClientInfo {
    pub dir: PathBuf,
    pub exe: PathBuf,
    pub exe_present: bool,
    pub version: Option<(u16, u16, u16, u16)>,
    pub archive_ok: bool,
    /// Langues dont l'archive est présente (« fr », « en », « de »).
    pub languages: Vec<String>,
}

impl ClientInfo {
    pub fn is_ok(&self) -> bool {
        self.exe_present && self.archive_ok && self.version.map(|v| v.3 == EXPECTED_BUILD).unwrap_or(false) && !self.languages.is_empty()
    }

    pub fn version_string(&self) -> String {
        self.version.map(|(a, b, c, d)| format!("{a}.{b}.{c}.{d}")).unwrap_or_else(|| "?".into())
    }

    pub fn problem(&self) -> Option<String> {
        if !self.exe_present {
            return Some(format!("WildStar64.exe introuvable dans {}", self.dir.join("Client64").display()));
        }
        if self.version.map(|v| v.3 != EXPECTED_BUILD).unwrap_or(true) {
            return Some(format!("version {} : NexusForever n'accepte que la version 1.7.8.{EXPECTED_BUILD}", self.version_string()));
        }
        if !self.archive_ok {
            return Some("archives Patch\\ClientData.index / .archive manquantes".into());
        }
        if self.languages.is_empty() {
            return Some("aucune archive de langue (ClientDataFR, ClientDataEN, ClientDataDE)".into());
        }
        None
    }

    /// Langue passée au client : réglage si son archive est présente, sinon français, anglais, allemand.
    pub fn language(&self, preferred: &str) -> String {
        if self.languages.iter().any(|l| l == preferred) {
            return preferred.into();
        }
        for l in ["fr", "en", "de"] {
            if self.languages.iter().any(|x| x == l) {
                return l.into();
            }
        }
        "en".into()
    }
}

pub fn client_dir(layout: &crate::paths::Layout, settings: &crate::settings::Settings) -> PathBuf {
    if settings.client_dir.trim().is_empty() { layout.default_client_dir() } else { PathBuf::from(settings.client_dir.trim()) }
}

pub fn probe(dir: &Path) -> ClientInfo {
    let exe = dir.join("Client64").join("WildStar64.exe");
    let patch = dir.join("Patch");
    let mut languages = Vec::new();
    for (code, file) in [("fr", "ClientDataFR.index"), ("en", "ClientDataEN.index"), ("de", "ClientDataDE.index")] {
        if patch.join(file).is_file() {
            languages.push(code.to_string());
        }
    }
    ClientInfo {
        dir: dir.to_path_buf(),
        exe_present: exe.is_file(),
        version: if exe.is_file() { file_version(&exe) } else { None },
        exe,
        archive_ok: patch.join("ClientData.index").is_file() && patch.join("ClientData.archive").is_file(),
        languages,
    }
}

/// Version binaire (VS_FIXEDFILEINFO) d'un exécutable.
pub fn file_version(path: &Path) -> Option<(u16, u16, u16, u16)> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    let file: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(file.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(file.as_ptr(), 0, size, data.as_mut_ptr() as *mut _) == 0 {
            return None;
        }
        let root: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(data.as_ptr() as *const _, root.as_ptr(), &mut ptr, &mut len) == 0 || ptr.is_null() {
            return None;
        }
        let info = &*(ptr as *const VS_FIXEDFILEINFO);
        Some(((info.dwFileVersionMS >> 16) as u16, (info.dwFileVersionMS & 0xffff) as u16, (info.dwFileVersionLS >> 16) as u16, (info.dwFileVersionLS & 0xffff) as u16))
    }
}

/// Arguments de connexion au serveur local (cf. NexusForever.ClientConnector).
pub fn launch_args(language: &str) -> Vec<String> {
    let host = "127.0.0.1";
    ["/auth", host, "/authNc", host, "/lang", language, "/patcher", host, "/SettingsKey", "WildStar", "/realmDataCenterId", "9"].iter().map(|s| s.to_string()).collect()
}

pub fn launch(info: &ClientInfo, language: &str) -> Result<Child, String> {
    if let Some(p) = info.problem() {
        return Err(p);
    }
    let dir = info.exe.parent().unwrap_or(Path::new("."));
    Command::new(&info.exe).args(launch_args(language)).current_dir(dir).spawn().map_err(|e| crate::util::spawn_error("WildStar64.exe", &e))
}

#[cfg(test)]
mod tests {
    #[test]
    fn launch_arguments_point_to_loopback() {
        let a = super::launch_args("fr").join(" ");
        assert_eq!(a, "/auth 127.0.0.1 /authNc 127.0.0.1 /lang fr /patcher 127.0.0.1 /SettingsKey WildStar /realmDataCenterId 9");
    }

    #[test]
    fn language_falls_back_to_available_archive() {
        let info = super::ClientInfo { languages: vec!["fr".into()], ..Default::default() };
        assert_eq!(info.language("en"), "fr");
        assert_eq!(info.language("fr"), "fr");
    }
}
