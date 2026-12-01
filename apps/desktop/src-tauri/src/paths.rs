//! Cross-platform filesystem path normalization, wire formatting, and
//! Windows-safe atomic file operations.
//!
//! Single source of truth for how paths cross the Rust ↔ frontend boundary:
//! - On disk / inside Rust: `PathBuf` with Win32 verbatim prefixes (`\\?\`,
//!   `\\?\UNC\`) stripped whenever the simplified path is valid for normal
//!   Win32 APIs (`explorer.exe`, `cmd.exe`, `opener`, `ReadDirectoryChangesW`).
//! - On the IPC wire (returned to TypeScript and emitted in events): forward
//!   slashes on every platform (`C:/Users/alice/notes`, `//server/share/notes`,
//!   `/Users/alice/notes`) so frontend `Map`/`Set` keys, prefix rewrites, and
//!   Markdown link resolution agree by exact string equality.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Maximum legacy Win32 path length below which stripping `\\?\` is safe.
/// Leave a small margin below `MAX_PATH` (260) for NUL and child names.
const SAFE_WIN32_MAX_PATH: usize = 248;

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

fn has_unsafe_windows_component(path_body: &str) -> bool {
    for raw_component in path_body.split(['\\', '/']) {
        if raw_component.is_empty() {
            continue;
        }
        if raw_component == "." || raw_component == ".." {
            return true;
        }
        if raw_component.ends_with(' ') || raw_component.ends_with('.') {
            return true;
        }
        let stem = raw_component.split('.').next().unwrap_or(raw_component);
        if WINDOWS_RESERVED_NAMES
            .iter()
            .any(|reserved| stem.eq_ignore_ascii_case(reserved))
        {
            return true;
        }
    }
    false
}

/// Pure string helper that simplifies a Windows verbatim path (`\\?\C:\...` or
/// `\\?\UNC\server\share\...`) into its standard Win32 form when safe.
/// Exposed as a cross-platform helper so unit tests exercise Windows verbatim
/// handling on every host OS.
pub(crate) fn strip_verbatim_str(raw: &str) -> String {
    if let Some(unc_body) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        let simplified = format!(r"\\{unc_body}");
        if simplified.len() <= SAFE_WIN32_MAX_PATH && !has_unsafe_windows_component(unc_body) {
            return simplified;
        }
        return raw.to_string();
    }

    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        let is_drive = bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\';
        if is_drive
            && rest.len() <= SAFE_WIN32_MAX_PATH
            && !has_unsafe_windows_component(&rest[3..])
        {
            return uppercase_drive_letter(rest);
        }
    }

    raw.to_string()
}

fn uppercase_drive_letter(s: &str) -> String {
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_lowercase() && bytes[1] == b':' {
        let mut out = String::with_capacity(s.len());
        out.push(bytes[0].to_ascii_uppercase() as char);
        out.push_str(&s[1..]);
        out
    } else {
        s.to_string()
    }
}

/// Strip Win32 verbatim prefixes (`\\?\` / `\\?\UNC\`) from a `Path` when safe.
/// No-op on non-Windows platforms.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(s) = path.to_str() {
            let simplified = strip_verbatim_str(s);
            return PathBuf::from(simplified);
        }
        path.to_path_buf()
    }
    #[cfg(not(target_os = "windows"))]
    {
        path.to_path_buf()
    }
}

/// Canonicalize `path` and strip Win32 verbatim prefixes when safe so the
/// resulting path works with Explorer, `cmd.exe`, `tauri-plugin-opener`,
/// WebView2 asset URLs, and `notify::ReadDirectoryChangesWatcher`.
pub fn canonicalize_clean(path: &Path) -> io::Result<PathBuf> {
    let canonical = path.canonicalize()?;
    Ok(strip_verbatim_prefix(&canonical))
}

