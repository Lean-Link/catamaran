//! Saved logins: the passwords, key passphrases and secret keys of the user's own connections,
//! in one file that is encrypted with a master password. It keeps nothing else: this is not a
//! password manager.
//!
//! The file is JSON that says how the key is made from the master password (Argon2id, its cost
//! and a salt), and holds the list encrypted with ChaCha20-Poly1305: the names too, so the file
//! doesn't tell which servers there are. Every save takes a new nonce. Without the master
//! password nothing can be read, and nobody can get it back.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

/// What goes into the encryption beside the list: a file of another kind doesn't open.
const KIND: &[u8] = b"catamaran saved logins 1";

/// How much work it is to make the key from the master password, which is what guessing costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Cost {
    /// 64 MiB and three passes (RFC 9106's choice for computers with less memory): about a
    /// tenth of a second.
    pub const USUAL: Cost = Cost { memory_kib: 64 << 10, passes: 3, lanes: 1 };

    /// A file may ask for less or more, within reason: not for all the memory there is.
    fn sane(self) -> bool {
        (8..=1 << 20).contains(&self.memory_kib) && (1..=64).contains(&self.passes) && (1..=16).contains(&self.lanes) && self.memory_kib >= 8 * self.lanes
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Not the master password (a file that was changed by hand looks the same).
    Wrong,
    /// The file isn't one of ours, or is from a newer version.
    Damaged(String),
    /// Reading or writing failed.
    File(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Wrong => f.write_str("That isn't the master password"),
            Trouble::Damaged(why) => write!(f, "The file of saved logins can't be read: {why}"),
            Trouble::File(why) => write!(f, "The file of saved logins: {why}"),
        }
    }
}

/// The file as it stands on the disk.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnDisk {
    what: String,
    version: u32,
    kdf: String,
    memory_kib: u32,
    passes: u32,
    lanes: u32,
    salt: String,
    nonce: String,
    data: String,
}

/// The saved logins, open: the key stays in memory until this is dropped.
pub struct Logins {
    path: PathBuf,
    key: Zeroizing<[u8; 32]>,
    salt: [u8; 16],
    cost: Cost,
    all: BTreeMap<String, Zeroizing<String>>,
}

impl Logins {
    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    /// A new, empty file under this master password. Never over one that is there.
    pub fn create(path: &Path, master: &str, cost: Cost) -> Result<Self, Trouble> {
        if master.is_empty() {
            return Err(Trouble::File("a master password is needed".into()));
        }
        if path.exists() {
            return Err(Trouble::File("there is one already".into()));
        }
        let salt = random()?;
        let new = Self { path: path.to_path_buf(), key: key(master, &salt, cost)?, salt, cost, all: BTreeMap::new() };
        new.save(&new.all)?;
        Ok(new)
    }

