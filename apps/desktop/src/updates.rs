//! Authenticate release metadata before advertising a Windows installer. Only the
//! trusted Rust process handles asset URLs, hashes, and executable paths.
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{VerifyingKey, Signature};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::PathBuf, time::Duration};

#[derive(Deserialize)]
pub struct Asset {
    name: String,
    size: usize,
    url: String,
    digest: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema: u32,
    product: String,
    channel: String,
    version: String,
    engine_commit: String,
    commit: String,
    /// The bridge protocol the release speaks (BRIDGE_PROTOCOL). Manifests from before the field speak 1.
    #[serde(default = "first_protocol")]
    protocol: u32,
    files: Vec<File>,
}

fn first_protocol() -> u32 { 1 }

#[derive(Clone, Deserialize)]
struct File { name: String, size: usize, sha256: String }

#[derive(Clone)]
pub struct Installer {
    pub version: String,
    pub page: String,
    /// From the signed manifest. The update check offers only releases whose protocol the dashboard speaks.
    pub protocol: u32,
    asset: String,
    file: File,
}

fn authenticate(bytes: &[u8], signature: &[u8], key: &str, version: &str) -> Option<Manifest> {
    let key = VerifyingKey::from_bytes(&STANDARD.decode(key).ok()?.try_into().ok()?).ok()?;
    let decoded = STANDARD.decode(std::str::from_utf8(signature).ok()?.trim()).ok()?;
    let sig = Signature::from_slice(&decoded).ok()?;
    let message = [b"remote-release-manifest-v1\n".as_slice(), bytes].concat();
    key.verify_strict(&message, &sig).ok()?;
    let m: Manifest = serde_json::from_slice(bytes).ok()?;
    let hash = |s: &str| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    (m.schema == 1 && m.product == "remote" && m.channel == "stable" && m.version == version && m.protocol >= 1 &&
        hash(&m.engine_commit) && hash(&m.commit) && m.files.len() == 2).then_some(m)
}

async fn read(url: &str, token: Option<&str>, max: usize) -> Result<Vec<u8>, String> {
    let client = reqwest::Client::builder().https_only(true).user_agent("Remote-host")
        .timeout(Duration::from_secs(90)).build().map_err(|_| "Cannot initialize HTTPS.")?;
    let mut request = client.get(url).header("Accept", "application/octet-stream");
    if let Some(token) = token { request = request.bearer_auth(token); }
    let mut response = request.send().await.and_then(|r| r.error_for_status()).map_err(|_| "Release asset unavailable.")?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Download interrupted.")? {
        if bytes.len() + chunk.len() > max { return Err("Release asset too large.".into()); }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn check(file: &File, bytes: &[u8]) -> bool {
    file.size == bytes.len() && format!("{:x}", Sha256::digest(bytes)) == file.sha256
}

pub async fn verify(repo: &str, release: &super::GitHubRelease, version: &str, key: &str, token: Option<&str>) -> Result<Installer, String> {
    let page = format!("https://github.com/{repo}/releases/tag/{}", release.tag_name);
    if release.html_url != page { return Err("Invalid release origin.".into()); }
    let prefix = format!("https://api.github.com/repos/{repo}/releases/assets/");
    let asset = |name: &str| release.assets.iter().find(|a| a.name == name &&
        a.url.strip_prefix(&prefix).is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())))
        .ok_or("Invalid release asset.");
    let manifest = asset("remote-release.json")?;
    let signature = asset("remote-release.json.sig")?;
    let bytes = read(&manifest.url, token, 65536).await?;
    let sig = read(&signature.url, token, 1024).await?;
    let m = authenticate(&bytes, &sig, key, version).ok_or("Untrusted release.")?;
    let matching = |name: &str| {
        let a = asset(name)?;
        let f = m.files.iter().find(|f| f.name == name).ok_or("Missing signed file.")?;
        if a.size == 0 || a.size != f.size || a.digest.as_deref() != Some(&format!("sha256:{}", f.sha256)) {
            return Err("Release metadata mismatch.");
        }
        Ok((a, f))
    };
    let (marker, marker_file) = matching("ENGINE_COMMIT.txt")?;
    let marker_bytes = read(&marker.url, token, 128).await?;
    if !check(marker_file, &marker_bytes) || std::str::from_utf8(&marker_bytes).unwrap_or("").trim() != m.engine_commit {
        return Err("Invalid engine pin.".into());
    }
    let (exe, file) = matching(&format!("Remote_{version}_x64-setup.exe"))?;
    if exe.size > 256 * 1024 * 1024 { return Err("Installer too large.".into()); }
    Ok(Installer { version: version.to_owned(), page, protocol: m.protocol, asset: exe.url.clone(), file: file.clone() })
}

