//! `nook refresh` only updates files that are already installed.

use std::fs;
use std::process::Command;

#[test]
fn refreshes_installed_files_and_creates_nothing_else() {
    let home = std::env::temp_dir().join(format!("nook refresh {}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let skill = home.join(".agents/skills/nook");
    let completion = if cfg!(windows) {
        home.join("Nook/completions/nook.ps1")
    } else {
        home.join("data/bash-completion/completions/nook")
    };
    fs::create_dir_all(&skill).unwrap();
    fs::create_dir_all(completion.parent().unwrap()).unwrap();
    fs::write(skill.join("SKILL.md"), "---\nname: nook\n---\nold\n").unwrap();
    fs::write(&completion, "old").unwrap();

    let refresh = || {
        let output = Command::new(env!("CARGO_BIN_EXE_nook"))
            .arg("refresh")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("LOCALAPPDATA", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    assert_eq!(refresh().matches("refreshed ").count(), 2);
    assert!(skill.join("references/recovery.md").is_file());
    assert!(
        fs::read_to_string(skill.join("SKILL.md.bak"))
            .unwrap()
            .contains("old")
    );
    assert!(fs::read_to_string(&completion).unwrap().contains("refresh"));
    assert!(!home.join(".claude").exists());
    assert_eq!(refresh(), "");
    fs::remove_dir_all(&home).unwrap();
}
