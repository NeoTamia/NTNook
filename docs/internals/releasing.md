# Releasing

This guide is for maintainers. Users only need the [installation guide](../installation.md) and the
[changelog](../../CHANGELOG.md).

## How releases work

Release Please tracks Conventional Commits and opens release pull requests for two independent
components:

| Component | Tag | Published to |
| --- | --- | --- |
| `ntnook` (Rust crate and `nook` binary) | `v*` | GitHub Releases and crates.io |
| `@neotamia/nook-run` (npm wrapper) | `nook-run-v*` | npm |

Each `v*` tag runs `publish.yml`, which produces:

- `nook-x86_64-unknown-linux-musl.tar.xz`, its SHA-256 checksum and `nook-installer.sh`;
- `nook-x86_64-pc-windows-msvc.zip`, its SHA-256 checksum and `nook-installer.ps1`;
- GitHub attestations for these artifacts;
- the `ntnook` source package on crates.io.

Archives contain the binary, `README.md`, `CHANGELOG.md` and `LICENSE`. Artifacts must come from green
Linux and Windows CI runs. The Linux archive can be checked with
`sha256sum --check nook-x86_64-unknown-linux-musl.tar.xz.sha256`; the PowerShell installer checks the
Windows archive automatically with `Get-FileHash`.

The build uses the Rust version pinned in `rust-toolchain.toml` and the locked dependencies in
`Cargo.lock`.

## crates.io first-time setup

The name `nook` belongs to another crate, so the package is published as `ntnook` while installing
the `nook` command. Trusted Publishing requires one manual publication first:

```sh
cargo publish --locked
```

Then add a GitHub Actions Trusted Publisher to the `ntnook` crate with repository `NeoTamia/NTNook`,
workflow `publish.yml` and environment `release`. The GitHub `release` environment must allow `v*`
tags. After the first successful run, crates.io can be switched to "Trusted Publishing only".

crates.io renders the root `README.md` and resolves its relative links against the GitHub
repository's default branch. HTML layout and in-page anchors such as "back to top" may render
differently there, so check the crate page after a release that changes the README.

## npm first-time setup

`@neotamia/nook-run` has its own version, changelog and Release Please component. Its releases never
publish a Nook binary.

Before its first automated release, merge the package into `dev` and wait for CI to pass. From that
exact commit with a clean worktree, publish once by hand under a non-default tag to reserve the name:

```sh
git status --short
cd packages/nook-run
pnpm install --frozen-lockfile
pnpm test
pnpm publish --access public --tag bootstrap
```

Then configure npm Trusted Publishing with repository `NeoTamia/NTNook`, workflow
`.github/workflows/publish.yml` and environment `release`. The GitHub `release` environment must
allow `nook-run-v*` tags. Once an OIDC publication succeeds, deprecate the `0.0.0` bootstrap version
and remove any temporary npm token: normal releases need no `NPM_TOKEN` and include provenance.

The automated job uses pnpm to install, test and pack, but must call `npm publish`: npm Trusted
Publishing only exchanges OIDC credentials for the npm CLI's `publish` and `stage publish` commands.
