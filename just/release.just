# Generic drop-in release & branch management recipes.
# Auto-detects the app's *.metainfo.xml (in flatpak/ or data/) and repo URL.

set working-directory := '..'

[private]
default:
    @just --list release

# Safely merge develop into master and push
merge:
    #!/usr/bin/env bash
    set -euo pipefail

    echo "==> Checking git working directory..."
    if ! git diff-index --quiet HEAD --; then
        echo "❌ Error: You have uncommitted changes. Please commit or stash them before merging."
        exit 1
    fi

    echo "==> Running tests before merge..."
    cargo test --quiet

    echo "==> Fetching latest changes from GitHub..."
    git fetch origin

    echo "==> Switching to master..."
    git checkout master
    git pull --rebase origin master

    echo "==> Merging develop into master..."
    git merge develop -m "Merge branch 'develop' into master"

    echo "==> Pushing master to GitHub..."
    git push origin master

    echo "==> Switching back to develop..."
    git checkout develop

    echo ""
    echo "✅ Successfully merged develop into master and pushed to GitHub!"

# Add or edit release notes in metainfo.xml for a version (e.g.: just release notes 0.8.1)
notes version:
    #!/usr/bin/env bash
    set -euo pipefail

    version="{{version}}"
    version="${version#v}"
    today=$(date +%Y-%m-%d)

    metainfo=$(python3 - <<'EOF'
    import glob, sys

    candidates = sorted(glob.glob("flatpak/*.metainfo.xml")) or sorted(glob.glob("data/*.metainfo.xml"))
    if len(candidates) != 1:
        print(f"❌ Error: Expected 1 metainfo.xml file in flatpak/ or data/, found: {candidates}", file=sys.stderr)
        sys.exit(1)
    print(candidates[0])
    EOF
    )

    python3 - "$metainfo" "$version" "$today" <<'EOF'
    import re, subprocess, sys, xml.etree.ElementTree as ET

    path, version, today = sys.argv[1], sys.argv[2], sys.argv[3]
    with open(path, "r", encoding="utf-8") as f:
        content = f.read()

    if f'<release version="{version}"' in content:
        print(f"ℹ️  Release entry for v{version} already exists in {path}.")
        sys.exit(0)

    repo_url = ""
    try:
        root = ET.parse(path).getroot()
        for url_type in ("vcs-browser", "homepage"):
            el = root.find(f"./url[@type='{url_type}']")
            if el is not None and el.text and "github.com/" in el.text:
                repo_url = el.text.strip().rstrip("/")
                break
    except Exception:
        pass

    if not repo_url:
        try:
            remote = subprocess.check_output(["git", "remote", "get-url", "origin"], text=True).strip()
            remote = re.sub(r"\.git$", "", remote)
            if remote.startswith("git@github.com:"):
                remote = "https://github.com/" + remote.split(":", 1)[1]
            repo_url = remote.rstrip("/")
        except Exception:
            pass

    url_line = f'      <url type="details">{repo_url}/releases/tag/v{version}</url>\n' if repo_url else ""
    marker = "  <releases>\n"
    if marker not in content:
        print(f"❌ Error: Could not find <releases> section in {path}.")
        sys.exit(1)

    template = (
        f'    <release version="{version}" date="{today}">\n'
        f'{url_line}'
        f'      <description>\n'
        f'        <p>Short summary of this release.</p>\n'
        f'        <p>New</p>\n'
        f'        <ul>\n'
        f'          <li>TODO</li>\n'
        f'        </ul>\n'
        f'        <p>Fixes</p>\n'
        f'        <ul>\n'
        f'          <li>TODO</li>\n'
        f'        </ul>\n'
        f'      </description>\n'
        f'    </release>\n'
    )
    content = content.replace(marker, marker + template, 1)
    with open(path, "w", encoding="utf-8") as f:
        f.write(content)
    print(f"✅ Added release notes template for v{version} to {path}.")
    EOF

    editor="${VISUAL:-${EDITOR:-}}"
    if [ -t 0 ] && [ -n "$editor" ]; then
        "$editor" "$metainfo"
    elif [ -t 0 ]; then
        echo "ℹ️  Set \$EDITOR to open automatically, or edit ${metainfo} manually."
    fi

    if command -v appstreamcli >/dev/null 2>&1; then
        echo "==> Validating ${metainfo}..."
        appstreamcli validate --no-net "$metainfo"
    fi

    echo ""
    echo "Next: commit ${metainfo} and run: just release create ${version}"

