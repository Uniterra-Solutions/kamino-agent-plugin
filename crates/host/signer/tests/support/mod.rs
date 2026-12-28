#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use openssl::bn::BigNumContext;
use openssl::ec::{EcGroup, EcKey, PointConversionForm};
use openssl::nid::Nid;
use openssl::pkey::{PKey, Private};
use openssl::symm::Cipher;
use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, SignerProvider};
use uniclaviger_data::write::{SignerPublicKey, SignerSocketPath};
use uniclaviger_host_signer::SignerHostConfig;
use uniclaviger_openssl_signer::evm_address_from_public_key;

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

pub struct DynamicEvmKey {
    key: EcKey<Private>,
    pub public_key: EvmPublicKey,
    pub address: EvmAddress,
}

impl DynamicEvmKey {
    pub fn generate() -> Self {
        let group = EcGroup::from_curve_name(Nid::SECP256K1).unwrap();
        let key = EcKey::generate(&group).unwrap();
        let mut ctx = BigNumContext::new().unwrap();
        let raw = key
            .public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut ctx)
            .unwrap();
        assert_eq!(raw.len(), 65);
        assert_eq!(raw[0], 0x04);
        let public_key: EvmPublicKey =
            EvmPublicKey::from_bytes(raw[1..].try_into().unwrap()).unwrap();
        let address = evm_address_from_public_key(&public_key).unwrap();
        Self {
            key,
            public_key,
            address,
        }
    }

    pub fn pem(&self, passphrase: &[u8]) -> Vec<u8> {
        let pkey = PKey::from_ec_key(self.key.clone()).unwrap();
        pkey.private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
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

pub fn config_with_evm(
    dir: &Path,
    key_path: &Path,
    public_key: SignerPublicKey,
    evm_key_path: &Path,
    evm: &DynamicEvmKey,
    idle_timeout_secs: u64,
) -> SignerHostConfig {
    config(dir, key_path, public_key, idle_timeout_secs)
        .with_evm_slot(
            evm_key_path.to_path_buf(),
            evm.public_key.clone(),
            evm.address.clone(),
        )
        .unwrap()
}
