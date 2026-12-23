<div align="center">
  <img src="../data/io.github.irelandqlan.Obelisk.svg" width="96" height="96" alt="Obelisk Icon">

  # Development Guide

  <p>
    <a href="../README.md">Back to README</a> &bull;
    <a href="INSTALL.md">Install Guide</a> &bull;
    <a href="SCREENSHOTS.md">Screenshots</a> &bull;
    <a href="https://github.com/irelandqlan/obelisk/issues">Issues</a>
  </p>
</div>

## Basics

### Prerequisites
- **Rust Toolchain**: Stable (via [rustup](https://rustup.rs/))
- **Command Runner**: [just](https://github.com/casey/just) (`cargo install just`)
- **System Libraries**: GTK4 (`libgtk-4-dev` / `gtk4-devel`), Libadwaita (`libadwaita-1-dev` / `libadwaita-devel`), OpenSSL, `pkg-config`, `tar`, `unzip`
- **Flatpak Tools** *(optional, for Flatpak testing)*: `flatpak`, `flatpak-builder`

Shared `just` recipes live in the `shared/` submodule ([irelandqlan/shared](https://github.com/irelandqlan/shared)). When cloning fresh, pass `--recurse-submodules` (or run `git submodule update --init`). To pull updated shared recipes: `git submodule update --remote shared`.

### Everyday Commands
Run `just` with no arguments to list all available recipes:

```bash
just                 # List all available commands
just run             # Run Obelisk locally with cargo
just demo            # Run Obelisk in demo / screenshot mode (mock data)
just test            # Run the full unit test suite
just check           # Fast syntax & type check
just build           # Build release binary in target/release/obelisk
just sync            # Pull latest commits with rebase on the current branch

just release merge   # Merge development branch to master
# Verifies, tests, pulls/rebases, merges, pushes to master, and then switches back to develop
```

## Local Flatpak Development

Obelisk is packaged with App ID `io.github.irelandqlan.Obelisk` against the GNOME 50 runtime.

```bash
# Build and install Flatpak into user environment
just flatpak build

# Run the installed Flatpak
just flatpak run

# Create a standalone offline .flatpak bundle for distribution
just flatpak bundle
```

> **Note on configuration**: When running inside Flatpak, Obelisk uses standard sandboxed XDG directories (`~/.var/app/io.github.irelandqlan.Obelisk/data` and `~/.var/app/io.github.irelandqlan.Obelisk/config`). Native `cargo run` uses `~/.local/share/obelisk` and `~/.config/obelisk`.

## Automated Releases

Release notes live in `flatpak/io.github.irelandqlan.Obelisk.metainfo.xml` as the single source of truth for both GNOME Software and GitHub Releases.

```bash
# 1. Scaffold, edit, and validate release notes in metainfo.xml
just release notes 0.8.1
git add flatpak/io.github.irelandqlan.Obelisk.metainfo.xml
git commit -m "docs: add release notes for 0.8.1"

# 2. Verify notes, bump version, merge, tag, and push
just release create 0.8.1
```

### What `just release create <version>` does:
1. Verifies you have a clean working tree.
2. Verifies `flatpak/io.github.irelandqlan.Obelisk.metainfo.xml` has a `<description>` for `<version>` (with no leftover `TODO` placeholders) and validates it with `appstreamcli`.
3. If run from `develop`, automatically runs `just release merge` first.
4. Runs the full test suite (`cargo test`).
5. Bumps the version in `Cargo.toml` and updates `Cargo.lock`.
6. Commits: `chore: bump version to <version>`.
7. Creates annotated git tag: `v<version>`.
8. Pushes `master` and the tag to GitHub.
9. Fast-forwards `develop` with the release commit so both branches stay in sync.
10. GitHub Actions detects the `v*` tag push, builds `io.github.irelandqlan.Obelisk.flatpak`, extracts the release notes from `metainfo.xml` into Markdown, and publishes the GitHub Release.
