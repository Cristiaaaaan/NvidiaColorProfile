//! Quello che vive fuori dalla finestra: icona vicino all'orologio, menu, avvio con Windows.

use std::env;
use std::mem::{size_of, transmute, zeroed};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::PCWSTR;
use windows_sys::w;

use crate::language::tr;
use crate::nvidia::wide;
use crate::window::NAME;

/// Il messaggio che arriva alla finestra quando si usa l'icona vicino all'orologio.
pub const TRAY: u32 = WM_APP;

/// Con questo argomento parte nascosta.
pub const BACKGROUND: &str = "--background";

/// `action`: NIM_ADD o NIM_DELETE.
pub fn tray_icon(window: HWND, action: u32) {
    unsafe {
        let side = GetSystemMetrics(SM_CXSMICON);
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadImageW(GetModuleHandleW(null()), 1 as PCWSTR, IMAGE_ICON, side, side, LR_SHARED),
            ..zeroed()
        };
        for (to, from) in data.szTip.iter_mut().zip("NvidiaColorProfile".encode_utf16()) {
            *to = from;
        }
        Shell_NotifyIconW(action, &data);
    }
}

/// Menu scuri. La funzione di Windows non è documentata: se manca, restano chiari.
pub fn dark_menus() {
    unsafe {
        let library = LoadLibraryExW(w!("uxtheme.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if let Some(set_preferred_app_mode) = GetProcAddress(library, 135 as *const u8) {
            let set_preferred_app_mode: unsafe extern "system" fn(i32) -> i32 = transmute(set_preferred_app_mode);
            set_preferred_app_mode(2); // sempre scuro
        }
    }
}

/// Mostra un menu e dice quale voce è stata scelta. Il bool è la spunta.
pub fn menu(owner: HWND, entries: &[(String, bool)], at: POINT) -> Option<usize> {
    unsafe {
        let menu = CreatePopupMenu();
        for (i, (text, checked)) in entries.iter().enumerate() {
            AppendMenuW(menu, if *checked { MF_CHECKED } else { MF_STRING }, i + 1, wide(text).as_ptr());
        }
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, owner, null());
        DestroyMenu(menu);
        (chosen as usize).checked_sub(1)
    }
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn startup_command() -> Result<String, String> {
    let program = env::current_exe().map_err(|e| tr!("Non trovo il programma: {e}", "Cannot find the program: {e}", "No se encuentra el programa: {e}"))?;
    Ok(format!("\"{}\" {BACKGROUND}", program.display()))
}

/// Falso anche se all'avvio parte una copia in un'altra cartella.
pub fn starts_with_windows() -> bool {
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    let status = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, null_mut(), value.as_mut_ptr().cast(), &mut size) };
    let text = String::from_utf16_lossy(&value[..size as usize / 2]);
    status == ERROR_SUCCESS && Ok(text.trim_end_matches('\0').into()) == startup_command()
}

pub fn set_start_with_windows(on: bool) -> Result<(), String> {
    let status = if on {
        let command = wide(&startup_command()?);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ, command.as_ptr().cast(), command.len() as u32 * 2) }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
    };
    match status {
        ERROR_SUCCESS => Ok(()),
        _ => Err(tr!(
            "Non riesco a cambiare l'avvio automatico (errore {status}).",
            "Cannot change the automatic start (error {status}).",
            "No se puede cambiar el inicio automático (error {status})."
        )),
    }
}
