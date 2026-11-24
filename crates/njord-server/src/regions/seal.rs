//! Sealing the tiles of a licensed region's archive (`docs/CHART_ACCESS_CONTROL.md`, "Offline
//! region archives").
//!
//! A licensed region holds restricted charts, so every tile blob of its archive is encrypted.
//! Njord and the key issuer share one master secret, `regionKeyMaster`, and each derives an
//! archive's key from the archive's file name. No key is stored or crosses between them, and
//! every export gets a new key because every export gets a new, timestamped name.
//!
//! - **Archive key**: `HKDF-SHA256(ikm = master, salt = none, info = "mxmariner/tile-key/v1/" +
//!   archive file name)`, 32 bytes.
//! - **Key id**: the first 4 bytes of `SHA-256(archive file name)`. Public; it only says which
//!   key a blob was sealed with.
//! - **Blob**: `"MXT1" (4) | key id (4) | nonce (24) | ciphertext | tag (16)`, XChaCha20-Poly1305
//!   over the gzipped tile, with the 8-byte header (magic and key id) as associated data. The
//!   magic cannot be taken for gzip's `1f 8b`, so a reader tells a sealed blob from a plain one.
//!
//! `testdata/regions/mxt1_vectors.json` pins the format for the readers outside this repository.

use std::fmt;

use chacha20poly1305::aead::{Aead, AeadCore, KeyInit, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2::{Digest, Sha256};

/// The first four bytes of a sealed blob, and the value of the archive's `njord:encryption`
/// metadata row.
pub const MAGIC: &[u8; 4] = b"MXT1";

/// The HKDF `info` prefix an archive key is derived under; the archive file name follows it.
const KEY_INFO_PREFIX: &str = "mxmariner/tile-key/v1/";

const KEY_ID_LEN: usize = 4;
const NONCE_LEN: usize = 24;
const TAG_LEN: usize = 16;
/// Magic and key id: the bytes before the nonce, authenticated but not encrypted.
const HEADER_LEN: usize = MAGIC.len() + KEY_ID_LEN;

/// Why a blob could not be sealed or opened.
#[derive(Debug, PartialEq, Eq)]
pub enum SealError {
    /// The blob is shorter than a header, a nonce and a tag, or does not start with [`MAGIC`].
    NotSealed,
    /// The blob was sealed with another archive's key.
    WrongKey,
    /// The cipher refused: on opening, the blob was altered or the key is not the one it was
    /// sealed with.
    Cipher,
}

impl fmt::Display for SealError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SealError::NotSealed => "not an MXT1 blob",
            SealError::WrongKey => "sealed with another archive's key",
            SealError::Cipher => "the blob does not authenticate under this key",
        })
    }
}

impl std::error::Error for SealError {}

/// The key of one licensed region archive, derived from the master secret and the archive's
/// file name.
///
/// Its `Debug` shows the public key id and never the key.
#[derive(Clone)]
pub struct ArchiveKey {
    key: [u8; 32],
    id: [u8; KEY_ID_LEN],
}

impl fmt::Debug for ArchiveKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ArchiveKey({})", self.id_hex())
    }
}

impl ArchiveKey {
    /// The key of the archive named `archive_file_name` under `master`.
    ///
    /// The name is the archive's final file name, `<region>_<yyyy-MM-ddTHH-mm-ss>.mbtiles`, not
    /// the temporary name it is written under: the key issuer derives the same key from the name
    /// the manifest lists.
    pub fn derive(master: &[u8; 32], archive_file_name: &str) -> ArchiveKey {
        let mut key = [0u8; 32];
        let info = format!("{KEY_INFO_PREFIX}{archive_file_name}");
        Hkdf::<Sha256>::new(None, master)
            .expand(info.as_bytes(), &mut key)
            .expect("32 bytes is a valid HKDF-SHA256 output length");
        let digest = Sha256::digest(archive_file_name.as_bytes());
        let mut id = [0u8; KEY_ID_LEN];
        id.copy_from_slice(&digest[..KEY_ID_LEN]);
        ArchiveKey { key, id }
    }

    /// The key id as 8 lowercase hexadecimal digits: the archive's `njord:key_id` metadata row.
    pub fn id_hex(&self) -> String {
        self.id.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Seals `plaintext` (a gzipped tile) under a fresh random nonce from the operating system.
    ///
    /// # Errors
    ///
    /// [`SealError::Cipher`] when the cipher fails, which it does only for a plaintext too
    /// large for the construction.
    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, SealError> {
        let nonce: [u8; NONCE_LEN] = XChaCha20Poly1305::generate_nonce(&mut OsRng).into();
        self.seal_with_nonce(&nonce, plaintext)
    }

    /// [`seal`](Self::seal) under a given nonce, for the test vectors. A nonce must never be
    /// used twice with one key, so production sealing takes a random one.
    ///
    /// # Errors
    ///
    /// As [`seal`](Self::seal).
    pub fn seal_with_nonce(
        &self,
        nonce: &[u8; NONCE_LEN],
        plaintext: &[u8],
    ) -> Result<Vec<u8>, SealError> {
        let mut blob = Vec::with_capacity(HEADER_LEN + NONCE_LEN + plaintext.len() + TAG_LEN);
        blob.extend_from_slice(MAGIC);
        blob.extend_from_slice(&self.id);
        let sealed = XChaCha20Poly1305::new((&self.key).into())
            .encrypt(
                &XNonce::from(*nonce),
                Payload {
                    msg: plaintext,
                    aad: &blob[..HEADER_LEN],
                },
            )
            .map_err(|_| SealError::Cipher)?;
        blob.extend_from_slice(nonce);
        blob.extend_from_slice(&sealed);
        Ok(blob)
    }

    /// Opens a blob [`seal`](Self::seal) wrote and returns the plaintext.
    ///
    /// Njord itself never opens a blob; this is the reference for the readers that do, and what
    /// the tests check an archive with.
    ///
    /// # Errors
    ///
    /// [`SealError::NotSealed`] for a blob that is too short or lacks the magic,
    /// [`SealError::WrongKey`] when its key id is another archive's, and [`SealError::Cipher`]
    /// when it does not authenticate.
    pub fn open(&self, blob: &[u8]) -> Result<Vec<u8>, SealError> {
        if blob.len() < HEADER_LEN + NONCE_LEN + TAG_LEN || !blob.starts_with(MAGIC) {
            return Err(SealError::NotSealed);
        }
        let (header, rest) = blob.split_at(HEADER_LEN);
        if header[MAGIC.len()..] != self.id {
            return Err(SealError::WrongKey);
        }
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().expect("split at the nonce length");
        XChaCha20Poly1305::new((&self.key).into())
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: sealed,
                    aad: header,
                },
            )
            .map_err(|_| SealError::Cipher)
    }
}

