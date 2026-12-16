<div align="center">
  <img src="../data/io.github.irelandqlan.Obelisk.svg" width="96" height="96" alt="Obelisk Icon">

  # Roadmap

  <p>
    <a href="../README.md">Back to README</a> &bull;
    <a href="INSTALL.md">Install</a> &bull;
    <a href="DEVELOPMENT.md">Development</a> &bull;
    <a href="https://github.com/irelandqlan/obelisk/milestones">Milestones</a> &bull;
    <a href="https://github.com/irelandqlan/obelisk/issues">Issues</a>
  </p>
</div>

This is generally where I'd imagine Obelisk is headed. Feel free to add feature requests if there's something you'd use regularly or would like to see! As issues and feature requests start to pile up I'll group them into milestones for new releases. 

## Major Goals

### Official Microsoft / Azure Client ID
Right now, signing in with a Microsoft account requires bringing your own Azure Client ID during initial setup. Getting an official, Mojang-approved Client ID for Obelisk is a big priority so new users can just sign in out of the box without having to conjure a Client ID. 

### Flathub Release
Currently Obelisk is distributed as a `.flatpak` bundle on GitHub Releases. The goal is to get Obelisk packaged and published directly on [Flathub](https://flathub.org/) for automatic updates and easier discovery in GNOME Software / Discover.

### CurseForge Support
Modrinth is currently the only integrated mod repository. Adding CurseForge support for browsing, installing, and updating mods and modpacks is planned for the future (we'll see how feasible that is considering it's subject to CurseForge's API terms and limitations).

### Translations
I'd like to integrate something like [Weblate](https://github.com/weblateorg/weblate) eventually and de-hardcode all the text strings throughout the app. This is a lot of work but it's definitely something planned for future releases.

### CLI improval
I'm not sure exactly how many users would use the CLI for any kind of instance management, but I'd imagine it's a nice thing to have just in case, for the 1% of users that'd want that.

### Skin management
Currently you're not able to switch skins from inside the launcher (capes, however, yes.). Definitely something planned to make it full-featured.

### Log redaction
Should probably implement something to keep client IDs/other sensitive info out of launcher logs.

## Ongoing

- **Stability & Polish**: Fixing edge cases in instance management, mod loader installation, and Flatpak filesystem handling.
- **UI & Adaptive Improvements**: Refining Libadwaita layouts to improve discoverability and ease of use, especially given further testing on little screens or weird layouts.
- **Documentation & Packaging**: Keeping build docs, Flatpak metadata, and release automation clean and reliable.

## Tracking Progress

- **Release targets:** [GitHub Milestones](https://github.com/irelandqlan/obelisk/milestones)
- **Planned work & bugs:** [GitHub Issues](https://github.com/irelandqlan/obelisk/issues)
- **Want to suggest something?** Open a [Feature Request](https://github.com/irelandqlan/obelisk/issues/new/choose).
