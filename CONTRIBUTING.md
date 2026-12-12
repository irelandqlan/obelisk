# Contributing to Obelisk

Thanks for taking an interest in Obelisk! Whether it's a bug report, a suggestion, a doc fix, or a pull request, contributions are welcome.

## Ways to Help

- **Report bugs** or **suggest features** via [GitHub Issues](https://github.com/irelandqlan/obelisk/issues/new/choose).
- **Improve documentation** (`README.md`, `docs/`).
- **Submit code** for bug fixes, UI polish, or planned features (check the [Roadmap](docs/ROADMAP.md) and open issues first so we don't duplicate work).

## Getting Set Up

See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) for prerequisites, `just` commands, and Flatpak build instructions.

## Branching & Pull Requests

- **`develop`** is the active development branch — please target PRs against `develop`, not `master`.
- **`master`** tracks stable releases.
- Before opening a PR, please run:
  ```bash
  just check
  just test
  ```
- Keep PRs focused on one change or fix where possible, and briefly explain what changed and how you tested it (native vs. Flatpak).
- For larger features or architectural changes, open an issue first so we can make sure it fits the project's direction.

## License

By contributing to Obelisk, you agree that your contributions will be licensed under the [GNU General Public License v3.0](LICENSE).
