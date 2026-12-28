# aur-updater

Keep local AUR package recipes up to date. `aur-updater` edits `PKGBUILD`
files without upgrading installed packages or publishing to the AUR.

**[Install](#install)** · [Try a dry run](#usage) · [Configure packages](#config) · [Automate updates](#github-actions)

## Main features

- **Version checks:** Track GitHub releases, Git branches or npm and skip downgrades.
- **Dry runs:** Preview version changes without editing package files.
- **Recipe updates:** Bump `pkgver`, refresh checksums and regenerate `.SRCINFO`.
- **Per-package rollback:** If an edit fails, the updater tries to restore that
  package's `PKGBUILD` and `.SRCINFO`.
- **Batch updates:** Process multiple recipes and export a tab-separated change report.

## Install

On an up-to-date Arch Linux system, install the packaging tools and Git:

```sh
sudo pacman -S --needed base-devel git pacman-contrib
```

Download the [latest release](https://github.com/kralonur/aur-updater/releases/latest)
for your architecture (`uname -m`):
[x86_64](https://github.com/kralonur/aur-updater/releases/latest/download/aur-updater-x86_64-unknown-linux-musl)
or [aarch64](https://github.com/kralonur/aur-updater/releases/latest/download/aur-updater-aarch64-unknown-linux-musl).
From your download directory, run:

```sh
install -Dm755 "aur-updater-$(uname -m)-unknown-linux-musl" \
  "$HOME/.local/bin/aur-updater"
export PATH="$HOME/.local/bin:$PATH"
aur-updater --version
```

Keep `~/.local/bin` on your `PATH` for future sessions. If you prefer to build
from source, run `cargo install --locked --path .` from this repository with
stable Rust installed.

## Usage

### Preview one package

Try the [example package repository](https://github.com/kralonur/my-aur-packages).
It already has a [`packages.toml`](https://github.com/kralonur/my-aur-packages/blob/main/packages.toml)
and the package directories it references.

```sh
git clone --depth 1 https://github.com/kralonur/my-aur-packages.git
cd my-aur-packages
aur-updater update --config packages.toml --package tlp-ui-rs --dry-run
```

If the recipe is current, you'll see `No updates were necessary.` Otherwise,
the summary shows the proposed version change. For example, with an older
checkout (log prefixes omitted):

```text
Dry run: no package files were changed.
Planned package updates:
  - tlp-ui-rs: 0.1.0 -> 0.2.0
```

A dry run checks upstream versions and looks for `vercmp`, `updpkgsums` and
`makepkg` on your `PATH`. Git lookups still clone the upstream repository.
A preview doesn't regenerate checksums or test the build.

### Apply and review

> [!IMPORTANT]
> Arch packaging tools execute shell code from `PKGBUILD`. Review the recipe
> and its sources first. Fresh checksums alone don't prove a download is
> trustworthy. Run as a regular user, not root.

Remove `--dry-run` to update the selected package, then inspect the diff:

```sh
aur-updater update --config packages.toml --package tlp-ui-rs
git -C tlp-ui-rs diff -- PKGBUILD .SRCINFO
```

- **Building locally?** After reviewing the changes, run
  `(cd tlp-ui-rs && makepkg -si)` to build and install the package.
- **Maintaining a package?** Test the build, then commit `PKGBUILD` and
  `.SRCINFO` in your own package repository and push when ready.

## Update safety

Only strictly newer versions are applied. The updater uses Arch's `vercmp`
to compare versions, warns on downgrades and skips equivalent versions
without resetting `pkgrel`.

For each newer version, the updater takes one of these paths:

```mermaid
flowchart TD
    mode{"Dry run?"}
    mode -->|No| backup["Back up files"]
    mode -->|Yes| plan["Show plan"]
    backup --> edit["Update files"]
    edit -->|Error| restore["Try rollback"]
    edit -->|Success| keep["Keep edits"]
```

Before editing, the updater backs up `PKGBUILD` and any existing `.SRCINFO`.
Both must be regular files, not symlinks. It writes the new version, runs
`updpkgsums` and regenerates `.SRCINFO` with `makepkg --printsrcinfo`.

If a write or either command fails, the updater tries to restore those two
files **for that package only**. Earlier successful updates stay in place.
If restoration fails, the error points to the remaining backups. Rollback
doesn't cover downloads, other files or an interrupted process.

## Update multiple packages

Omit `--package` to select all enabled entries. Up to four upstream checks
run at once. Edits and reports follow the order in `packages.toml`.

```sh
aur-updater update --config packages.toml \
  --keep-going --changed-packages-out changes.tsv
```

| On a package error | Default | With `--keep-going` |
| --- | --- | --- |
| Remaining packages | Finish pending checks, stop editing | Continue to the next package |
| Requested report | Not written; an old file may remain | Successful changes only, or an empty file |
| Exit status | Nonzero | Nonzero after processing the rest |

`--changed-packages-out` writes one package name and new version per line,
separated by a tab. Skipped packages are omitted. With `--dry-run`, the file
is still written but lists **planned** changes. Use a separate output path:
the report replaces any existing file at that path.

With `--keep-going`, each package error goes to standard error. Configuration
errors and failed dry-run tool checks stop the entire run in either mode.

## Config

For your own checkout, clone the AUR package in a fresh working directory:

```sh
git clone https://aur.archlinux.org/tlp-ui-rs.git
```

Create `packages.toml` **next to** the cloned directory. Relative paths are
resolved from the directory where you run `aur-updater`, not from the config
file's location.

```toml
[[package]]
name = "tlp-ui-rs"
path = "tlp-ui-rs"
source = "github_release"
repo = "kralonur/tlp-ui-rs"
strip_prefixes = ["v"]
exclude_tags = ["nightly", "preview"]
reset_pkgrel = true
```

Run `aur-updater update --config packages.toml --dry-run` from the directory
containing `packages.toml`.

Add one `[[package]]` per recipe. Use `name` with `--package` and set
`enabled = false` to skip an entry. By default entries are enabled and
`pkgrel` is unchanged. Set `reset_pkgrel = true` to reset it to 1 on update.

### Version sources

- **GitHub releases:** Use the first matching release in GitHub's list.
  The updater skips drafts, prereleases and tags containing any `exclude_tags`
  substring, fetching more pages as needed. An optional `GITHUB_TOKEN` raises
  the API rate limit for these requests.
- **npm:** Read the registry's `latest` version directly. The npm CLI isn't
  needed for the lookup.
- **Git:** Clone the configured branch, or the default branch if omitted,
  and derive the version from its history.

The following examples assume you have the corresponding package directories:

```toml
[[package]]
name = "prettier"
path = "prettier"
source = "npm"
npm_package = "prettier"

[[package]]
name = "tlp-ui-rs-git"
path = "tlp-ui-rs-git"
source = "git"
git_url = "https://github.com/kralonur/tlp-ui-rs.git"
branch = "main"
version_template = "r{rev}.{sha7}"
```

The updater strips configured prefixes in order and replaces `-` with `_`.
Both the resulting version and the current `pkgver` must be nonempty literals
containing only ASCII letters, digits, `.`, `_` or `+`. Simple quotes and
trailing comments on `pkgver` are preserved. The updater doesn't evaluate
shell expressions to read the version.

### Git templates

The default is `r{rev}.{sha7}`. For a date-based version, use
`{date}.r{rev}.g{sha7}`. If you're switching from numbered releases, check
the order with `vercmp`: `r28.18ea9e0` sorts below `0.13.0`. To keep the
release number as a prefix, set both fields in the Git entry:

```toml
base_version = "0.13.0"
version_template = "{base}.r{rev}.g{sha10}"
```

| Token | Value |
| --- | --- |
| `{rev}` | Commit count from `git rev-list --count HEAD` |
| `{sha}` | Full commit SHA |
| `{shaN}` | First N characters, for example `{sha7}` |
| `{date}` | Latest commit date as `YYYYMMDD` |
| `{base}` | Value of `base_version`, which must be set to use this token |

## GitHub Actions

The [example workflow](https://github.com/kralonur/my-aur-packages/blob/main/.github/workflows/update.yml)
downloads a pinned release, checks packages and handles AUR publishing
separately. On an Arch runner with the tools and `aur-updater` on `PATH`,
start with a preview:

```yaml
- name: Preview package updates
  run: aur-updater update --config packages.toml --dry-run
```

## Contributing

[Report an issue](https://github.com/kralonur/aur-updater/issues) ·
[Run tests and contribute](CONTRIBUTING.md) ·
[Publish a release](CONTRIBUTING.md#publishing-a-release) ·
[Release notes](release-notes/)

## License

Choose either [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE).
