# Niri Settings

**A graphical settings app for the [niri](https://github.com/YaLTeR/niri) compositor, written in Rust with GTK 4 and libadwaita.**

It edits your real KDL files and keeps your comments and formatting. The interface is in English and German.

*Deutsch: siehe unten.*

## What it does

- **Screens:** arrange monitors by dragging, set resolution, refresh rate and scale, and keep a profile for each combination of monitors. If the external monitor is unplugged, the laptop screen comes back on by itself.
- **Everyday settings:** input devices, layout, animations, key bindings, window rules, autostart
- **Fonts & icons:** font, icon theme and colour scheme for GTK programs
- **Noctalia:** settings for the Noctalia shell, if you use it
- **Import & export:** move your setup to another computer as one file
- **Safety net:** checks the config for problems, suggests replacements for missing programs, and keeps the last 30 versions

## Build

Needs Rust 1.92 or newer, GTK 4.14 or newer and libadwaita 1.5 or newer. Checked against niri 26.04.

    git clone https://github.com/snowhuzuni/niri-settings && cd niri-settings
    cargo build --release
    ./target/release/niri-settings

## Without a window

    niri-settings --export niri.tar.gz             # pack the config
    niri-settings --import niri.tar.gz             # unpack it on a new system; --screens also takes the screen settings
    niri-settings --check                          # look for problems

An existing config is backed up to `~/.config/niri.bak-<time>` first.

## Tests

`cargo test` checks the rules. If `niri` is installed, the generated config is also validated with it.
`tests/gui.sh` operates the interface in an invisible KWin session.
`packaging/build-appimage.sh` builds an AppImage, but needs an older AppImage as a base that is not part of this repository.

This project is not related to [stefonarch/niri-settings](https://github.com/stefonarch/niri-settings), which has the same name.

## License

GPL-3.0-or-later, see `LICENSE`.

## Deutsch

Grafische Einstellungen für niri: Bildschirme mit Profilen, Eingabegeräte, Layout, Animationen, Tasten, Fensterregeln, Autostart, Schrift und Icons, Noctalia, dazu Import und Export für einen neuen Rechner. Die App ändert die echten KDL-Dateien und behält Kommentare und Formatierung. Bauen mit `cargo build --release`, die Sprache richtet sich nach dem System. Lizenz: GPL-3.0-or-later.