/// Normalize an in-memory `Path` for consistent equality/hashing across IPC
/// arguments and file-watcher events (on Windows, removes `\\?\`, converts `/`
/// to `\`, and uppercases the drive letter).
pub fn normalize_fs_path(path: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(s) = path.to_str() {
            let stripped = strip_verbatim_str(s);
            let with_backslashes = stripped.replace('/', "\\");
            return PathBuf::from(uppercase_drive_letter(&with_backslashes));
        }
        path.to_path_buf()
    }
    #[cfg(not(target_os = "windows"))]
    {
        path.to_path_buf()
    }
}

/// Pure helper converting a Windows path string into the canonical IPC wire
/// format (`/` separators, no `\\?\` prefix, uppercase drive letter).
pub(crate) fn windows_path_to_wire(raw: &str) -> String {
    let stripped = strip_verbatim_str(raw);
    let slashed = stripped.replace('\\', "/");
    uppercase_drive_letter(&slashed)
}

/// Convert a filesystem `Path` to the canonical IPC wire string expected by the
/// frontend. On Windows, strips verbatim prefixes and uses `/` separators; on
/// Unix, preserves paths verbatim.
pub fn path_to_wire(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        windows_path_to_wire(&raw)
    }
    #[cfg(not(target_os = "windows"))]
    {
        raw.into_owned()
    }
}

/// Convert a `Path` into a native non-verbatim string suitable for OS shell
/// utilities (`explorer.exe`, `cmd.exe`, `tauri-plugin-opener`).
pub fn to_native_path_string(path: &Path) -> String {
    normalize_fs_path(path).to_string_lossy().into_owned()
}

/// Normalize a workspace root into a stable key for `sessions.json`.
/// Strips trailing path separators while preserving filesystem roots (`/`,
/// `C:/`, and UNC share roots `//server/share`).
pub fn session_key(workspace_root: &str) -> String {
    let normalized = windows_path_to_wire(workspace_root);
    // Preserve POSIX root `/`
    if normalized == "/" {
        return normalized;
    }
    // Preserve Windows drive root `C:/`
    let bytes = normalized.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2..].iter().all(|&b| b == b'/')
    {
        return format!("{}:/", bytes[0].to_ascii_uppercase() as char);
    }
    // Trim trailing slashes for ordinary directories and UNC paths
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// True if `path` has a `.md` extension (case-insensitive). Used by sidebar,
/// index, watcher, and global recents.
pub fn is_md_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

/// True when `old` and `new` sit in the same parent directory and differ only
/// in filename casing (e.g. `notes.md` → `Notes.md`). On case-insensitive
/// filesystems (NTFS on Windows, default APFS on macOS), `new.exists()` is
/// true for the same file, so rename must not reject it as `AlreadyExists`.
pub fn is_case_only_rename(old: &Path, new: &Path) -> bool {
    if old.parent() != new.parent() {
        return false;
    }
    let (Some(old_name), Some(new_name)) = (
        old.file_name().and_then(|n| n.to_str()),
        new.file_name().and_then(|n| n.to_str()),
    ) else {
        return false;
    };
    old_name != new_name && old_name.to_lowercase() == new_name.to_lowercase()
}

#[cfg(target_os = "windows")]
fn is_transient_windows_lock(err: &io::Error) -> bool {
    // ERROR_ACCESS_DENIED (5) and ERROR_SHARING_VIOLATION (32) commonly happen
    // transiently on Windows while Defender, OneDrive, or Search Indexer holds
    // a brief handle on a file being replaced or renamed.
    matches!(err.raw_os_error(), Some(5 | 32)) || err.kind() == io::ErrorKind::PermissionDenied
}

/// Rename `from` to `to`, retrying briefly on Windows transient file-lock
/// errors (`ERROR_SHARING_VIOLATION` / `ERROR_ACCESS_DENIED`).
pub fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        const BACKOFF_MS: [u64; 5] = [10, 20, 40, 80, 160];
        let mut attempt = 0;
        loop {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(err) if attempt < BACKOFF_MS.len() && is_transient_windows_lock(&err) => {
                    std::thread::sleep(std::time::Duration::from_millis(BACKOFF_MS[attempt]));
                    attempt += 1;
                }
                Err(err) => return Err(err),
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(from, to)
    }
}

