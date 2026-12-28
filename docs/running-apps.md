# Running applications

`nook run` reserves a port, installs a Caddy route for `<name>.localhost`, then starts your command
attached to the terminal. The route is removed when the command ends.

```sh
nook run --name api -- bun run dev
nook api run -- bun run dev                          # shortcut for the line above
nook run --name docs --app-port 5173 --strict-port -- npm run dev
nook run --name legacy --no-tls -- ./server
nook run                                              # name and command from nook.toml
```

Arguments after `--` are passed through as-is, without a shell. Nook prints the selected domain, available
URLs and application port on stderr, so the application's stdout stays clean:

```text
nook: api.localhost (port 5173)
  local      https://api.localhost
```

LAN, public tunnel and Tailscale URLs appear on their own labelled lines when enabled. The global
`[output]` configuration selects categories, LAN address detail and color; `--verbose` shows everything
for one single-app run. Active public tunnel and Funnel exposures are always announced; excluding their
category hides the URL behind an explicit `--verbose` message. See
[configuration](configuration.md#global-configuration).

The child keeps the terminal's stdin, stdout and stderr, and its exit code is preserved even when
Caddy cleanup has to be retried later.

## Name

The name selects the domain; `.localhost` is appended automatically. It comes from, in order:
`--name`, the project file, the Git root directory name, then the current directory name.

## Options

| Option | Effect |
| --- | --- |
| `--name <name>` | Route name. |
| `--app-port <port>` | Preferred application port; falls back to a free one if occupied. |
| `--strict-port` | Fail instead of falling back. Requires `--app-port`. |
| `--run-bind-address <ip>` | Application bind address (IPv4 or IPv6), also injected as `HOST`. |
| `--no-tls` | Use the HTTP frontend on `:80` instead of HTTPS. |
| `--force` | Take over a hostname already owned by Nook without stopping the old process. |
| `--verbose` | For single-app runs, show every URL category and LAN interface address. |
| `--config <path>` | Use this project file instead of `nook.toml`. |
| `--local` | With `--config`, also apply the `nook.local.toml` next to it. |
| `--readiness-warn-after <s>` | Delay before warning that the application is not ready. |
| `--framework <name>` | Force Vite, Nuxt or Astro alignment, or `none`. |
| `--no-framework` | Disable framework detection and flag injection. |
| `--lan` / `--no-lan` | Expose `http://<name>.local` on the LAN. See [LAN access](exposure/lan.md). |
| `--tailscale` / `--funnel` / `--no-tailscale` | Expose through Tailscale. See [Tailscale](exposure/tailscale.md). |
| `--tunnel <provider>` / `--no-tunnel` | Public URL through [Cloudflare](exposure/cloudflare.md) or [ngrok](exposure/ngrok.md). |
| `--ngrok-url <url>` | Reserved ngrok domain. |
| `--cloudflare-domain <zone>` | Stable Cloudflare URL on this zone. |
| `--overwrite-dns` | Replace an existing DNS record for the stable Cloudflare hostname. |
| `--only <app>` / `--runner` | Workspace options. See [workspaces](workspaces.md). |
| `--worktree[=<id>]` / `--no-worktree` | Isolate this Git worktree. See [Git worktrees](workspaces.md#git-worktrees). |

Options that are also project settings can be saved in `nook.toml`. See
[configuration](configuration.md).

## Environment

Every child receives:

| Variable | Value |
| --- | --- |
| `PORT` | Reserved application port. |
| `HOST` | Bind address (`run_bind_address`, `127.0.0.1` by default). |
| `NOOK_URL` | Local URL, e.g. `https://api.localhost`. |
| `NOOK_LAN_URL` | `.local` URL, with `--lan`. |
| `NOOK_TAILSCALE_URL` | Tailnet URL, with `--tailscale` or `--funnel`. |
| `NOOK_TUNNEL_URL` | Public tunnel URL, with `--tunnel`. |

Nook also replaces `{port}` literally in each argument. Applications that are not a recognized
framework must listen on `HOST` and `PORT`.

## Framework alignment

When the child argv is Vite, Nuxt or Astro, Nook appends that CLI's host and port flags, so
`nook run -- vite` is enough. Detection also sees through `bunx`, `npx`, `pnpx`, `npm exec`,
`pnpm dlx` and `bun x`. It does not read `package.json`.

`<bind>` below is the bind address, `<port>` the reserved port and `<hostname>` the Nook domain. An
existing `--host` or `--port` on that CLI is overwritten.

| Framework | Matching argv | Flags appended | Extra environment |
| --- | --- | --- | --- |
| Vite | `vite` (also `vite@latest`) | `--host <bind>`, `--port <port>`, `--strictPort` with `--strict-port` | `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS=<hostname>` if unset |
| Nuxt | `nuxt` or `nuxi` with `dev`, `start`, `preview` or `serve` | `--host <bind>`, `--port <port>` | `NUXT_HOST`, `NUXT_PORT`, `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS` if unset |
| Astro | `astro` with `dev`, `start`, `preview` or `serve` | `--host <bind>`, `--port <port>`, `--allowed-hosts <hostname>` | `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS` if unset |
| Anything else | `bun run`, `bun --watch src/server.ts`, ... | none | none |

Builds such as `vite build`, `nuxt build` and `astro build` keep their argv unchanged.

`--framework <vite|nuxt|astro|none>` forces a choice and `--no-framework` disables detection; the two
cannot be combined. `framework = "none"` in `nook.toml` is the same opt-out. A forced framework always
adds its environment variables, but appends flags only when the argv contains that framework's
executable.

A `bun run` script without the [`nook-run` wrapper](#javascript-package-scripts), or a Bun/Elysia
server, only gets the base environment. Read it in the listener:

```ts
import { Elysia } from "elysia";

new Elysia()
  .get("/", () => "Hello")
  .listen({
    port: Number(process.env.PORT ?? 3000),
    hostname: process.env.HOST ?? "127.0.0.1",
  });
```

Plain `Bun.serve` takes the same `port` and `hostname` options.

## JavaScript package scripts

[`@neotamia/nook-run`](../packages/nook-run/README.md) gives a package-manager-independent `dev`
script that still works when Nook is not installed:

```sh
pnpm add --save-dev @neotamia/nook-run
```

```json
{
  "scripts": {
    "dev": "nook-run --name web -- vite"
  }
}
```

The wrapper passes its arguments to `nook run`, inherits the terminal and environment, forwards
interruption signals and preserves Nook's exit code. It needs Node.js 22 or newer, has no
dependencies or install hooks and never downloads Nook or Caddy.

If `nook` is missing from `PATH`, it warns and runs the command after `--` directly, without a domain
or HTTPS. Inside a workspace session it refuses that fallback, and an error from an installed Nook
never triggers it.

### Fallback without the wrapper

To keep a plain `dev` script usable for developers without Nook, test for the binary directly. With
pnpm:

```json
{
  "scripts": {
    "dev": "if command -v nook >/dev/null 2>&1; then exec nook run; else printf '%s\\n' 'warning: Nook is not installed; starting without the local domain proxy' >&2; exec pnpm run dev:app; fi",
    "dev:app": "vite"
  }
}
```

```toml
# nook.toml
format_version = 1
name = "app"
command = ["pnpm", "run", "dev:app"]
```

Replace `pnpm` with `npm`, `yarn` or `bun` as needed. The fallback runs only when the binary is
absent. This recipe uses a POSIX shell; on Windows, use `nook-run` or a Node script.

## Managing runs

```sh
nook list               # runs (starting/ready) and aliases
nook url                # URL registered for the current project
nook stop api           # graceful stop
nook stop api --force   # kill if still alive after two seconds
nook status             # reconcile, then report Caddy, routes and CA trust
nook prune              # clean up dead runs and orphaned routes
```

- `stop` signals the run's process group: SIGTERM on Unix, CTRL_BREAK on Windows.
- `prune` removes dead leases and orphaned routes, replays pending operations and restores missing
  routes.
- `list` and `status` reconcile first. Add `--read-only` (and `--json`) to only observe. See
  [diagnostics](diagnostics.md).

## Ownership

Nook never changes a Caddy route it does not own, even with `--force`. Each Nook route carries an
owner UUID, so an old process can never delete its replacement's route. If a previous run crashed,
the next Nook command (or `nook prune`) cleans up after it.
