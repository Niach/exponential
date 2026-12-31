//! Lazy snapshot restore: Firecracker hands its guest memory's userfaultfd
//! over a unix socket (SCM_RIGHTS + a JSON list of regions) and we fill each
//! faulting page from the snapshot's memory file, so a resume does not wait
//! for the whole file. Balloon `remove` events unregister their range first
//! (the kernel then hands the guest zero pages), as Firecracker's own example
//! handler does (examples/uffd, v1.18). Linux only; needs a privileged host
//! (`vm.unprivileged_userfaultfd = 0` refuses KVM faults to a user uffd).

use std::fs::File;
use std::io::IoSliceMut;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

/// One guest memory region (Firecracker's `GuestRegionUffdMapping`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Region {
    pub base_host_virt_addr: u64,
    pub size: usize,
    pub offset: u64,
    pub page_size: usize,
}

pub fn parse_regions(body: &str) -> Result<Vec<Region>> {
    let regions: Vec<Region> = serde_json::from_str(body).with_context(|| format!("uffd regions {body:?}"))?;
    let first = regions.first().ok_or_else(|| anyhow!("no uffd regions"))?;
    if !first.page_size.is_power_of_two() {
        bail!("page size {} is not a power of two", first.page_size);
    }
    Ok(regions)
}

/// For a faulting address: the page to fill and its offset in the memory file.
pub fn locate(regions: &[Region], addr: u64) -> Option<(u64, u64, usize)> {
    regions.iter().find_map(|r| {
        let page = addr & !(r.page_size as u64 - 1);
        (page >= r.base_host_virt_addr && page < r.base_host_virt_addr + r.size as u64)
            .then(|| (page, r.offset + (page - r.base_host_virt_addr), r.page_size))
    })
}

const UFFD_EVENT_PAGEFAULT: u8 = 0x12;
const UFFD_EVENT_REMOVE: u8 = 0x15;
/// `_IOWR(0xAA, 0x03, struct uffdio_copy)` (40 bytes).
const UFFDIO_COPY: u64 = 0xc028_aa03;
/// `_IOR(0xAA, 0x01, struct uffdio_range)` (16 bytes).
const UFFDIO_UNREGISTER: u64 = 0x8010_aa01;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Pagefault { addr: u64 },
    Remove { start: u64, end: u64 },
    Other(u8),
}

/// Decode one 32-byte `struct uffd_msg`.
pub fn decode(msg: &[u8; 32]) -> Event {
    let u64_at = |o: usize| u64::from_ne_bytes(msg[o..o + 8].try_into().unwrap());
    match msg[0] {
        UFFD_EVENT_PAGEFAULT => Event::Pagefault { addr: u64_at(16) },
        UFFD_EVENT_REMOVE => Event::Remove { start: u64_at(8), end: u64_at(16) },
        e => Event::Other(e),
    }
}

/// Bind `socket` and serve one VMM in a background thread.
pub fn serve(socket: &Path, mem_file: &Path) -> Result<()> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).with_context(|| format!("bind {}", socket.display()))?;
    // The socket sits in this VM's private root; its VMM runs as the VM's uid.
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o666))?;
    let mem = File::open(mem_file).with_context(|| format!("open {}", mem_file.display()))?;
    let name = socket.display().to_string();
    std::thread::Builder::new().name("uffd".into()).spawn(move || {
        if let Err(e) = wait_for_peer(&listener).and_then(|()| run(listener, mem)) {
            log::warn!("uffd handler {name}: {e:#}");
        }
    })?;
    Ok(())
}

/// Firecracker connects while it loads the snapshot, or never.
fn wait_for_peer(listener: &UnixListener) -> Result<()> {
    let mut fds = [libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
    // SAFETY: one valid pollfd.
    match unsafe { libc::poll(fds.as_mut_ptr(), 1, 120_000) } {
        n if n > 0 => Ok(()),
        0 => bail!("nobody connected"),
        _ => Err(std::io::Error::last_os_error().into()),
    }
}

/// A VMM whose handler fails is ended: its guest would hang at the next page.
/// (The host notices and boots it again on its disk.)
fn run(listener: UnixListener, mem: File) -> Result<()> {
    let (stream, _) = listener.accept()?;
    let result = handle(&stream, mem);
    if result.is_err() {
        if let Ok(peer) = peer_pid(&stream) {
            // SAFETY: plain syscall on the VMM at the other end.
            unsafe { libc::kill(peer, libc::SIGKILL) };
        }
    }
    result
}

fn handle(stream: &UnixStream, mem: File) -> Result<()> {
    let (body, uffd) = recv_with_fd(stream)?;
    let regions = parse_regions(&body)?;
    let len = mem.metadata()?.len() as usize;
    // SAFETY: a private read-only mapping of a file we hold open.
    let base = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, mem.as_raw_fd(), 0) };
    if base == libc::MAP_FAILED {
        bail!("mmap memory file: {}", std::io::Error::last_os_error());
    }
    let fd = uffd.as_raw_fd();
    // SAFETY: fcntl on an fd we own.
    unsafe { libc::fcntl(fd, libc::F_SETFL, libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK) };
    let result = event_loop(fd, stream, &regions, base as *const u8, len);
    // SAFETY: the mapping made above.
    unsafe { libc::munmap(base, len) };
    result
}

