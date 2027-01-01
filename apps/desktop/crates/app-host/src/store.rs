//! Our app store as a folder of files on a web server (#AOS-5): `store.json`
//! (what there is) and each package as `<id>.app.json`, all under one
//! `SHA256SUMS.txt` with its signature, made and checked exactly like a
//! release of the desktop app (`.github/actions/updater-feed`, [`updater`]),
//! with the same key. A build without a key has no store.
//!
//! An installed package is a file in the apps folder ([`crate::save::apps_dir`]),
//! which arcOS's shell watches: it starts, replaces or stops the app. Errors
//! are sentences for the person; the log has the reason.

use std::path::{Path, PathBuf};

use eui_core::host::convert::package_id7;
use eui_core::host::{supported_catalog_ids, validate_package};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use updater::is_newer;

pub const STORE_URL: &str = "https://agentremotecontrols.com/store";
const LIST: &str = "store.json";

/// One app the store offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    /// The name of its first screen's icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl Package {
    /// Is this a later version than `other`?
    pub fn is_newer(&self, other: &Package) -> bool {
        is_newer(&self.version, &other.version)
    }
}

#[derive(Serialize, Deserialize)]
struct List {
    packages: Vec<Package>,
}

/// The store as it is now; its signature holds.
pub struct Store {
    url: String,
    key: String,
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
        let key = key.ok_or("This version of arcOS has no store.")?;
        let url = url.trim_end_matches('/').to_string();
        let get = |name: &str| updater::fetch_bytes_once(&format!("{url}/{name}")).map_err(|e| said(UNREACHABLE, format!("{e:#}")));
        let (sums, signature) = (get(updater::SUMS_ASSET)?, get(updater::SIG_ASSET)?);
        updater::verify_sums_signature(&sums, std::str::from_utf8(&signature).ok(), Some(key)).map_err(|e| said(NOT_OURS, format!("{e:#}")))?;
        let sums = String::from_utf8(sums).map_err(|e| said(NOT_OURS, e))?;
        let list: List = serde_json::from_slice(&fetch(&url, &sums, LIST)?).map_err(|e| said(NOT_OURS, e))?;
        Ok(Store { url, key: key.to_string(), sums, packages: list.packages })
    }

    /// The package file of `id`, whole and checked.
    fn download(&self, id: &str) -> Result<Vec<u8>, String> {
        let offered = self.packages.iter().find(|p| p.id == id).ok_or("The store no longer has this app.")?;
        let bytes = fetch(&self.url, &self.sums, &file_name(id))?;
        // Signed, so it is a good package: what does not read is too new for this computer.
        let package = read(&bytes).map_err(|e| said(&too_new(&offered.name), e))?;
        if package != *offered {
            return Err(said(NOT_OURS, format!("the list has {offered:?}, the file {package:?}")));
        }
        Ok(bytes)
    }

    /// Installs `id` into `dir`, or updates it there; what is as new stays.
    /// The store may have changed since it was opened: it is read again
    /// before the person hears of an error.
    pub fn install(&mut self, dir: &Path, id: &str) -> Result<(), String> {
        let bytes = match self.download(id) {
            Ok(bytes) => bytes,
            Err(_) => {
                *self = Store::open_at(&self.url, Some(&self.key))?;
                self.download(id)?
            }
        };
        let version = read(&bytes)?.version;
        if installed(dir, id).is_some_and(|there| !is_newer(&version, &there)) {
            return Ok(());
        }
        crate::save::write(&dir.join(file_name(id)), &bytes).map_err(|e| said("The app could not be saved.", e))
    }
}

/// The version of `id` in `dir`.
pub fn installed(dir: &Path, id: &str) -> Option<String> {
    let file: Value = serde_json::from_slice(&std::fs::read(path(dir, id)?).ok()?).ok()?;
    Some(file["packageVersion"].as_str()?.to_string())
}

/// The packages in `dir`, by name; an app the user saved is none.
pub fn all_installed(dir: &Path) -> Vec<Package> {
    let mut packages: Vec<Package> = files(dir).filter(|(file, package)| *file == file_name(&package.id) && !crate::save::is_saved(&package.id)).map(|(_, package)| package).collect();
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    packages
}

