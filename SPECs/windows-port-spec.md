# Windows Port Spec

## Summary

Port Writer Computer natively to Windows x64 while preserving all existing macOS behavior and architecture (Tauri v2, React, TypeScript, Zustand, CodeMirror, Rust, Vite+). Deliver reproducible Windows x64 installers (NSIS `.exe` and MSI `.msi`), Windows updater support, and a Windows GitHub Actions CI/release workflow.

## Audit Findings

A full repository audit of `apps/desktop/src-tauri/`, `apps/desktop/src/`, `apps/desktop/vite.config.ts`, `apps/playground/vite.config.ts`, `tauri.conf.json`, and `scripts/distribute.sh` identified the following concrete Windows blockers and compatibility defects:

### 1. Launch blocker: multi-call CLI detection hijacks `Writer.exe` (`src/main.rs`)

`is_cli_invocation()` checks `Path::new(&arg0).file_stem().map(|name| name.eq_ignore_ascii_case("writer"))`. On Windows, the bundled GUI executable is `Writer.exe`, whose stem `"Writer"` matches `eq_ignore_ascii_case("writer")`. Launching the app enters `writer_cli::run()`, which spawns `writer.exe` in a loop instead of starting `desktop_lib::run()`.

- **Fix:** Gate symlink-based multi-call dispatch to `#[cfg(target_os = "macos")]` and use exact lowercase `"writer"` matching so macOS `/usr/local/bin/writer` still works while Windows `Writer.exe` always runs `desktop_lib::run()` (which already handles `argv` and single-instance forwarding).

### 2. Frontend build blocker: `URL.pathname` alias paths (`vite.config.ts`)

Both `apps/desktop/vite.config.ts` and `apps/playground/vite.config.ts` configure `@` and `@shared` aliases using `new URL("./src", import.meta.url).pathname`. On Windows, `.pathname` returns `/C:/...` (leading slash + URL-encoded spaces), breaking Vite/Rolldown alias resolution and Vitest runs.

- **Fix:** Use `fileURLToPath(new URL(..., import.meta.url))` from `"node:url"`.

### 3. Local image blocker: WebView2 asset protocol CSP (`tauri.conf.json`)

`app.security.csp` allows `img-src 'self' data: asset: https://asset.localhost https:`. On Windows WebView2, Tauri v2's `convertFileSrc()` serves local assets over `http://asset.localhost/...` by default, so all local Markdown images and Obsidian `![[image.png]]` embeds are blocked by CSP.

- **Fix:** Add `http://asset.localhost` to `img-src` in `tauri.conf.json`.

### 4. Windows path handling, verbatim prefixes, and separator drift (`src/paths.rs`, `src/lib/paths.ts`, stores, commands)

