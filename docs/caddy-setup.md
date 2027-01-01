# Caddy setup

Nook adds its routes to a Caddy instance you already run. It does not create listeners, start Caddy
or install its CA. Do this setup once per machine.

Requirements:

- Caddy `2.11.x`, running natively or in Docker ([Caddy in Docker](caddy-docker.md));
- its Admin API reachable by the user running Nook;
- exactly one Caddy server listening on `:443` for HTTPS routes, and exactly one on `:80` when you
  use `--no-tls` or `--lan`.

## Minimal Caddyfile

Add this site to your existing configuration so Caddy has an HTTPS server on `:443`:

```caddyfile
https://localhost {
	tls internal
	respond 404
}
```

If every command uses `--no-tls`, no HTTPS server is needed. Caddy must then provide exactly one HTTP
server on `:80`:

```caddyfile
http://:80 {
	respond 404
}
```

The `:80` server is also what [LAN access](exposure/lan.md) uses.

If discovery finds several compatible servers, set `https_server` or `http_server` in the
[global configuration](configuration.md#global-configuration).

## Windows: native Caddy (recommended)

Download the official `caddy.exe`, or install the community Chocolatey or Scoop package, and put it
on `%PATH%`. Caddy may run in a terminal or as a Windows service through `sc.exe` or WinSW; Nook does
not manage that lifecycle. Keep the Admin API on its loopback TCP default:

```caddyfile
{
	admin 127.0.0.1:2019
}

https://localhost {
	tls internal
	respond 404
}
```

Start Caddy, then check:

```powershell
caddy version
nook status
```

Unix sockets and `--caddy-socket` are not supported on Windows; use an HTTP(S) Admin API URL. Docker
Desktop is a supported secondary mode, described in [Caddy in Docker](caddy-docker.md).

## Linux: Unix Admin socket (optional)

With a system Caddy you can expose the Admin API on the standard Unix socket. Add this directive to
the existing global block of the Caddyfile:

```caddyfile
{
	admin "unix//run/caddy/admin.socket|0660"
}
```

The `|0660` suffix makes Caddy apply that mode every time it creates the socket. Do not replace it
with a systemd `ExecStartPost=chmod`: an Admin API change can recreate the socket with mode `0200`
after the startup hook and cut Nook off.

Give your user access through the `caddy` group, then log out completely and back in:

```sh
sudo usermod -aG caddy "$USER"
```

Check that the new session has the group and that the group can write to the socket:

```sh
id -nG                                          # must contain caddy
stat -c '%A %U:%G %n' /run/caddy/admin.socket   # e.g. srw-rw---- caddy:caddy
```

If `getent group caddy` lists your user but `id -nG` does not, the session has not loaded the new
membership yet.

Apply the configuration and point Nook at the socket:

```sh
sudo caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile
sudo systemctl restart caddy
nook config init --caddy-socket /run/caddy/admin.socket
nook status
```

Membership of the `caddy` group allows changing the whole Caddy configuration through the Admin API;
grant it only to trusted users. Do not run Nook with `sudo`: its configuration and state belong to
your user, and the applications it starts should keep your normal permissions.

For a one-off override without changing the configuration, pass the socket directly:

```sh
nook --caddy-socket /run/caddy/admin.socket status
```

## Trust the local CA

Caddy issues `*.localhost` certificates with its local CA. Install that CA from your user session so
the system and browsers trust it. Use the Admin API address reported by `nook status`:

```sh
caddy trust --address unix//run/caddy/admin.socket   # Unix socket
caddy trust --address 127.0.0.1:2019                 # TCP Admin API
nook status
```

`nook status` should report `trusted` for `local_ca`. Fully restart browsers that were already open.

On Windows, if `local_ca` is `not trusted`, run the exact `caddy trust --address ...` command printed
by Nook from a terminal with the required permissions. Nook checks the current user's `ROOT`
certificate store but never modifies it.

## Export the CA without Caddy on the host

When Caddy runs in a container, export its public certificate through the Admin API and install it
yourself:

```sh
nook ca export caddy-local-ca.pem
nook ca export caddy-local-ca.pem --force   # overwrite an existing file
```

Nook prints the SHA-256 fingerprint, refuses to overwrite by default and never installs the
certificate. With Caddy in Docker, the CA stays stable as long as the `/data` volume is kept.

## After a reboot

Caddy keeps Nook's routes in memory: a reboot, restart or reload drops them until a reconciling
command (`nook list`, `nook status`, `nook prune`) restores them. Run `nook autostart enable` once to
restore them at login. On Linux with a Unix Admin socket, it also restores them after Caddy restarts;
on Windows or with a TCP Admin API, run `nook prune` after restarting Caddy. See
[autostart](autostart.md).
