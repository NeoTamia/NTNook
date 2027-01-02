# Persistent aliases

An alias is a route to a service Nook does not start: a container, a server running elsewhere, a
port you already use. It stays in Nook's state until you remove it. Caddy forgets it when it
restarts from its Caddyfile; the next command that reconciles (`nook list`, `nook status`,
`nook prune`) restores it, or [`nook autostart`](autostart.md) does it for you.

```sh
nook alias set api 3000
nook alias set docs https://service.internal:8443 --preserve-host
nook alias set old 8080 --no-tls --force
nook alias list
nook alias remove api
```

Shortcuts: `nook alias api 3000` is `alias set`, and `nook alias --remove old` is `alias remove`.

## Targets

A target is one of:

- a port: `nook alias set api 3000`;
- an absolute `http://` or `https://` URL;
- the name of a running Nook run or existing alias: `web.feature`, `web.feature.localhost` or
  `https://web.feature.localhost`.

Credentials, queries, fragments and paths other than `/` are rejected.

A name is resolved once, when the alias is set, to that route's current upstream. With `--follow`,
the alias also moves to the run's new port each time a run of that name starts, and keeps its
Tailscale URL; between runs it returns `502`. This publishes a worktree run, which cannot use Funnel
itself:

```sh
nook alias set demo web.feature --funnel --follow
```

Runs joined through `nook-run` wrappers do not update followed aliases.

Upstream HTTPS certificates are always verified; there is no insecure mode. An unreachable upstream
does not remove the alias; Caddy returns `502` until it comes back.

## Options

| Option | Effect |
| --- | --- |
| `--no-tls` | Expose the alias over HTTP instead of HTTPS. |
| `--preserve-host` | Send the requested `.localhost` host to the upstream instead of the upstream's own. |
| `--force` | Replace an existing Nook-owned route. |
| `--follow` | Track a Nook run by name across restarts (name targets only). |
| `--tailscale` / `--funnel` | Also expose through [Tailscale](exposure/tailscale.md). |

`X-Forwarded-Host` always carries the `.localhost` hostname.

Aliases do not read project files: exposure must be requested on the command line. To publish an
alias through ngrok while a terminal stays open, use `nook tunnel alias`. See
[ngrok foreground aliases](exposure/ngrok.md#foreground-aliases).
