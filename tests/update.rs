#![cfg(unix)]

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

use tempfile::TempDir;

const ORIGINAL: &str = "pkgname=demo\npkgver=1.9\npkgrel=7\n";

fn read(dir: &Path, file: &str) -> String {
    fs::read_to_string(dir.join(file)).unwrap()
}

fn tool(dir: &Path, name: &str, script: &str) {
    let path = dir.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fixture(version: &str) -> TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("bin")).unwrap();
    fs::create_dir(dir.join("demo")).unwrap();
    fs::write(dir.join("demo/PKGBUILD"), ORIGINAL).unwrap();
    fs::write(dir.join("demo/.SRCINFO"), "old metadata\n").unwrap();
    fs::write(
        dir.join("packages.toml"),
        format!(
            r#"[[package]]
name = "demo"
path = "demo"
source = "git"
git_url = "upstream"
version_template = "{version}"
reset_pkgrel = true
"#
        ),
    )
    .unwrap();
    for args in [
        &["init", "-q", "upstream"][..],
        &[
            "-C",
            "upstream",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--no-gpg-sign",
            "--allow-empty",
            "-qm",
            "initial",
        ],
    ] {
        assert!(
            Command::new("git")
                .current_dir(dir)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    tool(
        dir,
        "vercmp",
        r#"case "$1 $2" in
    '1.10 1.9') echo 1 ;;
    '1.8 1.9') echo -1 ;;
    '1.09 1.9') echo 0 ;;
    *) exit 2 ;;
esac"#,
    );
    tool(dir, "updpkgsums", "echo checksums >> PKGBUILD");
    tool(dir, "makepkg", "echo 'new metadata'");
    tmp
}

fn with_other_packages(names: &[&str]) -> TempDir {
    let tmp = fixture("1.10");
    let dir = tmp.path();
    let demo = read(dir, "packages.toml");
    let mut config = demo.clone();
    for name in names {
        config.push_str(&demo.replace("demo", name));
        let package = dir.join(name);
        fs::create_dir(&package).unwrap();
        fs::write(package.join("PKGBUILD"), ORIGINAL.replace("demo", name)).unwrap();
    }
    fs::write(dir.join("packages.toml"), config).unwrap();
    tmp
}

fn update_command(dir: &Path) -> Command {
    let path = env::var_os("PATH").unwrap();
    let paths = std::iter::once(dir.join("bin")).chain(env::split_paths(&path));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_aur-updater"));
    cmd.current_dir(dir)
        .env("PATH", env::join_paths(paths).unwrap())
        .args([
            "update",
            "-c",
            "packages.toml",
            "--changed-packages-out",
            "changes.tsv",
        ]);
    cmd
}

fn update(dir: &Path, dry_run: bool) -> Output {
    let mut cmd = update_command(dir);
    if dry_run {
        cmd.arg("--dry-run");
    }
    cmd.output().unwrap()
}

#[test]
fn keep_going_reports_packages_in_config_order_across_more_than_four_checks() {
    let tmp = with_other_packages(&["zeta", "broken", "beta", "epsilon", "alpha"]);
    let dir = tmp.path();
    fs::remove_file(dir.join("broken/PKGBUILD")).unwrap();
    let result = update_command(dir).arg("--keep-going").output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("[broken] update failed"));
    assert_eq!(
        read(dir, "changes.tsv"),
        "demo\t1.10\nzeta\t1.10\nbeta\t1.10\nepsilon\t1.10\nalpha\t1.10\n"
    );
}

#[test]
fn only_keep_going_continues_after_a_failed_update() {
    let tmp = with_other_packages(&["next"]);
    let dir = tmp.path();
    fs::write(dir.join("demo/fail"), "").unwrap();
    tool(
        dir,
        "makepkg",
        "if [ -f fail ]; then exit 1; fi\necho 'new metadata'",
    );

    let before = read(dir, "next/PKGBUILD");
    assert!(!update(dir, false).status.success());
    assert_eq!(read(dir, "next/PKGBUILD"), before);
    assert!(!dir.join("changes.tsv").exists());

    let result = update_command(dir).arg("--keep-going").output().unwrap();
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("[demo] update failed"));
    assert!(stderr.contains("makepkg --printsrcinfo failed"));
    assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
    assert_eq!(read(dir, "demo/.SRCINFO"), "old metadata\n");
    assert!(read(dir, "next/PKGBUILD").contains("pkgver=1.10\n"));
    assert_eq!(read(dir, "changes.tsv"), "next\t1.10\n");
}

