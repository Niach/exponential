//! PAM through the system's `libpam.so.0`, opened at run time (no
//! libpam headers or a `-dev` package to build against): `pam_start`,
//! `pam_authenticate`, `pam_acct_mgmt`, `pam_end` with a conversation that
//! answers every prompt with the password. The service is `ede` when
//! `/etc/pam.d/exponential-desktop` exists, else `login`.

use std::ffi::{c_char, c_int, c_void, CStr, CString};

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_BUF_ERR: c_int = 5;
const PAM_AUTH_ERR: c_int = 7;
const PAM_USER_UNKNOWN: c_int = 10;
const PAM_NEW_AUTHTOK_REQD: c_int = 12;
const PAM_CONV_ERR: c_int = 19;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: Option<unsafe extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int>,
    appdata_ptr: *mut c_void,
}

type PamStart = unsafe extern "C" fn(*const c_char, *const c_char, *const PamConv, *mut *mut c_void) -> c_int;
type PamAuthenticate = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type PamAcctMgmt = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type PamEnd = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type PamStrerror = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;

/// Answers prompts with the password `appdata` points at (a `CString`).
unsafe extern "C" fn conversation(n: c_int, messages: *mut *const PamMessage, responses: *mut *mut PamResponse, appdata: *mut c_void) -> c_int {
    if n <= 0 || messages.is_null() || responses.is_null() || appdata.is_null() {
        return PAM_CONV_ERR;
    }
    let password = &*(appdata as *const CString);
    // SAFETY: libpam frees each `resp` and the array with `free`.
    let out = libc::calloc(n as usize, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
    if out.is_null() {
        return PAM_BUF_ERR;
    }
    for i in 0..n as usize {
        // Linux-PAM: an array of pointers to messages.
        let message: *const PamMessage = *messages.add(i);
        let style = (*message).msg_style;
        let reply = &mut *out.add(i);
        if style == PAM_PROMPT_ECHO_OFF || style == PAM_PROMPT_ECHO_ON {
            reply.resp = libc::strdup(password.as_ptr());
        }
    }
    *responses = out;
    PAM_SUCCESS
}

/// Why PAM said no (#EDE-69).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denied {
    /// The password is not the person's.
    WrongPassword,
    /// Anything else (an expired account, a closed system, no libpam), in
    /// PAM's words: typing it again does not help.
    Other(String),
}

impl From<String> for Denied {
    fn from(reason: String) -> Self {
        Denied::Other(reason)
    }
}

impl From<&str> for Denied {
    fn from(reason: &str) -> Self {
        Denied::Other(reason.into())
    }
}

/// What `pam_authenticate`, then `pam_acct_mgmt` (`None` = not asked)
/// answered. An expired password that was right still unlocks the person's
/// own session; changing it is the next login's.
fn verdict(auth: c_int, acct: Option<c_int>, message: impl Fn(c_int) -> String) -> Result<(), Denied> {
    match (auth, acct) {
        (PAM_SUCCESS, None | Some(PAM_SUCCESS | PAM_NEW_AUTHTOK_REQD)) => Ok(()),
        (PAM_AUTH_ERR | PAM_USER_UNKNOWN, _) => Err(Denied::WrongPassword),
        (PAM_SUCCESS, Some(rc)) | (rc, _) => Err(Denied::Other(message(rc))),
    }
}

/// `Ok(())` when `user` authenticates with `password`.
pub fn authenticate(user: &str, password: &str) -> Result<(), Denied> {
    let lib = unsafe { libloading::Library::new("libpam.so.0") }.map_err(|e| format!("libpam: {e}"))?;
    let (start, auth, acct, end, strerror) = unsafe {
        (
            *lib.get::<PamStart>(b"pam_start\0").map_err(|e| e.to_string())?,
            *lib.get::<PamAuthenticate>(b"pam_authenticate\0").map_err(|e| e.to_string())?,
            *lib.get::<PamAcctMgmt>(b"pam_acct_mgmt\0").map_err(|e| e.to_string())?,
            *lib.get::<PamEnd>(b"pam_end\0").map_err(|e| e.to_string())?,
            *lib.get::<PamStrerror>(b"pam_strerror\0").map_err(|e| e.to_string())?,
        )
    };
    let service = if std::path::Path::new("/etc/pam.d/exponential-desktop").exists() { "exponential-desktop" } else { "login" };
    let service = CString::new(service).unwrap();
    let user_c = CString::new(user).map_err(|_| "bad user name")?;
    let password = Box::new(CString::new(password).map_err(|_| "a password cannot contain NUL")?);
    let conv = PamConv { conv: Some(conversation), appdata_ptr: &*password as *const CString as *mut c_void };
    let mut handle: *mut c_void = std::ptr::null_mut();
    let message = |handle: *mut c_void, code: c_int| -> String {
        let p = unsafe { strerror(handle, code) };
        if p.is_null() { format!("PAM error {code}") } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    };
    let rc = unsafe { start(service.as_ptr(), user_c.as_ptr(), &conv, &mut handle) };
    if rc != PAM_SUCCESS {
        return Err(Denied::Other(message(std::ptr::null_mut(), rc)));
    }
    let rc = unsafe { auth(handle, 0) };
    let allowed = (rc == PAM_SUCCESS).then(|| unsafe { acct(handle, 0) });
    let result = verdict(rc, allowed, |code| message(handle, code));
    unsafe { end(handle, allowed.unwrap_or(rc)) };
    drop(password);
    result
}

#[cfg(test)]
mod tests {
    use super::{verdict, Denied, PAM_AUTH_ERR, PAM_NEW_AUTHTOK_REQD, PAM_SUCCESS, PAM_USER_UNKNOWN};

    /// Only a wrong password reads as one; an expired one that was right
    /// unlocks.
    #[test]
    fn each_refusal_keeps_its_reason() {
        let judge = |auth, acct| verdict(auth, acct, |code| format!("code {code}"));
        assert_eq!(judge(PAM_SUCCESS, Some(PAM_SUCCESS)), Ok(()));
        assert_eq!(judge(PAM_SUCCESS, Some(PAM_NEW_AUTHTOK_REQD)), Ok(()));
        assert_eq!(judge(PAM_AUTH_ERR, None), Err(Denied::WrongPassword));
        assert_eq!(judge(PAM_USER_UNKNOWN, None), Err(Denied::WrongPassword));
        assert_eq!(judge(11, None), Err(Denied::Other("code 11".into())), "too many tries");
        assert_eq!(judge(PAM_SUCCESS, Some(13)), Err(Denied::Other("code 13".into())), "the account expired");
        assert_eq!(judge(PAM_SUCCESS, Some(PAM_AUTH_ERR)), Err(Denied::Other("code 7".into())), "/run/nologin");
    }

    #[test]
    fn a_wrong_password_is_refused_with_a_reason() {
        let user = std::env::var("USER").unwrap_or_else(|_| "root".into());
        let result = super::authenticate(&user, "definitely-not-the-password");
        assert!(result.is_err(), "{result:?}");
    }
}
