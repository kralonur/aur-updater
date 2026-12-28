# aur-updater

Rust CLI for updating AUR package directories.

It reads a TOML config, checks upstream versions, updates `pkgver` in each
`PKGBUILD`, optionally resets `pkgrel=1`, then regenerates checksums and
`.SRCINFO`.

## Real-World Example

[kralonur/my-aur-packages](https://github.com/kralonur/my-aur-packages) uses
this updater in production. It is the best place to see a real `packages.toml`,
update workflow, and AUR synchronization setup.

## Usage

```bash
# Update every enabled package in the config.
aur-updater update --config packages.toml

# Try every package and save successful changes, even if another package fails.
aur-updater update --config packages.toml --keep-going --changed-packages-out changes.tsv

# Update only one package.
aur-updater update --config packages.toml --package your-package

# Check versions and tools without editing package files.
aur-updater update --config packages.toml --dry-run
```

Run it from an environment with Arch packaging tools available:

```bash
pacman -Syu --noconfirm --needed base-devel git pacman-contrib npm
```

`--dry-run` checks versions and required tools without editing package files.
If you specify `--changed-packages-out changes.tsv`, it still writes the list
of planned updates (one package name and new version per line, tab-separated).

`GITHUB_TOKEN` env variable is optional. When set, it is used only for `github_release`
requests to raise GitHub API rate limits.

The updater checks up to four upstream versions at once, including during dry
runs. It still edits packages one at a time and reports changes in config order.

By default, the first package error stops the run before the report is written.
Checks already in progress finish, but no later package is edited.
With `--keep-going`, the updater prints each package error to stderr, tries the
remaining selected packages, then exits nonzero if any failed. The report lists
only successful changes (or planned changes with `--dry-run`) and is empty if
none succeeded. Configuration errors and failed tool preflight checks still
stop the run immediately.

## Update safety

- Only strictly newer versions are applied. The updater uses Arch's `vercmp`
  (from `pacman`), warns about downgrades, and skips equivalent versions
  without resetting `pkgrel`. Skipped packages are omitted from the report.
- If writing the package or running `updpkgsums` or `makepkg` fails, the
  updater restores that package's `PKGBUILD` and `.SRCINFO`. Earlier
  successful updates remain in place. If restoration fails, the error tells
  you where to find the remaining backups.
- These files must be regular files, not symlinks. A missing `.SRCINFO` is
  fine. Rollback doesn't cover downloads, other files, or process termination.

## Local Users

Use this flow when an AUR package is stale and you want to build a newer version
locally without maintaining or publishing anything.

```bash
mkdir -p ~/tmp/aur-update
cd ~/tmp/aur-update

git clone https://aur.archlinux.org/your-package.git
```

Create `packages.toml` next to the cloned package:

```toml
[[package]]
name = "your-package"
path = "your-package"
source = "github_release"
repo = "owner/project"
strip_prefixes = ["v"]
exclude_tags = ["nightly", "preview"]
reset_pkgrel = true
```

Check what would change:

```bash
aur-updater update --config packages.toml --dry-run
```

Apply the update:

```bash
aur-updater update --config packages.toml
```

Then build and install the package locally:

```bash
cd your-package
makepkg -si
```

`aur-updater` already runs `updpkgsums` and regenerates `.SRCINFO`; you do not
need to run `makepkg --printsrcinfo` yourself unless you make additional manual
PKGBUILD edits.

## Local Maintainers

If you maintain the AUR package, use the same local flow, then review, commit,
and push the package repository:

```bash
git -C your-package diff
git -C your-package add PKGBUILD .SRCINFO
git -C your-package commit -m "Update to 1.2.3"
git -C your-package push
```

## GitHub Actions

For a complete automation example, see the
[update workflow](https://github.com/kralonur/my-aur-packages/blob/main/.github/workflows/update.yml)
in [kralonur/my-aur-packages](https://github.com/kralonur/my-aur-packages).

Copy it into your maintenance repository, then adjust `CONFIG_PATH` and the
`push.paths` entries to match your package layout.

Minimal workflow step:

```yaml
- name: Run updater
  env:
    # Optional: used only to raise GitHub API rate limits for github_release.
    GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
  run: ./aur-updater update --config packages.toml
```

## Config

Supported sources:

- `github_release`: first matching release in GitHub's list, skipping drafts,
  prereleases, and tags containing any `exclude_tags` substring. The updater
  requests additional pages only until it finds a match or runs out of releases.
- `npm`: npm registry `/latest`
- `git`: clone a branch and compute a VCS-style version

Example:

```toml
[[package]]
name = "your-package"
path = "aur/your-package"
source = "github_release"
repo = "owner/project"
strip_prefixes = ["v"]
exclude_tags = ["nightly", "preview"]
reset_pkgrel = true

[[package]]
name = "your-npm-package"
path = "aur/your-npm-package"
source = "npm"
npm_package = "@scope/package"
reset_pkgrel = true

[[package]]
name = "your-package-git"
path = "aur/your-package-git"
source = "git"
git_url = "https://example.com/owner/project.git"
branch = "main"
version_template = "r{rev}.{sha7}"
reset_pkgrel = true
```

Version normalization strips configured prefixes and replaces `-` with `_` for
Arch `pkgver` compatibility. Both the resulting version and the existing
`pkgver` must be nonempty literals containing only ASCII letters, digits,
`.`, `_` or `+`. Simple single or double quotes around the existing value
are supported. The updater doesn't evaluate shell expressions to read a version.

## Git Templates

For `source = "git"`, the default template is:

```toml
version_template = "r{rev}.{sha7}"
```

Available tokens:

- `{rev}`: `git rev-list --count HEAD`
- `{sha}`: full commit SHA
- `{shaN}`: first `N` SHA characters, for example `{sha7}` or `{sha10}`
- `{date}`: latest commit date as `YYYYMMDD`
- `{base}`: configured `base_version`

Examples:

```toml
version_template = "r{rev}.{sha7}"
version_template = "{date}.r{rev}.g{sha7}"
version_template = "{base}.r{rev}.g{sha10}"
base_version = "0.13.0"
```

The [release workflow](.github/workflows/release.yml) publishes Linux musl
binaries for x86-64 and ARM64 with [reviewed release notes](release-notes/).
See [Publishing a release](CONTRIBUTING.md#publishing-a-release) for the
version, tag and correction process.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for test requirements, commit message
rules, and pull request guidelines.

## License

Licensed under either of:

- MIT license ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
