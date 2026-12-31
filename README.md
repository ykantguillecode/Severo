# Severo

> **A local-first lab notebook with plates, western blots, qPCR and bench calculators for molecular and cell biology.**

**[⬇ Download the latest release](https://github.com/ykantguillecode/Severo/releases/latest)** · Beta. Linux, Windows and macOS.

<p align="center"><img src="docs/screenshot.png" alt="Severo 96-well plate editor" width="800"></p>

Named after Severo Ochoa, the Spanish biochemist who received the 1959 Nobel Prize in Physiology or Medicine for work on RNA synthesis.

A local-first lab notebook and bench tools for molecular and cell biology. It runs on your computer, keeps everything in one JSON file and sends nothing anywhere. The interface is in English.

> Beta software. Keep backups, and check calculator results before you weigh or pipette.

## Features

**Records**
- **Today:** a diary. Pick a day on the week strip, write what you did, and see that day's entries, plates, blots, freezes and thaws. Alerts and the bench sit beside it.
- **Notebook:** the archive of dated entries, with search, tags, status, links to protocols, plates and blots, and file attachments.
- **Protocols:** step lists with timed runs. Finishing a run files an entry in the diary.
- **Plates:** 6, 12, 24, 48 and 96-well maps with samples, conditions, replicates, a colour legend and TSV/CSV copy.
- **Attachments:** notebook entries, plates, blots, cultures and stocks take files, picked or dropped on the window. They are copied to an `attachments` folder next to the lab file; removing one never deletes the file.

**Experiment design and analysis**
- **qPCR plates:** lay out samples, targets, replicates, no-template controls and a standard curve; master mix per target with overage; paste a Ct table; standard curve (slope, R², efficiency), relative expression per group with warnings.
- **Western blot:** lane loading (sample, buffer and water per well), gel percentage and recipe, primary and secondary antibody volumes, and densitometry normalised to a loading control.
- **Antibodies:** reagents can carry role, target, host, conjugate and dilution; filter the inventory by antibodies.

**Cells and materials**
- **Cell culture:** lines, passages, mycoplasma tests, a passage schedule, hemocytometer counts and a log of frozen and thawed vials.
- **Strains & stocks:** plasmids, bacteria, yeast, cell lines and viruses with their freezer position.
- **Salas:** a stock can carry its sequence as a session of the [Salas](https://github.com/ykantguillecode/Salas) sequence editor (`.grsx`): import one (dropped on the screen, picked, or left by Salas in the `inbox` folder next to the lab file) with its primers, create one from a pasted sequence, and open it in Salas. Opening a file directly needs a Salas version that accepts it on the command line; with an older one, drag the file onto its window.
- **Inventory:** reagents and antibodies with lot, quantity, refill level and expiry date.

**Bench**
- **Timers:** several at once; they keep counting while the app is closed.
- **Growth curves:** replicates, doubling time, exponential and logistic fits;
  export as SVG, 300 dpi PNG, CSV or a Python/R script.
- **Images:** fluorescence channel overlay, nuclei counts, stain separation for IHC, colony counts (CFU/mL) and hemocytometer photos. Automatic counts are a starting point: check the marks. The image operations are equivalents of [ImageJ](https://imagej.net/ij/)'s (public domain), written from the published algorithms.
- **Notifications:** timers ring with a system notification, also after you
  close the app. A daily summary of what is due (passages, feeds, planned
  entries, expiring reagents) arrives only while Severo is open: with the app closed only timers ring.
- **Calculators:**
  - Solutions: molarity, dilution, serial dilution
  - Nucleic acids: quantification, primer tools (Tm, GC content, reverse complement), PCR mix, ligation
  - Cells: seeding
  - Equipment: centrifuge (RCF and RPM)

## First run and look

The first time you open Severo with no data, a short setup asks for the lab name, theme, accent colour, text size, reduced motion and which work areas to show (cells, molecular, proteins), then starts empty or with an example lab. All of it can be changed later in Settings.

## Install

Download the file for your system from [Releases](https://github.com/ykantguillecode/Severo/releases). Linux packages are x86_64.

| System | File | How to install |
|---|---|---|
| Debian, Ubuntu | `.deb` | `sudo apt install ./severo_*.deb` |
| Fedora, openSUSE | `.rpm` | `sudo dnf install ./severo-*.rpm` or `sudo zypper install ./severo-*.rpm` |
| Other Linux | `.AppImage` | `chmod +x Severo-*.AppImage`, then run it |
| macOS 11 or later | `.dmg` | Open it and drag Severo to Applications |
| Windows 10 or later | `-setup-x64.exe` | Run it. It is unsigned: on the SmartScreen warning choose **More info > Run anyway** |

The macOS app is not notarized. The first time, right-click it and choose **Open** (on macOS 15 or later: System Settings > Privacy & Security > Open Anyway).

To check a download, put `SHA256SUMS` next to it and run `sha256sum -c --ignore-missing SHA256SUMS`.

## Your data

| System | File |
|---|---|
| Linux | `~/.local/share/severo/lab.json` (or under `$XDG_DATA_HOME`) |
| macOS | `~/Library/Application Support/severo/lab.json` |

- Severo was formerly called LabTools. On first run, if Severo has no data yet, your LabTools file and its backups are copied automatically; the originals are left in place. Changes made in LabTools afterwards are not carried over.
- Set `SEVERO_DATA` to use a different file (the old `LABTOOLS_DATA` still works).
- Backups go to a `backups` folder next to the file. You can export and restore them from Settings.
- A second window on the same file opens read-only.
- Older files are upgraded when opened (now schema 4: cell counts, growth curves, images, Salas links and attachments on every record). Do not open a file saved by this version with an older release: it would drop the newer data when saving.
- Backups are JSON only; attached files, images and Salas sessions are not included in them. Copy the `attachments` folder too.

## Linux and Wayland

In a Wayland session with XWayland, Severo runs through X11, because files can only be dropped on it that way. On fractional scaling it may look less sharp; `SEVERO_WAYLAND=1` keeps native Wayland, without drag and drop.

## Build from source

You need a recent stable [Rust](https://rustup.rs) toolchain. On Linux you also need the development libraries listed in [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

```sh
cargo run --release
cargo run -- --demo     # example lab; your data is not touched
```

Before sending a change:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`.cargo/config.toml` limits builds to 4 jobs and slim debug info so they fit in 12 GB of RAM; raise `jobs` if you have more.

The code is a workspace of four crates: `severo-core` (data, rules and calculations, no GUI), `severo-image` (pixel operations), `severo-ui` (theme, widgets, charts, motion) and `severo` (the app, in `src/`, one folder per feature with its screen). Packaging scripts are in `packaging/`; pushing a `v<version>` tag builds and publishes a release.

## License

[GPL-3.0](LICENSE). The bundled Inter font has its own licence in [`assets/fonts/LICENSE.txt`](assets/fonts/LICENSE.txt).