- **Win32 verbatim prefixes (`\\?\`):** `std::fs::canonicalize()` on Windows returns `\\?\C:\...` and `\\?\UNC\server\share\...`. Verbatim paths break `explorer /select,...`, `cmd.exe` `current_dir`, `tauri-plugin-opener`, and WebView2 `convertFileSrc`, and can disagree with paths emitted by `notify::ReadDirectoryChangesWatcher`.
- **Separator drift across IPC:** Rust returns `\`-delimited paths on Windows while the entire frontend (`paths.ts`, `wiki-links.ts`, `workspace-store.ts`, `editor-store.ts`, `reveal-in-sidebar.ts`, `tree-move.ts`, `duplicate-file.ts`, `use-file-watcher.ts`, `file-tree.tsx`, `sidebar-navigator.tsx`, `command-palette`) uses `/` as the canonical string representation for exact-match `Map`/`Set` keys, `startsWith(prefix + "/")`, and `lastIndexOf("/")`.
- **UNC paths & drive roots in `src/lib/paths.ts`:**
  - `normalizePath("\\\\server\\share\\a.md")` collapses `//` into `/server/share/a.md`, corrupting UNC paths.
  - `getParentDir("C:/note.md")` returns `"C:"` instead of `"C:/"`, and `getParentDir("//server/share/note.md")` does not preserve the UNC share root.
  - `${dir}/${name}` produces `C://name` when `dir` is a drive root `C:/`.
  - `resolveLocalImageSrc` (`image-src-resolver.ts`) only checks `localSrc.startsWith("/")`, missing `C:/...` and `//server/share/...`.
  - `use-file-watcher.ts` computes parent via `path.substring(0, path.lastIndexOf("/"))` instead of `getParentDir(path)`.
  - `pickWorkspace()` / `pickFile()` return native `\` paths from the Windows dialog.
- **Rust path bugs:**
  - `commands/search.rs` uses `relative_path.rfind('/')`, mis-scoring matches when `relative_path` contains `\`.
  - `commands/workspace.rs` trims only `/` in `save_session` / `load_session_impl`.
  - `commands/fs.rs` `reveal_in_file_manager_impl` passes `/select,{path}` as a single escaped arg (broken for spaces/slashes/verbatim paths on `explorer.exe`).
  - `watcher.rs` self-write map (`recent_writes`) and event path comparisons can miss on Windows when path formatting differs between IPC input and `ReadDirectoryChangesWatcher` events.
- **Fix:**
  - Introduce a single Rust path module (`apps/desktop/src-tauri/src/paths.rs`) owning:
    - `canonicalize_clean(&Path)` — canonicalizes and strips `\\?\` / `\\?\UNC\` safely when the simplified path is valid for Win32 APIs (keeping `\\?\` only when required for long/reserved paths).
    - `strip_verbatim_prefix(&Path)` — simplifies verbatim paths without touching disk (used on watcher events and comparison keys).
    - `path_to_wire(&Path) -> String` — single canonical wire format (`/` separators, no verbatim prefix; `C:/...` for drives, `//server/share/...` for UNC) used for all paths returned to JS or emitted in events.
    - `to_native_path_string(&Path) -> String` — converts back to non-verbatim native Windows `\` paths when invoking `explorer.exe`, `cmd.exe`, or `tauri-plugin-opener`.
    - `normalize_key(&Path) -> PathBuf` — consistent key normalization for `recent_writes`, `workspace_root`, `standalone_file`, and `file_index` lookups.
    - `session_key(&str) -> String` — cross-platform session key normalization preserving drive roots (`C:/`) and UNC share roots (`//server/share`).
  - Strengthen `apps/desktop/src/lib/paths.ts` as the single frontend source of truth for UNC paths, drive roots, `isAbsolutePath`, `joinPath`, `ensureTrailingSlash`, and `isPathWithinPrefix`, and route all frontend path joins/prefix checks/dialog picks through it.

### 5. Windows filesystem semantics: locking, atomic saves, case-only renames, CRLF

- **Atomic writes & transient file locks (`commands/fs.rs`, `commands/recents.rs`, `telemetry.rs`):** On Windows, antivirus/Defender/OneDrive/Search Indexer can transiently hold a handle during `fs::rename`, raising `ERROR_SHARING_VIOLATION` (32) or `ERROR_ACCESS_DENIED` (5), and `write_file_impl` does not clean up `.~<uuid>` on failure.
  - **Fix:** Centralize atomic write in `paths.rs` (or `commands/fs.rs`) with bounded backoff retries on Windows transient lock errors and guaranteed temp-file cleanup on failure.
- **Case-only renames (`commands/fs.rs`):** `rename_entry_impl` rejects `notes.md` → `Notes.md` with `AlreadyExists` because `new.exists()` is true on case-insensitive filesystems (NTFS and default APFS).
  - **Fix:** Allow rename when `old` and `new` share the same parent directory and differ only in filename casing.
- **Case-insensitive `.md` extension checks:** Align `read_directory_impl`, `classify_directory_content`, `watcher.rs`, and `commands/search.rs` with `open_target.rs` and `markdown_file_entry` using `eq_ignore_ascii_case("md")`.
- **CRLF Markdown files (`src/lib/frontmatter.ts`):** `FRONTMATTER_RE` and `getLeadingHeadingTitle` assume `\n` only, breaking frontmatter parsing and H1 extraction on Windows `\r\n` files.
  - **Fix:** Support `\r?\n` in frontmatter parsing and leading H1 extraction.

### 6. Window chrome, translucency, title bar, native menus, and shortcuts

- **Window config (`tauri.conf.json` + `tauri.windows.conf.json`):** `tauri.conf.json` sets `title: ""`, `titleBarStyle: "Overlay"`, `hiddenTitle: true`, `trafficLightPosition`, `transparent: true`, and `windowEffects: { effects: ["hudWindow"] }`. On Windows, `hudWindow` is ignored while `transparent: true` + `--bg-opacity < 1` causes broken un-blurred translucency and WebView2 resize flicker, and `title: ""` leaves the taskbar/titlebar blank.
  - **Fix:** Add `apps/desktop/src-tauri/tauri.windows.conf.json` (auto-merged by Tauri v2 on Windows) specifying `title: "Writer"`, `transparent: false`, `decorations: true`, and standard geometry without macOS-only overlay/vibrancy fields. Leave `tauri.conf.json` macOS window config intact.
  - In `src/lib/theme.ts`, keep `--bg-opacity` at `1` on non-macOS platforms where OS vibrancy is not used.
- **Traffic-light padding (`app-layout.tsx`, `compact-file-layout.tsx`):** Hardcoded `92px` left padding (and `132px` collapsed tab offset) leaves an empty hole on Windows where there are no left-side traffic lights.
  - **Fix:** Derive chrome left inset from `isMacPlatform()` (`92px` / `132px` on macOS, `12px` / `52px` on Windows/Linux).
- **Native window title (`use-window-title.ts`, `capabilities/default.json`):** `document.title` does not update the Win32 native window title / taskbar label.
  - **Fix:** Call `getCurrentWindow().setTitle(title)` alongside `document.title = title` (fail-soft outside Tauri) and grant `core:window:allow-set-title`.
- **Native menu bar (`src/lib.rs`):** `install_app_menu` builds macOS-only predefined items (`services`, `hide`, `hide_others`, `show_all`, `fullscreen`).
  - **Fix:** Keep the macOS menu unchanged under `#[cfg(target_os = "macos")]` and add an idiomatic Windows/Linux menu bar under `#[cfg(not(target_os = "macos"))]` (`File` with Preferences `Ctrl+,` and Exit; `Edit`; `Window`; `Help` with Check for Updates and About Writer with `AboutMetadata`).
- **Single-instance & reveal (`src/lib.rs`):** Forward `cwd` into `handle_single_instance` so relative CLI paths (`Writer.exe .`, `Writer.exe note.md`) resolve against the launching shell's working directory; call `window.unminimize()` in `reveal_window()` so focusing a minimized window restores it on Windows.
- **Keyboard shortcuts & labels (`platform.ts`, `use-keyboard-shortcuts.ts`, `file-browser.tsx`, `new-tab-page.tsx`):**
  - Guard `mod` shortcuts with `!e.altKey` so Windows `AltGr` (`Ctrl+Alt`) on international keyboards does not misfire app shortcuts (such as `Ctrl+\`).
  - Render `Ctrl+P`, `Ctrl+N`, `Ctrl+O` on Windows/Linux instead of hardcoded `⌘P`, `⌘N`, `⌘O`.
- **System fonts (`commands/fonts.rs`):** Filter Windows vertical `@`-prefixed font families alongside macOS `.`-prefixed families.
- **`Cargo.toml` `notify` feature:** Gate `macos_fsevent` under `[target.'cfg(target_os = "macos")'.dependencies]` so Windows uses only `ReadDirectoryChangesWatcher`.

### 7. Windows Installer, Auto-Updater, and CI/Release Workflow

- **Installer configuration (`tauri.conf.json`):**
  - Configure `bundle.windows`:
    - `webviewInstallMode`: `{ "type": "downloadBootstrapper", "silent": true }`
    - `nsis`: `{ "installMode": "currentUser", "languages": ["English"], "displayLanguageSelector": false }` (per-user install without UAC admin elevation, automatic Start Menu & Desktop shortcuts, clean uninstall, `.md`/`.markdown` file associations)
    - `wix`: `{ "language": "en-US" }` (MSI support)
  - Add bundle metadata (`publisher`, `shortDescription`, `longDescription`, `category`) and verify `icons/icon.ico` (already contains 16/24/32/48/64/256px 32-bit RGBA PNG icons).
- **Auto-updater (`tauri.conf.json`, `src/updater.rs`):**
  - Keep existing macOS `pubkey` and `endpoints` untouched.
  - Add `plugins.updater.windows.installMode: "passive"`.
  - Clear `dismissed_version` inside `download_and_install`'s `on_before_exit` callback because Windows terminates the running app inside `download_and_install` before launching the NSIS updater.
  - Preserve `scripts/distribute.sh` for macOS; add a helper script / workflow step that generates `latest.json` (or `latest-windows.json` when building Windows standalone) with the `windows-x86_64` entry and signature when `TAURI_SIGNING_PRIVATE_KEY` is provided.
- **GitHub Actions (`.github/workflows/windows-build.yml`):**
  - Runs on `windows-latest` for PRs, pushes to `master`, manual dispatch (`workflow_dispatch`), and tag pushes (`v*`).
  - Sets up Vite+ (`voidzero-dev/setup-vp@v1`) and Rust (`dtolnay/rust-toolchain@stable` with `rustfmt`, `clippy`, and `Swatinem/rust-cache@v2`).
  - Runs `vp install`, `vp check`, `vp test`, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`.
  - Builds Windows x64 NSIS (`.exe`) and MSI (`.msi`) installers via `vp exec tauri build --bundles nsis,msi`.
  - Uploads installers (and updater `.sig` + manifest when signing keys are configured) as GitHub Actions artifacts.
  - On tag push (`v*`) when explicitly enabled in a fork/repo (`github.repository != 'joelbqz/writer-computer'` or release token), attaches Windows installers to a draft GitHub Release without modifying upstream release infrastructure.

## Non-Goals

- Replacing Tauri, React, Zustand, CodeMirror, or Vite+.
- Implementing Windows CLI PATH shim installer (`shell_install.rs` remains macOS-only for v1; `Writer.exe <path>` already works directly).
- Publishing any release to `joelbqz/writer-computer`.

## Files Expected To Change

- `apps/desktop/src-tauri/Cargo.toml`
- `apps/desktop/src-tauri/tauri.conf.json`
- `apps/desktop/src-tauri/tauri.windows.conf.json` (new)
- `apps/desktop/src-tauri/capabilities/default.json`
- `apps/desktop/src-tauri/src/paths.rs` (new)
- `apps/desktop/src-tauri/src/main.rs`
- `apps/desktop/src-tauri/src/lib.rs`
- `apps/desktop/src-tauri/src/open_target.rs`
- `apps/desktop/src-tauri/src/watcher.rs`
- `apps/desktop/src-tauri/src/updater.rs`
- `apps/desktop/src-tauri/src/telemetry.rs`
- `apps/desktop/src-tauri/src/commands/fs.rs`
- `apps/desktop/src-tauri/src/commands/workspace.rs`
- `apps/desktop/src-tauri/src/commands/search.rs`
- `apps/desktop/src-tauri/src/commands/images.rs`
- `apps/desktop/src-tauri/src/commands/recents.rs`
- `apps/desktop/src-tauri/src/commands/fonts.rs`
- `apps/desktop/vite.config.ts`
- `apps/playground/vite.config.ts`
- `apps/desktop/src/lib/paths.ts`
- `apps/desktop/src/lib/platform.ts`
- `apps/desktop/src/lib/tauri.ts`
- `apps/desktop/src/lib/frontmatter.ts`
- `apps/desktop/src/lib/theme.ts`
- `apps/desktop/src/lib/reveal-in-sidebar.ts`
- `apps/desktop/src/hooks/use-file-watcher.ts`
- `apps/desktop/src/hooks/use-keyboard-shortcuts.ts`
- `apps/desktop/src/stores/workspace-store.ts`
- `apps/desktop/src/stores/editor-store.ts`
- `apps/desktop/src/components/app-layout.tsx`
- `apps/desktop/src/components/compact-file-layout.tsx`
- `apps/desktop/src/components/window-title/use-window-title.ts`
- `apps/desktop/src/components/sidebar/file-browser.tsx`
- `apps/desktop/src/components/sidebar/file-tree.tsx`
- `apps/desktop/src/components/sidebar/sidebar-navigator.tsx`
- `apps/desktop/src/components/sidebar/tree-move.ts`
- `apps/desktop/src/components/sidebar/duplicate-file.ts`
- `apps/desktop/src/components/sidebar/workspace-switcher.tsx`
- `apps/desktop/src/components/sidebar/use-file-tree-context-menus.ts`
- `apps/desktop/src/components/editor-area/image-src-resolver.ts`
- `apps/desktop/src/components/editor-area/new-tab-page.tsx`
- `apps/desktop/src/components/command-palette/index.tsx`
- `.github/workflows/windows-build.yml` (new)
- `docs/windows.md` (new), `docs/releasing.md`, `docs/keyboard-shortcuts.md`, `README.md`, `CHANGELOG.md`, `TODOS.md`
- Unit tests covering Windows paths, UNC paths, drive roots, CRLF frontmatter, case-only renames, atomic write cleanup, platform shortcuts, and updater manifest generation.

## Acceptance Criteria

1. `vp check`, `vp test`, `cargo test`, `cargo clippy`, and `cargo fmt --check` pass cleanly.
2. Windows x64 Rust target compiles cleanly with no macOS leakage.
3. NSIS (`.exe`) and MSI (`.msi`) Windows x64 installers are configured and built via GitHub Actions on `windows-latest`.
4. All macOS functionality (overlay titlebar, vibrancy, traffic lights, Dock menu, `RunEvent::Opened`, `RunEvent::Reopen`, CLI symlink install, `scripts/distribute.sh`) remains intact.
5. Runtime verification on Windows confirms app launch, workspace operations, file watching, Markdown editing (including tables, Mermaid, LaTeX, local images), multiple windows, and restarts.
