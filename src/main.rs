#![cfg_attr(not(test), windows_subsystem = "windows")]

mod draw;
mod language;
mod nvidia;
mod paint;
mod profiles;
mod scene;
mod shell;
mod ui;
mod window;

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn main() {
    let background = std::env::args().any(|argument| argument == shell::BACKGROUND);
    unsafe {
        CreateMutexW(null(), FALSE, window::NAME);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if !background {
                let open = FindWindowW(window::NAME, null());
                ShowWindow(open, SW_RESTORE);
                SetForegroundWindow(open);
            }
            return;
        }
        language::load();
        match profiles::Config::load() {
            Ok(config) => window::run(config, background),
            Err(error) => {
                MessageBoxW(null_mut(), nvidia::wide(&error).as_ptr(), window::NAME, MB_ICONERROR);
            }
        }
    }
}
