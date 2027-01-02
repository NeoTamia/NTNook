#![deny(unsafe_code)]

mod api;
mod autostart;
mod caddy;
mod cli;
mod compose;
mod compose_config;
mod config;
mod doctor;
mod doctor_io;
mod framework;
mod lan;
mod mcp;
mod ngrok;
mod operation;
mod platform;
mod process;
mod reconcile;
mod refresh;
mod state;
mod tailscale;
mod tunnel;
mod update;
mod workspace;
mod workspace_config;
mod workspace_session;
mod worktree;

use std::fmt;
use std::io;

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// Error returned by the Nook application boundary.
///
/// Concrete variants are added only when their corresponding operations are
/// implemented. Internal modules use this common type instead of exposing an
/// error API outside the binary crate.
#[derive(Debug)]
pub(crate) enum Error {
    Caddy(caddy::Error),
    Cli(clap::Error),
    Config(config::Error),
    State(state::Error),
    Alias(reconcile::AliasError),
    Run(process::RunError),
    Stop(process::StopError),
    Tailscale(tailscale::Error),
    Update(update::Error),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Caddy(error) => error.fmt(formatter),
            Self::Cli(error) => error.fmt(formatter),
            Self::Config(error) => error.fmt(formatter),
            Self::State(error) => error.fmt(formatter),
            Self::Alias(error) => error.fmt(formatter),
            Self::Run(error) => error.fmt(formatter),
            Self::Stop(error) => error.fmt(formatter),
            Self::Tailscale(error) => error.fmt(formatter),
            Self::Update(error) => error.fmt(formatter),
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Caddy(error) => Some(error),
            Self::Cli(error) => Some(error),
            Self::Config(error) => Some(error),
            Self::State(error) => Some(error),
            Self::Alias(error) => Some(error),
            Self::Run(error) => Some(error),
            Self::Stop(error) => Some(error),
            Self::Tailscale(error) => Some(error),
            Self::Update(error) => Some(error),
            Self::Io(error) => Some(error),
        }
    }
}

impl Error {
    fn exit_code(&self) -> i32 {
        match self {
            Self::Caddy(_) => 1,
            Self::Cli(error) => error.exit_code(),
            Self::Config(_) => 1,
            Self::State(_)
            | Self::Alias(_)
            | Self::Run(_)
            | Self::Stop(_)
            | Self::Tailscale(_)
            | Self::Update(_) => 1,
            Self::Io(_) => 1,
        }
    }
}

impl From<caddy::Error> for Error {
    fn from(error: caddy::Error) -> Self {
        Self::Caddy(error)
    }
}

impl From<clap::Error> for Error {
    fn from(error: clap::Error) -> Self {
        Self::Cli(error)
    }
}

impl From<config::Error> for Error {
    fn from(error: config::Error) -> Self {
        Self::Config(error)
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<state::Error> for Error {
    fn from(error: state::Error) -> Self {
        Self::State(error)
    }
}

impl From<reconcile::AliasError> for Error {
    fn from(error: reconcile::AliasError) -> Self {
        Self::Alias(error)
    }
}

impl From<process::RunError> for Error {
    fn from(error: process::RunError) -> Self {
        Self::Run(error)
    }
}

impl From<process::StopError> for Error {
    fn from(error: process::StopError) -> Self {
        Self::Stop(error)
    }
}

impl From<tailscale::Error> for Error {
    fn from(error: tailscale::Error) -> Self {
        Self::Tailscale(error)
    }
}

impl From<update::Error> for Error {
    fn from(error: update::Error) -> Self {
        Self::Update(error)
    }
}

fn main() {
    let code = match cli::run() {
        Ok(code) => code,
        Err(Error::Cli(error)) => {
            let code = error.exit_code();
            let _ = error.print();
            code
        }
        Err(error) => {
            eprintln!("error: {error}");
            error.exit_code()
        }
    };
    // std::process::exit preserves the full 32-bit native status on Windows;
    // Unix consumers continue to observe the platform's low eight bits.
    std::process::exit(code)
}
