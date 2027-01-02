# Docker Compose stacks

`nook compose` drives the installed `docker compose` CLI and publishes only HTTP
endpoints declared by labels. It does not modify Compose files, inject
environment variables or publish extra ports.

```yaml
services:
  web:
    build: .
    ports:
      - target: 3000
        host_ip: "127.0.0.1"
        protocol: tcp
    labels:
      re.neotamia.nook.route.web.port: "3000"
      re.neotamia.nook.route.web.name: "web"
```

```sh
nook compose up -d
nook list
nook compose logs --follow web
nook compose down
```

The application must listen on the container interface, usually `0.0.0.0`. The
routed port must already be published under `ports`. Global options (`-f`, `-p`,
`--env-file`, `--profile`, `--worktree`) go before the action. `down` removes
only owned containers and routes, and keeps volumes and images. When Nook refuses
because the Docker engine changed and the original engine is gone, `down --forget`
releases Nook's routes and registration without touching Docker. `config` output
may contain secrets. Check `nook compose --help`, and read the
[Compose contract](https://github.com/NeoTamia/NTNook/blob/dev/docs/compose.md)
for label fields and limits.
