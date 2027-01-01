use super::*;

#[test]
fn seed_input_is_exact_and_errors_do_not_echo_secrets() {
    assert!(read_seed(&[1; 31][..]).is_err());
    assert!(read_seed(&[1; 33][..]).is_err());
    let key = read_seed(&[0xab; 32][..]).unwrap();
    let decoded = signing_key(Zeroizing::new("ab".repeat(32))).unwrap();
    assert_eq!(key.verifying_key(), decoded.verifying_key());
    let secret = "sensitive-invalid-material";
    let error = signing_key(Zeroizing::new(secret.to_owned())).unwrap_err();
    assert!(!format!("{error:?}").contains(secret));
}

#[test]
fn every_package_is_bound_to_the_beta_release() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("packages");
    fs::create_dir(&dir)?;
    let log = temp.path().join("CHANGELOG.md");
    let version = "2.0.1-beta.3";
    fs::write(&log, "## 2.0.1-beta.3 · Beta\r\n- 测试\r\n")?;
    let key = SigningKey::from_bytes(&[24; 32]);
    let public = hex::encode(key.verifying_key().as_bytes());
    let names = asset_names(version);
    for name in &names {
        fs::write(dir.join(name), b"original")?;
    }
    assert!(sign(version, &dir, &log, &"00".repeat(32), &key).is_err());
    assert!(sign("2.0.1", &dir, &log, &public, &key).is_err());
    let wrong = dir.join("ElegantClipboard-v2.0.1-beta.3-x86_64-apple-darwin.dmg");
    fs::write(&wrong, b"wrong")?;
    assert!(sign(version, &dir, &log, &public, &key).is_err());
    fs::remove_file(wrong)?;
    fs::remove_file(dir.join(&names[1]))?;
    assert!(sign(version, &dir, &log, &public, &key).is_err());
    fs::write(dir.join(&names[1]), b"")?;
    assert!(sign(version, &dir, &log, &public, &key).is_err());
    assert!(!dir.join(SIG).exists());
    fs::write(dir.join(&names[1]), b"original")?;
    sign(version, &dir, &log, &public, &key)?;
    verify_packages(version, &dir, &public)?;
    let raw = fs::read(dir.join(JSON))?;
    let sig = fs::read(dir.join(SIG))?;
    assert_eq!(verify(&raw, &sig, &public)?.channel, "beta");
    assert!(verify_packages("2.0.1", &dir, &public).is_err());
    let sidecar = dir.join(format!("{}.sha256", installer_name(version)));
    let checksum = fs::read(&sidecar)?;
    fs::write(&sidecar, "wrong")?;
    assert!(verify_packages(version, &dir, &public).is_err());
    fs::write(sidecar, checksum)?;
    for name in names {
        let path = dir.join(name);
        fs::write(&path, b"tampered")?;
        assert!(verify_packages(version, &dir, &public).is_err());
        fs::write(path, b"original")?;
    }
    fs::write(dir.join(SIG), [0; 65])?;
    assert!(verify_packages(version, &dir, &public).is_err());
    Ok(())
}
