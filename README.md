# <img src="assets/transmuta.svg" width="40" align="top" alt=""> Transmuta

A video converter that is easy to use and has the filters of the professionals: recipes for tapes, DVDs, old film and animation, presets for
every suggested filter, every setting explained, and a live preview beside the original. Written in Rust, on top of FFmpeg and VapourSynth.

## Install

Everything is in the package: Python, VapourSynth, the plugins and FFmpeg.

| System | File | How |
|---|---|---|
| Linux, x86_64 and arm64 | `.AppImage` | `chmod +x` it and open it. Needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36). |
| Windows 10/11, x86_64 | `-setup.exe` | Run it. No administrator needed. |
| Windows 11, arm64 | `-setup.exe` | Run it. The window is native; the plugins and FFmpeg are x86_64, which Windows runs by emulation, so they are slower. |
| macOS 15 or newer, Apple silicon | `.dmg` | Drag Transmuta to Applications. Not on Intel yet: QTGMC crashes there. |

The files are not signed with a paid certificate, so the first time:

- **Windows** may show "Windows protected your PC": More info › Run anyway.
- **macOS** says it cannot check the app: open System Settings › Privacy & Security and choose Open Anyway.

## Use

- Drag a video into the window. Pick a recipe, or add filters one by one; the preview follows.
- The star of a filter puts it among your **Favorites**. The search also knows the names filters have elsewhere, such as “mc temporal denoise”.
- **Cut** under the preview keeps or removes parts. **Size** has 4:3 and 16:9 sizes, and 4fsc ones for vhs-decode tapes.
- **Settings › Classic layout** shows every tab, organized as in [Hybrid](https://www.selur.de/).
- Conversions go on when the window is closed. A failed one leaves a full report in **Errors**.
- When a new version is out, a window offers to install it. **Settings** can turn that off.

Everything is kept in your home folder: `.local/share/transmuta` (queue, reports), `.cache/transmuta` (video indexes) and `.config/transmuta`
(settings, and your own presets in `presets.json`).

What differs between systems:

- A few plugins do not exist for every system. They are named in `runtime/missing.txt` inside the package, and the program does not show them.
- The Kvazaar encoder is not in the Windows package.
- The memory limit of a conversion works only on Linux with systemd.
- Using the original Hybrid as the engine (classic layout, Tools) works only on Linux.

## Build

    python3 pacote.py ~/.local/share/transmuta/runtime   # Python, VapourSynth, plugins, FFmpeg: about 1.5 GB
    ./instalar.sh                                        # Linux: builds and puts it in ~/.local/bin and in the menu

Pushing a `release/**` branch builds and tests the packages of every system on GitHub.

| File | What it is |
|---|---|
| `src/native.rs` | the engine: settings, script and commands |
| `src/motor.py` | describes and applies the filters, renders the preview |
| `src/limits.txt`, `src/explain.txt` | limits, names and explanations of the filter parameters |
| `src/presets.json` | recipes, suggested filters and their presets |
| `src/queue.rs` | the queue, a process of its own (`transmuta --fila`) |
| `src/problems.rs` | the reports of the Errors page |
| `src/engine.rs` | the original engine (Hybrid) |
| `src/preview.rs` | the preview: play, compare, zoom, cut |
| `src/simple.rs` | the default window |
| `src/model.rs`, `src/main.rs` | data and rules; classic window |
| `plugins.txt`, `pacote.py` | the plugins of the package, and what collects them |
| `pacote.sh` | makes the AppImage, the disk image and the installers |

`cargo test` is quick. `cargo test -- --ignored` converts real videos with every codec (use another `HOME`).

## Credits

Transmuta stands on the work of others: FFmpeg, VapourSynth, vs-jetpack and more than a hundred plugins. The organization of the classic window
comes from Hybrid, by Selur, who also collected, maintains and builds many of the plugins. All authors, licences and addresses: [CREDITS.md](CREDITS.md).
