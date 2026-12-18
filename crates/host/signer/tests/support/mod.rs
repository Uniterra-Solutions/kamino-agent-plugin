#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_data::signer::SignerProvider;
use kamino_agent_data::write::{SignerPublicKey, SignerSocketPath};
use kamino_agent_host_signer::SignerHostConfig;
use openssl::pkey::{PKey, Private};
use openssl::symm::Cipher;

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let path = PathBuf::from("/tmp").join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct DynamicKey {
    key: PKey<Private>,
    pub public_key: SignerPublicKey,
}

impl DynamicKey {
    pub fn generate() -> Self {
        let key = PKey::generate_ed25519().unwrap();
        let raw: [u8; 32] = key.raw_public_key().unwrap().try_into().unwrap();
        Self {
            key,
            public_key: SignerPublicKey::from_bytes(raw),
        }
    }

    pub fn pem(&self, passphrase: &[u8]) -> Vec<u8> {
        self.key
            .private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
            .unwrap()
    }
}

pub fn write_key_file(path: &Path, pem: &[u8], mode: u32) {
    let mut file = fs::File::create(path).unwrap();
    file.write_all(pem).unwrap();
    file.sync_all().unwrap();
    drop(file);
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

pub fn config(
    dir: &Path,
    key_path: &Path,
    public_key: SignerPublicKey,
    idle_timeout_secs: u64,
) -> SignerHostConfig {
    let sign = SignerSocketPath::parse(dir.join("s.sock").to_str().unwrap()).unwrap();
    let control = SignerSocketPath::parse(dir.join("c.sock").to_str().unwrap()).unwrap();
    SignerHostConfig::new(sign, control, key_path.to_path_buf(), public_key)
        .with_provider(SignerProvider::OpenSsl)
        .unwrap()
        .with_idle_timeout_secs(idle_timeout_secs)
        .unwrap()
}
