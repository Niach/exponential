//! Our app store as a folder of files on a web server (#AOS-5): `store.json`
//! (what there is) and each package as `<id>.app.json`, all under one
//! `SHA256SUMS.txt` with its signature, made and checked exactly like a
//! release of the desktop app (`.github/actions/updater-feed`, [`updater`]),
//! with the same key. A build without a key has no store.

use std::path::Path;

use eui_core::host::convert::package_id7;
use eui_core::host::{supported_catalog_ids, validate_package};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const STORE_URL: &str = "https://agentremotecontrols.com/store";
const LIST: &str = "store.json";

/// One app the store offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
}

#[derive(Serialize, Deserialize)]
struct List {
    packages: Vec<Package>,
}

/// The store as it is now; its signature holds.
pub struct Store {
    url: String,
    sums: String,
    pub packages: Vec<Package>,
}

impl Store {
    /// The store of this build (`$EDE_STORE_URL`, else [`STORE_URL`]). Blocks on the network.
    pub fn open() -> Result<Store, String> {
        let url = std::env::var("EDE_STORE_URL").ok().filter(|url| !url.is_empty());
        Store::open_at(url.as_deref().unwrap_or(STORE_URL), updater::pinned_pubkey())
    }

    /// The store at `url`, signed with `key`.
    pub fn open_at(url: &str, key: Option<&str>) -> Result<Store, String> {
        let key = key.ok_or("This build has no key to check the store with.")?;
        let url = url.trim_end_matches('/').to_string();
        let sums = updater::fetch_verified_sums_with(&format!("{url}/{}", updater::SUMS_ASSET), Some(&format!("{url}/{}", updater::SIG_ASSET)), Some(key)).map_err(|e| format!("{e:#}"))?;
        let list: List = serde_json::from_slice(&fetch(&url, &sums, LIST)?).map_err(|e| format!("{LIST}: {e}"))?;
        Ok(Store { url, sums, packages: list.packages })
    }

    /// The package file of `id`, whole and checked.
    pub fn download(&self, id: &str) -> Result<Vec<u8>, String> {
        let offered = self.packages.iter().find(|p| p.id == id).ok_or_else(|| format!("The store has no {id}."))?;
        let bytes = fetch(&self.url, &self.sums, &file_name(id))?;
        match read(&bytes)? {
            package if package == *offered => Ok(bytes),
            package => Err(format!("The store lists {id} {}, but its file is {} {}.", offered.version, package.id, package.version)),
        }
    }
}

