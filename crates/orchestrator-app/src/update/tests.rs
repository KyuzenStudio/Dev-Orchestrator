use super::*;
use std::process::{Command, Stdio};

fn metadata(tag: &str) -> String {
    format!(
        r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[{{"name":"{EXE}","size":1024,"digest":"sha256:{}"}}]}}"#,
        "ab".repeat(32)
    )
}

#[test]
fn only_newer_stable_versions_are_offered() {
    let release = parse(metadata("v0.10.0").as_bytes(), "0.9.0")
        .unwrap()
        .unwrap();
    assert_eq!(release.tag(), "v0.10.0");
    assert_eq!(release.checksum, [0xab; 32]);
    for tag in ["0.9.0", "v0.8.5"] {
        assert!(parse(metadata(tag).as_bytes(), "0.9.0").unwrap().is_none());
    }
    for tag in ["v0.10.0-beta", "../v0.10.0", "v1.2.3+untrusted"] {
        assert!(parse(metadata(tag).as_bytes(), "0.9.0").is_err());
    }
}

#[test]
fn unsuitable_releases_fail_closed() {
    let data = metadata("v1.0.0");
    for invalid in [
        "not a release".to_owned(),
        data.replace("false", "true"),
        data.replace(EXE, "other.exe"),
        data.replace("sha256:", "sha512:"),
        data.replace("abab", "zzzz"),
        data.replace("1024", "0"),
        data.replace("1024", "999999999"),
    ] {
        assert!(parse(invalid.as_bytes(), "0.1.0").is_err());
    }
}

#[test]
fn checks_size_hash_and_windows_machine_before_install() {
    let mut bytes = vec![0; 1024];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 80;
    bytes[80..86].copy_from_slice(b"PE\0\0\x64\x86");
    let release = || Release {
        tag: "v2.0.0".into(),
        size: bytes.len(),
        checksum: Sha256::digest(&bytes).into(),
    };
    assert_eq!(
        release()
            .verify(&bytes[..], |percent| assert_eq!(percent, 100))
            .unwrap()
            .tag(),
        "v2.0.0"
    );
    assert!(release().verify(&bytes[..64], |_| {}).is_err());
    assert!(
        release()
            .verify(bytes.as_slice().chain(&b"extra"[..]), |_| {})
            .is_err()
    );
    let mut changed = bytes.clone();
    changed[100] = 1;
    assert!(release().verify(&changed[..], |_| {}).is_err());
    changed[84] = 0;
    let wrong_arch = Release {
        checksum: Sha256::digest(&changed).into(),
        ..release()
    };
    assert!(wrong_arch.verify(&changed[..], |_| {}).is_err());
}

#[test]
fn running_windows_app_can_be_replaced_without_killing_it() {
    let directory = tempfile::tempdir().unwrap();
    let exe = directory.path().join(EXE);
    let backup = directory
        .path()
        .join(format!("dev-orchestrator-{VERSION}.backup.exe"));
    let helper = std::env::current_exe().unwrap();
    fs::copy(&helper, &exe).unwrap();
    let mut staged = NamedTempFile::new_in(directory.path()).unwrap();
    staged.write_all(b"new release").unwrap();
    let mut child = Command::new(&exe)
        .args(["--exact", "orchestration::tests::fixture", "--nocapture"])
        .env("ORCHESTRATOR_TEST_MODE", "eof")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let result = replace(&exe, staged.into_temp_path());
    let running = child.try_wait().unwrap().is_none();
    assert!(child.wait().unwrap().success());
    assert!(running);
    result.unwrap();
    assert_eq!(fs::read(&exe).unwrap(), b"new release");
    assert_eq!(fs::read(&backup).unwrap(), fs::read(helper).unwrap());
    let another = NamedTempFile::new_in(directory.path()).unwrap();
    assert!(replace(&exe, another.into_temp_path()).is_err());
    assert_eq!(fs::read(&exe).unwrap(), b"new release");
}

#[test]
fn missing_staged_file_rolls_back_the_previous_executable() {
    let directory = tempfile::tempdir().unwrap();
    let exe = directory.path().join(EXE);
    fs::write(&exe, "original").unwrap();
    let staged = NamedTempFile::new_in(directory.path())
        .unwrap()
        .into_temp_path();
    fs::remove_file(&staged).unwrap();
    assert!(replace(&exe, staged).is_err());
    assert_eq!(fs::read(&exe).unwrap(), b"original");
}
