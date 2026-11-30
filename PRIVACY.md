# Privacy Policy for Obelisk

**Last updated:** November 30, 2026

Obelisk is an open-source, local-first Minecraft launcher for Linux. Your privacy is respected by design: Obelisk does not operate any analytics, telemetry, crash-reporting, or user-tracking servers.

## Data Stored Locally

All application data is stored exclusively on your device in your local configuration, data, and cache directories (such as `~/.config/obelisk`, `~/.local/share/obelisk`, and `~/.cache/obelisk`):

- **Account & Authentication Tokens:** When you sign in with Microsoft, your OAuth2 access token, refresh token, Minecraft profile UUID, username, and skin/cape metadata are stored locally in `config.json` so you stay signed in and can launch Minecraft.
- **Game Instances & Playtime:** Your Minecraft instances, mods, worlds, logs, and playtime statistics (`playtime.json`) are stored locally on your machine.

Obelisk never transmits your credentials, tokens, or personal data to the developer or any third-party analytics service.

## Network Requests

Obelisk only makes direct HTTPS requests from your device to the services required for launcher functionality:

- **Microsoft & Xbox Live (`login.microsoftonline.com`, `user.auth.xboxlive.com`, `xsts.auth.xboxlive.com`):** Used solely to authenticate your Microsoft account via OAuth2 Device Code flow (scopes: `XboxLive.signin offline_access`).
- **Mojang / Minecraft Services (`api.minecraftservices.com`, `launchermeta.mojang.com`, `piston-meta.mojang.com`, `resources.download.minecraft.net`, `libraries.minecraft.net`):** Used to verify game ownership, fetch your Minecraft profile/skins/capes, and download official Minecraft game files.
- **Mod Repositories & Loaders (Modrinth, Fabric, Forge, NeoForge, Quilt, Adoptium/Java runtimes):** Used when you search for or install mods, modpacks, mod loaders, or Java runtimes.

## Removing Your Data

You can remove an account from Obelisk at any time via **Accounts**, which deletes its stored tokens from `config.json`. You can remove all Obelisk data by deleting your local Obelisk config, data, and cache directories.

## Contact

If you have questions about this privacy policy, please open an issue on the [Obelisk GitHub repository](https://github.com/irelandqlan/obelisk/issues).