impl Installer {
    pub async fn download(&self, token: Option<&str>) -> Result<(tempfile::TempDir, PathBuf), String> {
        use std::io::Write;
        let bytes = read(&self.asset, token, self.file.size).await?;
        if !check(&self.file, &bytes) { return Err("Installer integrity check failed.".into()); }
        let dir = tempfile::Builder::new().prefix(TEMP_PREFIX).tempdir().map_err(|_| "Cannot prepare update.")?;
        let path = dir.path().join("Remote-setup.exe");
        std::fs::File::create_new(&path).and_then(|mut f| f.write_all(&bytes)).map_err(|_| "Cannot save update.")?;
        Ok((dir, path))
    }
}

/// Every verified installer is saved in a folder with this prefix inside the temp directory.
const TEMP_PREFIX: &str = "remote-update-";

/// Removes update folders that earlier runs left behind (the installer needs its folder after the app exits).
/// Only real directories with the app's own prefix directly inside `temp` are touched; links and junctions are skipped
/// and never followed. Errors, such as an installer that is still running, are ignored.
fn clean_stale_in(temp: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(temp) else { return };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) { continue; }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        #[cfg(windows)]
        let link = { use std::os::windows::fs::MetadataExt; meta.file_attributes() & 0x400 != 0 }; // REPARSE_POINT
        #[cfg(not(windows))]
        let link = meta.file_type().is_symlink();
        if !meta.is_dir() || link { continue; }
        // A directory prefix alone is not proof that every file inside it belongs to us.
        let Ok(entries) = std::fs::read_dir(&path) else { continue };
        let mut entries = entries.take(2);
        let Some(Ok(file)) = entries.next() else { continue };
        if entries.next().is_some() || file.file_name() != "Remote-setup.exe" ||
            !file.file_type().is_ok_and(|kind| kind.is_file()) { continue; }
        if std::fs::remove_file(file.path()).is_ok() { let _ = std::fs::remove_dir(&path); }
    }
}

pub fn clean_stale() { clean_stale_in(&std::env::temp_dir()); }

