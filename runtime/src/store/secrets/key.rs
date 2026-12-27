//! The key that seals secrets, and the file it is in.

use crate::domain::{SecretName, SecretValue};
use anyhow::{Context, Result, anyhow, bail};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    digest,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

const LENGTH: usize = 32;

/// How the name of a file ends that is not the key file yet.
const NEXT: &str = ".next";

/// A key for AES-256-GCM.
#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; LENGTH]);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({})", self.id())
    }
}

impl Key {
    pub fn random() -> Result<Self> {
        Ok(Self(random()?))
    }

    /// Names the key in the database without telling anything about it.
    pub fn id(&self) -> String {
        let mut named = b"amaru-runtime key id\0".to_vec();
        named.extend(self.0);
        hex(&digest::digest(&digest::SHA256, &named).as_ref()[..8])
    }

    /// Seal the value of `name`: a random nonce, and then the sealed bytes.
    /// It opens only as the value of the same name.
    pub fn seal(&self, name: &SecretName, value: &SecretValue) -> Result<Vec<u8>> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let mut bytes = value.reveal().as_bytes().to_vec();
        self.cipher()?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(bound_to(name)),
                &mut bytes,
            )
            .map_err(|_| anyhow!("cannot encrypt the secret {name}"))?;
        Ok([nonce.as_slice(), &bytes].concat())
    }

    pub fn open(&self, name: &SecretName, sealed: &[u8]) -> Result<SecretValue> {
        let opened = || {
            let (nonce, bytes) = sealed.split_first_chunk::<NONCE_LEN>()?;
            let mut bytes = bytes.to_vec();
            let nonce = Nonce::assume_unique_for_key(*nonce);
            let cipher = self.cipher().ok()?;
            let value = cipher.open_in_place(nonce, Aad::from(bound_to(name)), &mut bytes);
            SecretValue::new(String::from_utf8(value.ok()?.to_vec()).ok()?)
        };
        opened().with_context(|| {
            format!("the record of the secret {name} was changed or damaged; set the secret again")
        })
    }

    fn cipher(&self) -> Result<LessSafeKey> {
        let key = UnboundKey::new(&AES_256_GCM, &self.0);
        Ok(LessSafeKey::new(key.map_err(|_| anyhow!("bad key"))?))
    }
}

/// What a sealed value belongs to.
fn bound_to(name: &SecretName) -> Vec<u8> {
    format!("amaru-runtime secret v1\0{name}").into_bytes()
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    let filled = SystemRandom::new().fill(&mut bytes);
    filled.map_err(|_| anyhow!("the system gives no random numbers"))?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The file with the key: one line of 64 hexadecimal digits. While the key
/// changes it has two, the new one first.
#[derive(Clone, Debug)]
pub struct KeyFile(PathBuf);

impl KeyFile {
    pub fn new(path: &Path) -> Self {
        Self(path.to_owned())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The keys in the file; `None` when there is no file.
    pub fn read(&self) -> Result<Option<Vec<Key>>> {
        let place = self.0.display();
        let mode = match fs::metadata(&self.0) {
            Ok(file) => file.permissions().mode(),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("cannot read the key file {place}")),
        };
        if mode & 0o077 != 0 {
            bail!("others can read the key file {place}: run chmod 600 on it");
        }
        let text = fs::read_to_string(&self.0);
        let text = text.with_context(|| format!("cannot read the key file {place}"))?;
        let keys: Option<Vec<Key>> = text.lines().map(parse).collect();
        match keys {
            Some(keys) if !keys.is_empty() => Ok(Some(keys)),
            _ => bail!(
                "the key file {place} is damaged. Restore it from its backup. If there is none, \
                 delete the file and run `amaru-runtime secrets forget-all --yes`, which deletes \
                 the secrets, and set them again"
            ),
        }
    }

    /// Make the file with a new key. When another process made it first, its
    /// key is the one.
    pub fn create(&self) -> Result<Key> {
        let next = self.write_next(&[Key::random()?])?;
        // Unlike a rename, a link never replaces a file.
        let linked = fs::hard_link(&next, &self.0);
        fs::remove_file(&next)?;
        match linked {
            Err(e) if e.kind() != ErrorKind::AlreadyExists => {
                return Err(e).with_context(|| format!("cannot make {}", self.0.display()));
            }
            _ => self.sync_folder()?,
        }
        let keys = self.read()?.context("the key file is gone again")?;
        keys.into_iter().next().context("the key file is empty")
    }

    /// Put `keys` in place of what the file has: all of it or nothing. Of a
    /// symbolic link, the file it points to is replaced and not the link.
    pub fn replace(&self, keys: &[Key]) -> Result<()> {
        let file = fs::canonicalize(&self.0);
        let file = file.with_context(|| format!("cannot find {}", self.0.display()))?;
        Self(file).replace_file(keys)
    }

    fn replace_file(&self, keys: &[Key]) -> Result<()> {
        let next = self.write_next(keys)?;
        if let Err(e) = fs::rename(&next, &self.0) {
            // It has keys in it. The first error is the one to report.
            let _ = fs::remove_file(&next);
            return Err(e).with_context(|| format!("cannot replace {}", self.0.display()));
        }
        self.remove_leftovers()?;
        self.sync_folder()
    }

    /// Remove what a process that was killed in `write_next` left: it can have
    /// a key that is not used any more.
    fn remove_leftovers(&self) -> Result<()> {
        let file = self.0.file_name().context("the key file has no name")?;
        let start = format!("{}.", file.to_string_lossy());
        for entry in fs::read_dir(self.folder()?)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let id = name.strip_prefix(&start).and_then(|n| n.strip_suffix(NEXT));
            if id.is_some_and(|id| id.parse::<u32>().is_ok()) {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Write `keys` to a file next to this one, and to the disk.
    fn write_next(&self, keys: &[Key]) -> Result<PathBuf> {
        let mut name = self.0.clone().into_os_string();
        name.push(format!(".{}{NEXT}", std::process::id()));
        let next = PathBuf::from(name);
        let write = || {
            // One that a killed process left could have other rights.
            match fs::remove_file(&next) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let mut options = OpenOptions::new();
            let mut file = options
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&next)?;
            for key in keys {
                writeln!(file, "{}", hex(&key.0))?;
            }
            file.sync_all()
        };
        write().with_context(|| format!("cannot write the key file {}", next.display()))?;
        Ok(next)
    }

    fn folder(&self) -> Result<&Path> {
        self.0.parent().context("the key file has no folder")
    }

    fn sync_folder(&self) -> Result<()> {
        Ok(File::open(self.folder()?)?.sync_all()?)
    }
}

fn parse(line: &str) -> Option<Key> {
    let digits = line.trim().as_bytes();
    if digits.len() != LENGTH * 2 {
        return None;
    }
    let mut key = [0; LENGTH];
    for (byte, pair) in key.iter_mut().zip(digits.chunks(2)) {
        let pair = std::str::from_utf8(pair).ok()?;
        // `from_str_radix` takes a sign too.
        if !pair.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        *byte = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(Key(key))
}