    pub fn open(path: &Path, master: &str) -> Result<Self, Trouble> {
        let text = fs::read_to_string(path).map_err(|e| Trouble::File(e.to_string()))?;
        let file: OnDisk = serde_json::from_str(&text).map_err(|e| Trouble::Damaged(e.to_string()))?;
        if file.version != 1 || file.kdf != "argon2id" {
            return Err(Trouble::Damaged("it was made by a newer version of Catamaran".into()));
        }
        let cost = Cost { memory_kib: file.memory_kib, passes: file.passes, lanes: file.lanes };
        let (salt, nonce, mut data) = (unhex(&file.salt), unhex(&file.nonce), unhex(&file.data).unwrap_or_default());
        let (Some(Ok(salt)), Some(Ok(nonce)), true) = (salt.map(<[u8; 16]>::try_from), nonce.map(<[u8; 12]>::try_from), cost.sane()) else {
            return Err(Trouble::Damaged("its numbers aren't what they should be".into()));
        };
        let key = key(master, &salt, cost)?;
        let plain = cipher(&key).open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(KIND), &mut data).map_err(|_| Trouble::Wrong)?;
        let list: Result<BTreeMap<String, String>, _> = serde_json::from_slice(plain);
        plain.zeroize();
        let all = list.map_err(|e| Trouble::Damaged(e.to_string()))?.into_iter().map(|(name, secret)| (name, Zeroizing::new(secret))).collect();
        Ok(Self { path: path.to_path_buf(), key, salt, cost, all })
    }

    /// The names, as they were saved.
    pub fn names(&self) -> Vec<String> {
        self.all.keys().cloned().collect()
    }

    /// Names are the connections' names, where capitals don't count.
    fn find(&self, name: &str) -> Option<&String> {
        self.all.keys().find(|k| k.to_lowercase() == name.to_lowercase())
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.find(name).map(|k| self.all[k].as_str())
    }

    pub fn set(&mut self, name: &str, secret: &str) -> Result<(), Trouble> {
        let mut all = self.all.clone();
        if let Some(old) = self.find(name) {
            all.remove(old);
        }
        all.insert(name.to_string(), Zeroizing::new(secret.to_string()));
        self.keep(all)
    }

    /// Nothing there is fine.
    pub fn forget(&mut self, name: &str) -> Result<(), Trouble> {
        let Some(old) = self.find(name).cloned() else { return Ok(()) };
        let mut all = self.all.clone();
        all.remove(&old);
        self.keep(all)
    }

    /// Moves a login along when its connection gets another name.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), Trouble> {
        let Some(old) = self.find(from).cloned() else { return Ok(()) };
        let mut all = self.all.clone();
        let secret = all.remove(&old).unwrap();
        if let Some(other) = all.keys().find(|k| k.to_lowercase() == to.to_lowercase()).cloned() {
            all.remove(&other);
        }
        all.insert(to.to_string(), secret);
        self.keep(all)
    }

    /// Another master password: a new salt and key, and the file written again.
    pub fn change_master(&mut self, master: &str) -> Result<(), Trouble> {
        if master.is_empty() {
            return Err(Trouble::File("a master password is needed".into()));
        }
        let salt = random()?;
        let before = (std::mem::replace(&mut self.key, key(master, &salt, self.cost)?), std::mem::replace(&mut self.salt, salt));
        self.save(&self.all).inspect_err(|_| (self.key, self.salt) = before)
    }

    /// The list is changed in memory only once it is on the disk.
    fn keep(&mut self, all: BTreeMap<String, Zeroizing<String>>) -> Result<(), Trouble> {
        self.save(&all)?;
        self.all = all;
        Ok(())
    }

    fn save(&self, all: &BTreeMap<String, Zeroizing<String>>) -> Result<(), Trouble> {
        let list: BTreeMap<&str, &str> = all.iter().map(|(name, secret)| (name.as_str(), secret.as_str())).collect();
        let mut data = Zeroizing::new(serde_json::to_vec(&list).map_err(|e| Trouble::File(e.to_string()))?);
        let nonce: [u8; 12] = random()?;
        cipher(&self.key).seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(KIND), &mut *data).map_err(|_| Trouble::File("it couldn't be encrypted".into()))?;
        let file = OnDisk {
            what: "Catamaran: the saved logins of your connections, encrypted with your master password".into(),
            version: 1,
            kdf: "argon2id".into(),
            memory_kib: self.cost.memory_kib,
            passes: self.cost.passes,
            lanes: self.cost.lanes,
            salt: hex(&self.salt),
            nonce: hex(&nonce),
            data: hex(&data),
        };
        let text = serde_json::to_string_pretty(&file).map_err(|e| Trouble::File(e.to_string()))?;
        // Beside the file first, then in its place: a save that breaks off leaves the old one whole.
        let beside = self.path.with_extension("new");
        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut options = fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let mut f = options.open(&beside)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            fs::rename(&beside, &self.path)
        };
        write().map_err(|e| {
            let _ = fs::remove_file(&beside);
            Trouble::File(e.to_string())
        })
    }
}

fn cipher(key: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("a key of 32 bytes"))
}

fn key(master: &str, salt: &[u8], cost: Cost) -> Result<Zeroizing<[u8; 32]>, Trouble> {
    let params = argon2::Params::new(cost.memory_kib, cost.passes, cost.lanes, Some(32)).map_err(|e| Trouble::Damaged(e.to_string()))?;
    let mut key = Zeroizing::new([0; 32]);
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(master.as_bytes(), salt, &mut *key)
        .map_err(|e| Trouble::File(format!("the key couldn't be made ({e})")))?;
    Ok(key)
}

