//! #EDE-327 (the reader): a process started with AT_SECURE (eDE's real
//! compositor) NEVER lifts its non-dumpable state, not even at a crash:
//! Yama >= 1 still lets every ancestor attach (the session and the hops a
//! login file controls), and a dumpable crashing process could be read
//! whole (sealed-prompt text, tokens, buffers), or leave a core its owner
//! reads. `crash-handler` lifts it in every signal it handles, so such a
//! process does not use it: this module's own handler writes the report
//! from inside, with no memory but addresses: the signal, its code and
//! address, the program counter and the frames a frame-pointer walk finds
//! (read with `process_vm_readv`, so a bad pointer ends the walk instead
//! of faulting), then, as release builds keep no frame pointers, the words
//! of the crashed stack that point into a module's code (trust `scan`,
//! as Breakpad's stack scan; only code addresses, never other stack
//! contents), each as module + offset from `/proc/self/maps`, and the
//! main executable's build id for symbolication. No minidump, no thread
//! stacks. Everything it needs is prepared at install; the handler only
//! makes async-signal-safe calls into static buffers.

use std::{
    ffi::CString,
    fmt::Write as _,
    os::raw::{c_int, c_void},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

use crate::Setup;

struct Prepared {
    /// `<dir>/<id>.json`.
    path: CString,
    id: String,
    release: String,
    component: String,
    /// `/proc/self/exe`'s target.
    main: String,
    debug_id: Option<String>,
    code_id: Option<String>,
}

static PREPARED: OnceLock<Prepared> = OnceLock::new();
const DELETED: &[u8] = b" (deleted)";
static BUSY: AtomicBool = AtomicBool::new(false);
const MAPS_SIZE: usize = 512 * 1024;
static mut MAPS: [u8; MAPS_SIZE] = [0; MAPS_SIZE];
const OUT_SIZE: usize = 64 * 1024;
static mut OUT: [u8; OUT_SIZE] = [0; OUT_SIZE];
static mut RANGES: [(u64, u64); 1024] = [(0, 0); 1024];
/// At most this many frames are reported.
pub const MAX_WALK: usize = 64;
const SIGNALS: [c_int; 6] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT, libc::SIGTRAP];

/// Installs the handler for this process (its main thread's alternate
/// stack: a stack overflow on another thread ends it unreported).
pub fn install(setup: &Setup) -> Result<(), String> {
    std::fs::create_dir_all(&setup.dir).map_err(|e| format!("{}: {e}", setup.dir.display()))?;
    let id = uuid::Uuid::new_v4().to_string();
    let path = CString::new(setup.dir.join(format!("{id}.json")).into_os_string().into_encoded_bytes()).map_err(|e| e.to_string())?;
    let main = std::fs::read_link("/proc/self/exe").map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let main = main.strip_suffix(" (deleted)").unwrap_or(&main).to_string();
    let build_id = main_build_id();
    let prepared = Prepared {
        path,
        id,
        release: setup.release.clone(),
        component: setup.component.clone(),
        main,
        debug_id: build_id.as_deref().map(debug_id),
        code_id: build_id.as_deref().map(hex),
    };
    if PREPARED.set(prepared).is_err() {
        return Ok(());
    }
    // Safety: setrlimit; a leaked stack for the alternate stack; sigaction
    // with a handler that only makes async-signal-safe calls.
    unsafe {
        // No core, whatever `fs.suid_dumpable` says (eDE's compositor sets
        // this first thing too).
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &none);
        let size = 256 * 1024;
        let stack = Box::leak(vec![0u8; size].into_boxed_slice());
        let alt = libc::stack_t { ss_sp: stack.as_mut_ptr().cast(), ss_flags: 0, ss_size: size };
        libc::sigaltstack(&alt, std::ptr::null_mut());
        for signal in SIGNALS {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK | libc::SA_RESETHAND;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                return Err(format!("sigaction {signal}: {}", std::io::Error::last_os_error()));
            }
        }
    }
    Ok(())
}

