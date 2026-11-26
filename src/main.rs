#![cfg_attr(not(test), windows_subsystem = "windows")]

mod branches;
mod changes;
mod editor;
mod fetch;
mod instance;
mod json;
mod menu_controls;
mod projects;
mod render;
mod servers;
mod theme;
mod ui;
mod update;

use std::ptr::null_mut;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let menu_request = match args.as_slice() {
        [arg] if arg == "--quit" => return instance::close_existing(),
        [arg] if arg == "--start" => return instance::start(),
        [arg] if arg == "--show-menu" => {
            let request = instance::MenuRequest::capture();
            if instance::setup_running() {
                return Ok(());
            }
            request
        }
        [] => None,
        _ => return Err("Run without arguments.".into()),
    };
    let Some(_instance) = instance::acquire()? else {
        if let Some(request) = menu_request {
            request.forward();
        }
        return Ok(());
    };
    update::start();
    ui::run(menu_request)
}

fn main() {
    if let Err(error) = run() {
        if std::env::args().any(|arg| arg == "--quit" || arg == "--start") {
            eprintln!("{error}");
            std::process::exit(1);
        }
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&error).as_ptr(),
                wide("Portside").as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(1);
    }
}
