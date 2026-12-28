# Configuration

Settings come from these layers, each overriding the previous one:

1. defaults and the **global configuration** (per user);
2. **`nook.toml`**, the project file you commit;
3. **`nook.local.toml`**, personal overrides you do not commit;
4. command-line options.

## Project file: `nook.toml`

Generate a documented template in the current directory:

```sh
nook init                                          # nook.toml with every setting documented
nook init --name api --app-port 5173 -- pnpm run dev
nook init --workspace                              # multi-app workspace
nook init --print                                  # print instead of writing
```

Values given on the command line become active settings; the others stay as documented comments.
Existing files are protected unless `--force` is passed.

A single-application `nook.toml`:

```toml
format_version = 1
name = "api.neotamia"
command = ["bun", "run", "dev"]
tls = true
lan = false
app_port = 5173
strict_port = false
readiness_warn_after_seconds = 30
run_bind_address = "127.0.0.1"
# framework = "vite"
# tailscale = true
# funnel = true
```

`command` is required unless a command is given after `--`. Each file is validated separately, must
declare its `format_version` and rejects unknown fields.

Several applications in one repository use `format_version = 2` with `[[apps]]`. See
[workspaces](workspaces.md).

Exposure settings are documented with each feature: [LAN](exposure/lan.md),
[Tailscale](exposure/tailscale.md), [Cloudflare](exposure/cloudflare.md),
[ngrok](exposure/ngrok.md) and [Git worktrees](workspaces.md#git-worktrees).

## Personal overrides: `nook.local.toml`

Each developer can add a `nook.local.toml` next to `nook.toml`. Its fields override the shared ones:

```toml
format_version = 1
name = "api-neotamia"
lan = true
app_port = 5180
strict_port = true
```

```sh
nook init --local
nook init --local --lan
nook init --local --run-bind-address 0.0.0.0
```

The local file also works on its own, without `nook.toml`. It is workstation-specific, so ignore it
in Git; Nook does not touch `.gitignore`:

```gitignore
/nook.local.toml
```

## Explicit project file

`--config path/custom.toml` loads only that file. If a `nook.local.toml` sits next to it, Nook reports
that it is ignored. Pass `--local` to apply it:

```sh
nook run --config path/custom.toml --local
```

`--local` requires `--config` and fails if the neighboring file is absent.

## Global configuration

| Platform | Path |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/nook/config.toml`, or `~/.config/nook/config.toml` |
| Windows | `%APPDATA%\Nook\config.toml` |

```sh
nook config init                                         # create with safe defaults
nook config init --caddy-socket /run/caddy/admin.socket  # Linux only
nook config show                                         # effective values, defaults included
nook config path                                         # raw path, e.g. bat "$(nook config path)"
nook config migrate                                      # add newly introduced settings
nook config set caddy-admin unix:///run/caddy/admin.socket
nook config set output-lan-ips all
nook config set output-show local,lan,public,tailscale
```

`config init` refuses to overwrite an existing file without `--force`.

```toml
format_version = 1
caddy_admin = "http://127.0.0.1:2019"
run_bind_address = "127.0.0.1"
caddy_loopback_host = "127.0.0.1"
caddy_client_ip_ranges = ["127.0.0.0/8", "::1"]

# Set only when server discovery is ambiguous.
# https_server = "https"
# http_server = "http"

[output]
show = ["local", "lan", "public", "tailscale"]
lan_ips = "auto"
color = "auto"
```

| Key (`config set` name) | Meaning |
| --- | --- |
| `caddy_admin` (`caddy-admin`) | Admin API address: `http://...`, `unix//path` or `unix:///path`. |
| `https_server` (`https-server`) | Caddy server for HTTPS routes. `auto` removes the override. |
| `http_server` (`http-server`) | Caddy server for HTTP routes. `auto` removes the override. |
| `run_bind_address` (`run-bind-address`) | Interface used to reserve ports, probe readiness and inject `HOST`. Projects can override it. |
| `caddy_loopback_host` (`caddy-loopback-host`) | Address Caddy uses to reach local upstreams. |
| `caddy_client_ip_ranges` (`caddy-client-ip-ranges`) | `remote_ip` matcher added to every Nook route. Comma-separated with `config set`. |
| `output.show` (`output-show`) | URL categories printed by single-app runs: `local`, `lan`, `public`, `tailscale`. Comma-separated with `config set`. Active public tunnel and Funnel exposures are always announced; excluding their category hides the URL behind an explicit `--verbose` message. |
| `output.lan_ips` (`output-lan-ips`) | `auto` hides common virtual interfaces unless one is explicitly bound, `all` prints every address, `hidden` prints none. |
| `output.color` (`output-color`) | `auto` uses color only on a terminal and honors `NO_COLOR`; `always` and `never` force the choice. |

All available URL categories are shown by default. For single-app runs, `--verbose` shows every category
and LAN address for one run, regardless of these settings. These are personal global preferences, not
project settings.

`config init` and `config set` write the current defaults automatically. Older files remain valid, but
single-app `nook run` and `config show` warn when `[output]` settings are missing. Run `nook config migrate` to
insert only the missing keys. Migration preserves comments, unrelated settings, file permissions and
existing line endings outside edited regions. Inserted lines use CRLF if the file contains CRLF, and LF
otherwise; reordered regions are normalized to that style. Migration is idempotent. If the global file is
a symlink, migration refuses to replace it; add
the missing `[output]` keys manually in the symlink target instead.

`config init`, `config set` and `config migrate` serialize their read-modify-write cycles with a
local lock. External editors should still avoid writing the file while a configuration command is
running.

The defaults keep native loopback behavior. Change `caddy_loopback_host` and
`caddy_client_ip_ranges` only when Caddy runs elsewhere, for example
[in Docker](caddy-docker.md).

`--caddy-socket <path>` overrides `caddy_admin` for one command; it can appear before or after the
subcommand.

## Environment variables

| Variable | Effect |
| --- | --- |
| `NOOK_DISABLE_UPDATE_CHECK=1` | Disable the update notice. |
| `NOOK_TAILSCALE` | Path to the `tailscale` executable. |
| `NO_COLOR` | Disable automatic colors in run announcements. |
