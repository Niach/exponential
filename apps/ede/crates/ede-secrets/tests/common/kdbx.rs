//! Throwaway KeePass XML for the keepassxc-cli tests: the two scenarios
//! measured on 2.8.0 (`tests/data/keepassxc-2.8.0-*.txt` are their merge
//! outputs). UUID n = `00000000-0000-0000-0000-<n in hex>`. Every value is
//! a placeholder.

pub const T0: &str = "2026-01-01T00:00:00Z";
pub const T1: &str = "2026-02-01T00:00:00Z";
pub const T2: &str = "2026-03-01T00:00:00Z";
pub const T3: &str = "2026-04-01T00:00:00Z";

/// A title with a quote, a slash, double quotes and a line break.
pub const WEIRD: &str = "We'ird / \"ti\ntle\"";
/// A group name with a slash, quotes and a line break.
pub const WEIRD_GROUP: &str = "G/'q'\nz";
pub const ATTACHMENT: &[u8] = b"hello";
pub const OTP: &str = "otpauth://totp/throwaway?secret=JBSWY3DPEHPK3PXP";

pub fn uuid(n: u128) -> String {
    let hex = format!("{n:032x}");
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn uuid_b64(n: u128) -> String {
    b64(&n.to_be_bytes())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

fn times(modified: &str, location: &str) -> String {
    format!("<Times><LastModificationTime>{modified}</LastModificationTime><CreationTime>{T0}</CreationTime><LastAccessTime>{modified}</LastAccessTime><ExpiryTime>{T0}</ExpiryTime><Expires>False</Expires><UsageCount>0</UsageCount><LocationChanged>{location}</LocationChanged></Times>")
}

#[derive(Clone)]
pub struct E {
    pub n: u128,
    pub title: String,
    pub user: String,
    pub password: String,
    pub modified: &'static str,
    pub location: &'static str,
    pub totp: bool,
    pub history: Vec<E>,
}

pub fn e(n: u128, title: &str) -> E {
    E { n, title: title.into(), user: "throwaway-user".into(), password: format!("throwaway-{n}"), modified: T0, location: T0, totp: false, history: Vec::new() }
}

impl E {
    pub fn user(mut self, user: &str) -> Self {
        self.user = user.into();
        self
    }
    pub fn password(mut self, password: &str) -> Self {
        self.password = password.into();
        self
    }
    pub fn at(mut self, modified: &'static str) -> Self {
        self.modified = modified;
        self
    }
    pub fn moved(mut self, location: &'static str) -> Self {
        self.location = location;
        self
    }
    pub fn history(mut self, old: E) -> Self {
        self.history.push(old);
        self
    }
    pub fn totp(mut self) -> Self {
        self.totp = true;
        self
    }

    fn xml(&self, in_history: bool) -> String {
        let s = |k: &str, v: &str, protect: bool| format!("<String><Key>{k}</Key><Value{}>{}</Value></String>", if protect { " ProtectInMemory=\"True\"" } else { "" }, esc(v));
        let extra = if self.totp { format!("{}<Binary><Key>a.txt</Key><Value Ref=\"0\"/></Binary>", s("otp", OTP, true)) } else { String::new() };
        let history = if in_history { String::new() } else { format!("<History>{}</History>", self.history.iter().map(|h| h.xml(true)).collect::<String>()) };
        format!("<Entry><UUID>{}</UUID><IconID>0</IconID>{}{}{}{}{}{}{extra}{history}</Entry>", uuid_b64(self.n), times(self.modified, self.location), s("Title", &self.title, false), s("UserName", &self.user, false), s("Password", &self.password, true), s("URL", "", false), s("Notes", "", false))
    }
}

pub fn group(n: u128, name: &str, modified: &str, body: &str) -> String {
    format!("<Group><UUID>{}</UUID><Name>{}</Name><IconID>48</IconID>{}{body}</Group>", uuid_b64(n), esc(name), times(modified, T0))
}

pub fn database(root_body: &str, deleted: &[(u128, &str)]) -> String {
    let deleted: String = deleted.iter().map(|(n, at)| format!("<DeletedObject><UUID>{}</UUID><DeletionTime>{at}</DeletionTime></DeletedObject>", uuid_b64(*n))).collect();
    let meta = format!("<Meta><Generator>ede-secrets tests</Generator><RecycleBinEnabled>True</RecycleBinEnabled><RecycleBinUUID>{}</RecycleBinUUID><Binaries><Binary ID=\"0\" Compressed=\"False\">{}</Binary></Binaries></Meta>", uuid_b64(3), b64(ATTACHMENT));
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><KeePassFile>{meta}<Root>{}<DeletedObjects>{deleted}</DeletedObjects></Root></KeePassFile>", group(1, "Root", T0, root_body))
}

fn entries(list: &[Option<E>]) -> String {
    list.iter().flatten().map(|e| e.xml(false)).collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    /// The main file (this device).
    Main,
    /// The conflict copy (the other device).
    Conflict,
    /// A second, newer conflict copy: the main file's state on a device
    /// that then deleted D2 permanently and added Z.
    Later,
}

/// Scenario 1 (section 12's six cases): X added on the main side, Y and
/// "New 'one'/x" on the other; E1 changed on both (password on the other
/// side at T1, user name here at T2); E2 changed here, moved to the
/// recycle bin there; D deleted permanently here, untouched there; M moved
/// there; T (TOTP and attachment) untouched; WEIRD changed there only.
/// `d2`: D2 exists (the integration test's third copy deletes it).
pub fn scenario1(side: Side, d2: bool) -> String {
    let mut root = vec![Some(e(10, "E1").user("old").password("throwaway-old")), Some(e(11, "E2")), Some(e(12, "D")), Some(e(13, "M")), Some(e(14, "T").totp()), Some(e(15, WEIRD))];
    let mut in_group = Vec::new();
    let mut bin = Vec::new();
    let mut deleted = Vec::new();
    if d2 {
        root.push(Some(e(32, "D2")));
    }
    match side {
        Side::Main | Side::Later => {
            root[0] = Some(e(10, "E1").user("new-user").password("throwaway-old").at(T2).history(e(10, "E1").user("old").password("throwaway-old")));
            root[1] = Some(e(11, "E2").password("throwaway-main").at(T3).history(e(11, "E2")));
            root[2] = None;
            deleted.push((12, T2));
            root.insert(0, Some(e(20, "X")));
            if side == Side::Later {
                root.retain(|e| e.as_ref().is_none_or(|e| e.n != 32));
                deleted.push((32, T3));
                root.push(Some(e(33, "Z")));
            }
        }
        Side::Conflict => {
            root[0] = Some(e(10, "E1").user("old").password("throwaway-new").at(T1).history(e(10, "E1").user("old").password("throwaway-old")));
            bin.push(Some(e(11, "E2").moved(T2)));
            root[1] = None;
            in_group.push(Some(e(13, "M").moved(T2)));
            root[3] = None;
            root[5] = Some(e(15, WEIRD).user("changed").at(T2).history(e(15, WEIRD)));
            root.push(Some(e(21, "Y")));
            in_group.push(Some(e(22, "New 'one'/x")));
        }
    }
    let body = entries(&root) + &group(2, WEIRD_GROUP, T0, &entries(&in_group)) + &group(3, "Recycle Bin", T0, &entries(&bin));
    let deleted: Vec<(u128, &str)> = deleted;
    database(&body, &deleted)
}

/// Scenario 2: B1 moved to the recycle bin there; B2 moved to the bin here
/// and changed there; D2 deleted permanently there; G renamed there; a new
/// group with one entry there.
pub fn scenario2(side: Side) -> String {
    let mut root = vec![Some(e(30, "B1")), Some(e(31, "B2")), Some(e(32, "D2"))];
    let mut bin = Vec::new();
    let mut deleted = Vec::new();
    let mut name = "G";
    let mut changed = T0;
    let mut new_group = String::new();
    match side {
        Side::Main | Side::Later => {
            bin.push(Some(e(31, "B2").moved(T2)));
            root[1] = None;
        }
        Side::Conflict => {
            bin.push(Some(e(30, "B1").moved(T2)));
            root[0] = None;
            root[1] = Some(e(31, "B2").user("x").at(T3).history(e(31, "B2")));
            root[2] = None;
            deleted.push((32, T2));
            name = "G renamed";
            changed = T2;
            new_group = group(40, "NewG", T0, &entries(&[Some(e(41, "in new group"))]));
        }
    }
    let body = entries(&root) + &group(2, name, changed, "") + &new_group + &group(3, "Recycle Bin", T0, &entries(&bin));
    database(&body, &deleted)
}
