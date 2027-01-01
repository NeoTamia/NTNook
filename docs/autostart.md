# Restoring routes after a reboot

Nook adds its routes to Caddy through the Admin API, and Caddy keeps those changes in memory. When
Caddy starts again from its Caddyfile (after a reboot, `systemctl restart caddy` or
`systemctl reload caddy`), every Nook route is gone: aliases, Compose endpoints and runs answer with
an error until a Nook command reconciles them.

Nook's state still holds every route. A command that reconciles (`nook list`, `nook status`,
`nook prune`) puts back the routes of aliases, Compose endpoints and runs that are still alive. A
reboot also stops the processes of `nook run`: reconciliation removes those runs, so start them
again. `nook autostart` runs that reconciliation for you:

```sh
nook autostart enable    # install the login hook and restore now
nook autostart status    # show what is installed
nook autostart disable   # remove it
```

`nook autostart enable --print` shows what would be installed without changing anything. Run
`enable` again after moving the `nook` binary or changing `caddy_admin`.

Nothing stays resident. The hook starts `nook autostart run`, which reconciles, then retries every
5 seconds for up to 5 minutes (`--wait <SECONDS>` changes it) while something is left to do:

- Caddy does not answer, or a route is still missing from it;
- a recovery operation is pending, or writing a Compose route to Caddy failed;
- Docker does not answer yet, or a Compose container is not ready yet.

It exits as soon as nothing is left. If the wait ends first, it fails, except when it was only
waiting on Docker or a container: it then reports those Compose endpoints and exits successfully, and
their routes come back with the next reconciling command once they are ready. A stopped container
does not keep it waiting at all. When the Docker engine that answers is not the one a Compose
project was started on, and that project had a route served and not stopped, it fails once nothing
else is left to wait for: Nook keeps that project's routes for the original engine. If that engine is gone for good, `nook compose down --forget` in the
project releases them.

## Linux

`enable` writes systemd user units to `~/.config/systemd/user` (or `$XDG_CONFIG_HOME/systemd/user`)
and enables them:

| Unit | Role |
| --- | --- |
| `nook-autostart.service` | Runs `nook autostart run` when your user session starts. |
| `nook-autostart.path` | With a Unix Admin socket only: runs the service again when the socket changes. Caddy updates it when it starts and on every config change, so the service also runs after Nook's own route changes (`nook run`, `stop`, `alias set`, `compose up`). A change made while the service runs does not start it again. |

With a TCP Admin API, only the login hook is installed: run `nook prune` after restarting Caddy.

Logs are in the journal:

```sh
journalctl --user -u nook-autostart.service
```

The user manager starts at login. To restore routes at boot without logging in, enable lingering:

```sh
loginctl enable-linger "$USER"
```

The service inherits the user manager's environment, not your shell's. `enable` copies
`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `DOCKER_HOST` and `DOCKER_CONTEXT` when they are set. If
`docker` is not on the manager's `PATH` (check with `systemctl --user show-environment`), add it
through `~/.config/environment.d/`.

Without systemd, call `nook autostart run` from your session startup instead.

## Windows

`enable` adds a `Nook` value to `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; no elevation is
needed. Like on Linux, `enable` also restores routes now, in the background. At login, a console
window flashes while Nook detaches, and the output of the last run goes to `autostart.log` next to
the state file (`%LOCALAPPDATA%\Nook\autostart.log`, or `%XDG_STATE_HOME%\nook\autostart.log` when
`XDG_STATE_HOME` is set).

Windows has no equivalent of the socket watcher: run `nook prune` after restarting Caddy.

## Without the hook

Caddy can also reload its last configuration itself with `caddy run --resume`. It then ignores the
Caddyfile for as long as the autosave exists, and routes to Compose containers whose published port
changed stay stale, so the hook is the recommended way.