fn event_loop(fd: RawFd, stream: &UnixStream, regions: &[Region], base: *const u8, len: usize) -> Result<()> {
    // Firecracker closes the handshake socket right away, so its exit is
    // seen through its pid (SO_PEERCRED, already in our pid namespace).
    let peer = peer_pid(stream)?;
    let mut deferred: Vec<Event> = vec![];
    loop {
        let mut fds = [libc::pollfd { fd, events: libc::POLLIN, revents: 0 }];
        // SAFETY: one valid pollfd.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 1, if deferred.is_empty() { 1000 } else { 1 }) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e.into());
        }
        if fds[0].revents & (libc::POLLHUP | libc::POLLERR) != 0 || (n == 0 && deferred.is_empty() && !alive(peer)) {
            return Ok(());
        }
        let mut events = std::mem::take(&mut deferred);
        loop {
            let mut msg = [0u8; 32];
            // SAFETY: reading into a 32-byte buffer.
            let r = unsafe { libc::read(fd, msg.as_mut_ptr().cast(), 32) };
            if r != 32 {
                break;
            }
            events.push(decode(&msg));
        }
        // Removes first: a fault in a removed range must get a zero page.
        events.sort_by_key(|e| !matches!(e, Event::Remove { .. }));
        for ev in events {
            match ev {
                Event::Remove { start, end } => {
                    let range = [start, end - start];
                    // SAFETY: UFFDIO_UNREGISTER with a 16-byte uffdio_range.
                    unsafe { libc::ioctl(fd, UFFDIO_UNREGISTER as _, range.as_ptr()) };
                }
                Event::Pagefault { addr } => {
                    let Some((page, off, size)) = locate(regions, addr) else {
                        bail!("fault at {addr:#x} outside guest memory");
                    };
                    if off as usize + size > len {
                        bail!("fault at {addr:#x} beyond the memory file");
                    }
                    // struct uffdio_copy { dst, src, len, mode, copy }
                    let mut copy: [i64; 5] = [page as i64, base as i64 + off as i64, size as i64, 0, 0];
                    // SAFETY: UFFDIO_COPY from our mapping into the faulting page.
                    let r = unsafe { libc::ioctl(fd, UFFDIO_COPY as _, copy.as_mut_ptr()) };
                    if r != 0 {
                        let errno = std::io::Error::last_os_error().raw_os_error();
                        match errno {
                            // Already there (another vCPU won the race).
                            Some(libc::EEXIST) => {}
                            // A remove is queued: handle it first, retry.
                            Some(libc::EAGAIN) => deferred.push(ev),
                            _ => bail!("UFFDIO_COPY at {page:#x}: {:?}", std::io::Error::last_os_error()),
                        }
                    }
                }
                Event::Other(e) => log::debug!("uffd event {e:#x} ignored"),
            }
        }
    }
}

fn peer_pid(stream: &UnixStream) -> Result<i32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt into a ucred of the right size.
    let r = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut size)
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(cred.pid)
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only checks existence.
    unsafe { libc::kill(pid, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) }
}

fn recv_with_fd(stream: &UnixStream) -> Result<(String, OwnedFd)> {
    for _ in 0..5 {
        let mut buf = vec![0u8; 4096];
        let mut cmsg = [0u8; 64];
        let mut iov = [IoSliceMut::new(&mut buf)];
        // SAFETY: a zeroed msghdr filled with valid buffers.
        let mut hdr: libc::msghdr = unsafe { std::mem::zeroed() };
        hdr.msg_iov = iov.as_mut_ptr().cast();
        hdr.msg_iovlen = 1;
        hdr.msg_control = cmsg.as_mut_ptr().cast();
        hdr.msg_controllen = cmsg.len() as _;
        // SAFETY: recvmsg into the buffers above.
        let n = unsafe { libc::recvmsg(stream.as_raw_fd(), &mut hdr, 0) };
        if n < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: walking the control buffer the kernel filled.
        let fd = unsafe {
            let c = libc::CMSG_FIRSTHDR(&hdr);
            if !c.is_null() && (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                Some(std::ptr::read_unaligned(libc::CMSG_DATA(c) as *const RawFd))
            } else {
                None
            }
        };
        let body = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
        if let Some(fd) = fd {
            // SAFETY: the kernel just gave us this fd.
            return Ok((body, unsafe { OwnedFd::from_raw_fd(fd) }));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    bail!("no userfaultfd received from firecracker")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_and_fault_lookup() {
        let regions = parse_regions(
            r#"[{"base_host_virt_addr":140000000000000,"size":3221225472,"offset":0,"page_size":4096},
                {"base_host_virt_addr":150000000000000,"size":1073741824,"offset":3221225472,"page_size":4096}]"#,
        )
        .unwrap();
        // Inside region 0: the page start and its file offset.
        assert_eq!(locate(&regions, 140000000000000 + 8195), Some((140000000000000 + 8192, 8192, 4096)));
        // Region 1 starts at its own file offset.
        assert_eq!(locate(&regions, 150000000000000 + 4096), Some((150000000000000 + 4096, 3221225472 + 4096, 4096)));
        assert_eq!(locate(&regions, 1), None);
        assert!(parse_regions("[]").is_err());
        assert!(parse_regions(r#"[{"base_host_virt_addr":0,"size":1,"offset":0,"page_size":3000}]"#).is_err());
    }

    #[test]
    fn decodes_uffd_msgs() {
        let mut m = [0u8; 32];
        m[0] = 0x12;
        m[16..24].copy_from_slice(&0x7f00_0000_1234u64.to_ne_bytes());
        assert_eq!(decode(&m), Event::Pagefault { addr: 0x7f00_0000_1234 });
        let mut m = [0u8; 32];
        m[0] = 0x15;
        m[8..16].copy_from_slice(&0x1000u64.to_ne_bytes());
        m[16..24].copy_from_slice(&0x3000u64.to_ne_bytes());
        assert_eq!(decode(&m), Event::Remove { start: 0x1000, end: 0x3000 });
    }
}