/// Writes the store's folder for the packages (`*.app.json`) in `from` into
/// the empty `to`; what is left to do is to sign it.
pub fn build(from: &Path, to: &Path) -> Result<Vec<Package>, String> {
    let io = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(to).map_err(io)?;
    if std::fs::read_dir(to).map_err(io)?.next().is_some() {
        return Err(format!("{} is not empty", to.display()));
    }
    let mut packages: Vec<Package> = Vec::new();
    for entry in std::fs::read_dir(from).map_err(io)? {
        let path = entry.map_err(io)?.path();
        if !path.to_string_lossy().ends_with(".app.json") {
            continue;
        }
        let bytes = std::fs::read(&path).map_err(io)?;
        let package = read(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if packages.iter().any(|p| p.id == package.id) {
            return Err(format!("{}: there is already a package {}", path.display(), package.id));
        }
        std::fs::write(to.join(file_name(&package.id)), bytes).map_err(io)?;
        packages.push(package);
    }
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    let list = serde_json::to_vec_pretty(&List { packages: packages.clone() }).map_err(|e| e.to_string())?;
    std::fs::write(to.join(LIST), list).map_err(io)?;
    Ok(packages)
}

fn file_name(id: &str) -> String {
    format!("{id}.app.json")
}

fn fetch(url: &str, sums: &str, name: &str) -> Result<Vec<u8>, String> {
    let bytes = updater::fetch_bytes(&format!("{url}/{name}")).map_err(|e| format!("{e:#}"))?;
    updater::verify_sha256_of(&bytes[..], sums, name).map_err(|e| format!("{e:#}"))?;
    Ok(bytes)
}

/// What a package file holds; `Err` = this computer could not run it.
fn read(bytes: &[u8]) -> Result<Package, String> {
    let file: Value = serde_json::from_slice(bytes).map_err(|e| format!("not an app package: {e}"))?;
    let text = |key: &str| file[key].as_str().unwrap_or_default().to_string();
    let package = Package { id: text("id"), name: text("name"), description: text("description"), version: text("packageVersion") };
    // The id names the file.
    if package.id.is_empty() || package_id7(&package.id) != package.id || package.name.is_empty() || package.version.is_empty() {
        return Err("a package needs an id, a name and a version".into());
    }
    let view = eengine_plan::view(&file, &package.id, &[]).map_err(|e| format!("not a valid app: {e:?}"))?;
    match validate_package(&view, &supported_catalog_ids::<&str>(&[])).first() {
        Some(issue) => Err(format!("{} ({})", issue.message, issue.path)),
        None => Ok(package),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::path::PathBuf;

    /// `fixtures/store` was signed by `updater-feed` with this key, made for it and thrown away.
    const KEY: &str = "RWS6HFOdruzhJ3M4dM9QRpvQjutHT0/U6PS7A8TktLWlvpleioG3nZtD";
    const OTHER_KEY: &str = "RWRRBEFNvlEu22NyHZg6KvyFpD5FWe5N/2lx0j3XrAzdb+UBlptio0Ke";

    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/store")
    }

    /// The sample in a folder of its own, served; `change` may spoil it first.
    fn served(change: impl FnOnce(&Path)) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        for file in std::fs::read_dir(sample()).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), dir.path().join(file.file_name())).unwrap();
        }
        change(dir.path());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (url, root) = (format!("http://{}/store", listener.local_addr().unwrap()), dir.path().to_path_buf());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let asked = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or_default().trim_start_matches("/store/").to_string();
                let (status, body) = std::fs::read(root.join(asked)).map_or(("404 Not Found", Vec::new()), |body| ("200 OK", body));
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|()| stream.write_all(&body));
            }
        });
        (dir, url)
    }

    #[test]
    fn a_signed_store_lists_and_gives_its_packages() {
        let (_dir, url) = served(|_| ());
        let store = Store::open_at(&format!("{url}/"), Some(KEY)).unwrap();
        assert_eq!(store.packages, [Package { id: "hello".into(), name: "Hello".into(), description: "Says hello.".into(), version: "1.2.0".into() }]);
        assert_eq!(store.download("hello").unwrap(), std::fs::read(sample().join("hello.app.json")).unwrap());
        assert_eq!(store.download("../hello").unwrap_err(), "The store has no ../hello.");
    }

    #[test]
    fn what_the_key_did_not_sign_is_refused() {
        let (_dir, url) = served(|_| ());
        assert!(Store::open_at(&url, None).is_err(), "no key, no store");
        assert!(Store::open_at(&url, Some(OTHER_KEY)).is_err(), "another key");
        let spoil = |name: &'static str| move |dir: &Path| { let mut bytes = std::fs::read(dir.join(name)).unwrap(); bytes.push(b'\n'); std::fs::write(dir.join(name), bytes).unwrap() };
        for name in ["store.json", "SHA256SUMS.txt"] {
            let (_dir, url) = served(spoil(name));
            assert!(Store::open_at(&url, Some(KEY)).is_err(), "{name} was changed");
        }
        let (_dir, url) = served(|dir| std::fs::remove_file(dir.join("SHA256SUMS.txt.minisig")).unwrap());
        assert!(Store::open_at(&url, Some(KEY)).is_err(), "no signature");
        let (_dir, url) = served(spoil("hello.app.json"));
        let err = Store::open_at(&url, Some(KEY)).unwrap().download("hello").unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
    }

    #[test]
    fn a_list_that_says_another_version_than_the_file_is_refused() {
        let (_dir, url) = served(|_| ());
        let mut store = Store::open_at(&url, Some(KEY)).unwrap();
        store.packages[0].version = "1.3.0".into();
        assert_eq!(store.download("hello").unwrap_err(), "The store lists hello 1.3.0, but its file is hello 1.2.0.");
    }

    #[test]
    fn a_release_signed_with_the_same_key_is_no_store() {
        // A release's sums name no store.json.
        let sums = "aa11  asset-a.bin\nbb22  asset-b.bin\n";
        let (_dir, url) = served(|_| ());
        assert!(fetch(&url, sums, LIST).unwrap_err().contains("not listed"));
    }

    #[test]
    fn building_makes_the_folder_that_is_signed() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::copy(sample().join("hello.app.json"), from.path().join("any-name.app.json")).unwrap();
        std::fs::write(from.path().join("README.md"), "no package").unwrap();
        build(from.path(), to.path()).unwrap();
        assert_eq!(std::fs::read_dir(to.path()).unwrap().count(), 2);
        for name in ["store.json", "hello.app.json"] {
            assert_eq!(std::fs::read(to.path().join(name)).unwrap(), std::fs::read(sample().join(name)).unwrap(), "{name}");
        }
        assert!(build(from.path(), to.path()).unwrap_err().ends_with("is not empty"));
        let refused = || build(from.path(), tempfile::tempdir().unwrap().path()).unwrap_err();
        std::fs::copy(sample().join("hello.app.json"), from.path().join("again.app.json")).unwrap();
        assert!(refused().ends_with("there is already a package hello"));
        let broken = std::fs::read_to_string(sample().join("hello.app.json")).unwrap().replace("\"Heading\"", "\"Hologram\"");
        std::fs::write(from.path().join("again.app.json"), broken.replace("\"hello\"", "\"broken\"")).unwrap();
        assert!(refused().contains("again.app.json"));
    }

    #[test]
    fn our_own_apps_can_be_offered() {
        let to = tempfile::tempdir().unwrap();
        let apps = build(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ede/apps"), to.path()).unwrap();
        assert!(apps.iter().any(|app| app.id == "at-exponential-weather"), "{apps:?}");
    }
}