extern "C" fn handler(signal: c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
    if !BUSY.swap(true, Ordering::SeqCst) {
        // Safety: the kernel's siginfo and ucontext for this signal.
        unsafe { report(signal, info, context) };
    }
    // SA_RESETHAND gave the signal its default back; raised again it ends
    // the process once this handler returns (a fault would also recur).
    // Safety: a plain call.
    unsafe { libc::raise(signal) };
}

/// Registers of the crashed thread: program counter, stack pointer, frame
/// pointer, link register (aarch64).
unsafe fn registers(context: *mut c_void) -> (u64, u64, u64, Option<u64>) {
    unsafe {
        let uc = &*(context as *const libc::ucontext_t);
        #[cfg(target_arch = "x86_64")]
        {
            let g = &uc.uc_mcontext.gregs;
            (g[libc::REG_RIP as usize] as u64, g[libc::REG_RSP as usize] as u64, g[libc::REG_RBP as usize] as u64, None)
        }
        #[cfg(target_arch = "aarch64")]
        {
            (uc.uc_mcontext.pc, uc.uc_mcontext.sp, uc.uc_mcontext.regs[29], Some(uc.uc_mcontext.regs[30]))
        }
    }
}

/// Bytes of the crashed stack the scan looks at.
pub const SCAN_BYTES: u64 = 64 * 1024;

/// Executable file mappings of `maps` (at most `ranges.len()`).
pub fn code_ranges(maps: &[u8], ranges: &mut [(u64, u64)]) -> usize {
    let mut n = 0;
    for line in maps.split(|b| *b == b'\n') {
        if n == ranges.len() {
            break;
        }
        if let Some((start, end)) = code_range(line) {
            ranges[n] = (start, end);
            n += 1;
        }
    }
    n
}

fn code_range(line: &[u8]) -> Option<(u64, u64)> {
    let mut fields = line.splitn(6, |b| *b == b' ');
    let range = fields.next()?;
    let perms = fields.next()?;
    let path = fields.nth(3).map(|p| p.trim_ascii_start()).unwrap_or_default();
    let dash = range.iter().position(|b| *b == b'-')?;
    (perms.get(2) == Some(&b'x') && path.first() == Some(&b'/')).then_some((parse_hex(&range[..dash])?, parse_hex(&range[dash + 1..])?))
}

/// After the walk: the words from `sp` up that point into code, read a
/// page at a time until a page cannot be read.
pub fn scan(sp: u64, ranges: &[(u64, u64)], read_page: impl Fn(u64, &mut [u64; 512]) -> bool, frames: &mut [(u64, Trust)], mut n: usize) -> usize {
    let mut page = [0u64; 512];
    let mut at = sp & !7;
    while n < frames.len() && at < sp.saturating_add(SCAN_BYTES) {
        let page_end = (at | 4095) + 1;
        if !read_page(at & !4095, &mut page) {
            break;
        }
        for word in &page[((at & 4095) / 8) as usize..] {
            if n < frames.len() && (n == 0 || *word != frames[n - 1].0) && ranges.iter().any(|(start, end)| (*start..*end).contains(word)) {
                frames[n] = (*word, Trust::Scan);
                n += 1;
            }
        }
        at = page_end;
    }
    n
}

fn read_page(at: u64, page: &mut [u64; 512]) -> bool {
    let local = libc::iovec { iov_base: page.as_mut_ptr().cast(), iov_len: 4096 };
    let remote = libc::iovec { iov_base: at as *mut c_void, iov_len: 4096 };
    // Safety: our own buffer; the kernel checks the remote range.
    unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == 4096 }
}

/// How a frame was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    Context,
    FramePointer,
    Scan,
}

impl Trust {
    fn name(self) -> &'static str {
        match self {
            Trust::Context => "context",
            Trust::FramePointer => "frame_pointer",
            Trust::Scan => "scan",
        }
    }
}

/// Two words at `at` of this process, or none (a bad pointer).
fn read_pair(at: u64) -> Option<(u64, u64)> {
    let mut words = [0u64; 2];
    let local = libc::iovec { iov_base: words.as_mut_ptr().cast(), iov_len: 16 };
    let remote = libc::iovec { iov_base: at as *mut c_void, iov_len: 16 };
    // Safety: our own buffers; the kernel checks the remote range.
    let read = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
    (read == 16).then_some((words[0], words[1]))
}

