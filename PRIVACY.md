# Privacy Policy

**Last updated:** December 12, 2026

Obelisk is a local-first, open-source Minecraft launcher. There's no telemetry, no analytics, no crash reporting, and no backend server of mine collecting anything about you.

## What's Stored on Your Device

Everything Obelisk saves stays on your machine in its standard config, data, and cache folders (`~/.config/obelisk`, `~/.local/share/obelisk`, `~/.cache/obelisk` on native builds, or under `~/.var/app/io.github.irelandqlan.Obelisk/` in Flatpak unless you're using host directories):

- **Accounts (`config.json` & System Keyring):** When you sign in with Microsoft, Obelisk stores your OAuth access and refresh tokens securely in your system keyring (GNOME Keyring, KWallet, or the Flatpak Secret Portal) rather than in plaintext. Your username, Minecraft UUID, token expiry, account type (Microsoft or Offline), and any custom Azure Client ID are stored locally in `config.json` with owner-only (`0600`) permissions. If no system keyring service is available on your desktop, tokens fall back to the `0600`-protected `config.json` and are automatically migrated to the keyring once available.
- **Game Data & Playtime:** Your instances, mods, worlds, logs, cached skins/icons, and playtime history (`playtime.json`) all stay local.

None of your credentials, tokens, or personal data are ever sent to me or any third-party tracking service.

## Where Obelisk Connects

Obelisk only talks directly from your machine to the services needed to actually run the launcher:

- **Microsoft & Xbox Live** (`login.microsoftonline.com`, `user.auth.xboxlive.com`, `xsts.auth.xboxlive.com`) — for signing in via OAuth2 Device Code flow (`XboxLive.signin offline_access`).
- **Mojang / Minecraft Services** (`api.minecraftservices.com`, `launchermeta.mojang.com`, `piston-meta.mojang.com`, `resources.download.minecraft.net`, `libraries.minecraft.net`) — for verifying game ownership, fetching your profile/skins/capes, and downloading Minecraft files.
- **Mod & Runtime Sources** (Modrinth, Fabric, Forge, NeoForge, Quilt, Adoptium) — when you browse/download mods, modpacks, loaders, or Java runtimes.

## Deleting Your Data

Removing an account in **Accounts** deletes its metadata from `config.json` and removes its OAuth tokens from your system keyring. If you want to wipe everything, remove your accounts in Obelisk and delete Obelisk's local config, data, and cache directories.

## Questions

If anything here is unclear or you have a question, open an issue on the [Obelisk GitHub repo](https://github.com/irelandqlan/obelisk/issues).
