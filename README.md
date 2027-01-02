<!-- Improved compatibility of back to top link: See: https://github.com/othneildrew/Best-README-Template/pull/73 -->
<a name="readme-top"></a>

<!-- PROJECT LOGO -->
<br />
<div align="center">
  <a href="https://github.com/NeoTamia/NTNook">
    <img src="https://avatars.githubusercontent.com/u/210235009?s=200&v=4" alt="Logo" width="80" height="80">
  </a>

<h3 align="center">Nook</h3>

  <p align="center">
    Stable <code>*.localhost</code> HTTPS domains for your local apps, through the Caddy you already run. <br />
    <br />
    <a href="docs/README.md"><strong>Explore the docs »</strong></a>
    <br />
    <br />
    <a href="https://github.com/NeoTamia/NTNook/issues">Report Bug</a>
    ·
    <a href="https://github.com/NeoTamia/NTNook/issues">Request Feature</a>
  </p>

[![crates.io][crates-shield]][crates-url]
[![License][license-shield]][license-url]

</div>

<!-- TABLE OF CONTENTS -->
<details>
  <summary>Table of Contents</summary>
  <ol>
    <li>
      <a href="#about-the-project">About The Project</a>
      <ul>
        <li><a href="#features">Features</a></li>
        <li><a href="#uses">Uses</a></li>
      </ul>
    </li>
    <li>
      <a href="#getting-started">Getting Started</a>
      <ul>
        <li><a href="#prerequisites">Prerequisites</a></li>
        <li><a href="#installation">Installation</a></li>
        <li><a href="#prepare-caddy">Prepare Caddy</a></li>
      </ul>
    </li>
    <li>
      <a href="#usage">Usage</a>
      <ul>
        <li><a href="#running">Running</a></li>
        <li><a href="#project-configuration">Project configuration</a></li>
        <li><a href="#aliases">Aliases</a></li>
        <li><a href="#everyday-commands">Everyday commands</a></li>
      </ul>
    </li>
    <li><a href="#documentation">Documentation</a></li>
    <li><a href="#build">Build</a></li>
    <li><a href="#contributing">Contributing</a></li>
    <li><a href="#license">License</a></li>
    <li><a href="#authors">Authors</a></li>
  </ol>
</details>

<!-- ABOUT THE PROJECT -->

## About The Project

Nook is a Linux and Windows CLI that runs your development servers behind stable domains such as
`https://api.localhost`. It picks a free port, starts your command, and adds a route to an existing
Caddy instance through its Admin API. The route is removed when the command stops.

No daemon, no hosts file, no `sudo`: Caddy is the only long-running process, and names under
`.localhost` already resolve to your machine.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

### Features

- **Local HTTPS domains** for any command, with Caddy's local CA.
- **Framework alignment** for Vite, Nuxt and Astro: host, port and allowed hosts are set for you.
- **Persistent aliases** to ports or URLs that Nook does not start.
- **Monorepo workspaces** with several apps, existing runners (Turborepo, Nx, pnpm, ...) and isolated
  Git worktrees.
- **Exposure** on the LAN (`.local` with mDNS), to your tailnet or the internet (Tailscale Serve and
  Funnel), or through Cloudflare (Quick Tunnels or your own domain) and ngrok.
- **Docker Compose** services published by label.
- **Diagnostics** with `nook doctor`, and a local **MCP server** plus a skill for coding agents.

Nook does not install or start Caddy, install certificates, edit the hosts file or orchestrate
Docker. macOS is not supported natively.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

### Uses

- [![rust][rust]][rust-url]
- [![caddy][caddy]][caddy-url]
- [![tokio][tokio]][tokio-url]
- [![git][git]][git-url]

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- GETTING STARTED -->

## Getting Started

### Prerequisites

- Linux x86-64 or Windows x86-64.
- [Caddy 2.11.x][caddy-url], running natively or in Docker, with its Admin API reachable.

### Installation

Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf \
  https://github.com/NeoTamia/NTNook/releases/latest/download/nook-installer.sh | sh
```

Windows (PowerShell, no elevation):

```powershell
irm https://github.com/NeoTamia/NTNook/releases/latest/download/nook-installer.ps1 | iex
```

With Cargo, on either platform:

```sh
cargo install ntnook --locked
```

The installers also set up shell completion. Update later with `nook update`. See the
[installation guide](docs/installation.md) for options and Cargo updates.

### Prepare Caddy

Nook needs exactly one Caddy server listening on `:443`. Add this site to your Caddyfile and reload
Caddy:

```caddyfile
https://localhost {
	tls internal
	respond 404
}
```

Then trust Caddy's local CA and check the setup:

```sh
caddy trust --address 127.0.0.1:2019
nook status
```

`nook status` should report `trusted` for `local_ca`. For a Unix socket on Linux, Windows services or
Caddy in Docker, see [Caddy setup](docs/caddy-setup.md) and [Caddy in Docker](docs/caddy-docker.md).

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- USAGE -->

## Usage

### Running

Put `nook run` in front of your development command:

```sh
nook run --name api -- bun run dev
```

```text
nook: api.localhost (port 5173)
  local      https://api.localhost