/// Atomically write `data` to `path` via a sibling temp file + rename.
/// Always cleans up the temp file if writing or renaming fails.
pub fn atomic_write(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "No parent directory"))?;
    let temp_path = dir.join(format!(".~{}", uuid::Uuid::new_v4()));
    if let Err(err) = fs::write(&temp_path, data) {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    if let Err(err) = rename_with_retry(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn strip_verbatim_simplifies_standard_windows_drive_and_unc_paths() {
        assert_eq!(
            strip_verbatim_str(r"\\?\C:\Users\alice\notes"),
            r"C:\Users\alice\notes"
        );
        assert_eq!(
            strip_verbatim_str(r"\\?\c:\Users\alice\notes"),
            r"C:\Users\alice\notes"
        );
        assert_eq!(
            strip_verbatim_str(r"\\?\UNC\fileserver\vault\docs"),
            r"\\fileserver\vault\docs"
        );
        assert_eq!(
            strip_verbatim_str(r"\\?\unc\fileserver\vault\docs"),
            r"\\fileserver\vault\docs"
        );
    }

    #[test]
    fn strip_verbatim_preserves_long_and_reserved_paths() {
        let long_path = format!(r"\\?\C:\{}\note.md", "a".repeat(260));
        assert_eq!(strip_verbatim_str(&long_path), long_path);

        let reserved = r"\\?\C:\vault\CON.md";
        assert_eq!(strip_verbatim_str(reserved), reserved);

        let trailing_dot = r"\\?\C:\vault\weird.";
        assert_eq!(strip_verbatim_str(trailing_dot), trailing_dot);
    }

    #[test]
    fn windows_path_to_wire_produces_forward_slashes_without_verbatim_prefix() {
        assert_eq!(
            windows_path_to_wire(r"\\?\C:\Users\alice\notes\hello.md"),
            "C:/Users/alice/notes/hello.md"
        );
        assert_eq!(
            windows_path_to_wire(r"\\?\UNC\server\share\docs\note.md"),
            "//server/share/docs/note.md"
        );
        assert_eq!(
            windows_path_to_wire(r"c:\vault\sub\file.md"),
            "C:/vault/sub/file.md"
        );
    }

    #[test]
    fn session_key_normalizes_separators_and_preserves_roots() {
        assert_eq!(session_key("/Users/alice/notes/"), "/Users/alice/notes");
        assert_eq!(session_key("/"), "/");
        assert_eq!(
            session_key(r"C:\Users\alice\notes\"),
            "C:/Users/alice/notes"
        );
        assert_eq!(session_key(r"c:\"), "C:/");
        assert_eq!(session_key("C:/"), "C:/");
        assert_eq!(
            session_key(r"\\server\share\vault\"),
            "//server/share/vault"
        );
        assert_eq!(session_key(r"\\server\share\"), "//server/share");
    }

    #[test]
    fn case_only_rename_detection_matches_only_same_dir_case_changes() {
        assert!(is_case_only_rename(
            Path::new("/vault/notes.md"),
            Path::new("/vault/Notes.md")
        ));
        assert!(!is_case_only_rename(
            Path::new("/vault/notes.md"),
            Path::new("/vault/notes.md")
        ));
        assert!(!is_case_only_rename(
            Path::new("/vault/notes.md"),
            Path::new("/vault/other.md")
        ));
        assert!(!is_case_only_rename(
            Path::new("/vault/a/notes.md"),
            Path::new("/vault/b/Notes.md")
        ));
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_file() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("note.md");
        atomic_write(&file, "first").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "first");

        atomic_write(&file, "second").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "second");

        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["note.md"]);
    }

    #[test]
    fn atomic_write_cleans_up_temp_file_on_failure() {
        let dir = TempDir::new().unwrap();
        let target_is_dir = dir.path().join("folder");
        fs::create_dir(&target_is_dir).unwrap();

        assert!(atomic_write(&target_is_dir, "data").is_err());

        let entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["folder"]);
    }
}
