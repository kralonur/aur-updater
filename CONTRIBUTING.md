# Contributing

Thanks for taking time to improve `aur-updater`. Keep changes focused and easy
to review.

## Before Opening a Pull Request

[CI](.github/workflows/ci.yml) runs these checks on every pull request.
To run them locally, use stable Rust with `rustfmt` and `clippy` installed:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The tests use Git and local fixtures. You don't need Arch packaging tools
or a GitHub token to run them.

If you add a new source type, verify it locally against a real package
directory. See
[kralonur/my-aur-packages](https://github.com/kralonur/my-aur-packages) for
real-world examples. From the package directory, check that Arch can parse the
package metadata:

```bash
makepkg --printsrcinfo
```

For new source types, small focused tests are strongly encouraged. They help
future contributors understand the source behavior, version parsing, version
normalization, and source-specific edge cases.

## Commit Messages

Use Conventional Commits. Commit messages should pass commitlint-style rules:

```text
type(scope): summary
```

The scope is optional:

```text
feat: add npm source support
fix(config): reject empty package paths
docs: update local usage instructions
test: cover git version templates
chore: update examples
```

Use one of these common types:

- `feat`: user-facing feature
- `fix`: bug fix
- `docs`: documentation-only change
- `test`: tests only
- `refactor`: code change without behavior change
- `chore`: maintenance, examples, tooling, or release work

Keep the summary short, lowercase after the type, and written in the imperative
style.

## Pull Request Guidelines

- Explain what changed and why.
- Mention any behavior or CLI output changes.
- Include tests for behavior changes when practical.
- Keep unrelated cleanup out of the pull request.
- Do not commit generated build artifacts, downloaded source archives, or local
  package build directories.

## Publishing a release

Update `Cargo.toml` and `Cargo.lock` in the same PR as
[`release-notes/<tag>.md`](release-notes/). Use `v` followed by the exact
package version, for example `v0.4.0.md` or `v0.4.0-beta.1.md`.

Use plain English. Put upgrade requirements near the top and link the merged
PRs. Credit other contributors beside their changes with `@username` and a
link; don't credit yourself. Reports, testing and suggestions can count without
a merged PR. Include verified results in a collapsible **Validation and testing**
section before the changelog. Leave downloads in Assets.

The [notes check](.github/workflows/check-release-notes.yml) validates the full
archive on version and notes PRs and before syncing corrections. On a tag it
checks only that release's notes against the manifest version. Use a nonempty
file under 10,000 characters, replace all template placeholders, and finish
with a full changelog link ending in `...<tag>` (or `/commits/<tag>` for the
first release). Missing or invalid notes block publication. The title is the
exact tag; there is no generated fallback.

After the checks pass and the PR merges into `master`, tag the reviewed
commit and push that tag. The [publisher](.github/workflows/release.yml)
requires the same Rust checks as PRs, both musl builds and the validated notes
from that commit. Only the two binaries are attached to the release.
A tag with a prerelease suffix is marked as a prerelease, never Latest.

To correct a published description, edit its existing file in a PR. On
`master`, the [sync workflow](.github/workflows/release-notes.yml) updates only
the matching release body. Adding, renaming or removing a file does not change
a release. If someone edited the text on GitHub, first merge the live text
unchanged, then merge your correction separately. Do not retag or rebuild.