#[test]
fn stale_update_folders_are_removed_safely() {
    let root = tempfile::tempdir().unwrap();
    let stale = root.path().join(format!("{TEMP_PREFIX}abc"));
    std::fs::create_dir(&stale).unwrap();
    std::fs::write(stale.join("Remote-setup.exe"), b"x").unwrap();
    let shared = root.path().join(format!("{TEMP_PREFIX}unrelated"));
    std::fs::create_dir(&shared).unwrap();
    std::fs::write(shared.join("keep"), b"x").unwrap();
    let other = root.path().join("someone-else");
    std::fs::create_dir(&other).unwrap();
    let lookalike = root.path().join(format!("{TEMP_PREFIX}file"));
    std::fs::write(&lookalike, b"x").unwrap();
    let target = root.path().join("target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("keep"), b"x").unwrap();
    let link = root.path().join(format!("{TEMP_PREFIX}link"));
    let linked = if cfg!(windows) {
        std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&target)
            .stdout(std::process::Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
    } else { false };
    clean_stale_in(root.path());
    assert!(!stale.exists(), "stale update folder removed");
    assert!(shared.join("keep").exists());
    assert!(other.exists() && lookalike.exists(), "unrelated entries stay");
    assert!(target.join("keep").exists(), "a junction is never followed");
    if linked { assert!(link.exists(), "the junction itself is left alone"); }
}

#[test]
fn signed_metadata_and_file_integrity() {
    use ed25519_dalek::{Signer, SigningKey};
    let signing = SigningKey::from_bytes(&[42; 32]);
    let key = STANDARD.encode(signing.verifying_key().as_bytes());
    let bytes = serde_json::to_vec(&serde_json::json!({
        "schema":1,"product":"remote","version":"1.2.3","channel":"stable",
        "engineCommit":"a".repeat(40),"commit":"b".repeat(40),
        "files":[{"name":"ENGINE_COMMIT.txt","size":1,"sha256":"a"},{"name":"Remote_1.2.3_x64-setup.exe","size":1,"sha256":"b"}]
    })).unwrap();
    let signature = STANDARD.encode(signing.sign(&[b"remote-release-manifest-v1\n".as_slice(), &bytes].concat()).to_bytes());
    assert_eq!(authenticate(&bytes, signature.as_bytes(), &key, "1.2.3").map(|m| m.protocol), Some(1), "older manifests speak protocol 1");
    assert!(authenticate(&bytes, signature.as_bytes(), &key, "1.2.4").is_none());
    assert!(authenticate(b"{}", signature.as_bytes(), &key, "1.2.3").is_none());
    let sign = |value: serde_json::Value| {
        let bytes = serde_json::to_vec(&value).unwrap();
        let signature = STANDARD.encode(signing.sign(&[b"remote-release-manifest-v1\n".as_slice(), &bytes].concat()).to_bytes());
        authenticate(&bytes, signature.as_bytes(), &key, "1.2.3").map(|m| m.protocol)
    };
    let mut manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    manifest["protocol"] = 2.into();
    assert_eq!(sign(manifest.clone()), Some(2));
    manifest["protocol"] = 0.into();
    assert_eq!(sign(manifest), None);
    // A validly signed manifest is still rejected when any signed field is wrong.
    let tamper = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut m: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        edit(&mut m);
        sign(m)
    };
    assert_eq!(tamper(&|_| {}), Some(1), "the untouched manifest is accepted");
    assert_eq!(tamper(&|m| m["channel"] = "development".into()), None, "channel");
    assert_eq!(tamper(&|m| m["product"] = "other".into()), None, "product");
    assert_eq!(tamper(&|m| m["schema"] = 2.into()), None, "schema");
    assert_eq!(tamper(&|m| { m["files"].as_array_mut().unwrap().pop(); }), None, "fewer files");
    assert_eq!(tamper(&|m| { let f = m["files"][0].clone(); m["files"].as_array_mut().unwrap().push(f); }), None, "more files");
    let other_key = STANDARD.encode(SigningKey::from_bytes(&[7; 32]).verifying_key().as_bytes());
    assert!(authenticate(&bytes, signature.as_bytes(), &other_key, "1.2.3").is_none(), "signing key");
    let file = File {name:"setup".into(),size:2,sha256:format!("{:x}",Sha256::digest(b"ok"))};
    assert!(check(&file,b"ok") && !check(&file,b"no"));
}

