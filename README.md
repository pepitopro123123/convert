# Convert to it! — Native Rust port

**Truly universal, on-device file converter — now as a native desktop app and CLI written in Rust.**

This repository is a fork of [p2r3/convert](https://github.com/p2r3/convert). Alongside the original web app source, it contains a native Rust port under [`rust/`](rust/): **convert-gui**, a desktop application that mirrors the original "Convert to it!" screens and workflow, and **convert-rs**, a command-line tool built on the same conversion engine.

No Electron, no Node.js, no browser: the GUI is rendered with [egui/eframe](https://github.com/emilk/egui), and the conversion engine, format catalog, graph search and handlers are pure Rust.

<p align="center">
  <img src="rust/docs/screenshots/upload.png" alt="Convert to it! upload screen" width="49%">
  <img src="rust/docs/screenshots/formats.png" alt="Convert to it! format explorer" width="49%">
</p>
<p align="center">
  <img src="rust/docs/screenshots/run.png" alt="Conversion finished screen" width="49%">
</p>

## Download

Grab the latest Windows x64 binaries from the [Releases](https://github.com/pepitopro123123/convert/releases/latest) page:

| Asset | What it is |
| --- | --- |
| `convert-gui.exe` | Native desktop GUI (single executable, no installer needed) |
| `convert-rs.exe` | Command-line converter |
| `convert-gui.ico` | App icon, useful for creating a shortcut |

> The executables are unsigned, so Windows SmartScreen may warn about an unknown publisher. Do **not** rename `convert-rs.exe` to `convert.exe`: Windows already ships a `convert.exe` in `System32` that shadows it on `PATH`.

## Desktop GUI

1. Run `convert-gui.exe`, then click the big box to pick one or more files, or drag and drop them onto the window. Files added in the same batch must share the same extension.
2. Confirm the auto-detected input format (or choose another one) and press **Next**.
3. Search, filter by category, or browse the ranked format grid, then pick the output format.
4. Press **Convert** and follow the progress, logs and per-step route (for example `TOON → JSON via toon → json`).
5. When it finishes, press **Save ...** to reveal the output file in Explorer. Use the settings panel (sliders icon, top right) to choose an output folder and to select **Rename** (`name (1).ext`) or **Overwrite** when a file already exists.

Other screens:

- **App settings** (gear icon): light/dark theme toggle, plus info about the compiled handlers and format counts.
- **Help & Info**: how-to and background.
- **Formats**: an explorer of the formats compiled into the current build.
- **Logs / errors**: failed conversions show the error and offer **Try again**; running conversions can be paused or discarded.

## Command line (`convert-rs`)

```powershell
convert-rs convert sample.toon --to json
convert-rs convert sample.toon --to bson --output out
convert-rs search sample.toon --to bson
convert-rs detect sample.toon
convert-rs list formats --available
convert-rs list handlers
convert-rs --help
```

`convert` accepts `--from`, `--handler`, `--mime`, `--output`, `--set key=value`, `--simple`, `--strict-settings`, `--overwrite`, `--debug` and `--json`; run `convert-rs <command> --help` for details. Data commands support `--json`; exit codes are `0` on success, `1` on a runtime error and `2` on a usage error.

## Supported formats

The port currently compiles **9 handlers** into the binary. After deduplicating by format identifier, the catalog offers **42 input formats** and **29 target formats**; conversions can chain steps through the graph (for example `toon → json → bson`).

| Handler | What it converts |
| --- | --- |
| `bson` | JSON ↔ BSON |
| `curani` | Microsoft Windows ANI, CUR and ICO |
| `exeToBat` | Windows x64 EXE → self-contained batch wrapper (Base64 payload extracted with `certutil`) |
| `htmlEmbed` | PNG, JPEG, WebP, GIF, SVG, MP4, MP3 and plain text → single-file HTML embed |
| `minecraftLang` | JSON ↔ Minecraft `.lang` |
| `textEncoding` | Plain text between UTF-8 (with/without BOM), UTF-16 LE/BE, UTF-32 LE/BE, UTF-1, UTF-7, UTF-8-Mod and UTF-EBCDIC |
| `textToSource` | Plain text → Python, JavaScript, C, C++, Go, Windows batch, shell, C# or Rust source |
| `toon` | JSON ↔ TOON (Token-Oriented Object Notation) |
| `wavebreak` | 19 raw PCM sample formats (8–32-bit integer and 32/64-bit float, little/big-endian) → WAV |

The original web app has many more handlers, including browser/WASM- and npm-bound ones. Porting status, verified behaviors and known gaps are documented in [`rust/HANDOFF.md`](rust/HANDOFF.md). The format explorer and CLI catalog update automatically when handlers are registered in `convert-cli`.

## Build from source

Requires a recent stable [Rust toolchain](https://rustup.rs/) (the workspace uses edition 2024).

```powershell
git clone https://github.com/pepitopro123123/convert.git
cd convert\rust
cargo build --release --workspace
cargo test --workspace
```

The release binaries are written to `rust\target\release\convert-gui.exe` and `rust\target\release\convert-rs.exe`. The test suite contains 90 tests, including oracle fixtures recorded from the original TypeScript implementation for the ported handlers.

If you want the original browser version instead, see the upstream project at [p2r3/convert](https://github.com/p2r3/convert).

## Repository layout

| Path | Contents |
| --- | --- |
| `rust/convert-core/` | Core library: formats, settings, MIME normalization, detection, traversal graph, 9 handlers and the LZH codec |
| `rust/convert-cli/` | `convert-rs` CLI and the conversion engine |
| `rust/convert-gui/` | Native desktop GUI (egui/eframe 0.38 + rfd 0.18), embedded Inter fonts, format catalog/ranking |
| `rust/settings-rs/` | napi verification unit for the original `Settings.ts` |
| `rust/DECISIONS.md` | Architecture decision records (ADR-001..ADR-017) |
| `rust/HANDOFF.md` | Current status, verification evidence, next steps and gotchas |
| `rust/MAP.md` | Source-to-Rust mapping and test/release evidence |
| `rust/GLOSSARY.md` | Glossary of original and Rust names |
| `src/`, `docs/`, ... | Original upstream web app source (kept from `p2r3/convert`) |

## Issues and pull requests

Issues and pull requests are welcome in this fork:

- **Bugs / questions:** open an [issue](https://github.com/pepitopro123123/convert/issues) with what you ran, what you expected and what happened (include the input format, target format and any error text).
- **Pull requests:** fork the repository, branch from `master`, and open a PR against `pepitopro123123/convert:master` with a short description of the change and how you tested it. For larger changes, please open an issue first.

This fork is focused on the native Rust port. If you want to contribute a handler to the original web app, please do that upstream at [p2r3/convert](https://github.com/p2r3/convert) and follow its contribution guidelines.

## Credits and license

- Original **Convert to it!** by [p2r3](https://github.com/p2r3) and contributors: https://github.com/p2r3/convert and https://convert.to.it/.
- Rust port, native GUI and CLI: code and documentation under `rust/`.
- License: [GPL-2.0-or-later](LICENSE), same as the original project.
- Embedded Inter fonts are © The Inter Project Authors, licensed under the SIL Open Font License 1.1 (see `rust/convert-gui/assets/Inter-LICENSE.txt`).