/// The frames: the program counter, the link register (aarch64), then the
/// return addresses a frame-pointer walk finds (the first frame within
/// 8 MiB above the stack pointer, each next one above the last and at most
/// 1 MiB apart). Release builds keep no frame pointers, so a "return
/// address" may be any word (the reader): but for the pc, only an address
/// inside a file's code (`ranges`) is kept; the walk ends at the first
/// that is not.
pub fn walk(pc: u64, sp: u64, mut fp: u64, lr: Option<u64>, ranges: &[(u64, u64)], read: impl Fn(u64) -> Option<(u64, u64)>, frames: &mut [(u64, Trust)]) -> usize {
    let code = |address: u64| ranges.iter().any(|(start, end)| (*start..*end).contains(&address));
    fn push(frames: &mut [(u64, Trust)], n: &mut usize, address: u64, trust: Trust) {
        if *n < frames.len() && address != 0 {
            frames[*n] = (address, trust);
            *n += 1;
        }
    }
    let mut n = 0;
    push(frames, &mut n, pc, Trust::Context);
    if let Some(lr) = lr.filter(|lr| code(*lr)) {
        push(frames, &mut n, lr, Trust::Context);
    }
    if fp < sp || fp - sp > 8 << 20 {
        return n;
    }
    while n < frames.len() && fp != 0 && fp % 8 == 0 {
        let Some((next, ret)) = read(fp) else { break };
        if !code(ret) {
            break;
        }
        push(frames, &mut n, ret, Trust::FramePointer);
        if next <= fp || next - fp > 1 << 20 {
            break;
        }
        fp = next;
    }
    n
}

/// Where a fault address lies.
#[derive(Debug, PartialEq, Eq)]
pub enum Place<'a> {
    /// Below 64 KiB: a null pointer and a field offset.
    NullPage,
    /// In a system file's mapping (under `/usr/` or `/lib`), at this
    /// offset of the file.
    File { path: &'a [u8], offset: u64 },
    /// In any other file's mapping: a client's shared memory (`/memfd:`
    /// with a name the client chose, `/dev/shm`), a replaced file, the
    /// person's file. Neither its name nor the offset (where in someone's
    /// window it happened) is told.
    Shared,
    /// In memory without a file (heap, stack, anonymous).
    Mapped,
    Unmapped,
}

/// [`Place`] of `address` in `maps`.
pub fn fault_place(maps: &[u8], address: u64) -> Place<'_> {
    if address < 64 * 1024 {
        return Place::NullPage;
    }
    for line in maps.split(|b| *b == b'\n') {
        let mut fields = line.splitn(6, |b| *b == b' ');
        let (Some(range), _, Some(offset)) = (fields.next(), fields.next(), fields.next()) else { continue };
        let path = fields.nth(2).map(|p| p.trim_ascii_start()).unwrap_or_default();
        let Some(dash) = range.iter().position(|b| *b == b'-') else { continue };
        let (Some(start), Some(end), Some(offset)) = (parse_hex(&range[..dash]), parse_hex(&range[dash + 1..]), parse_hex(offset)) else { continue };
        if (start..end).contains(&address) {
            let system = (path.starts_with(b"/usr/") || path.starts_with(b"/lib")) && !path.ends_with(DELETED);
            return if system {
                Place::File { path, offset: offset + (address - start) }
            } else if path.first() == Some(&b'/') {
                Place::Shared
            } else if path.is_empty() || path.starts_with(b"[") {
                Place::Mapped
            } else {
                Place::Shared
            };
        }
    }
    Place::Unmapped
}

