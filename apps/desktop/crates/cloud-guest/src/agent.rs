//! `exponential-cloud-guest agent`: the resume listener (root,
//! `exponential-cloud-agent.service`). After a snapshot restore the guest's
//! wall clock is wherever it was at suspend and every TCP connection is
//! dead; the host connects on vsock [`RESUME_PORT`] and sends
//! `{"type":"resumed","v":1,"host_unix_ms":…}`. We step the clock, ack,
//! then poke the daemon (SIGUSR1 to its main PID through systemd), which
//! drops its pooled connections and restarts its sync at once instead of
//! waiting out a dead socket.

use std::io::{BufRead as _, BufReader, Read, Write};
use std::process::Command;

use crate::contract::{ResumeMessage, ACK_LINE};

/// The daemon's unit (apps/cloud-image/rootfs/etc/systemd/system).
pub const DAEMON_UNIT: &str = "exponential-daemon.service";

/// What a resume does to the machine: the seams the tests replace.
pub trait Effects {
    fn step_clock(&mut self, unix_ms: u64) -> std::io::Result<()>;
    fn poke_daemon(&mut self);
}

/// Serve one host connection: read ONE line, act on it. Returns whether it
/// was a resume.
pub fn serve<S: Read + Write>(stream: S, effects: &mut dyn Effects) -> anyhow::Result<bool> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    match ResumeMessage::parse(&line)? {
        ResumeMessage::Resumed { host_unix_ms } => {
            if let Err(err) = effects.step_clock(host_unix_ms) {
                // Still ack and poke: a reconnect with a stale clock beats
                // none (TLS tolerates minutes of skew; the watchdog's next
                // tick catches up when the clock does).
                eprintln!("cloud-guest: clock step failed: {err}");
            }
            let stream = reader.get_mut();
            stream.write_all(ACK_LINE.as_bytes())?;
            stream.flush()?;
            effects.poke_daemon();
            Ok(true)
        }
        ResumeMessage::Other => Ok(false),
    }
}

/// The real machine.
pub struct System;

impl Effects for System {
    #[cfg(target_os = "linux")]
    fn step_clock(&mut self, unix_ms: u64) -> std::io::Result<()> {
        let spec = libc::timespec {
            tv_sec: (unix_ms / 1000) as libc::time_t,
            tv_nsec: ((unix_ms % 1000) * 1_000_000) as libc::c_long,
        };
        // SAFETY: a valid timespec on the stack.
        if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &spec) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    fn step_clock(&mut self, _unix_ms: u64) -> std::io::Result<()> {
        Err(std::io::Error::other("the guest agent runs on Linux only"))
    }

    fn poke_daemon(&mut self) {
        // The unit's main PID only (never a name or pattern match).
        let status = Command::new("systemctl")
            .args(["kill", "--kill-whom=main", "--signal=SIGUSR1", DAEMON_UNIT])
            .status();
        if !matches!(status, Ok(status) if status.success()) {
            eprintln!("cloud-guest: could not poke {DAEMON_UNIT} ({status:?})");
        }
    }
}