/// A manifest and signature made by the release flow itself (.github/release-manifest.mjs: buildManifest, then
/// signManifest with Node's Ed25519) for the PKCS #8 key whose seed is 32 bytes of 0x11.
#[test]
fn node_signed_manifest_verifies_strictly() {
    use ed25519_dalek::{Signer, SigningKey, Verifier};
    const KEY: &str = "0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc=";
    const SIG: &str = "rJ2MCbHRNeEmeSH3PJhv/2ilWFWNslWaAViSpmQqnbLKuNKa29PSe8XOD27NJaV3rLTG0xvF6xgfj69AOHTJAw==";
    let bytes = concat!(
        "{\n",
        "  \"schema\": 1,\n",
        "  \"product\": \"remote\",\n",
        "  \"channel\": \"stable\",\n",
        "  \"version\": \"1.2.3\",\n",
        "  \"commit\": \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\",\n",
        "  \"engineCommit\": \"cccccccccccccccccccccccccccccccccccccccc\",\n",
        "  \"protocol\": 1,\n",
        "  \"files\": [\n",
        "    {\n",
        "      \"name\": \"Remote_1.2.3_x64-setup.exe\",\n",
        "      \"size\": 9,\n",
        "      \"sha256\": \"9c0d294c05fc1d88d698034609bb81c0c69196327594e4c69d2915c80fd9850c\"\n",
        "    },\n",
        "    {\n",
        "      \"name\": \"ENGINE_COMMIT.txt\",\n",
        "      \"size\": 41,\n",
        "      \"sha256\": \"b2c54548ef9312fb099460e8a556a56f4bbd5fa422100b89f8364a8ad07ce996\"\n",
        "    }\n",
        "  ]\n",
        "}\n",
    ).as_bytes();
    let accept = |bytes: &[u8], sig: &[u8], key: &str| authenticate(bytes, sig, key, "1.2.3").map(|m| (m.protocol, m.files.len()));
    assert_eq!(accept(bytes, format!("{SIG}\n").as_bytes(), KEY), Some((1, 2)), "Node's signature file verifies");
    // Ed25519 is deterministic: the same seed gives the same key and the same signature here.
    let signing = SigningKey::from_bytes(&[0x11; 32]);
    let context = |bytes: &[u8]| [b"remote-release-manifest-v1\n".as_slice(), bytes].concat();
    assert_eq!(STANDARD.encode(signing.verifying_key().as_bytes()), KEY);
    assert_eq!(STANDARD.encode(signing.sign(&context(bytes)).to_bytes()), SIG);
    // Any flipped signature bit, or one more signed byte that still parses as the same JSON, is rejected.
    let raw = STANDARD.decode(SIG).unwrap();
    for i in [0, 31, 32, 63] {
        let mut s = raw.clone();
        s[i] ^= 1;
        assert_eq!(accept(bytes, STANDARD.encode(&s).as_bytes(), KEY), None, "signature byte {i}");
    }
    let spaced = [bytes, b" "].concat();
    assert!(serde_json::from_slice::<serde_json::Value>(&spaced).is_ok());
    assert_eq!(accept(&spaced, SIG.as_bytes(), KEY), None, "signed bytes");
    // The signature covers the context prefix: one over the bare manifest is not accepted.
    assert_eq!(accept(bytes, STANDARD.encode(signing.sign(bytes).to_bytes()).as_bytes(), KEY), None, "context");
    // Non-canonical s (s + l, the group order added) is rejected.
    const L: [u8; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];
    let mut high = raw.clone();
    let mut carry = 0u16;
    for (b, l) in high[32..].iter_mut().zip(L) { let v = *b as u16 + l as u16 + carry; *b = v as u8; carry = v >> 8; }
    assert_eq!(carry, 0);
    assert_eq!(accept(bytes, STANDARD.encode(&high).as_bytes(), KEY), None, "non-canonical s");
    // A small-order (weak) key: the identity point with R = identity and s = 0 passes the lax check for any
    // message, and the strict check refuses it.
    let mut weak = [0u8; 32];
    weak[0] = 1;
    let forged = [weak, [0; 32]].concat();
    assert!(VerifyingKey::from_bytes(&weak).unwrap().verify(&context(bytes), &Signature::from_slice(&forged).unwrap()).is_ok());
    assert_eq!(accept(bytes, STANDARD.encode(&forged).as_bytes(), &STANDARD.encode(weak)), None, "weak key");
    // Keys that are not 32 bytes, or not a curve point, are rejected.
    assert_eq!(accept(bytes, SIG.as_bytes(), &STANDARD.encode(&STANDARD.decode(KEY).unwrap()[..31])), None, "short key");
    let off_curve = (2u8..).map(|y| { let mut k = [0u8; 32]; k[0] = y; k }).find(|k| VerifyingKey::from_bytes(k).is_err()).unwrap();
    assert_eq!(accept(bytes, SIG.as_bytes(), &STANDARD.encode(off_curve)), None, "off-curve key");
}