/// The executable mapping of `maps` that holds `address`: its module's
/// base (start - file offset), the mapping's end, and the file.
pub fn module_of(maps: &[u8], address: u64) -> Option<(u64, u64, &[u8])> {
    for line in maps.split(|b| *b == b'\n') {
        let mut fields = line.splitn(6, |b| *b == b' ');
        let range = fields.next()?;
        let perms = fields.next().unwrap_or_default();
        let offset = fields.next().unwrap_or_default();
        let _dev = fields.next();
        let _inode = fields.next();
        let path = fields.next().map(|p| p.trim_ascii_start()).unwrap_or_default();
        let Some(dash) = range.iter().position(|b| *b == b'-') else { continue };
        let (Some(start), Some(end), Some(offset)) = (parse_hex(&range[..dash]), parse_hex(&range[dash + 1..]), parse_hex(offset)) else { continue };
        if perms.get(2) == Some(&b'x') && (start..end).contains(&address) && path.first() == Some(&b'/') {
            return Some((start.saturating_sub(offset), end, path));
        }
    }
    None
}

fn parse_hex(text: &[u8]) -> Option<u64> {
    if text.is_empty() || text.len() > 16 {
        return None;
    }
    text.iter().try_fold(0u64, |value, b| Some(value << 4 | (*b as char).to_digit(16)? as u64))
}

/// A fixed buffer as a `fmt::Write`; what does not fit is dropped.
pub struct Buffer<'a> {
    pub bytes: &'a mut [u8],
    pub len: usize,
}

impl std::fmt::Write for Buffer<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let room = self.bytes.len() - self.len;
        let n = s.len().min(room);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        if n < s.len() {
            Err(std::fmt::Error)
        } else {
            Ok(())
        }
    }
}

/// `text` as a JSON string's contents.
pub fn json_str(out: &mut Buffer<'_>, text: &[u8]) {
    for chunk in text.utf8_chunks() {
        for c in chunk.valid().chars() {
            let _ = match c {
                '"' => out.write_str("\\\""),
                '\\' => out.write_str("\\\\"),
                c if (c as u32) < 0x20 => write!(out, "\\u{:04x}", c as u32),
                c => out.write_char(c),
            };
        }
        if !chunk.invalid().is_empty() {
            let _ = out.write_char('\u{fffd}');
        }
    }
}

fn signal_name(signal: c_int) -> &'static str {
    match signal {
        libc::SIGSEGV => "SIGSEGV",
        libc::SIGBUS => "SIGBUS",
        libc::SIGILL => "SIGILL",
        libc::SIGFPE => "SIGFPE",
        libc::SIGABRT => "SIGABRT",
        libc::SIGTRAP => "SIGTRAP",
        _ => "signal",
    }
}