/// Listen on vsock and serve hosts forever, one connection at a time (a
/// resume is one line; the host gives up after 5 s).
#[cfg(target_os = "linux")]
pub fn run() -> anyhow::Result<()> {
    let listener = vsock::Listener::bind(crate::contract::RESUME_PORT)?;
    eprintln!("cloud-guest: listening on vsock port {}", crate::contract::RESUME_PORT);
    let mut system = System;
    loop {
        match listener.accept() {
            Ok(stream) => match serve(stream, &mut system) {
                Ok(true) => eprintln!("cloud-guest: resumed: clock stepped, daemon poked"),
                Ok(false) => {}
                Err(err) => eprintln!("cloud-guest: bad resume connection: {err}"),
            },
            Err(err) => {
                eprintln!("cloud-guest: vsock accept failed: {err}");
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod vsock {
    use std::fs::File;
    use std::io;
    use std::os::fd::{FromRawFd as _, OwnedFd};

    pub struct Listener(OwnedFd);

    impl Listener {
        pub fn bind(port: u32) -> io::Result<Self> {
            // SAFETY: plain socket syscalls on a fd we own.
            unsafe {
                let fd = libc::socket(libc::AF_VSOCK, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                let owned = OwnedFd::from_raw_fd(fd);
                let mut addr: libc::sockaddr_vm = std::mem::zeroed();
                addr.svm_family = libc::AF_VSOCK as libc::sa_family_t;
                addr.svm_port = port;
                addr.svm_cid = libc::VMADDR_CID_ANY;
                if libc::bind(
                    fd,
                    &addr as *const libc::sockaddr_vm as *const libc::sockaddr,
                    std::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t,
                ) != 0
                    || libc::listen(fd, 4) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(owned))
            }
        }

        pub fn accept(&self) -> io::Result<File> {
            use std::os::fd::AsRawFd as _;
            // SAFETY: accept on our listening fd; the new fd is owned by the File.
            unsafe {
                let fd = libc::accept4(self.0.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut(), libc::SOCK_CLOEXEC);
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                let timeout = libc::timeval { tv_sec: 5, tv_usec: 0 };
                libc::setsockopt(
                    fd,
                    libc::SOL_SOCKET,
                    libc::SO_RCVTIMEO,
                    &timeout as *const libc::timeval as *const libc::c_void,
                    std::mem::size_of::<libc::timeval>() as libc::socklen_t,
                );
                Ok(File::from_raw_fd(fd))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[derive(Default)]
    struct Fake {
        clock: Option<u64>,
        pokes: usize,
        fail_clock: bool,
    }

    impl Effects for Fake {
        fn step_clock(&mut self, unix_ms: u64) -> std::io::Result<()> {
            if self.fail_clock {
                return Err(std::io::Error::other("EPERM"));
            }
            self.clock = Some(unix_ms);
            Ok(())
        }
        fn poke_daemon(&mut self) {
            self.pokes += 1;
        }
    }

    /// An in-memory duplex: reads the host's line, records our answer.
    struct Duplex {
        input: Cursor<Vec<u8>>,
        output: Vec<u8>,
    }
    impl Read for Duplex {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.input.read(buf)
        }
    }
    impl Write for Duplex {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.output.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn duplex(line: &str) -> Duplex {
        Duplex { input: Cursor::new(line.as_bytes().to_vec()), output: Vec::new() }
    }

    #[test]
    fn a_resume_steps_the_clock_acks_and_pokes() {
        let mut fake = Fake::default();
        let mut stream = duplex("{\"type\":\"resumed\",\"v\":1,\"host_unix_ms\":1764792000123}\n");
        assert!(serve(&mut stream, &mut fake).unwrap());
        assert_eq!(fake.clock, Some(1_764_792_000_123));
        assert_eq!(fake.pokes, 1);
        assert_eq!(String::from_utf8(stream.output).unwrap(), "{\"type\":\"ack\",\"v\":1}\n");
    }

    #[test]
    fn a_failed_clock_step_still_acks_and_pokes() {
        let mut fake = Fake { fail_clock: true, ..Fake::default() };
        let mut stream = duplex("{\"type\":\"resumed\",\"v\":1,\"host_unix_ms\":5}\n");
        assert!(serve(&mut stream, &mut fake).unwrap());
        assert_eq!(fake.pokes, 1);
        assert!(!stream.output.is_empty());
    }

    #[test]
    fn unknown_types_get_no_answer() {
        let mut fake = Fake::default();
        let mut stream = duplex("{\"type\":\"metrics\",\"v\":1}\n");
        assert!(!serve(&mut stream, &mut fake).unwrap());
        assert!(stream.output.is_empty());
        assert_eq!((fake.clock, fake.pokes), (None, 0));
    }
}