/// Whether `blob` is a sealed tile: it starts with [`MAGIC`].
pub fn is_sealed(blob: &[u8]) -> bool {
    blob.starts_with(MAGIC)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: [u8; 32] = [7u8; 32];
    const NAME: &str = "REGION_A_2026-01-02T03-04-05.mbtiles";

    #[test]
    fn a_blob_opens_only_under_the_key_of_its_archive() {
        let key = ArchiveKey::derive(&MASTER, NAME);
        let blob = key.seal(b"gzipped tile").unwrap();
        assert!(is_sealed(&blob));
        assert_eq!(&blob[..4], b"MXT1");
        assert_eq!(blob.len(), 4 + 4 + 24 + b"gzipped tile".len() + 16);
        assert_eq!(key.open(&blob).unwrap(), b"gzipped tile");

        let other_name = ArchiveKey::derive(&MASTER, "REGION_A_2026-01-02T03-04-06.mbtiles");
        assert_eq!(other_name.open(&blob), Err(SealError::WrongKey));
        let other_master = ArchiveKey::derive(&[8u8; 32], NAME);
        assert_eq!(
            other_master.open(&blob),
            Err(SealError::Cipher),
            "the same key id, since it comes from the name alone, and another key"
        );
    }

    #[test]
    fn every_seal_takes_a_fresh_nonce() {
        let key = ArchiveKey::derive(&MASTER, NAME);
        let (a, b) = (key.seal(b"tile").unwrap(), key.seal(b"tile").unwrap());
        assert_ne!(a, b, "the same tile never seals to the same bytes");
        assert_ne!(a[8..32], b[8..32]);
    }

    #[test]
    fn an_altered_blob_does_not_open() {
        let key = ArchiveKey::derive(&MASTER, NAME);
        let blob = key.seal(b"gzipped tile").unwrap();
        for i in [0, 5, 10, 40, blob.len() - 1] {
            let mut altered = blob.clone();
            altered[i] ^= 1;
            assert!(key.open(&altered).is_err(), "byte {i}");
        }
        assert_eq!(key.open(&blob[..40]), Err(SealError::NotSealed));
        assert_eq!(
            key.open(&[0x1f, 0x8b, 0, 0]),
            Err(SealError::NotSealed),
            "gzip"
        );
        assert!(!is_sealed(&[0x1f, 0x8b]));
    }

    /// `testdata/regions/mxt1_vectors.json`, which libsodium wrote: sealing with the vector's
    /// nonce gives its blob byte for byte, and the blob opens to its plaintext.
    #[test]
    fn the_shared_vectors_seal_and_open() {
        let hex = |v: &serde_json::Value| -> Vec<u8> {
            let text = v.as_str().unwrap();
            (0..text.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
                .collect()
        };
        let cases = njord_testdata::cases("regions/mxt1_vectors.json");
        assert!(cases.len() >= 6);
        for case in cases {
            let (input, expected) = (&case["input"], &case["expected"]);
            let what = input["description"].as_str().unwrap();
            let master: [u8; 32] = base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                input["regionKeyMaster"].as_str().unwrap(),
            )
            .unwrap()
            .try_into()
            .unwrap();
            let key = ArchiveKey::derive(&master, input["archive"].as_str().unwrap());
            assert_eq!(key.key.to_vec(), hex(&expected["key"]), "{what}: key");
            assert_eq!(key.id_hex(), expected["keyId"].as_str().unwrap(), "{what}");
            let nonce: [u8; NONCE_LEN] = hex(&input["nonce"]).try_into().unwrap();
            let plaintext = hex(&input["plaintext"]);
            let blob = key.seal_with_nonce(&nonce, &plaintext).unwrap();
            assert_eq!(blob, hex(&expected["blob"]), "{what}: blob");
            assert_eq!(key.open(&blob).unwrap(), plaintext, "{what}: open");
        }
    }

    #[test]
    fn debug_shows_the_key_id_and_not_the_key() {
        let key = ArchiveKey::derive(&MASTER, NAME);
        assert_eq!(format!("{key:?}"), format!("ArchiveKey({})", key.id_hex()));
        assert_eq!(key.id_hex().len(), 8);
    }
}