/// The apps arcOS brings itself, in `dir`; their files have short names.
pub fn built_in(dir: &Path) -> Vec<Package> {
    files(dir).map(|(_, package)| package).collect()
}

/// The files in `dir` by name, with what each says about itself.
fn files(dir: &Path) -> impl Iterator<Item = (String, Package)> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|file| {
        let package = named(&serde_json::from_slice(&std::fs::read(file.path()).ok()?).ok()?);
        Some((file.file_name().into_string().ok()?, package))
    })
}

/// Takes the package `id` of [`all_installed`] out of `dir`, no other file.
/// Its data stays for when it is installed again.
pub fn remove(dir: &Path, id: &str) -> Result<(), String> {
    if !all_installed(dir).iter().any(|p| p.id == id) {
        return Ok(());
    }
    std::fs::remove_file(dir.join(file_name(id))).map_err(|e| said("The app could not be removed.", e))
}

/// The store did not answer.
pub const UNREACHABLE: &str = "Can't reach the extension store.";

/// The store has the package `name`, but this arcOS can't run it.
pub fn too_new(name: &str) -> String {
    format!("{name} needs a newer version of arcOS.")
}

const NOT_OURS: &str = "The store could not be checked, so nothing was installed.";

/// What the person reads; why goes to the log.
fn said(sentence: &str, why: impl std::fmt::Display) -> String {
    log::warn!("store: {why}");
    sentence.to_string()
}

/// The file of `id` in `dir`; `None` = no id, which might name another file.
fn path(dir: &Path, id: &str) -> Option<PathBuf> {
    (package_id7(id) == id).then(|| dir.join(file_name(id)))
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
    let bytes = updater::fetch_bytes_once(&format!("{url}/{name}")).map_err(|e| said(UNREACHABLE, format!("{e:#}")))?;
    updater::verify_sha256_of(&bytes[..], sums, name).map_err(|e| said(NOT_OURS, format!("{e:#}")))?;
    Ok(bytes)
}

/// What a package file says about itself.
fn named(file: &Value) -> Package {
    let text = |key: &str| file[key].as_str().unwrap_or_default().to_string();
    let icon = file["body"]["screens"][0]["icon"].as_str().map(String::from);
    Package { id: text("id"), name: text("name"), description: text("description"), version: text("packageVersion"), icon }
}

