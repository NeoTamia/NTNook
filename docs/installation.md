# Installation

Nook is a single binary for Linux x86-64 and Windows x86-64. It needs a running Caddy `2.11.x`
reachable through its Admin API. See [Caddy setup](caddy-setup.md) once Nook is installed.

Nook never starts or installs Caddy, never elevates privileges, never edits the hosts file and never
installs a CA. Browsers and operating systems already resolve names under `.localhost` to loopback.

## Linux

```sh
curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/NeoTamia/NTNook/releases/latest/download/nook-installer.sh | sh
nook --help
```

The script installs the static binary into `$XDG_BIN_HOME`, or `~/.local/bin` by default, without
`sudo`. It also installs Bash and Zsh completions under `${XDG_DATA_HOME:-~/.local/share}` and adds
idempotent source blocks to `~/.bashrc` and `~/.zshrc`.

## Windows

Run the PowerShell installer without elevation:

```powershell
irm https://github.com/NeoTamia/NTNook/releases/latest/download/nook-installer.ps1 | iex
nook --help
```

The installer verifies the release checksum, installs `nook.exe` under
`%LOCALAPPDATA%\Programs\Nook\bin`, adds that directory to the user `PATH` and configures
PowerShell completion. Open a new terminal after the first installation so it picks up the updated
`PATH`.

If a running Nook process delays the replacement during a reinstall, the installer reports the
operation as scheduled. A failed deferred replacement is persisted and shown by the next Nook or
installer invocation.

## Installer options

Both installers accept the same environment variables:

| Variable | Effect |
| --- | --- |
| `NOOK_INSTALL_DIR` | Install into another directory. |
| `NOOK_VERSION` | Install a specific version instead of the latest release. |

## Cargo

Rust users on either platform can build the published crate:

```sh
cargo install ntnook --locked
```

The crate is named `ntnook` because `nook` is already taken on crates.io; the installed command is
still `nook`. To build from a checkout instead:

```sh
cargo install --path .
```

## Updating

```sh
nook update           # install the latest release
nook update --check   # only report whether a newer version exists
nook update --force   # reinstall the latest release even if already current
```

`nook update` downloads the latest GitHub release, verifies its SHA-256 checksum and replaces a
binary installed by the installation script. On Windows, the verified replacement is scheduled after
the current process exits; a failure is reported by the next invocation.

A binary installed with Cargo must be updated with Cargo:

```sh
cargo install ntnook --locked --force
```

Nook prints a notice on stderr when an update is available. Set `NOOK_DISABLE_UPDATE_CHECK=1` to
disable that check.

## After an update

`nook refresh` rewrites the completion scripts written by the release installers, and reports the
[agent skill](agents.md) copies in `~/.agents/skills/nook`, `~/.claude/skills/nook` and
`~/.config/opencode/skills/nook` which differ from this version. It does not modify them: run
`nook refresh --skill` to do so. The previous content of a changed file is kept as `<file>.bak`.

`nook update` runs `nook refresh` with the new binary. On Windows, or after `cargo install`, run it
yourself to see the skill report. Nothing is ever installed for the first time, and symbolic links
and project copies are left alone.

## Shell completion

The release installers already set up completion. For Cargo or source installations, generate the
scripts yourself. They follow the commands and options of the installed version, so run `nook refresh`
or regenerate them after each update.

Current session only:

```sh
# Bash
source <(nook completions bash)

# Zsh
autoload -Uz compinit
compinit
source <(nook completions zsh)

# PowerShell
nook completions power-shell | Out-String | Invoke-Expression
```

Persistent Bash installation:

```sh
completion_dir="${XDG_DATA_HOME:-$HOME/.local/share}/bash-completion/completions"
mkdir -p "$completion_dir"
nook completions bash > "$completion_dir/nook"
```

Persistent Zsh installation, then add the directory to `fpath` in `.zshrc` before `compinit`:

```sh
completion_dir="${XDG_DATA_HOME:-$HOME/.local/share}/zsh/site-functions"
mkdir -p "$completion_dir"
nook completions zsh > "$completion_dir/_nook"
```

```zsh
fpath=("${XDG_DATA_HOME:-$HOME/.local/share}/zsh/site-functions" $fpath)
autoload -Uz compinit
compinit
```

Persistent PowerShell installation:

```powershell
$completion = Join-Path $env:LOCALAPPDATA "Nook\completions\nook.ps1"
New-Item -ItemType Directory -Force (Split-Path $completion) | Out-Null
nook completions power-shell | Set-Content -Encoding utf8 $completion
Add-Content $PROFILE.CurrentUserAllHosts ". '$completion'"
```

The scripts complete canonical forms such as `nook run --name api` and `nook alias set api 3000`,
existing run names after `nook stop`, alias names after `nook alias remove`, and the names accepted by
the `nook <name> run` and `nook alias <name>` shortcuts. Dynamic completion reads the local registry
without reconciling Caddy or changing state; an unavailable or busy registry produces no candidates.

## Files

| File | Linux | Windows |
| --- | --- | --- |
| Global configuration | `$XDG_CONFIG_HOME/nook/config.toml` (`~/.config/nook/config.toml`) | `%APPDATA%\Nook\config.toml` |
| State registry | `$XDG_STATE_HOME/nook/state.json` (`~/.local/state/nook/state.json`) | `%LOCALAPPDATA%\Nook\state.json` |

Writes to the registry are atomic and locked. Do not edit it while Nook is running.
