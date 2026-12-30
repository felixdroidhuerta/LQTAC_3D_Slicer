//! Consultas a Windows que no tiene la biblioteca estándar.
use std::{os::windows::ffi::OsStringExt, path::{Path, PathBuf}};
use windows::{
    core::{Interface, Result, BOOL, HSTRING, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::{
            Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
            Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
            Threading::{OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE},
        },
        UI::{
            Shell::{IShellLinkW, ShellLink},
            WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, MessageBoxW, IDOK, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND, MESSAGEBOX_STYLE},
        },
    },
};

fn message(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("3D Slicer by LQTAC"), style | MB_SETFOREGROUND) == IDOK }
}
pub fn ask(text: &str) -> bool {
    message(text, MB_OKCANCEL | MB_ICONINFORMATION)
}
pub fn warn(text: &str) {
    message(text, MB_OK | MB_ICONERROR);
}

/// Espacio libre en la unidad de `dir` (que debe existir).
pub fn free_disk(dir: &Path) -> Option<u64> {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut free), None, None) }.ok().map(|_| free)
}

pub fn shortcut(target: &Path, place: &Path, about: &str) -> Result<()> {
    unsafe {
        // Si el hilo ya tenía COM iniciado, sirve igual.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target))?;
        link.SetWorkingDirectory(&HSTRING::from(target.parent().unwrap_or(target)))?;
        link.SetDescription(&HSTRING::from(about))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(place), true)
    }
}

/// Programas en marcha cuyo ejecutable está dentro de `dir`: la ventana, los servidores MCP que
/// arrancan Claude o Codex y el motor de Slicy. No cuenta este proceso.
pub fn processes_in(dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(dir) = std::fs::canonicalize(dir) else { return vec![] };
    // Si el programa se ha movido estando en marcha, Windows puede dar su ruta anterior: vale la de su carpeta.
    let inside = |exe: &Path| std::fs::canonicalize(exe).or_else(|_| std::fs::canonicalize(exe.parent().unwrap_or(exe))).is_ok_and(|e| e.starts_with(&dir));
    processes().into_iter().filter(|(pid, exe)| *pid != std::process::id() && inside(exe)).collect()
}

fn processes() -> Vec<(u32, PathBuf)> {
    let mut found = vec![];
    unsafe {
        let Ok(shot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(shot, &mut e);
        while more.is_ok() {
            // Los procesos de otros usuarios no se pueden consultar: se pasan por alto.
            if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let (mut buf, mut len) = ([0u16; 1024], 1024);
                if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                    found.push((e.th32ProcessID, std::ffi::OsString::from_wide(&buf[..len as usize]).into()));
                }
                let _ = CloseHandle(p);
            }
            more = Process32NextW(shot, &mut e);
        }
        let _ = CloseHandle(shot);
    }
    found
}

/// El proceso tiene alguna ventana visible, también minimizada.
pub fn has_window(pid: u32) -> bool {
    unsafe extern "system" fn look(window: HWND, data: LPARAM) -> BOOL {
        let search = &mut *(data.0 as *mut (u32, bool));
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        search.1 = owner == search.0 && IsWindowVisible(window).as_bool();
        BOOL::from(!search.1)
    }
    let mut search = (pid, false);
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut search as *mut _ as isize)) };
    search.1
}

/// Cierra un proceso y espera a que termine (5 s como mucho).
pub fn terminate(pid: u32) {
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
            if TerminateProcess(p, 1).is_ok() {
                WaitForSingleObject(p, 5000);
            }
            let _ = CloseHandle(p);
        }
    }
}
