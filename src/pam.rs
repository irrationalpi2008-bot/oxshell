//! Minimal PAM authentication (for lock screens). Runs on a worker thread.

use std::ffi::{CStr, CString, c_char, c_int, c_void};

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
    conv: extern "C" fn(c_int, *mut *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    appdata_ptr: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(service: *const c_char, user: *const c_char, conv: *const PamConv, pamh: *mut *mut c_void) -> c_int;
    fn pam_authenticate(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_setcred(pamh: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(pamh: *mut c_void, status: c_int) -> c_int;
    fn pam_strerror(pamh: *mut c_void, errnum: c_int) -> *const c_char;
}

const PAM_SUCCESS: c_int = 0;
const PAM_BUF_ERR: c_int = 5;
const PAM_CONV_ERR: c_int = 19;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_REFRESH_CRED: c_int = 0x0010;

extern "C" fn conversation(
    n: c_int,
    msgs: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    data: *mut c_void,
) -> c_int {
    if n <= 0 || n > 32 {
        return PAM_CONV_ERR;
    }
    unsafe {
        let out = libc::calloc(n as usize, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
        if out.is_null() {
            return PAM_BUF_ERR;
        }
        let password = data as *const c_char;
        for i in 0..n as usize {
            let m = *msgs.add(i);
            let style = (*m).msg_style;
            if style == PAM_PROMPT_ECHO_OFF || style == PAM_PROMPT_ECHO_ON {
                (*out.add(i)).resp = libc::strdup(password);
            }
        }
        *resp = out;
    }
    PAM_SUCCESS
}

/// Pick a PAM service: oxshell's own if installed, else swaylock's, else login.
pub fn default_service() -> &'static str {
    if std::path::Path::new("/etc/pam.d/oxshell").exists() {
        "oxshell"
    } else if std::path::Path::new("/etc/pam.d/swaylock").exists() {
        "swaylock"
    } else {
        "login"
    }
}

/// Authenticate `user` with `password`. Returns Ok(()) or a PAM error string.
pub fn authenticate(service: &str, user: &str, mut password: Vec<u8>) -> Result<(), String> {
    let service = CString::new(service).map_err(|e| e.to_string())?;
    let user = CString::new(user).map_err(|e| e.to_string())?;
    password.retain(|b| *b != 0);
    password.push(0);
    let conv = PamConv { conv: conversation, appdata_ptr: password.as_ptr() as *mut c_void };
    let mut h: *mut c_void = std::ptr::null_mut();
    let result = unsafe {
        let mut r = pam_start(service.as_ptr(), user.as_ptr(), &conv, &mut h);
        if r == PAM_SUCCESS {
            r = pam_authenticate(h, 0);
        }
        if r == PAM_SUCCESS {
            r = pam_acct_mgmt(h, 0);
        }
        if r == PAM_SUCCESS {
            let _ = pam_setcred(h, PAM_REFRESH_CRED);
        }
        let msg = if r == PAM_SUCCESS {
            None
        } else {
            let p = pam_strerror(h, r);
            Some(if p.is_null() { format!("pam error {r}") } else { CStr::from_ptr(p).to_string_lossy().into_owned() })
        };
        if !h.is_null() {
            pam_end(h, r);
        }
        msg
    };
    // scrub our copy of the secret
    for b in password.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    match result {
        None => Ok(()),
        Some(e) => Err(e),
    }
}
