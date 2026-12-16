//! What the process does to itself before it reads anything: no other
//! process of the person reads its memory or attaches to it
//! (`PR_SET_DUMPABLE 0`, also making its `/proc` files root's), it never
//! writes a core dump (`RLIMIT_CORE 0`), and it ends with its parent
//! (`PR_SET_PDEATHSIG`). Values live only in `Secret` (zeroed on drop).

use std::io;

pub fn process() -> io::Result<()> {
    // Safety: plain prctl/setrlimit calls on this process.
    unsafe {
        if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
            return Err(io::Error::last_os_error());
        }
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if libc::setrlimit(libc::RLIMIT_CORE, &none) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
