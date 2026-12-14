//! Client WildStar : contrôle (WildStar64.exe 1.7.8.16042, archives ClientData), langue, lancement vers le
//! serveur local (mêmes arguments que NexusForever.ClientConnector).

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};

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

/// Ligne de commande donnée au jeu : les arguments seuls, sans le chemin de l'exécutable, exactement comme
/// NexusForever.ClientConnector (CreateProcess avec l'exécutable à part). Avec le chemin en tête (ce que fait
/// `std::process::Command`), WildStar64.exe ne reconnaît pas ses arguments — notamment quand le chemin contient une
/// espace, comme « H:\Wilds Star » — et relance son launcher d'origine (WildStar.exe), qui cherche son serveur de mise
/// à jour sur Internet (« Échec de la mise à jour… a02f0067 »).
pub fn command_line(language: &str) -> String {
    launch_args(language).join(" ")
}

/// Processus du jeu lancé par `launch` (poignée Windows, fermée à la destruction).
pub struct GameProcess {
    handle: HANDLE,
    pid: u32,
}

// une poignée de processus s'utilise depuis n'importe quel thread
unsafe impl Send for GameProcess {}

impl GameProcess {
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Code de sortie si le jeu est fermé, `None` s'il tourne encore.
    pub fn try_wait(&self) -> Option<u32> {
        unsafe {
            if WaitForSingleObject(self.handle, 0) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0u32;
            GetExitCodeProcess(self.handle, &mut code);
            Some(code)
        }
    }

    /// Ferme le jeu de force et attend sa fin (5 s au plus).
    pub fn kill(&self) {
        unsafe {
            TerminateProcess(self.handle, 1);
            WaitForSingleObject(self.handle, 5000);
        }
    }
}

impl Drop for GameProcess {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

/// Lance WildStar64.exe vers le serveur local, depuis son dossier, avec `command_line` pour seule ligne de commande.
pub fn launch(info: &ClientInfo, language: &str) -> Result<GameProcess, String> {
    if let Some(p) = info.problem() {
        return Err(p);
    }
    let dir = info.exe.parent().unwrap_or(Path::new("."));
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let app = wide(info.exe.as_os_str());
    let cwd = wide(dir.as_os_str());
    // tampon modifiable : CreateProcessW peut écrire dans la ligne de commande
    let mut cmd: Vec<u16> = command_line(language).encode_utf16().chain(Some(0)).collect();
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(app.as_ptr(), cmd.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), cwd.as_ptr(), &si, &mut pi)
    };
    if ok == 0 {
        return Err(crate::util::spawn_error("WildStar64.exe", &std::io::Error::last_os_error()));
    }
    unsafe {
        CloseHandle(pi.hThread);
    }
    Ok(GameProcess { handle: pi.hProcess, pid: pi.dwProcessId })
}

/// Launcher d'origine du client (WildStar.exe à la racine du client), que WildStar64.exe relance s'il refuse ses
/// arguments.
pub fn original_launcher(info: &ClientInfo) -> PathBuf {
    info.dir.join("WildStar.exe")
}

#[cfg(test)]
mod tests {
    #[test]
    fn launch_arguments_point_to_loopback() {
        let a = super::launch_args("fr").join(" ");
        assert_eq!(a, "/auth 127.0.0.1 /authNc 127.0.0.1 /lang fr /patcher 127.0.0.1 /SettingsKey WildStar /realmDataCenterId 9");
    }

    #[test]
    fn command_line_has_arguments_only() {
        // pas de chemin d'exécutable en tête : c'est ce qui fait relancer le launcher d'origine au jeu
        let c = super::command_line("fr");
        assert!(c.starts_with("/auth 127.0.0.1 "), "{c}");
        assert!(!c.to_lowercase().contains(".exe"));
    }

    #[test]
    fn launched_process_is_tracked_until_it_exits() {
        // même mécanisme que pour le jeu, sur un programme de Windows qui se termine seul
        let exe = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\where.exe");
        let info = super::ClientInfo { dir: exe.parent().unwrap().to_path_buf(), exe: exe.clone(), exe_present: true, version: Some((1, 7, 8, super::EXPECTED_BUILD)), archive_ok: true, languages: vec!["fr".into()] };
        if info.problem().is_some() {
            return; // contrôle du client propre à WildStar : rien à tester ici
        }
        let g = super::launch(&info, "fr").unwrap();
        assert!(g.id() > 0);
        let t = std::time::Instant::now();
        while g.try_wait().is_none() && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(g.try_wait().is_some());
    }

    /// Essai avec le vrai client (`WildStar\` à la racine) : il doit rester ouvert (pas de relance du launcher
    /// d'origine). À lancer jeu fermé : `cargo test --release -- --ignored real_client`.
    #[test]
    #[ignore]
    fn real_client_stays_up() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let info = super::probe(&root.join("WildStar"));
        assert!(info.problem().is_none(), "{:?}", info.problem());
        let g = super::launch(&info, "fr").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(12));
        let alive = g.try_wait().is_none();
        let relaunched = crate::process::find_by_path(&super::original_launcher(&info));
        println!("pid {} ; en marche après 12 s : {alive} ; launcher d'origine : {relaunched:?}", g.id());
        g.kill();
        assert!(alive, "le jeu s'est fermé");
        assert!(relaunched.is_empty(), "le jeu a relancé WildStar.exe");
    }

    #[test]
    fn language_falls_back_to_available_archive() {
        let info = super::ClientInfo { languages: vec!["fr".into()], ..Default::default() };
        assert_eq!(info.language("en"), "fr");
        assert_eq!(info.language("fr"), "fr");
    }
}
