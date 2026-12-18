<div align="center">
  <img src="data/io.github.irelandqlan.Obelisk.svg" width="120" height="120" alt="Obelisk Logo">

  # Obelisk

  A GTK4 and Libadwaita Minecraft launcher for the Linux desktop.

  <p>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-ea6344?style=flat&logo=rust&logoColor=white" alt="Rust"></a>
    <a href="https://gtk.org/"><img src="https://img.shields.io/badge/GTK-4-3584e4?style=flat&logo=gnome&logoColor=white" alt="GTK4"></a>
    <a href="https://gnome.pages.gitlab.gnome.org/libadwaita/"><img src="https://img.shields.io/badge/Libadwaita-1.x-3584e4?style=flat" alt="Libadwaita"></a>
    <a href="https://flatpak.org/"><img src="https://img.shields.io/badge/Flatpak-GNOME_50-4b89dc?style=flat&logo=flatpak&logoColor=white" alt="Flatpak"></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-blue?style=flat" alt="License: GPLv3"></a>
  </p>

  <p>
    <a href="docs/INSTALL.md">Install</a> &bull;
    <a href="docs/ROADMAP.md">Roadmap</a> &bull;
    <a href="docs/DEVELOPMENT.md">Development</a> &bull;
    <a href="docs/SCREENSHOTS.md">Screenshots</a> &bull;
    <a href="https://github.com/irelandqlan/obelisk/issues">Issues</a>
  </p>

  <a href="docs/SCREENSHOTS.md">
    <img src="docs/screenshots/readme/screenshot-combined.png" alt="Obelisk Preview" width="850">
  </a>
</div>

<br>

> [!NOTE]
> Obelisk is an unofficial, independent third-party launcher.
> 
> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

> [!WARNING]
> From personal experience, it's stable enough to use regularly, but as always, it's in development. So there's a risk of data loss, etc. Be careful!

---

## About

**Obelisk** is a Minecraft launcher designed specifically and mainly for the GNOME desktop environment.

It uses the same instance layout (`mmc-pack.json`) as Prism Launcher and MultiMC. If you already have instances from those launchers, you can generally reuse them directly.

## Features

- **Instance Management**: Create, edit, and launch Minecraft versions with their own mod sets, worlds, and custom settings.
- **Mod Loaders**: Handles setup for Fabric, Forge, NeoForge, and Quilt.
- **Modrinth Integration**: Search, download, and update mods, modpacks, resource packs, and shaders directly in the app.
- **Accounts**: Requires a Microsoft account owning Minecraft; supports optional offline profiles once a Microsoft account is linked.
- **Java Manager**: Download and manage isolated runtimes (Java 8, 17, 21, and 25) or point instances to system runtimes.
- **Playtime Tracking**: Tracks session history and total hours per instance. Persists even if you remove an instance.
- **Drag and Drop**: Pretty self-explanatory, but you can drag jar/zips into the different editors across the app (as expected)
- **Instance Sharing**: Export and import instances via compressed archives or share codes (!).
- **Adaptive UI**: It should work on pretty much any form factor of screen hopefully, resizing the window will adjust the UI to fit.

## Known Limitations and TODOs

- **No CurseForge**: You just get Modrinth for downloading/updating mods etc. CurseForge maybe in the future?
- **Client ID Requirement**: Microsoft login currently requires providing your own Azure Client ID during initial setup.
- **Flatpak File Permissions**: If your instances are on some other drive, you might need to give extra permissions (via Flatseal or whatever method you prefer)

See [docs/ROADMAP.md](docs/ROADMAP.md) and [GitHub Milestones](https://github.com/irelandqlan/obelisk/milestones) for what's planned next.

## Architecture

- **Language**: [Rust](https://www.rust-lang.org/)
- **UI**: [GTK4](https://gtk.org/) + [Libadwaita](https://gnome.pages.gitlab.gnome.org/libadwaita/)
- **State & Widgets**: [Relm4](https://relm4.org/)
- **Networking & Async**: [Tokio](https://tokio.rs/) and [Reqwest](https://docs.rs/reqwest)

## Installation

### Flatpak (Recommended)

Download the latest `.flatpak` bundle from the [GitHub Releases](https://github.com/irelandqlan/obelisk/releases/latest) page and install it (requires Flathub for the `org.gnome.Platform//50` runtime, which Flatpak will pull automatically):

```bash
flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install io.github.irelandqlan.Obelisk.flatpak
```

### Native

See [INSTALL.md](docs/INSTALL.md) for dependencies and instructions on building from source.

## Privacy, License & Disclaimer

- **Privacy:** See [PRIVACY.md](PRIVACY.md) for how Obelisk handles authentication tokens and local data.
- **License:** Obelisk is licensed under the [GNU General Public License v3.0](LICENSE).
- **Contributing:** Interested in helping out? Check out [CONTRIBUTING.md](CONTRIBUTING.md).

## AI
Obviously AI was used in the development of this project, as visible throughout the code. This was mainly just in the name of efficiency (it writes a million times faster than I could ever, even though I can write Rust). So if this is a dealbreaker, just avoid using this project. I do go through and regularly security audit the app, so you shouldn't have to worry about losing your account or data, but feel free to read through the code and come to your own conclusions about its security.
