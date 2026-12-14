//! Processus Windows : recherche par chemin d'exécutable, arrêt forcé, Ctrl+C envoyé à la console (cachée) d'un
//! serveur .NET pour un arrêt propre, objet de travail (job) qui ferme les serveurs si le launcher disparaît, et ports TCP
//! en écoute lus dans la table de Windows (sans se connecter).

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess};

fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        if ok { Some(String::from_utf16_lossy(&buf[..len as usize])) } else { None }
    }
}

/// Processus en cours dont l'exécutable est exactement `exe` (comparaison sans la casse).
pub fn find_by_path(exe: &Path) -> Vec<u32> {
    let target = exe.display().to_string().to_lowercase();
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let n = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                if n == name && image_path(e.th32ProcessID).map(|p| p.to_lowercase() == target).unwrap_or(false) {
                    out.push(e.th32ProcessID);
                }
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

pub fn kill_pid(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        ok
    }
}

static CONSOLE_LOCK: Mutex<()> = Mutex::new(());

/// Ctrl+C vers un processus console lancé sans fenêtre : le launcher s'attache un instant à sa console, ignore
/// lui-même l'évènement, l'émet, puis se détache. L'hôte .NET (ConsoleLifetime) déclenche alors un arrêt propre.
pub fn send_ctrl_c(pid: u32) -> bool {
    let _guard = CONSOLE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return false;
        }
        SetConsoleCtrlHandler(None, 1);
        let ok = GenerateConsoleCtrlEvent(0, 0) != 0; // CTRL_C_EVENT à tous les processus de cette console
        std::thread::sleep(Duration::from_millis(250));
        FreeConsole();
        SetConsoleCtrlHandler(None, 0);
        ok
    }
}

/// Objet de travail « fermeture = arrêt » : les serveurs qui y sont rattachés s'arrêtent avec le launcher, même en
/// cas de plantage de celui-ci (MariaDB n'y est pas rattachée : elle est arrêtée proprement par SQL).
pub struct Job(HANDLE);

unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> Option<Job> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(h);
                return None;
            }
            Some(Job(h))
        }
    }

    pub fn assign(&self, child: &std::process::Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) != 0 }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Nom de l'exécutable d'un processus (par exemple « starcore.exe »), s'il est lisible.
pub fn process_name(pid: u32) -> Option<String> {
    image_path(pid).and_then(|p| Path::new(&p).file_name().map(|n| n.to_string_lossy().into_owned()))
}

const AF_INET: u32 = 2;
const AF_INET6: u32 = 23;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

/// Table des écoutes TCP d'une famille d'adresses, dans un tampon aligné sur 8 octets.
fn tcp_listener_table(af: u32) -> Option<Vec<u64>> {
    let mut size: u32 = 0;
    let mut buf: Vec<u64> = Vec::new();
    // la table peut grandir entre l'appel qui donne la taille et celui qui la remplit
    for _ in 0..5 {
        let p = if buf.is_empty() { std::ptr::null_mut() } else { buf.as_mut_ptr().cast() };
        let r = unsafe { GetExtendedTcpTable(p, &mut size, 0, af, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        match r {
            0 if !buf.is_empty() => return Some(buf),
            0 | ERROR_INSUFFICIENT_BUFFER => buf = vec![0u64; (size as usize).div_ceil(8) + 1],
            _ => return None,
        }
    }
    None
}

/// Lignes d'une table « en-tête u32 + lignes » contenues dans `buf`, après contrôle de la taille.
fn table_rows<R: Copy>(buf: &[u64], rows_offset: usize) -> Vec<R> {
    let bytes = buf.len() * 8;
    if bytes < 4 {
        return Vec::new();
    }
    let n = unsafe { *(buf.as_ptr() as *const u32) } as usize;
    if rows_offset + n * std::mem::size_of::<R>() > bytes {
        return Vec::new();
    }
    let first = unsafe { (buf.as_ptr() as *const u8).add(rows_offset) as *const R };
    (0..n).map(|i| unsafe { *first.add(i) }).collect()
}

/// Port d'une table TCP de Windows : 16 bits de poids faible, dans l'ordre du réseau.
fn table_port(dw: u32) -> u16 {
    u16::from_be((dw & 0xffff) as u16)
}

/// Ports TCP en écoute (IPv4 et IPv6) avec le processus qui les tient, lus dans la table de Windows
/// (GetExtendedTcpTable) : aucune connexion n'est ouverte vers le programme. `None` si la table IPv4 est illisible.
pub fn tcp_listeners() -> Option<Vec<(u16, u32)>> {
    let v4 = tcp_listener_table(AF_INET)?;
    let mut out: Vec<(u16, u32)> = table_rows::<MIB_TCPROW_OWNER_PID>(&v4, std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table))
        .into_iter()
        .map(|r| (table_port(r.dwLocalPort), r.dwOwningPid))
        .collect();
    if let Some(v6) = tcp_listener_table(AF_INET6) {
        out.extend(
            table_rows::<MIB_TCP6ROW_OWNER_PID>(&v6, std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table))
                .into_iter()
                .map(|r| (table_port(r.dwLocalPort), r.dwOwningPid)),
        );
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listeners_include_our_own_socket_with_our_pid() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let all = tcp_listeners().expect("table TCP lisible");
        assert!(all.contains(&(port, std::process::id())), "port {port} absent de {} écoutes", all.len());
        drop(l);
        let after = tcp_listeners().unwrap();
        assert!(!after.iter().any(|(p, pid)| *p == port && *pid == std::process::id()));
    }

    #[test]
    fn own_process_name_is_readable() {
        let name = process_name(std::process::id()).unwrap().to_lowercase();
        assert!(name.ends_with(".exe"), "{name}");
    }
}