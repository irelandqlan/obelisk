# Obelisk Flatpak packaging & bundle recipes.

set working-directory := '..'

[private]
default:
    @just --list flatpak

manifest := 'flatpak/io.github.irelandqlan.Obelisk.yaml'
app_id := 'io.github.irelandqlan.Obelisk'
bundle_file := 'io.github.irelandqlan.Obelisk.flatpak'

# Build and install Flatpak package locally
build:
    flatpak-builder --user --install --force-clean build-dir {{manifest}}

# Bundle standalone offline Flatpak (.flatpak)
bundle:
    flatpak-builder --repo=repo --force-clean build-dir {{manifest}}
    flatpak build-bundle repo {{bundle_file}} {{app_id}}

# Run the installed Flatpak package
run *args:
    flatpak run {{app_id}} {{args}}