# Create, tag, and push a new release (e.g.: just release create 0.8.1)
create version:
    #!/usr/bin/env bash
    set -euo pipefail

    version="{{version}}"
    version="${version#v}"
    echo "==> Preparing release v${version}..."

    if ! git diff-index --quiet HEAD --; then
        echo "❌ Error: Working tree has uncommitted changes. Please commit or stash them first."
        exit 1
    fi

    metainfo=$(python3 - <<'EOF'
    import glob, sys

    candidates = sorted(glob.glob("flatpak/*.metainfo.xml")) or sorted(glob.glob("data/*.metainfo.xml"))
    if len(candidates) != 1:
        print(f"❌ Error: Expected 1 metainfo.xml file in flatpak/ or data/, found: {candidates}", file=sys.stderr)
        sys.exit(1)
    print(candidates[0])
    EOF
    )

    echo "==> Checking release notes for v${version} in ${metainfo}..."
    python3 - "$metainfo" "$version" <<'EOF'
    import sys, xml.etree.ElementTree as ET

    path, version = sys.argv[1], sys.argv[2]
    try:
        tree = ET.parse(path)
    except Exception as e:
        print(f"❌ Error: Failed to parse {path}: {e}")
        sys.exit(1)

    for rel in tree.findall("./releases/release"):
        if rel.attrib.get("version") == version:
            desc = rel.find("description")
            if desc is not None and len(desc) > 0:
                text = "".join(desc.itertext())
                if "TODO" in text:
                    print(f"❌ Error: Release notes for v{version} still contain placeholder 'TODO'.")
                    print(f"    Finish editing them with: just release notes {version}")
                    sys.exit(1)
                print(f"✅ Found release notes for v{version}.")
                sys.exit(0)
            print(f"❌ Error: v{version} in {path} has no <description> block.")
            print(f"    Add release notes with: just release notes {version}")
            sys.exit(1)

    print(f"❌ Error: No <release version=\"{version}\"> entry found in {path}.")
    print(f"    Create one with: just release notes {version}")
    sys.exit(1)
    EOF

    if command -v appstreamcli >/dev/null 2>&1; then
        echo "==> Validating ${metainfo}..."
        appstreamcli validate --no-net "$metainfo"
    fi

    current_branch=$(git rev-parse --abbrev-ref HEAD)
    if [ "$current_branch" = "develop" ]; then
        echo "==> Merging develop to master first..."
        just release merge
        git checkout master
    elif [ "$current_branch" != "master" ]; then
        echo "❌ Error: Releases must be triggered from 'develop' or 'master' branch (currently on '$current_branch')."
        exit 1
    fi

    echo "==> Running test suite..."
    cargo test --quiet

    echo "==> Updating version to ${version} in Cargo.toml..."
    sed -i -E "s/^version = \"[^\"]*\"/version = \"${version}\"/" Cargo.toml
    cargo check --quiet

    echo "==> Committing release bump..."
    git commit -am "chore: bump version to ${version}"

    echo "==> Creating git tag v${version}..."
    git tag -a "v${version}" -m "Release v${version}"

    echo "==> Pushing commit and tag to GitHub..."
    git push origin master
    git push origin "v${version}"

    if [ "$current_branch" = "develop" ]; then
        echo "==> Updating develop with the release commit..."
        git checkout develop
        git merge master --ff-only || git merge master -m "Merge master into develop after v${version}"
        git push origin develop
    fi

    echo ""
    echo "🎉 Release v${version} published!"
    echo "GitHub Actions is now compiling the Flatpak release bundle."
