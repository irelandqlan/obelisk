<div align="center">
  <img src="data/io.github.irelandqlan.Obelisk.svg" width="120" height="120" alt="Obelisk Logo">

  # Obelisk

  A GTK4 and Libadwaita Minecraft launcher for the Linux desktop.

  <p>
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-ea6344?style=flat&logo=rust&logoColor=white" alt="Rust"></a>
    <a href="https://gtk.org/"><img src="https://img.shields.io/badge/GTK-4-3584e4?style=flat&logo=gnome&logoColor=white" alt="GTK4"></a>
    <a href="https://gnome.pages.gitlab.gnome.org/libadwaita/"><img src="https://img.shields.io/badge/Libadwaita-1.x-3584e4?style=flat" alt="Libadwaita"></a>
    <a href="https://flatpak.org/"><img src="https://img.shields.io/badge/Flatpak-GNOME_50-4b89dc?style=flat&logo=flatpak&logoColor=white" alt="Flatpak"></a>
  </p>

  <p>
    <a href="docs/INSTALL.md">Install</a> &bull;
    <a href="docs/DEVELOPMENT.md">Development</a> &bull;
    <a href="docs/SCREENSHOTS.md">Screenshots</a> &bull;
    <a href="https://github.com/irelandqlan/obelisk/issues">Issues</a>
  </p>

  <a href="docs/SCREENSHOTS.md">
    <img src="docs/screenshots/readme/screenshot-combined.png" alt="Obelisk Preview" width="850">
  </a>
</div>

<br>

> [!CAUTION]
> Made while assisted by AI for repetitive tasks, I know this is often a dealbreaker

> [!WARNING]
> Still in active development. Bugs and potential data loss can happen, so back up your instances and worlds.

---

## About

Obelisk is a Minecraft launcher designed specifically for the GNOME desktop environment.

It uses the same instance layout (`mmc-pack.json`) as Prism Launcher and MultiMC. If you already have instances from those launchers, you can generally reuse them directly.

## Features

- **Instance Management**: Create, edit, and launch Minecraft versions with their own mod sets, worlds, and custom settings.
- **Mod Loaders**: Handles setup for Fabric, Forge, NeoForge, and Quilt.
- **Modrinth Integration**: Search, download, and update mods, modpacks, resource packs, and shaders directly in the app.
- **Accounts**: Requires a Microsoft account owning Minecraft; supports optional offline profiles once a Microsoft account is linked.
- **Java Manager**: Download and manage isolated runtimes (Java 8, 17, 21, and 25) or point instances to system runtimes.
- **Playtime Tracking**: Tracks session history and total hours per instance. Persists even if you remove an instance.
- **Drag and Drop**: Drop `.jar` and `.zip` files straight into the editor to install them.
- **Instance Sharing**: Export and import instances via compressed archives or share codes.
- **Adaptive UI**: Collapses into a bottom drawer layout on smaller viewports and handheld devices.

## Known Limitations and TODOs

- **No CurseForge**: Modrinth is currently the only supported mod repository. CurseForge support is not implemented yet.
- **Client ID Requirement**: Microsoft login currently requires providing your own Azure Client ID during initial setup.
- **Flatpak File Permissions**: If your instances live on a secondary drive, you may need to grant Flatpak extra filesystem permissions via Flatseal.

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

## Privacy & Disclaimer

See [PRIVACY.md](PRIVACY.md) for details on how Obelisk handles authentication tokens and local data.

> **Disclaimer:** Obelisk is an unofficial, independent third-party launcher. NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.
