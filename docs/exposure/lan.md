# LAN access

`--lan` makes an application reachable from other devices on the same network as
`http://<name>.local`, announced through mDNS:

```sh
nook run --name api --lan -- node server.js
nook run --name web --lan -- vite
```

```text
nook: web.localhost (port 5173)
  local      https://web.localhost
  lan        http://web.local
```

The application keeps its dynamic port and its bind address (`127.0.0.1` by default). Caddy forwards
`http://web.local` on port 80 to it, so there is no port to type. The local `https://web.localhost`
URL keeps working.

A multi-label name gets two LAN names: `api.shop` is announced and routed as `http://api-shop.local`
(the `lan` line and `NOOK_LAN_URL`) and `http://api.shop.local` (the `lan alt` line). Windows only
resolves single-label `.local` names through mDNS, so use the dashed name there.

## Requirements

Caddy needs an explicit HTTP server on port 80, listening on all interfaces or on a LAN IPv4 address:

```caddyfile
http://:80 {
	respond 404
}
```

Other devices need mDNS support, multicast discovery (UDP 5353) and access to Caddy's port 80.

Nook adds and removes the `.local` route itself. It keeps the client restrictions of `.localhost`
routes and never changes Caddy's listeners, the Admin API or firewall rules. The LAN route accepts
IPv4 clients on the HTTP listener; your firewall decides which networks can reach it. LAN access uses
HTTP, so other devices need no certificate.

## Direct access by IP and port

To also reach the application directly, bind it on all interfaces:

```sh
nook run --name web --lan --run-bind-address 0.0.0.0 -- vite
```

Nook then also prints URLs such as `http://192.168.1.20:5173`. Add `--app-port 5173 --strict-port` to
fix that port. With the default loopback bind, other devices only go through Caddy. By default, common
virtual interfaces are hidden; for single-app runs, use `--verbose` or set `output.lan_ips = "all"`
globally to print every address, or `"hidden"` to omit direct IP URLs.

## Configuration

```toml
format_version = 1
lan = true
# Optional: also expose the application port directly on all IPv4 interfaces.
# run_bind_address = "0.0.0.0"
```

LAN mode is off by default. A local `lan = false` overrides a shared `lan = true`, and `--lan` /
`--no-lan` override both files. `--no-lan` only removes the `.local` exposure; it does not change an
explicitly configured bind address.

## Environment

`HOST` and `PORT` hold the effective bind address and port, and `NOOK_LAN_URL` holds the `.local` URL.
Recognized framework CLIs receive the host and port flags automatically; other applications must
read these variables. For Vite-based servers, Nook also adds the `.local` hostname to
`__VITE_ADDITIONAL_SERVER_ALLOWED_HOSTS`.

## Troubleshooting

- The announcement and the route are withdrawn when the run ends.
- If mDNS reports a name conflict, restart with another `--name` so that Caddy and mDNS use the same
  hostname.
- If multicast discovery is blocked, use direct IP access with a bind address reachable from the LAN.

LAN access can be combined with [Tailscale](tailscale.md) and [tunnels](cloudflare.md). For
per-worktree LAN names, see [Git worktrees](../workspaces.md#lan-and-tunnels-to-caddy).