/// The report (`report::Crash` as JSON) into `out`.
#[allow(clippy::too_many_arguments)]
pub fn write_report(out: &mut Buffer<'_>, prepared_id: &str, release: &str, component: &str, main: &str, debug_id: Option<&str>, code_id: Option<&str>, timestamp: u64, signal: c_int, code: c_int, address: Option<u64>, tid: u32, frames: &[(u64, Trust)], maps: &[u8]) {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
    let kind = signal_name(signal);
    let _ = write!(out, "{{\"id\":\"{prepared_id}\",\"release\":\"");
    json_str(out, release.as_bytes());
    let _ = out.write_str("\",\"component\":\"");
    json_str(out, component.as_bytes());
    let _ = write!(out, "\",\"timestamp\":{timestamp},\"os\":\"Linux\",\"os_version\":null,\"arch\":\"{arch}\",\"kind\":\"{kind}\",\"reason\":\"{kind} / code {code} / ");
    // Never the raw fault address (the reader: a pointer overwritten with
    // data would put that data here): where it lies, or its class.
    match address.map(|a| (a, fault_place(maps, a))) {
        None => {
            let _ = out.write_str("sent by a process");
        }
        Some((_, Place::NullPage)) => {
            let _ = out.write_str("null page");
        }
        Some((_, Place::File { path, offset })) => {
            json_str(out, path);
            let _ = write!(out, "+0x{offset:x}");
        }
        Some((_, Place::Mapped)) => {
            let _ = out.write_str("mapped memory");
        }
        Some((_, Place::Shared)) => {
            let _ = out.write_str("client or shared file mapping");
        }
        Some((_, Place::Unmapped)) => {
            let _ = out.write_str("unmapped");
        }
    }
    let _ = write!(out, "\",\"address\":0,\"thread_id\":{tid},\"thread_name\":null,\"frames\":[");
    // The modules the frames point into (at most 32), by base.
    let mut bases = [(0u64, 0u64, 0usize, 0usize); 32];
    let mut modules = 0;
    for (i, (frame, trust)) in frames.iter().enumerate() {
        let module = module_of(maps, *frame).map(|(base, end, path)| {
            let start = path.as_ptr() as usize - maps.as_ptr() as usize;
            match bases[..modules].iter().position(|m| m.0 == base && m.2 == start) {
                Some(at) => at,
                None if modules < bases.len() => {
                    bases[modules] = (base, end, start, path.len());
                    modules += 1;
                    modules - 1
                }
                None => usize::MAX,
            }
        });
        // Only the pc may lie outside a file's code (a JIT): any other
        // frame there is not written at all (the walk and the scan keep
        // none; this is the belt).
        if i > 0 && module.is_none() {
            continue;
        }
        let _ = write!(out, "{}{{\"address\":{frame},\"module\":", if i == 0 { "" } else { "," });
        let _ = match module {
            Some(m) if m != usize::MAX => write!(out, "{m}"),
            _ => out.write_str("null"),
        };
        let _ = write!(out, ",\"trust\":\"{}\"}}", trust.name());
    }
    let _ = out.write_str("],\"modules\":[");
    for (i, (base, end, start, len)) in bases[..modules].iter().enumerate() {
        let path = &maps[*start..*start + *len];
        // An upgrade replaced the files: the maps then say "(deleted)".
        let is_main = path.strip_suffix(DELETED).unwrap_or(path) == main.as_bytes();
        let _ = write!(out, "{}{{\"code_file\":\"", if i == 0 { "" } else { "," });
        json_str(out, path);
        let _ = write!(out, "\",\"base\":{base},\"size\":{},\"debug_id\":", end - base);
        let _ = match (is_main, debug_id) {
            (true, Some(id)) => write!(out, "\"{id}\""),
            _ => out.write_str("null"),
        };
        let _ = out.write_str(",\"code_id\":");
        let _ = match (is_main, code_id) {
            (true, Some(id)) => write!(out, "\"{id}\""),
            _ => out.write_str("null"),
        };
        let _ = out.write_str(",\"debug_file\":");
        if is_main {
            let _ = out.write_char('"');
            json_str(out, path);
            let _ = out.write_char('"');
        } else {
            let _ = out.write_str("null");
        }
        let _ = write!(out, ",\"main\":{is_main}}}");
    }
    let _ = out.write_str("]}");
}

unsafe fn report(signal: c_int, info: *mut libc::siginfo_t, context: *mut c_void) {
    unsafe {
        let Some(prepared) = PREPARED.get() else { return };
        let (pc, sp, fp, lr) = registers(context);
        // /proc/self/maps, read with plain calls.
        let maps = &mut *std::ptr::addr_of_mut!(MAPS);
        let mut len = 0;
        let fd = libc::open(c"/proc/self/maps".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        if fd >= 0 {
            while len < maps.len() {
                let got = libc::read(fd, maps[len..].as_mut_ptr().cast(), maps.len() - len);
                if got <= 0 {
                    break;
                }
                len += got as usize;
            }
            libc::close(fd);
        }
        let ranges = &mut *std::ptr::addr_of_mut!(RANGES);
        let count = code_ranges(&maps[..len], ranges);
        let mut frames = [(0u64, Trust::Context); MAX_WALK];
        let n = walk(pc, sp, fp, lr, &ranges[..count], read_pair, &mut frames);
        let n = scan(sp, &ranges[..count], read_page, &mut frames, n);
        let mut now: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_REALTIME, &mut now);
        let code = (*info).si_code;
        // The kernel's fault (si_code > 0) has an address; a signal sent by
        // a process (kill, tgkill, abort) has a pid in that place.
        let address = (code > 0).then(|| (*info).si_addr() as u64);
        let tid = libc::syscall(libc::SYS_gettid) as u32;
        let out = &mut *std::ptr::addr_of_mut!(OUT);
        let mut buffer = Buffer { bytes: out, len: 0 };
        write_report(&mut buffer, &prepared.id, &prepared.release, &prepared.component, &prepared.main, prepared.debug_id.as_deref(), prepared.code_id.as_deref(), now.tv_sec as u64, signal, code, address, tid, &frames[..n], &maps[..len]);
        let fd = libc::open(prepared.path.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC, 0o600);
        if fd >= 0 {
            let mut done = 0;
            while done < buffer.len {
                let wrote = libc::write(fd, buffer.bytes[done..buffer.len].as_ptr().cast(), buffer.len - done);
                if wrote <= 0 {
                    break;
                }
                done += wrote as usize;
            }
            libc::close(fd);
        }
    }
}