fn random<const N: usize>() -> Result<[u8; N], Trouble> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| Trouble::File("this computer gave no random numbers".into()))?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (text.len() % 2 == 0 && text.is_ascii()).then(|| (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16)).collect::<Result<_, _>>().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUICK: Cost = Cost { memory_kib: 64, passes: 1, lanes: 1 };

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("catamaran-logins-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("deeper").join("saved-logins.json")
    }

    #[test]
    fn kept_and_found_again() {
        let path = scratch("kept");
        assert!(!Logins::exists(&path));
        let mut l = Logins::create(&path, "hunter22", QUICK).unwrap();
        l.set("My Server", "tr\u{e9}sor \"quoted\"").unwrap();
        l.set("store", "zuf+hidden/key").unwrap();
        assert_eq!((l.get("my server"), l.get("STORE"), l.get("other")), (Some("tr\u{e9}sor \"quoted\""), Some("zuf+hidden/key"), None));
        drop(l);

        // Nothing of it stands in the file, not even the names.
        let text = fs::read_to_string(&path).unwrap();
        for hidden in ["My Server", "store", "quoted", "hidden", "hunter"] {
            assert!(!text.contains(hidden) && !text.contains(&hex(hidden.as_bytes())), "{hidden} in {text}");
        }
        assert!(matches!(Logins::open(&path, "Hunter22"), Err(Trouble::Wrong)));
        assert!(matches!(Logins::open(&path, ""), Err(Trouble::Wrong)));
        assert!(matches!(Logins::create(&path, "another", QUICK), Err(Trouble::File(_))), "never over one that is there");
        assert!(matches!(Logins::create(&scratch("empty"), "", QUICK), Err(Trouble::File(_))));

        let mut l = Logins::open(&path, "hunter22").unwrap();
        assert_eq!(l.names(), ["My Server", "store"]);
        // The same name in other capitals is the same login; renaming takes the place of what is there.
        l.set("MY SERVER", "newer").unwrap();
        assert_eq!((l.names(), l.get("my server")), (vec!["MY SERVER".to_string(), "store".to_string()], Some("newer")));
        l.rename("my server", "Store").unwrap();
        assert_eq!((l.names(), l.get("store")), (vec!["Store".to_string()], Some("newer")));
        l.rename("nothing", "x").unwrap();
        l.forget("STORE").unwrap();
        l.forget("STORE").unwrap();
        assert!(l.names().is_empty());
        assert!(Logins::open(&path, "hunter22").unwrap().names().is_empty());
        assert!(!path.with_extension("new").exists());
    }

    #[test]
    fn every_save_looks_different_and_a_changed_file_stays_shut() {
        let path = scratch("changed");
        let mut l = Logins::create(&path, "master", QUICK).unwrap();
        l.set("a", "one").unwrap();
        let first: OnDisk = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        l.set("a", "one").unwrap();
        let second: OnDisk = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(first.nonce != second.nonce && first.data != second.data && first.salt == second.salt);

        // One bit of the list turned over, the salt of another file, a cost that isn't one.
        let flip = |text: &str| format!("{}{}", &text[..text.len() - 1], if text.ends_with('0') { '1' } else { '0' });
        let write = |change: &dyn Fn(&mut OnDisk)| {
            let mut file: OnDisk = serde_json::from_str(&serde_json::to_string(&second).unwrap()).unwrap();
            change(&mut file);
            fs::write(&path, serde_json::to_string(&file).unwrap()).unwrap();
            Logins::open(&path, "master").err()
        };
        assert_eq!(write(&|f| f.data = flip(&f.data)), Some(Trouble::Wrong));
        assert_eq!(write(&|f| f.salt = flip(&f.salt)), Some(Trouble::Wrong));
        assert_eq!(write(&|f| f.nonce = flip(&f.nonce)), Some(Trouble::Wrong));
        assert_eq!(write(&|f| f.passes += 1), Some(Trouble::Wrong));
        assert!(matches!(write(&|f| f.memory_kib = u32::MAX), Some(Trouble::Damaged(_))), "never all the memory there is");
        assert!(matches!(write(&|f| f.salt = "xyz".into()), Some(Trouble::Damaged(_))));
        assert!(matches!(write(&|f| f.version = 2), Some(Trouble::Damaged(_))));
        assert_eq!(write(&|_| {}), None);
        fs::write(&path, "not ours").unwrap();
        assert!(matches!(Logins::open(&path, "master"), Err(Trouble::Damaged(_))));
        assert!(matches!(Logins::open(&scratch("none"), "master"), Err(Trouble::File(_))));
    }

    #[test]
    fn another_master_password() {
        let path = scratch("master");
        let mut l = Logins::create(&path, "first", QUICK).unwrap();
        l.set("a", "one").unwrap();
        assert!(matches!(l.change_master(""), Err(Trouble::File(_))));
        l.change_master("second").unwrap();
        l.set("b", "two").unwrap();
        assert!(matches!(Logins::open(&path, "first"), Err(Trouble::Wrong)));
        let l = Logins::open(&path, "second").unwrap();
        assert_eq!((l.get("a"), l.get("b")), (Some("one"), Some("two")));
    }

    #[test]
    fn the_usual_cost() {
        let path = scratch("usual");
        let started = std::time::Instant::now();
        Logins::create(&path, "master", Cost::USUAL).unwrap().set("a", "one").unwrap();
        assert_eq!(Logins::open(&path, "master").unwrap().get("a"), Some("one"));
        println!("made the key twice in {:?}", started.elapsed());
        let file: OnDisk = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((file.memory_kib, file.passes, file.lanes, file.kdf.as_str()), (65536, 3, 1, "argon2id"));
    }
}