#[test]
fn keep_going_dry_run_reports_plans_and_all_failures() {
    let tmp = with_other_packages(&["next"]);
    let dir = tmp.path();
    let preview = || {
        update_command(dir)
            .args(["--dry-run", "--keep-going"])
            .output()
            .unwrap()
    };
    assert!(preview().status.success());
    assert_eq!(read(dir, "changes.tsv"), "demo\t1.10\nnext\t1.10\n");

    fs::remove_file(dir.join("demo/PKGBUILD")).unwrap();
    assert!(!preview().status.success());
    assert_eq!(read(dir, "changes.tsv"), "next\t1.10\n");
    assert_eq!(read(dir, "next/PKGBUILD"), ORIGINAL.replace("demo", "next"));

    fs::remove_file(dir.join("next/PKGBUILD")).unwrap();
    let result = preview();
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("[demo] update failed"));
    assert!(stderr.contains("[next] update failed"));
    assert!(!String::from_utf8_lossy(&result.stdout).contains("No updates were necessary"));
    assert_eq!(read(dir, "changes.tsv"), "");
}

#[test]
fn failed_checksums_restore_both_files_and_allow_retry() {
    let tmp = fixture("1.10");
    let dir = tmp.path();
    tool(
        dir,
        "updpkgsums",
        "echo partial >> PKGBUILD\necho partial > .SRCINFO\nexit 1",
    );
    let result = update(dir, false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("updpkgsums failed"));
    assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
    assert_eq!(read(dir, "demo/.SRCINFO"), "old metadata\n");
    assert!(!dir.join("changes.tsv").exists());

    tool(dir, "updpkgsums", "echo checksums >> PKGBUILD");
    assert!(update(dir, false).status.success());
    assert_eq!(
        read(dir, "demo/PKGBUILD"),
        "pkgname=demo\npkgver=1.10\npkgrel=1\nchecksums\n"
    );
    assert_eq!(read(dir, "demo/.SRCINFO"), "new metadata\n");
    assert_eq!(read(dir, "changes.tsv"), "demo\t1.10\n");
}

#[test]
fn failed_makepkg_does_not_leave_new_srcinfo_or_checksums() {
    let tmp = fixture("1.10");
    let dir = tmp.path();
    fs::remove_file(dir.join("demo/.SRCINFO")).unwrap();
    tool(dir, "makepkg", "echo partial > .SRCINFO\nexit 1");
    let result = update(dir, false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("makepkg --printsrcinfo failed"));
    assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
    assert!(!dir.join("demo/.SRCINFO").exists());
}

#[test]
fn failed_rollback_preserves_backups_and_reports_both_errors() {
    let tmp = fixture("1.10");
    let dir = tmp.path();
    tool(dir, "makepkg", "rm .SRCINFO; mkdir .SRCINFO; exit 1");
    let result = update(dir, false);
    assert!(!result.status.success());
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(stderr.contains("makepkg --printsrcinfo failed"));
    assert!(stderr.contains("rollback failed"));
    assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
    let backup = fs::read_dir(dir.join("demo"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.join(".SRCINFO").is_file())
        .unwrap();
    assert!(stderr.contains(backup.file_name().unwrap().to_str().unwrap()));
    assert_eq!(read(&backup, ".SRCINFO"), "old metadata\n");
}

#[test]
fn lower_and_equivalent_versions_are_not_planned_or_applied() {
    for version in ["1.8", "1.09"] {
        let tmp = fixture(version);
        let dir = tmp.path();
        for dry_run in [true, false] {
            assert!(update(dir, dry_run).status.success());
            assert_eq!(read(dir, "changes.tsv"), "");
            assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
        }
    }
}

#[test]
fn invalid_upstream_version_fails_before_comparison_or_changes() {
    let tmp = fixture("release/2.0");
    let dir = tmp.path();
    for dry_run in [true, false] {
        let result = update(dir, dry_run);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("invalid pkgver"));
        assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
        assert!(!dir.join("changes.tsv").exists());
    }
}

#[test]
fn failed_or_invalid_vercmp_cannot_trigger_an_update() {
    let tmp = fixture("1.10");
    let dir = tmp.path();
    for script in ["echo 1; exit 1", "echo unexpected"] {
        tool(dir, "vercmp", script);
        let result = update(dir, false);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("vercmp"));
        assert_eq!(read(dir, "demo/PKGBUILD"), ORIGINAL);
    }
}
