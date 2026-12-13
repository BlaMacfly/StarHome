//! Utilitaires : horodatage local, journal du launcher, empreintes SHA-256, aléa, tailles lisibles.

use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;

fn local_offset_seconds() -> i64 {
    use windows_sys::Win32::System::Time::GetTimeZoneInformation;
    unsafe {
        let mut tz = std::mem::zeroed();
        let r = GetTimeZoneInformation(&mut tz);
        let bias = tz.Bias + if r == 2 { tz.DaylightBias } else { tz.StandardBias };
        -(bias as i64) * 60
    }
}

/// (année, mois, jour) depuis un nombre de jours depuis 1970-01-01 (algorithme de H. Hinnant).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

struct LocalTime {
    y: i64,
    mo: u32,
    d: u32,
    h: u32,
    mi: u32,
    s: u32,
}

fn now_local() -> LocalTime {
    let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + local_offset_seconds();
    let days = epoch.div_euclid(86_400);
    let t = epoch.rem_euclid(86_400) as u32;
    let (y, mo, d) = civil_from_days(days);
    LocalTime { y, mo, d, h: t / 3600, mi: (t % 3600) / 60, s: t % 60 }
}

/// « 23:05:28 »
pub fn time_hms() -> String {
    let t = now_local();
    format!("{:02}:{:02}:{:02}", t.h, t.mi, t.s)
}

/// « 2026-12-13 23:05:28 »
pub fn datetime_readable() -> String {
    let t = now_local();
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.y, t.mo, t.d, t.h, t.mi, t.s)
}

/// « 20261213-230528 » (noms de fichiers)
pub fn datetime_compact() -> String {
    let t = now_local();
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.y, t.mo, t.d, t.h, t.mi, t.s)
}

static LOG_PATH: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);

pub fn init_log(path: &Path) {
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    *LOG_PATH.lock().unwrap() = Some(path.to_path_buf());
}

/// Journal du launcher (Logs\launcher.log), une ligne horodatée par événement.
pub fn log(msg: impl AsRef<str>) {
    let guard = LOG_PATH.lock().unwrap();
    if let Some(p) = guard.as_ref() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{} {}", datetime_readable(), msg.as_ref());
        }
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    getrandom::fill(&mut v).expect("générateur aléatoire du système");
    v
}

/// Mot de passe aléatoire (lettres et chiffres), pour les comptes SQL locaux.
pub fn random_password(len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    random_bytes(len).iter().map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char).collect()
}

pub fn human_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} Go", bytes as f64 / (1u64 << 30) as f64)
    } else if bytes >= 1 << 20 {
        format!("{:.1} Mo", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} Ko", bytes / 1024)
    }
}

pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                total += dir_size(&p);
            } else if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

pub fn dir_file_count(dir: &Path, ext: &str) -> usize {
    std::fs::read_dir(dir)
        .map(|r| r.filter_map(Result::ok).filter(|e| e.path().extension().map(|x| x.eq_ignore_ascii_case(ext)).unwrap_or(false)).count())
        .unwrap_or(0)
}

/// Retire les séquences d'échappement ANSI (couleurs de console) d'une ligne de journal.
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Message d'erreur de lancement d'un programme, avec une explication quand Windows a bloqué l'exécutable.
pub fn spawn_error(name: &str, e: &std::io::Error) -> String {
    match e.raw_os_error() {
        Some(4551) | Some(4553) | Some(1260) => format!("{name} : {e}. Windows (contrôle des applications) a bloqué ce programme."),
        Some(225) => format!("{name} : {e}. L'antivirus a bloqué ce programme."),
        _ => format!("{name} : {e}"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ansi_sequences_are_removed() {
        assert_eq!(super::strip_ansi("\u{1b}[37m[INFO]\u{1b}[0m ok"), "[INFO] ok");
    }

    #[test]
    fn passwords_are_alphanumeric() {
        let p = super::random_password(24);
        assert_eq!(p.len(), 24);
        assert!(p.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}
