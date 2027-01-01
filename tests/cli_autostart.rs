//! `nook autostart enable --print` shows the login hook without installing it.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use uuid::Uuid;

fn nook(home: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nook"))
        .args(arguments)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home.join("appdata"))
        .env("LOCALAPPDATA", home.join("localappdata"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("NOOK_DISABLE_UPDATE_CHECK", "1")
        .output()
        .unwrap()
}

fn stdout(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[cfg(unix)]
fn enable_print_watches_the_admin_socket_only_when_there_is_one() {
    let home = std::env::temp_dir().join(format!("nook-autostart-{}", Uuid::new_v4()));
    let config = home.join("config/nook/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();

    fs::write(
        &config,
        "format_version = 1\ncaddy_admin = \"unix:///run/caddy/admin.socket\"\n",
    )
    .unwrap();
    let socket = stdout(nook(&home, &["autostart", "enable", "--print"]));
    let units = home.join("config/systemd/user");
    assert!(
        socket.contains(&format!(
            "# {}",
            units.join("nook-autostart.service").display()
        )),
        "{socket}"
    );
    assert!(socket.contains("Type=exec\n"), "{socket}");
    assert!(
        socket.contains(&format!(
            "Environment=\"XDG_STATE_HOME={}\"\n",
            home.join("state").display()
        )),
        "{socket}"
    );
    assert!(
        socket.contains(&format!(
            "ExecStart=\"{}\" \"autostart\" \"run\"\n",
            env!("CARGO_BIN_EXE_nook")
        )),
        "{socket}"
    );
    assert!(
        socket.contains("PathChanged=/run/caddy/admin.socket\n"),
        "{socket}"
    );

    let overridden = stdout(nook(
        &home,
        &[
            "--caddy-socket",
            "/tmp/caddy.sock",
            "autostart",
            "enable",
            "--print",
        ],
    ));
    assert!(
        overridden.contains("\"--caddy-socket\" \"/tmp/caddy.sock\" \"autostart\" \"run\""),
        "{overridden}"
    );
    assert!(
        overridden.contains("PathChanged=/tmp/caddy.sock\n"),
        "{overridden}"
    );

    fs::write(
        &config,
        "format_version = 1\ncaddy_admin = \"http://127.0.0.1:2019\"\n",
    )
    .unwrap();
    let tcp = stdout(nook(&home, &["autostart", "enable", "--print"]));
    assert!(tcp.contains("nook-autostart.service"), "{tcp}");
    assert!(!tcp.contains("nook-autostart.path"), "{tcp}");

    // An Admin address the hook could never use is rejected before any unit is written.
    let relative = nook(
        &home,
        &["--caddy-socket", "relative.sock", "autostart", "enable"],
    );
    assert!(!relative.status.success(), "{relative:?}");
    assert!(
        String::from_utf8_lossy(&relative.stderr).contains("must be absolute"),
        "{relative:?}"
    );

    // --print never installs anything, and nothing is there to remove.
    assert!(!units.exists());
    assert_eq!(
        stdout(nook(&home, &["autostart", "disable"])),
        "autostart is not enabled\n"
    );
    let status = stdout(nook(&home, &["autostart", "status"]));
    assert!(
        status.contains("nook-autostart.service\tnot installed"),
        "{status}"
    );
    fs::remove_dir_all(&home).unwrap();
}

#[test]
#[cfg(windows)]
fn enable_print_shows_the_run_key_command() {
    let home = std::env::temp_dir().join(format!("nook-autostart-{}", Uuid::new_v4()));
    let output = stdout(nook(&home, &["autostart", "enable", "--print"]));
    assert!(
        output.starts_with(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Nook = "),
        "{output}"
    );
    assert!(
        output.contains(&format!(
            "\"{}\" autostart run --detach",
            env!("CARGO_BIN_EXE_nook")
        )),
        "{output}"
    );
    let _ = fs::remove_dir_all(&home);
}
