use super::*;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};

const VERSION: &str = "2.0.1";

fn fixture() -> Value {
    let assets: Vec<_> = asset_names(VERSION)
        .into_iter()
        .rev()
        .map(|name| json!({"name": name, "size": 42, "sha256": "ab".repeat(32)}))
        .collect();
    json!({
        "schema": 1, "channel": "stable", "version": VERSION, "assets": assets,
        "changelog": "# 更新日志\r\n## 2.0.1 · Stable · 2027-01-01\r\n\r\n- 内容\r\n## 2.0.0\r\n- 旧版"
    })
}

fn signed(value: Value) -> Result<Manifest> {
    let key = SigningKey::from_bytes(&[17; 32]);
    let raw = serde_json::to_vec(&value)?;
    let public = hex::encode(key.verifying_key().as_bytes());
    verify(&raw, &key.sign(&raw).to_bytes(), &public)
}

#[test]
fn accepts_only_canonical_release_versions() {
    assert!(parse_version("0.1.2").is_some());
    assert!(parse_version("10.20.300-beta.0").is_some());
    for invalid in [
        "v2.0.1",
        "2.0.01",
        "2.0",
        "2.0.1+build",
        "2.0.1-beta",
        "2.0.1-beta.01",
        "2.0.1-beta.1.0",
        "2.0.1-rc.1",
        "2.0.1-beta.1+x",
        "2.0.1-beta.x",
        "2.0.1 ",
    ] {
        assert!(parse_version(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn authenticates_exact_bytes_before_decoding() {
    let key = SigningKey::from_bytes(&[9; 32]);
    let public = hex::encode(key.verifying_key().as_bytes());
    let mut raw = serde_json::to_vec(&fixture()).unwrap();
    let signature = key.sign(&raw).to_bytes();
    let manifest = verify(&raw, &signature, &public).unwrap();
    assert_eq!(
        manifest.installer().name,
        "ElegantClipboard-v2.0.1-windows-x64-setup.exe"
    );
    assert!(manifest.changelog.ends_with("\r\n- 旧版"));
    assert!(verify(&raw, &signature[..63], &public).is_err());
    assert!(verify(&raw, &signature, &"00".repeat(32)).is_err());
    raw.push(b' ');
    assert!(verify(&raw, &signature, &public).is_err());
    let error = verify(b"invalid", &signature, &public).unwrap_err();
    assert!(error.to_string().contains("签名"));
}

#[test]
fn even_valid_signatures_cannot_override_release_constraints() {
    for (pointer, bad) in [
        ("/schema", json!(2)),
        ("/channel", json!("beta")),
        ("/version", json!("2.0.2")),
        ("/changelog", json!("## 2.0.1-beta.1\n- wrong")),
        ("/changelog", json!("## 2.0.1\r\n \r\n## 2.0.0\r\n- old")),
        ("/assets/0/name", json!(installer_name(VERSION))),
        ("/assets/0/name", json!("../file.rpm")),
        ("/assets/0/size", json!(0)),
        ("/assets/0/size", json!(MAX_ASSET_BYTES + 1)),
        ("/assets/0/sha256", json!("ab")),
        ("/assets/0/sha256", json!("gg".repeat(32))),
    ] {
        let mut value = fixture();
        *value.pointer_mut(pointer).unwrap() = bad;
        assert!(signed(value).is_err(), "{pointer}");
    }
    let mut value = fixture();
    value["assets"][0]["url"] = json!("https://example.invalid");
    assert!(signed(value).is_err());
    let mut value = fixture();
    value["assets"].as_array_mut().unwrap().pop();
    assert!(signed(value).is_err());
}
