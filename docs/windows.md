# Building and Releasing for Windows

Writer Computer supports Windows 10 and Windows 11 (x64) natively via Tauri v2, WebView2, and Rust.

## Prerequisites (Windows Build Machine)

1. **Windows 10 (1809+) or Windows 11 x64**
2. **Microsoft C++ Build Tools** (Visual Studio Build Tools with the "Desktop development with C++" workload)
3. **WebView2 Runtime** (preinstalled on Windows 11 and modern Windows 10; the NSIS/MSI installers also include automatic bootstrapper handling for machines without it)
4. **Rust stable toolchain** (`rustup` with `rustfmt` and `clippy`, `x86_64-pc-windows-msvc` target)
5. **Node.js `>=22.12.0` and Vite+ (`vp`)** — see [docs/vite-plus.md](./vite-plus.md)

## Local Development on Windows

```powershell
vp install
vp dev
```

## Validation

Run both frontend and Rust checks before building installers:

```powershell
vp check
vp test
vp run desktop#build

Push-Location apps/desktop/src-tauri
cargo fmt --check
cargo clippy --all-targets
cargo test
Pop-Location
```

## Building Windows x64 Installers

Writer builds two Windows x64 installer formats:

- **NSIS installer (`.exe`)** — per-user install (`%LOCALAPPDATA%\Writer`), requires no administrator privileges, creates Start Menu and Desktop shortcuts, registers `.md` and `.markdown` file associations, and includes a clean uninstaller.
- **MSI installer (`.msi`)** — standard Windows Installer package for enterprise or per-machine deployment.

Both installers configure WebView2 via `downloadBootstrapper` (silent install if WebView2 is missing).

### Unsigned local build

If `TAURI_SIGNING_PRIVATE_KEY` is not set, disable updater artifact signing for local testing:

```powershell
Push-Location apps/desktop
vp exec tauri build --bundles nsis,msi --config '{"bundle":{"createUpdaterArtifacts":false}}'
Pop-Location
```

Outputs are written to:

- `apps/desktop/src-tauri/target/release/bundle/nsis/Writer_<version>_x64-setup.exe`
- `apps/desktop/src-tauri/target/release/bundle/msi/Writer_<version>_x64_en-US.msi`

### Signed release build (with Auto-Updater)

Set the Tauri updater signing environment variables (never commit private keys to the repository):

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content -Raw "C:\path\to\writer-updater.key"
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "" # if encrypted, provide passphrase

Push-Location apps/desktop
vp exec tauri build --bundles nsis,msi
Pop-Location
```

Tauri generates signed updater artifacts alongside the installers:

- `Writer_<version>_x64-setup.exe` + `Writer_<version>_x64-setup.exe.sig`
- `Writer_<version>_x64_en-US.msi` + `Writer_<version>_x64_en-US.msi.sig`

Generate the Windows updater manifest (or merge into an existing macOS `latest.json` so both `darwin-aarch64` and `windows-x86_64` ship together):

```powershell
node scripts/build-windows-updater-manifest.mjs `
  --version 0.8.0 `
  --tag v0.8.0 `
  --repo owner/writer-computer `
  --bundle-dir apps/desktop/src-tauri/target/release/bundle `
  --output apps/desktop/src-tauri/target/release/bundle/latest-windows.json
```

To merge `windows-x86_64` into an existing macOS `latest.json`:

```powershell
node scripts/build-windows-updater-manifest.mjs `
  --version 0.8.0 `
  --tag v0.8.0 `
  --repo owner/writer-computer `
  --bundle-dir apps/desktop/src-tauri/target/release/bundle `
  --merge path/to/latest.json `
  --output path/to/latest.json
```

The Windows updater runs in `passive` install mode (`plugins.updater.windows.installMode` in `tauri.conf.json`), downloading the signed NSIS installer, verifying its minisign signature against `plugins.updater.pubkey`, exiting the running app, installing the update, and relaunching automatically.

## GitHub Actions CI & Releases

`.github/workflows/windows-build.yml` runs on `windows-latest` for every pull request, push to `master`, manual dispatch, and `v*` tag push:

1. Sets up Vite+ (`voidzero-dev/setup-vp@v1`) and Rust stable (`rustfmt`, `clippy`).
2. Runs `vp install --frozen-lockfile`, `vp check`, `vp test`, and `vp run desktop#build`.
3. Runs `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`.
4. Builds NSIS (`.exe`) and MSI (`.msi`) installers (automatically signing updater artifacts when `TAURI_SIGNING_PRIVATE_KEY` is configured as a repository secret).
5. Uploads installers (and signatures/manifest when signed) as the `writer-windows-x64` workflow artifact.
6. On `v*` tag pushes in forks/downstream repositories, attaches the Windows installers to a draft GitHub Release.

Configure these optional repository secrets for signed releases:

- `TAURI_SIGNING_PRIVATE_KEY` — Tauri updater minisign private key contents
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — key passphrase (if any)
- `WRITER_POSTHOG_KEY` / `WRITER_POSTHOG_HOST` — optional opt-in telemetry key (see [docs/telemetry.md](./telemetry.md))

## Windows Runtime Verification Checklist

Before publishing a Windows release, verify on a real Windows 10/11 machine:

1. **Installer & launch:** Install `Writer_<version>_x64-setup.exe` as a standard (non-admin) user; confirm Start Menu shortcut, Desktop shortcut, app icon, and clean launch without console window flicker.
2. **Workspace & filesystem:** Open a folder (including paths with spaces, deep nesting, `.gitignore`, and a UNC share if applicable); create, edit, auto-save, rename (including case-only rename like `note.md` → `Note.md`), duplicate, drag-move, and delete to Recycle Bin.
3. **File watcher:** Edit, create, rename, and delete `.md` files externally (PowerShell, Explorer, Notepad/VS Code); confirm sidebar updates and open tabs reload cleanly without self-write echo loops.
4. **Markdown rendering:** Verify CRLF (`\r\n`) frontmatter, tables, LaTeX math, Mermaid diagrams, pasted clipboard images, relative Markdown images, and Obsidian `![[image.png]]` embeds load over `http://asset.localhost`.
5. **Search, menus, and shortcuts:** Test `Ctrl+P`, `Ctrl+N`, `Ctrl+O`, `Ctrl+W`, `Ctrl+\`, `Ctrl+,` (Preferences), formatting shortcuts (`Ctrl+B`, `Ctrl+I`, `Ctrl+K`), native menu bar (`File`, `Edit`, `Window`, `Help → Check for Updates…`), Reveal in Explorer, and Open in Terminal.
6. **Multi-window & restarts:** Open a second workspace in a new window, test `Writer.exe <folder>` / `Writer.exe <file.md>` single-instance forwarding, close and reopen Writer, and confirm session + preferences + recents persist.
7. **Uninstall:** Uninstall via Windows Settings → Apps and confirm clean removal.