/// The main program's GNU build id, from its program headers in memory.
fn main_build_id() -> Option<Vec<u8>> {
    unsafe extern "C" fn first(info: *mut libc::dl_phdr_info, _: usize, data: *mut c_void) -> c_int {
        // Safety: the loader's info for the first object (the program).
        unsafe {
            let found = &mut *(data as *mut Option<Vec<u8>>);
            let info = &*info;
            for i in 0..info.dlpi_phnum as usize {
                let header = &*info.dlpi_phdr.add(i);
                if header.p_type != libc::PT_NOTE {
                    continue;
                }
                let notes = std::slice::from_raw_parts((info.dlpi_addr + header.p_vaddr) as *const u8, header.p_memsz as usize);
                if let Some(id) = gnu_build_id(notes) {
                    *found = Some(id.to_vec());
                    break;
                }
            }
            1
        }
    }
    let mut found: Option<Vec<u8>> = None;
    // Safety: the callback above, with our Option as its data.
    unsafe { libc::dl_iterate_phdr(Some(first), (&mut found as *mut Option<Vec<u8>>).cast()) };
    found
}

/// The `NT_GNU_BUILD_ID` note's bytes in ELF notes `notes`.
pub fn gnu_build_id(mut notes: &[u8]) -> Option<&[u8]> {
    let word = |b: &[u8], at: usize| b.get(at..at + 4).map(|w| u32::from_ne_bytes([w[0], w[1], w[2], w[3]]) as usize);
    let align = |n: usize| (n + 3) & !3;
    while notes.len() >= 12 {
        let (name, desc, kind) = (word(notes, 0)?, word(notes, 4)?, word(notes, 8)?);
        let name_at = 12;
        let desc_at = name_at + align(name);
        let next = desc_at + align(desc);
        if kind == 3 && notes.get(name_at..name_at + name)? == b"GNU\0" {
            return notes.get(desc_at..desc_at + desc);
        }
        notes = notes.get(next..)?;
    }
    None
}