```

Your app is now at `https://api.localhost`. It receives `PORT`, `HOST` and `NOOK_URL`, and Vite, Nuxt
and Astro are configured automatically:

```sh
nook run -- vite
nook run --name docs --app-port 5173 --strict-port -- npm run dev
nook run --lan -- vite              # also http://<name>.local on your network
nook run --tailscale -- vite        # also on your tailnet
```

See [running applications](docs/running-apps.md) for every option.

### Project configuration

Save the name and command in a `nook.toml`, then just run `nook run`:

```sh
nook init --name api -- pnpm run dev
nook run
```

```toml
format_version = 1
name = "api"
command = ["pnpm", "run", "dev"]
```

Personal overrides go in an untracked `nook.local.toml`. Several apps in one repository use a
[workspace](docs/workspaces.md). See [configuration](docs/configuration.md).

### Aliases

Route a domain to a service Nook does not start:

```sh
nook alias set db-admin 8080
nook alias set docs https://service.internal:8443 --preserve-host
nook alias remove db-admin
```

See [persistent aliases](docs/aliases.md).

### Everyday commands

```sh
nook list           # runs and aliases
nook stop api       # stop a run
nook status         # reconcile and check Caddy, routes and CA trust
nook doctor         # inspect without changing anything
nook prune          # clean up after crashes
nook autostart enable  # restore routes at login (and after Caddy restarts, with a Unix socket)
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- DOCUMENTATION -->

## Documentation

| Topic | Guide |
| --- | --- |
| Setup | [Installation](docs/installation.md) · [Caddy setup](docs/caddy-setup.md) · [Caddy in Docker](docs/caddy-docker.md) · [Autostart](docs/autostart.md) |
| Usage | [Running applications](docs/running-apps.md) · [Configuration](docs/configuration.md) · [Aliases](docs/aliases.md) · [Workspaces and worktrees](docs/workspaces.md) · [Docker Compose](docs/compose.md) |
| Exposure | [LAN](docs/exposure/lan.md) · [Tailscale](docs/exposure/tailscale.md) · [Cloudflare](docs/exposure/cloudflare.md) · [ngrok](docs/exposure/ngrok.md) |
| Troubleshooting | [Diagnostics and common errors](docs/diagnostics.md) |
| Agents | [Coding agents](docs/agents.md) · [MCP server](docs/mcp.md) · [`@neotamia/nook-run`](packages/nook-run/README.md) |

The full index is in [docs/README.md](docs/README.md). Release history is in the
[changelog](CHANGELOG.md).

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- BUILD -->

## Build

Build the binary with the toolchain pinned in `rust-toolchain.toml`:

```sh
git clone git@github.com:NeoTamia/NTNook.git
cd NTNook
cargo build --release --locked
```

The binary is written to `target/release/nook` (`nook.exe` on Windows). Install it from the checkout
with `cargo install --path .`. Checks and test requirements are described in the
[contributing guide][contributing-url].

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- CONTRIBUTING -->

## Contributing

Contributions are what make the open source community such an amazing place to learn, inspire, and
create. Any contributions you make are **greatly appreciated**.

Read the [contributing guide][contributing-url] to learn how to contribute to the project.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

<!-- LICENSE -->

## License

Distributed under the GNU Lesser General Public License v3.0 only. See [LICENSE][license-url] for
more information.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Authors

<table>
    <tbody>
        <tr>
            <td align="center"><a href="https://github.com/alwyn974/"><img src="https://avatars.githubusercontent.com/u/47529956?v=4?s=100" width="100px;" alt="Alwyn974"/><br /><sub><b>Alwyn974</b></sub></a><br /></td>
        </tr>
    </tbody>
</table>

<!-- MARKDOWN LINKS & IMAGES -->
<!-- https://www.markdownguide.org/basic-syntax/#reference-style-links -->

[crates-shield]: https://img.shields.io/crates/v/ntnook.svg?style=for-the-badge
[crates-url]: https://crates.io/crates/ntnook
[license-shield]: https://img.shields.io/github/license/NeoTamia/NTNook.svg?style=for-the-badge
[license-url]: LICENSE
[contributing-url]: CONTRIBUTING.md

[rust]: https://img.shields.io/badge/rust-%23000000.svg?style=for-the-badge&logo=rust&logoColor=white
[rust-url]: https://www.rust-lang.org/
[caddy]: https://img.shields.io/badge/caddy-%231F88C0.svg?style=for-the-badge&logo=caddy&logoColor=white
[caddy-url]: https://caddyserver.com/
[tokio]: https://img.shields.io/badge/tokio-%23000000.svg?style=for-the-badge&logo=rust&logoColor=white
[tokio-url]: https://tokio.rs/
[git]: https://img.shields.io/badge/git-%23F05032.svg?style=for-the-badge&logo=git&logoColor=white
[git-url]: https://git-scm.com/
