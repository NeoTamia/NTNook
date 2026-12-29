use std::fs;
use std::process::{Command, Output};

use uuid::Uuid;

#[test]
#[cfg(unix)]
fn config_commands_create_show_update_and_protect_the_global_file() {
    let directory = std::env::temp_dir().join(format!("nook-cli-config-{}", Uuid::new_v4()));
    let config_home = directory.join("config");
    let state_home = directory.join("state");

    let init = nook(
        &config_home,
        &state_home,
        &[
            "config",
            "init",
            "--caddy-socket",
            "/run/caddy/admin.socket",
        ],
    );
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    let path = config_home.join("nook/config.toml");
    let contents = fs::read_to_string(&path).unwrap();
    assert!(contents.contains("unix//run/caddy/admin.socket"));
    assert!(contents.contains("[output]"));
    assert!(contents.contains("lan_ips = \"auto\""));
    assert!(contents.contains("color = \"auto\""));
    let displayed_path = nook(&config_home, &state_home, &["config", "path"]);
    assert!(displayed_path.status.success());
    assert_eq!(
        String::from_utf8(displayed_path.stdout).unwrap(),
        format!("{}\n", path.display())
    );

    let repeated = nook(&config_home, &state_home, &["config", "init"]);
    assert!(!repeated.status.success());
    assert!(String::from_utf8_lossy(&repeated.stderr).contains("already exists"));

    let set = nook(
        &config_home,
        &state_home,
        &["config", "set", "run-bind-address", "127.0.0.2"],
    );
    assert!(
        set.status.success(),
        "{}",
        String::from_utf8_lossy(&set.stderr)
    );
    for arguments in [
        &["config", "set", "output-show", "local,public"][..],
        &["config", "set", "output-lan-ips", "all"][..],
        &["config", "set", "output-color", "never"][..],
    ] {
        let output = nook(&config_home, &state_home, arguments);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let show = nook(&config_home, &state_home, &["config", "show"]);
    assert!(
        show.status.success(),
        "{}",
        String::from_utf8_lossy(&show.stderr)
    );
    let shown = String::from_utf8(show.stdout).unwrap();
    assert!(shown.contains("run_bind_address = \"127.0.0.2\""));
    assert!(shown.contains("caddy_admin = \"unix//run/caddy/admin.socket\""));
    assert!(shown.contains("show = [\n    \"local\",\n    \"public\",\n]"));
    assert!(shown.contains("lan_ips = \"all\""));
    assert!(shown.contains("color = \"never\""));

    fs::remove_dir_all(directory).unwrap();
}

#[test]
#[cfg(windows)]
fn windows_rejects_unix_admin_sockets() {
    let directory = std::env::temp_dir().join(format!("nook-cli-config-{}", Uuid::new_v4()));
    let config_home = directory.join("config");
    let state_home = directory.join("state");

    let result = nook(
        &config_home,
        &state_home,
        &["config", "init", "--caddy-socket", r"C:\caddy\admin.sock"],
    );
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("Unix sockets are not supported on Windows")
    );
    if directory.exists() {
        fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn config_show_materializes_defaults_without_changing_the_file() {
    let directory = std::env::temp_dir().join(format!("nook-cli-config-{}", Uuid::new_v4()));
    let config_home = directory.join("config");
    let state_home = directory.join("state");
    let nook_directory = config_home.join("nook");
    fs::create_dir_all(&nook_directory).unwrap();
    let contents = "format_version = 1\ncaddy_admin = \"http://127.0.0.1:2019\"\n";
    fs::write(nook_directory.join("config.toml"), contents).unwrap();

    let show = nook(&config_home, &state_home, &["config", "show"]);
    assert!(
        show.status.success(),
        "{}",
        String::from_utf8_lossy(&show.stderr)
    );
    let shown = String::from_utf8_lossy(&show.stdout);
    assert!(shown.contains("caddy_admin = \"http://127.0.0.1:2019\""));
    assert!(shown.contains("run_bind_address = \"127.0.0.1\""));
    assert!(shown.contains("caddy_loopback_host = \"127.0.0.1\""));
    assert!(shown.contains("caddy_client_ip_ranges = ["));
    assert!(shown.contains("[output]"));
    assert!(String::from_utf8_lossy(&show.stderr).contains("nook config migrate"));
    assert_eq!(
        fs::read_to_string(nook_directory.join("config.toml")).unwrap(),
        contents
    );

    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn config_migrate_adds_missing_output_settings_and_preserves_existing_values() {
    let directory = std::env::temp_dir().join(format!("nook-cli-config-{}", Uuid::new_v4()));
    let config_home = directory.join("config");
    let state_home = directory.join("state");
    let nook_directory = config_home.join("nook");
    fs::create_dir_all(&nook_directory).unwrap();
    let path = nook_directory.join("config.toml");
    fs::write(
        &path,
        "# keep this comment\nformat_version = 1\ncaddy_admin = \"http://127.0.0.1:2020\" # keep admin\n\n[output]\n# keep public only\nshow = [\"public\"]\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let migrated = nook(&config_home, &state_home, &["config", "migrate"]);
    assert!(
        migrated.status.success(),
        "{}",
        String::from_utf8_lossy(&migrated.stderr)
    );
    assert!(String::from_utf8_lossy(&migrated.stdout).contains("migrated"));
    let contents = fs::read_to_string(&path).unwrap();
    assert!(contents.contains("# keep this comment"));
    assert!(contents.contains("# keep admin"));
    assert!(contents.contains("# keep public only"));
    assert!(contents.contains("caddy_admin = \"http://127.0.0.1:2020\""));
    assert!(contents.contains("show = [\"public\"]"));
    assert!(contents.contains("lan_ips = \"auto\""));
    assert!(contents.contains("color = \"auto\""));
    assert!(!contents.contains("[cloudflare]"));
    assert!(!contents.contains("[ngrok]"));
    assert!(!contents.contains("run_bind_address"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let show = nook(&config_home, &state_home, &["config", "show"]);
    assert!(show.status.success());
    assert!(!String::from_utf8_lossy(&show.stderr).contains("nook config migrate"));
    let repeated = nook(&config_home, &state_home, &["config", "migrate"]);
    assert!(repeated.status.success());
    assert!(String::from_utf8_lossy(&repeated.stdout).contains("already up to date"));
    assert_eq!(fs::read_to_string(&path).unwrap(), contents);

    fs::remove_dir_all(directory).unwrap();
}

#[test]
#[cfg(unix)]
fn config_init_respects_the_process_umask() {
    use std::os::unix::fs::PermissionsExt;

    let directory = std::env::temp_dir().join(format!("nook-cli-config-{}", Uuid::new_v4()));
    for (umask, expected) in [("077", 0o600), ("022", 0o644)] {
        let config_home = directory.join(format!("config-{umask}"));
        let state_home = directory.join(format!("state-{umask}"));
        let script = format!("umask {umask}; exec \"$0\" \"$@\"");
        let output = Command::new("sh")
            .arg("-c")
            .arg(&script)
            .arg(env!("CARGO_BIN_EXE_nook"))
            .args(["config", "init"])
            .env("XDG_CONFIG_HOME", &config_home)
            .env("XDG_STATE_HOME", &state_home)
            .env("NOOK_DISABLE_UPDATE_CHECK", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mode = fs::metadata(config_home.join("nook/config.toml"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, expected, "umask {umask}");
    }
    fs::remove_dir_all(directory).unwrap();
}

fn nook(config_home: &std::path::Path, state_home: &std::path::Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nook"))
        .env("XDG_CONFIG_HOME", config_home)
        .env("XDG_STATE_HOME", state_home)
        .env("NOOK_DISABLE_UPDATE_CHECK", "1")
        .args(arguments)
        .output()
        .unwrap()
}
