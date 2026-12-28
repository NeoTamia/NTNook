# Tailscale Serve and Funnel

Nook can also publish a run or an alias to your tailnet with
[Tailscale Serve](https://tailscale.com/kb/1312/serve), or publicly on the internet with
[Tailscale Funnel](https://tailscale.com/docs/features/tailscale-funnel). The local `.localhost`
route is unchanged; Tailscale is an opt-in second entry point.

```sh
nook run --tailscale --name api -- bun run dev     # private, tailnet only
nook run --funnel --name demo -- bun run dev       # public, internet
nook alias set docs 5173 --tailscale
nook alias set webhook 3000 --funnel
nook tailscale status
```

```text
nook: api.localhost (port 5173)
  local      https://api.localhost
  tailscale  https://laptop.example.ts.net (tailnet only)
```

A Funnel run labels the same line `(public Funnel)` so the internet exposure remains explicit. If
`tailscale` is excluded from the global `output.show` categories, Nook still announces the active
Funnel exposure but hides its URL behind an explicit `--verbose` message.

## Requirements

- Tailscale 1.52 or newer, installed and connected;
- HTTPS certificates enabled for the tailnet;
- a user allowed to change Serve (on Linux, root or the Tailscale operator);
- for Funnel, the tailnet policy must already authorize this device. Nook checks it and never starts
  the activation flow.

Nook runs `tailscale` from `PATH` (`tailscale.exe` on Windows, falling back to
`%ProgramFiles%\Tailscale\tailscale.exe`). Set `NOOK_TAILSCALE` to use another executable.

Serve reaches the run through `127.0.0.1`, so `run_bind_address` must be `127.0.0.1` or `0.0.0.0`.
Other addresses, including `::1` and `::`, are refused.

Every prerequisite is checked before Nook changes anything or starts the child. A missing client, an
unreachable `tailscaled`, a disconnected device (with the login URL), a version without background
Serve, or disabled HTTPS certificates (with the admin page to enable them) exits with status `1`.

## Project configuration

```toml
tailscale = true   # expose every `nook run` privately
# funnel = true    # or publicly; takes precedence over tailscale
```

`nook.local.toml` overrides `nook.toml`, and the command line overrides both:

- `--tailscale` selects private Serve, even if the project sets `tailscale = false`;
- `--funnel` selects public Funnel;
- `--no-tailscale` keeps the run local, even if the project sets `tailscale` or `funnel`.

These flags cannot be combined. `funnel = false` in `nook.local.toml` disables a shared public default
while keeping Serve if `tailscale` is true. Aliases never read project files.

Serve is not supported for multi-app workspaces, and Funnel is unavailable in
[worktree mode](../workspaces.md#git-worktrees).

## Ports and URLs

Each private run or alias takes the root of one tailnet HTTPS port: `443`
(`https://<device>.<tailnet>.ts.net`), then `8443`, `8444` and so on. A name gets its previous port
back when it is still free. Allocation happens under the registry lock, so concurrent commands never
get the same port.

Funnel only uses `443`, `8443` and `10000`, as required by the
[Funnel CLI](https://tailscale.com/docs/reference/tailscale-cli/funnel). Serve and Funnel share the
pool, and Nook reports an error when all three public ports are taken.

Nook skips a port when:

- a Serve configuration it does not own uses it;
- a local server accepts connections on it through a tailnet address, for example a Caddy listening
  on `*:443`. From this machine, the tailnet URL would reach that server instead of Serve. Servers
  bound only to loopback do not count.

```text
warning: skipped Tailscale Serve port 443: a local server already accepts connections on 100.101.102.103:443 (for example a web server listening on *:443), so https://laptop.example.ts.net would reach it instead of Tailscale Serve from this machine
```

The child receives `NOOK_TAILSCALE_URL`; Nook removes an inherited value from every child started
without exposure. For detected Vite, Nuxt and Astro dev servers, Nook allows the exact tailnet
hostname. Explicit allowed-host settings and an inherited `__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS`
take precedence and must include it.

`alias set --tailscale` prints a second `<tailnet URL> -> <target>` line, and `nook list` shows both
URLs. Funnel entries are labelled `exposure=public` and get a `public` column.

```text
alias	persistent	docs.localhost	http://127.0.0.1:5173/	https://docs.localhost	https://laptop.example.ts.net:8443
```

## Lifecycle

- The registration is created after the local Caddy route and before the child starts.
- A run removes it when it ends. An alias keeps it until `nook alias remove`, or until it is replaced
  without `--tailscale` or `--funnel`.
- `alias set --tailscale` publishes under the same lock that records the alias. If Serve refuses, the
  previous alias and its URL stay in place. A forced replacement gets the next free port; the previous
  one is released once the replacement is recorded.
- After a crash, the next command (or `nook prune`) removes registrations whose run is gone:

  ```text
  restored=0 removed_dead=1 removed_orphans=0 completed_operations=0 tailscale_restored=0 tailscale_removed=1
  ```

- While Tailscale is stopped, registrations are kept as pending. After `tailscale up` (or a manual
  Serve reset), the next command restores them on the same port.
- Registrations are bound to the device's MagicDNS name. After an account switch or a rename, Nook
  defers cleanup, refuses new exposure and `nook tailscale status` fails until the original identity
  is back. Remove exposures before switching if you want to publish under the new identity.

## Safeguards

- Serve proxies directly to the loopback application, so `Tailscale-User-*` identity headers reach
  it unchanged. Aliases to any other upstream are refused. Funnel visitors are public and get no
  identity headers; add your own authentication if needed.
- A private registration is never made public silently. If Funnel is enabled later on its port, the
  next reconciliation withdraws Nook's handler and does not restore it. Foreground sessions belong to
  their caller: Nook warns, keeps tracking the registration and `nook tailscale status` fails with a
  `public` state until that session stops.
- Nook only runs `tailscale version`, `status --json`, `serve status --json`,
  `{serve,funnel} --bg --https=<port> <target>` and `serve --https=<port> --set-path=/ off`. It never
  runs `serve reset`, `up`, `login`, `set` or `cert`, never changes ACLs or tailnet settings and never
  elevates. The tailnet policy remains the only authorization source.
- Only the root handler is removed, and only while it still points to the upstream Nook recorded.
  Other paths on the same port are preserved. A registration replaced by someone else is reported as
  `foreign` and left alone.

## Status

`nook tailscale status` checks the client, `tailscaled`, the login, HTTPS and the device name, then
lists each Nook registration:

| State | Meaning |
| --- | --- |
| `active` | Private Serve registration in place. |
| `active-public` | Requested Funnel registration in place. |
| `missing` | Registration expected but absent. |
| `pending` | Waiting for Tailscale to be reachable. |
| `foreign` | Replaced or changed by someone else. |
| `public` | Unexpectedly public and could not be withdrawn; the command fails. |

It reconciles Tailscale registrations first, does not need Caddy, and exits with status `1` when Serve
cannot be used.