/// Breakpad's debug id of a build id: its first 16 bytes as a GUID whose
/// first three fields are little-endian.
pub fn debug_id(build_id: &[u8]) -> String {
    let mut b = [0u8; 16];
    let n = build_id.len().min(16);
    b[..n].copy_from_slice(&build_id[..n]);
    format!(
        "{:08x}-{:04x}-{:04x}-{}-{}",
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        hex(&b[8..10]),
        hex(&b[10..16])
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = "\
5600-5700 r--p 00000000 08:01 10 /usr/bin/exponential-compositor
5700-5900 r-xp 00100000 08:01 10 /usr/bin/exponential-compositor
7f00-7f80 r-xp 00020000 08:01 11 /usr/lib/x86_64-linux-gnu/libc.so.6
7fa0-7fb0 r-xp 00000000 00:00 0
";

    #[test]
    fn frames_go_to_their_module() {
        assert_eq!(module_of(MAPS.as_bytes(), 0x5710).map(|(b, e, p)| (b, e, p.to_vec())), Some((0x5700 - 0x100000u64.min(0x5700), 0x5900, b"/usr/bin/exponential-compositor".to_vec())));
        assert_eq!(module_of(MAPS.as_bytes(), 0x7f10).map(|(b, _, _)| b), Some(0x7f00u64.saturating_sub(0x20000)));
        assert!(module_of(MAPS.as_bytes(), 0x7fa8).is_none(), "anonymous code is no module");
        assert!(module_of(MAPS.as_bytes(), 0x5650).is_none(), "not executable");
    }

    #[test]
    fn the_walk_stops_at_a_bad_frame() {
        // fp 0x1000 -> 0x1100 -> 0x2000000 (too far): two return addresses.
        let read = |at: u64| match at {
            0x1000 => Some((0x1100, 0xaaa)),
            0x1100 => Some((0x2000000, 0xbbb)),
            _ => None,
        };
        let mut frames = [(0, Trust::Context); MAX_WALK];
        let code = [(0xa00, 0xc00)];
        let n = walk(0x5710, 0xff0, 0x1000, None, &code, read, &mut frames);
        assert_eq!(&frames[..n], &[(0x5710, Trust::Context), (0xaaa, Trust::FramePointer), (0xbbb, Trust::FramePointer)]);
        let n = walk(0x5710, 0xff0, 0x1003, None, &code, read, &mut frames);
        assert_eq!(n, 1, "a misaligned frame pointer is not followed");
        let n = walk(0x5710, 0x2000, 0x1000, None, &code, read, &mut frames);
        assert_eq!(n, 1, "a frame pointer below the stack is no frame pointer");
        // The reader: a word that is not code (perhaps the person's data)
        // ends the walk and is never kept, nor a link register that is not.
        let secret = |at: u64| match at {
            0x1000 => Some((0x1100, 0xaaa)),
            0x1100 => Some((0x1200, 0x5ec2e7)),
            0x1200 => Some((0x1300, 0xbbb)),
            _ => None,
        };
        let n = walk(0x5710, 0xff0, 0x1000, Some(0x7e57), &code, secret, &mut frames);
        assert_eq!(&frames[..n], &[(0x5710, Trust::Context), (0xaaa, Trust::FramePointer)]);
    }

    #[test]
    fn the_scan_keeps_only_code_addresses() {
        let mut ranges = [(0, 0); 8];
        let count = code_ranges(MAPS.as_bytes(), &mut ranges);
        assert_eq!(&ranges[..count], &[(0x5700, 0x5900), (0x7f00, 0x7f80)], "file code only");
        // The stack page at 0x10000: a data word, two code addresses, a
        // repeat of the last frame; the page above cannot be read.
        let read_page = |at: u64, page: &mut [u64; 512]| {
            *page = [0; 512];
            page[2] = 0x1234;
            page[3] = 0x5800;
            page[4] = 0x5800;
            page[9] = 0x7f40;
            page[1] = 0x7f50;
            at == 0x10000
        };
        let mut frames = [(0, Trust::Context); MAX_WALK];
        frames[0] = (0x5710, Trust::Context);
        let n = scan(0x10000 + 16, &ranges[..count], read_page, &mut frames, 1);
        assert_eq!(&frames[..n], &[(0x5710, Trust::Context), (0x5800, Trust::Scan), (0x7f40, Trust::Scan)], "from sp up, no repeats, no data");
    }

    #[test]
    fn the_report_is_a_crash_the_next_launch_sends() {
        let mut bytes = [0u8; 8192];
        let mut out = Buffer { bytes: &mut bytes, len: 0 };
        let build = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11];
        let id = debug_id(&build);
        assert_eq!(id, "04030201-0605-0807-090a-0b0c0d0e0f10");
        write_report(&mut out, "6c1f0e8e-0000-4000-8000-000000000000", "exponential-desktop@0.2.60", "compositor", "/usr/bin/exponential-compositor", Some(&id), Some(&hex(&build)), 1_800_000_000, libc::SIGSEGV, 1, Some(8), 4242, &[(0x5710, Trust::Context), (0x7f10, Trust::FramePointer), (0x9999, Trust::Scan)], MAPS.as_bytes());
        let crash: crate::report::Crash = serde_json::from_slice(&out.bytes[..out.len]).unwrap();
        assert_eq!((crash.kind.as_str(), crash.address, crash.thread_id, crash.frames.len()), ("SIGSEGV", 0, Some(4242), 2), "0x9999 is no code: not written");
        assert_eq!(crash.reason, "SIGSEGV / code 1 / null page");
        assert_eq!(crash.frames[0].module, Some(0));
        assert!(crash.modules[0].main && crash.modules[0].debug_id.as_deref() == Some(id.as_str()));
        assert!(!crash.modules[1].main && crash.modules[1].debug_id.is_none());
        let _ = crash.to_event();
        // After an upgrade the maps name the replaced file "(deleted)": still the main module.
        let deleted = MAPS.replace("exponential-compositor\n", "exponential-compositor (deleted)\n");
        let mut bytes = [0u8; 8192];
        let mut out = Buffer { bytes: &mut bytes, len: 0 };
        write_report(&mut out, "6c1f0e8e-0000-4000-8000-000000000000", "r", "compositor", "/usr/bin/exponential-compositor", Some(&id), None, 0, libc::SIGSEGV, 0, None, 1, &[(0x5710, Trust::Context)], deleted.as_bytes());
        let crash: crate::report::Crash = serde_json::from_slice(&out.bytes[..out.len]).unwrap();
        assert!(crash.modules[0].main && crash.modules[0].code_file.ends_with("(deleted)"));
        assert_eq!(crash.reason, "SIGSEGV / code 0 / sent by a process");
    }

    #[test]
    fn a_fault_address_is_a_place_never_a_value() {
        let maps = "5600000-5700000 r--p 00001000 08:01 10 /usr/bin/exponential-compositor\n7f000000-7f100000 rw-p 00000000 00:00 0 [heap]\n7e000000-7e100000 rw-s 00000000 00:01 9 /memfd:the-clients-own-name (deleted)\n7d000000-7d100000 rw-s 00000000 00:1a 8 /dev/shm/wl_shm-77\n";
        assert_eq!(fault_place(maps.as_bytes(), 0x18), Place::NullPage);
        assert_eq!(fault_place(maps.as_bytes(), 0x5600010), Place::File { path: b"/usr/bin/exponential-compositor", offset: 0x1010 });
        assert_eq!(fault_place(maps.as_bytes(), 0x7f000010), Place::Mapped);
        assert_eq!(fault_place(maps.as_bytes(), 0x7e000010), Place::Shared, "a client's pool: no name, no offset");
        assert_eq!(fault_place(maps.as_bytes(), 0x7d000010), Place::Shared);
        assert_eq!(fault_place(maps.as_bytes(), 0x4141_4141_4141), Place::Unmapped);
        let mut bytes = [0u8; 4096];
        let mut out = Buffer { bytes: &mut bytes, len: 0 };
        write_report(&mut out, "6c1f0e8e-0000-4000-8000-000000000000", "r", "compositor", "/x", None, None, 0, libc::SIGSEGV, 1, Some(0x4141_4141_4141), 1, &[(0x10, Trust::Context)], maps.as_bytes());
        let text = std::str::from_utf8(&out.bytes[..out.len]).unwrap();
        assert!(!text.contains(&0x4141_4141_4141u64.to_string()) && !text.contains("414141"), "{text}");
        let crash: crate::report::Crash = serde_json::from_str(text).unwrap();
        assert_eq!(crash.reason, "SIGSEGV / code 1 / unmapped");
    }

    #[test]
    fn the_build_id_note_is_found() {
        let mut notes = Vec::new();
        for (name, kind, desc) in [(&b"Go\0\0"[..], 4u32, &b"abcd"[..]), (&b"GNU\0"[..], 3u32, &b"\x01\x02\x03\x04\x05"[..])] {
            notes.extend((name.len() as u32).to_ne_bytes());
            notes.extend((desc.len() as u32).to_ne_bytes());
            notes.extend(kind.to_ne_bytes());
            notes.extend(name);
            notes.extend(desc);
            while notes.len() % 4 != 0 {
                notes.push(0);
            }
        }
        assert_eq!(gnu_build_id(&notes), Some(&b"\x01\x02\x03\x04\x05"[..]));
        assert!(main_build_id().is_some_and(|id| !id.is_empty()), "this test binary's own");
    }
}
