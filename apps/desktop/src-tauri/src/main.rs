// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::ExitCode;

/// Multi-call dispatch: on macOS, a symlink named `writer` in the user's PATH
/// points at the Writer app binary. When invoked through that symlink,
/// argv[0]'s basename is exact lowercase `writer` and we run the CLI. Invoked
/// directly as the app binary (`Writer` / `Writer.exe` / `desktop`), we run
/// the Tauri GUI app (which handles file/folder argv and single-instance
/// forwarding natively on Windows and Linux).
fn main() -> ExitCode {
    if is_cli_invocation() {
        let argv: Vec<_> = std::env::args_os().collect();
        let cwd = std::env::current_dir().unwrap_or_else(|_| Path::new(".").into());
        return desktop_lib::writer_cli::run(argv, &cwd, &desktop_lib::writer_cli::SystemLauncher);
    }
    desktop_lib::run();
    ExitCode::SUCCESS
}

#[cfg(target_os = "macos")]
fn is_cli_invocation() -> bool {
    let Some(arg0) = std::env::args_os().next() else {
        return false;
    };
    Path::new(&arg0)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|name| name == "writer")
        .unwrap_or(false)
}

#[cfg(not(target_os = "macos"))]
fn is_cli_invocation() -> bool {
    false
}