/// What a package file holds; `Err` = this computer could not run it.
fn read(bytes: &[u8]) -> Result<Package, String> {
    let file: Value = serde_json::from_slice(bytes).map_err(|e| format!("not an app package: {e}"))?;
    let package = named(&file);
    // The id names the file.
    if package.id.is_empty() || package_id7(&package.id) != package.id || package.name.is_empty() || package.version.is_empty() {
        return Err("a package needs an id, a name and a version".into());
    }
    // `is_newer` compares three numbers.
    if package.version.split('.').count() > 3 || !package.version.split('.').all(|part| part.parse::<u64>().is_ok()) {
        return Err(format!("the version {} is not up to three numbers with dots, so no update would be found", package.version));
    }
    if crate::save::is_saved(&package.id) {
        return Err(format!("{} is the id of an app the user saved", package.id));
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
        assert_eq!(store.packages, [Package { id: "hello".into(), name: "Hello".into(), description: "Says hello.".into(), version: "1.2.0".into(), icon: None }]);
        assert_eq!(store.download("hello").unwrap(), std::fs::read(sample().join("hello.app.json")).unwrap());
        assert!(store.download("../hello").is_err());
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
        assert_eq!(err, NOT_OURS);
    }

    #[test]
    fn a_list_that_says_another_version_than_the_file_is_refused() {
        let (_dir, url) = served(|_| ());
        let mut store = Store::open_at(&url, Some(KEY)).unwrap();
        store.packages[0].version = "1.3.0".into();
        assert_eq!(store.download("hello").unwrap_err(), NOT_OURS);
    }

    #[test]
    fn a_release_signed_with_the_same_key_is_no_store() {
        // A release's sums name no store.json.
        let sums = "aa11  asset-a.bin\nbb22  asset-b.bin\n";
        let (_dir, url) = served(|_| ());
        assert_eq!(fetch(&url, sums, LIST).unwrap_err(), NOT_OURS);
    }

    #[test]
    fn an_app_is_installed_updated_and_removed() {
        let (_dir, url) = served(|_| ());
        let mut store = Store::open_at(&url, Some(KEY)).unwrap();
        let apps = tempfile::tempdir().unwrap();
        let (apps, file) = (apps.path().join("apps"), apps.path().join("apps/hello.app.json"));
        assert_eq!(installed(&apps, "hello"), None);
        store.install(&apps, "hello").unwrap();
        let signed = std::fs::read_to_string(sample().join("hello.app.json")).unwrap();
        assert_eq!((std::fs::read_to_string(&file).unwrap(), installed(&apps, "hello")), (signed.clone(), Some("1.2.0".into())));

        for (there, after) in [("1.1.9", "1.2.0"), ("1.10.0", "1.10.0")] {
            std::fs::write(&file, signed.replace("1.2.0", there)).unwrap();
            store.install(&apps, "hello").unwrap();
            assert_eq!(installed(&apps, "hello").as_deref(), Some(after), "over {there}");
        }

        for saved in ["saved-lamp", "saved"] {
            std::fs::write(apps.join(file_name(saved)), signed.replace("\"hello\"", &format!("\"{saved}\""))).unwrap();
        }
        std::fs::write(apps.join("mine.app.json"), &signed).unwrap();
        assert_eq!(all_installed(&apps).iter().map(|p| (p.id.as_str(), p.version.as_str())).collect::<Vec<_>>(), [("hello", "1.10.0")], "no saved app, no file of another name");
        for other in ["saved-lamp", "saved", "mine"] {
            remove(&apps, other).unwrap();
            assert!(apps.join(file_name(other)).exists(), "{other} is not the store's to remove");
            std::fs::remove_file(apps.join(file_name(other))).unwrap();
        }

        remove(&apps, "hello").unwrap();
        remove(&apps, "hello").unwrap();
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 0);
        std::fs::write(apps.join("../other.app.json"), &signed).unwrap();
        remove(&apps, "../other").unwrap();
        assert!(apps.join("../other.app.json").exists(), "an id names no other file");
    }

    #[test]
    fn a_store_that_changed_while_it_was_open_is_read_again() {
        let (_dir, url) = served(|_| ());
        let mut store = Store::open_at(&url, Some(KEY)).unwrap();
        store.sums = store.sums.replace("hello.app.json", "before.app.json");
        let apps = tempfile::tempdir().unwrap();
        store.install(apps.path(), "hello").unwrap();
        store.packages[0].id = "gone".into();
        assert_eq!(store.install(apps.path(), "gone").unwrap_err(), "The store no longer has this app.");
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
        for saved in ["saved-hello", "saved"] {
            std::fs::write(from.path().join("again.app.json"), std::fs::read_to_string(sample().join("hello.app.json")).unwrap().replace("\"hello\"", &format!("\"{saved}\""))).unwrap();
            assert!(refused().contains("the user saved"), "{saved}");
        }
        for version in ["v2", "1.2.0.1"] {
            std::fs::write(from.path().join("again.app.json"), std::fs::read_to_string(sample().join("hello.app.json")).unwrap().replace("1.2.0", version)).unwrap();
            assert!(refused().contains(&format!("the version {version} ")));
        }
    }

    #[test]
    fn our_own_apps_can_be_offered() {
        let (ours, to) = (Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ede/apps"), tempfile::tempdir().unwrap());
        let apps = build(&ours, to.path()).unwrap();
        let weather = apps.iter().find(|app| app.id == "at-exponential-weather").unwrap();
        assert_eq!(weather.icon.as_deref(), Some("cloud"));
        let list: List = serde_json::from_slice(&std::fs::read(to.path().join(LIST)).unwrap()).unwrap();
        assert_eq!(list.packages, apps);
        assert!(built_in(&ours).contains(weather));
        // arcOS's shell lets a file of the same name win whatever its version
        // (`scan_installed`), so none of ours is named as the store names it.
        assert_eq!(all_installed(&ours), []);
    }
}
