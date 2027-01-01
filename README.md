<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Writer: Publish several document editions from shared material"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Writer</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Writer/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Writer/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Writer/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Writer/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#example-two-editions-of-a-workshop-invitation">How to use it</a> &middot; <a href="#keyboard">Shortcuts</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Writer/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Writer is a local Markdown editor for assembling multiple documents and audience-specific editions from a shared library.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Writer/releases/latest/download/Writer-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Writer/releases/latest/download/Writer-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Writer/releases/latest/download/Writer-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Writer/releases/latest/download/Writer-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Writer** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Writer.exe`. Keep `rusty-writer-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Writer.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Writer-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Writer/releases/latest/download/SHA256SUMS.txt) from the same release.

No account or server is needed.

## Example: two editions of a workshop invitation

1. In **Documents**, choose **+ Document** and name it `Workshop`. Use **Write part** to create `Welcome` with key `welcome`. Leave **Also append** checked. Write:

   ```md
   # Garden workshop

   See you on Saturday at **{{>location}}**.
   ```

2. In **Fragments**, make `Location` with key `location` and text `Oak Hall`. Don't append it: the welcome already links to it. Create a third fragment, `Parking`, containing `Parking is behind the hall.` and append that one.
3. **Documents** lists the reading order. The arrows move parts; replace changes one reference; remove detaches just that occurrence. The same key can appear repeatedly and in other documents. Opening a row edits the referenced fragment, not a private copy.
4. In **Editions**, create `Remote`. Open `Location`, choose **Customize** and enter `the video room`. In this edition choose **Omit** for `Parking`. Create a second edition `In person` and leave both fragments shared.
5. In **Publish**, switch between editions. Remote now says “See you on Saturday at **the video room**.” with no parking paragraph. In person still uses Oak Hall and includes parking. Editing `Welcome` in **Shared** affects both editions. **Revert** removes a variant, restoring inheritance.

## References, proof and export

- Keys are permanent (1–48 lowercase ASCII letters, digits or hyphens). Renaming a fragment changes its label, not its references. **Insert link** inserts `{{>key}}` at the cursor. Click the key to copy the token; **Uses** lists direct references across documents and variants.
- References expand recursively, including inside code and imported Markdown. Use `\{{>key}}` for a literal token. Spaces around the key are allowed. Keys never read files or URLs. Empty variants omit text; a customized variant is independent of subsequent shared edits.
- Each document uses the same ordered list for every edition. **Publish** validates the selected document and edition, including nested references. Missing keys, malformed tokens, cycles, empty output and expansion limits block that proof and export, but not saving drafts. Other documents or unused fragments aren't checked by this proof.
- Nonempty parts are joined with two LF characters, preserving their existing whitespace. The title is metadata, not an extra Markdown heading. **Read** approximates formatting; large reading samples stop around 48 KB or 400 blocks. The paged **Markdown** and **HTML source** views show actual output. Review expanded content before sharing, especially after importing unfamiliar files.
- Export to a **new** `.md`/`.markdown` or `.html`/`.htm` file. Writer refuses an existing filename even if Windows offers to replace it. Markdown is plain UTF-8, including any raw HTML you wrote. **Save source** exports a fragment without expansion. Exported documents are flattened; use a library backup to preserve links and variants.
- HTML uses CommonMark plus tables, strikethrough and task lists. It escapes embedded HTML, substitutes image descriptions and restricts link targets to HTTP(S), `mailto:` and anchors. Other destinations become inert anchors. Writer doesn't fetch assets or follow links. External Markdown viewers may treat your source differently.

## Local files and recovery

**Import Markdown** or drop up to 64 UTF-8 `.md`/`.markdown` files. An initial UTF-8 BOM is removed. Check the proposed keys (collisions get numbered suffixes) and choose fragments only, a new document, or append in the displayed order. A failed batch adds nothing. Originals are never synchronized or rewritten.

The active library autosaves in `%LOCALAPPDATA%\Rusty\Writer.WinUI\library.json`; appearance and session lock files also live there. **Back up** writes a versioned, readable JSON `.writer` file including **all** source text. **Restore** or drop one `.writer` file to validate it and review counts before replacing the active library. A nonempty prior library is backed up as `Previous-*.writer` in that same local folder. No encryption, cloud synchronization or telemetry is included. Backups remain until you remove them. Don't edit the active file while Writer is running.

If a save fails, retry or use **Back up** before exiting. If the active file is unreadable, Writer won't overwrite it: move it aside, choose **Try again**, then restore a known-good backup.

Limits per library: 128 documents (512 parts each), 1,024 fragments, 24 named editions, 65,536 characters per source and 4 MiB total source text. Proofs allow 48 nested levels, 8,192 expansions and 2 MiB assembled Markdown; HTML output is limited to about 16 MiB.

## Keyboard

| Keys | Action |
| --- | --- |
| Ctrl+1 / 2 / 3 / 4 | Documents / Fragments / Editions / Publish |
| Ctrl+N / Ctrl+Shift+N | New document / fragment |
| Ctrl+I / Ctrl+S / Ctrl+P | Import / save locally / proof |
| Ctrl+F / Ctrl+K | Find fragments / insert reference when editing |
| Ctrl+B | Toggle compact sidebar |
| Tab, Shift+Tab, Enter, Escape | Navigate controls, activate, dismiss dialogs |

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Writer.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Writer.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyWriter.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Writer.exe` in the build output. Keep `rusty-writer-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust (MSVC), Visual Studio C++ Build Tools and a Windows SDK with the resource compiler. The repository includes `pulse_ui` (egui/eframe); Cargo resolves the locked Rust dependencies including pulldown-cmark, Serde and rfd. No browser runtime is required.

```powershell
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
.\release.ps1
```

For another supported Windows target install the corresponding Rust MSVC target and build tools, then use `.\release.ps1 -Architecture arm64` or `-Architecture x64`.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
