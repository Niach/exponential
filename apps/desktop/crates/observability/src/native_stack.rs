//! #EXP-2653: the main thread's own native stack while it hangs (macOS,
//! Linux).
//!
//! A hang outside every span read `(no span)`: the span stack names only
//! the code that opened one, and a disk read in gpui's event loop, a
//! settings write in a listener or a page-in in a paint opens none. Here
//! the watchdog stops the main thread for a few microseconds, copies its
//! frame-pointer chain (arm64 and x86_64 macOS keep frame pointers in every
//! frame) and lets it go; the addresses are named later, on the watchdog's
//! own thread, from the binary's symbol table (release builds keep it; the
//! debug info is split off into the dSYM).
//!
//! Between suspend and resume the watchdog allocates nothing and takes no
//! lock: the main thread may hold the allocator's.
//!
//! Linux (DESKTOP-2): nothing suspends a thread there, and release builds
//! keep no frame pointers. A hung main thread sits in a syscall, though, and
//! the kernel says where: `/proc/self/task/<tid>/syscall` ends in its stack
//! pointer and pc. The watchdog copies that thread's stack from the stack
//! pointer up (`process_vm_readv` on its own process: a page that went away
//! is an error, never a fault) and unwinds the copy by the CFI (`.eh_frame`)
//! of every loaded object it can pin (x86_64, the `cfi` module): the binary,
//! libc and the libraries in between, a GPU driver's too (#EXP-2731: its
//! frames were missing between libc's sleep and wgpu). Where that finds
//! nothing, the words that point into some object's text right after a call
//! instruction are kept instead: the return addresses, plus the odd stale one
//! a frame left in a local. A second read of the `syscall` file must find the
//! same stack pointer, else the thread moved while it was copied and the
//! sample is dropped.
//!
//! A release binary is stripped, so [`name`] also writes every frame as
//! `object+0xoffset` (the address in the object's own ELF address space) and
//! lists each object with its GNU build id ([`Named::modules`]): the frame
//! symbolizes against the debug file uploaded for that build id
//! (`addr2line -e <debug file> <offset>`; a non-leaf frame is a return
//! address, one past its call).
//!
//! Elsewhere [`Target`] is never set and every call is a no-op.

/// Frames kept per sample (leaf first).
pub const MAX_FRAMES: usize = 64;

/// One sample's return addresses, leaf first; `len` of them are valid.
#[derive(Clone, Copy)]
pub struct Frames {
    pub pcs: [u64; MAX_FRAMES],
    pub len: usize,
}

impl Frames {
    pub fn as_slice(&self) -> &[u64] {
        &self.pcs[..self.len]
    }
}

/// The thread to sample: its Mach port (macOS) or tid (Linux) and its
/// stack's bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub thread: u64,
    /// Lowest and one-past-highest stack address.
    pub stack: (u64, u64),
}

impl Target {
    /// The calling thread.
    #[cfg(target_os = "macos")]
    pub fn current() -> Option<Self> {
        // SAFETY: all three take the calling thread's own handle.
        let (port, top, size) = unsafe {
            let this = libc::pthread_self();
            (libc::pthread_mach_thread_np(this), libc::pthread_get_stackaddr_np(this) as u64, libc::pthread_get_stacksize_np(this) as u64)
        };
        (port != 0 && top > size).then_some(Self { thread: u64::from(port), stack: (top - size, top) })
    }

    /// The calling thread.
    #[cfg(target_os = "linux")]
    pub fn current() -> Option<Self> {
        // SAFETY: gettid has no preconditions; the attr is initialised by
        // pthread_getattr_np before it is read and destroyed after.
        unsafe {
            let tid = libc::syscall(libc::SYS_gettid) as u64;
            let mut attr = std::mem::MaybeUninit::<libc::pthread_attr_t>::uninit();
            if libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()) != 0 {
                return None;
            }
            let mut low: *mut libc::c_void = std::ptr::null_mut();
            let mut size: libc::size_t = 0;
            let ok = libc::pthread_attr_getstack(attr.as_ptr(), &mut low, &mut size) == 0;
            libc::pthread_attr_destroy(attr.as_mut_ptr());
            let low = low as u64;
            (ok && tid != 0 && size != 0).then_some(Self { thread: tid, stack: (low, low.saturating_add(size as u64)) })
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn current() -> Option<Self> {
        None
    }
}

/// Stops `target`, copies its frames, resumes it. `None` when the thread
/// could not be stopped or read (or not macOS). Never call it on `target`
/// itself.
#[cfg(target_os = "macos")]
pub fn sample(target: Target) -> Option<Frames> {
    mod mach {
        extern "C" {
            pub fn thread_suspend(thread: u32) -> i32;
            pub fn thread_resume(thread: u32) -> i32;
            pub fn thread_get_state(thread: u32, flavor: i32, state: *mut u32, count: *mut u32) -> i32;
        }
    }
    struct Resume(u32);
    impl Drop for Resume {
        fn drop(&mut self) {
            // SAFETY: resumes the suspend below, exactly once.
            unsafe { mach::thread_resume(self.0) };
        }
    }

    let port = target.thread as u32;
    // SAFETY: a valid port of a thread of this process; resumed by `Resume`.
    if unsafe { mach::thread_suspend(port) } != 0 {
        return None;
    }
    let _resume = Resume(port);
    // (pc, the return address in a register if any, frame pointer).
    #[cfg(target_arch = "aarch64")]
    let (pc, lr, fp) = {
        // ARM_THREAD_STATE64: x0..x28, fp, lr, sp, pc (u64), cpsr, pad (u32).
        let mut state = [0u64; 34];
        let mut count = 68u32;
        // SAFETY: `state` holds ARM_THREAD_STATE64_COUNT u32s.
        if unsafe { mach::thread_get_state(port, 6, state.as_mut_ptr().cast(), &mut count) } != 0 {
            return None;
        }
        (state[32], Some(state[30]), state[29])
    };
    #[cfg(target_arch = "x86_64")]
    let (pc, lr, fp) = {
        // x86_THREAD_STATE64: rax rbx rcx rdx rdi rsi rbp rsp r8..r15 rip …
        let mut state = [0u64; 21];
        let mut count = 42u32;
        // SAFETY: `state` holds x86_THREAD_STATE64_COUNT u32s.
        if unsafe { mach::thread_get_state(port, 4, state.as_mut_ptr().cast(), &mut count) } != 0 {
            return None;
        }
        (state[16], None, state[6])
    };
    let mut frames = Frames { pcs: [0; MAX_FRAMES], len: 0 };
    fn push(frames: &mut Frames, pc: u64) {
        let pc = strip_pac(pc);
        if pc != 0 && frames.len < MAX_FRAMES {
            frames.pcs[frames.len] = pc;
            frames.len += 1;
        }
    }
    push(&mut frames, pc);
    if let Some(lr) = lr {
        push(&mut frames, lr);
    }
    let mut fp = fp;
    while frames.len < MAX_FRAMES && valid_frame(fp, target.stack) {
        // SAFETY: `fp .. fp + 16` lies inside the stopped thread's own
        // stack (checked by `valid_frame`): mapped, and no one writes it.
        let (next, ret) = unsafe { (std::ptr::read_volatile(fp as *const u64), std::ptr::read_volatile((fp + 8) as *const u64)) };
        push(&mut frames, ret);
        if next <= fp {
            break;
        }
        fp = next;
    }
    drop(_resume);
    // The leaf's own frame may already hold `lr`: drop the repeat.
    if frames.len >= 3 && frames.pcs[1] == frames.pcs[2] {
        frames.pcs.copy_within(2..frames.len, 1);
        frames.len -= 1;
    }
    Some(frames)
}

/// Copies the stack of `target` while it sits in a syscall and walks it.
/// `None` when it runs (no syscall to read), moved while it was read, or
/// its stack could not be read.
#[cfg(target_os = "linux")]
pub fn sample(target: Target) -> Option<Frames> {
    let path = format!("/proc/self/task/{}/syscall", target.thread);
    let (sp, pc) = syscall_sp_pc(&std::fs::read_to_string(&path).ok()?)?;
    let (low, high) = target.stack;
    if sp >= high || sp < low {
        return None;
    }
    let len = (high - sp).min(MAX_SCAN as u64) as usize & !7;
    let mut words = vec![0u64; len / 8];
    let local = libc::iovec { iov_base: words.as_mut_ptr().cast(), iov_len: len };
    let remote = libc::iovec { iov_base: sp as *mut libc::c_void, iov_len: len };
    // SAFETY: reads this process's own memory into `words` (`len` bytes);
    // an unmapped page fails the call, it never faults.
    let read = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
    if read <= 0 {
        return None;
    }
    words.truncate(read as usize / 8);
    // The thread left the syscall while it was copied: the copy is torn.
    if syscall_sp_pc(&std::fs::read_to_string(&path).ok()?)? != (sp, pc) {
        return None;
    }
    let stack = Stack { sp, words: &words };
    let text = text_ranges();
    // Words that point right after a call into the binary or libc, with
    // the slot each sits in: the return addresses, and some stale ones.
    let candidates = || stack.words.iter().enumerate().filter(|(_, word)| returns_into(text, **word)).map(|(i, word)| (sp + 8 * i as u64, *word));
    // A walk starts in the binary only: a stale libc word right below the
    // first real frame would walk one frame longer than the real start.
    #[cfg(target_arch = "x86_64")]
    if let Some((frames, start)) = cfi::unwind(pc, &stack, |at| returns_into(text, at), candidates().filter(|(_, word)| in_exe(text, *word))) {
        // #EXP-2731: a walk that started on a return address into the binary
        // skipped the frames below it (a driver's, libc's): keep the words
        // there that return into another object, leaf first.
        return Some(match start {
            Some(slot) => with_gap(&frames, candidates().take_while(|(at, _)| *at < slot).filter(|(_, word)| !in_exe(text, *word)).map(|(_, word)| word)),
            None => frames,
        });
    }
    let mut frames = Frames { pcs: [0; MAX_FRAMES], len: 1 };
    frames.pcs[0] = pc;
    for (_, word) in candidates().take(MAX_FRAMES - 1) {
        frames.pcs[frames.len] = word;
        frames.len += 1;
    }
    Some(frames)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn sample(_: Target) -> Option<Frames> {
    None
}

/// Pure: `frames` (leaf, then a walk) with `gap` between the leaf and the
/// walk, up to [`MAX_FRAMES`].
#[cfg_attr(not(all(target_os = "linux", target_arch = "x86_64")), allow(dead_code))]
fn with_gap(frames: &Frames, gap: impl Iterator<Item = u64>) -> Frames {
    let mut out = Frames { pcs: [0; MAX_FRAMES], len: 0 };
    let walk = frames.as_slice();
    for pc in walk.iter().take(1).copied().chain(gap).chain(walk.iter().skip(1).copied()).take(MAX_FRAMES) {
        out.pcs[out.len] = pc;
        out.len += 1;
    }
    out
}

/// Linux: a copy of a thread's stack from its stack pointer up.
#[cfg(target_os = "linux")]
struct Stack<'a> {
    sp: u64,
    words: &'a [u64],
}

#[cfg(target_os = "linux")]
impl Stack<'_> {
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    fn read(&self, at: u64) -> Result<u64, ()> {
        let offset = at.checked_sub(self.sp).ok_or(())?;
        if offset % 8 != 0 {
            return Err(());
        }
        self.words.get((offset / 8) as usize).copied().ok_or(())
    }
}

/// Linux: `at` lies in the binary's own text.
#[cfg(target_os = "linux")]
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
fn in_exe(text: &[TextRange], at: u64) -> bool {
    text.iter().any(|range| range.exe && at >= range.low && at < range.high)
}

/// Linux: `at` points into `text` right after a call instruction.
#[cfg(target_os = "linux")]
fn returns_into(text: &[TextRange], at: u64) -> bool {
    let Some(start) = at.checked_sub(CALL_WINDOW) else { return false };
    if !text.iter().any(|range| start >= range.low && at <= range.high) {
        return false;
    }
    // SAFETY: `start .. at` lies inside a mapped, read-only text segment of
    // the binary or of an object `text_ranges` pinned: mapped for the
    // process's life.
    follows_call(unsafe { std::slice::from_raw_parts(start as *const u8, CALL_WINDOW as usize) })
}

/// Linux x86_64: the copied stack unwound by CFI (framehop over the
/// `.eh_frame` the binary and libc carry in memory).
///
/// The kernel gives a blocked thread's stack pointer and pc, no other
/// register. A libc built with frame pointers (Ubuntu 24.04 on) finds its
/// frame through `rbp`, so the walk from the pc alone may stop in libc at
/// once. So it also starts at each of the first candidate return addresses
/// (slot + 8 = the caller's stack pointer, the word below the slot = the
/// `rbp` a frame-pointer callee pushed), every walk going on only while
/// each frame returns right after a call, and keeps the longest.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod cfi {
    use super::{Frames, Stack, MAX_FRAMES};
    use framehop::x86_64::{CacheX86_64, UnwindRegsX86_64, UnwinderX86_64};
    use framehop::{ExplicitModuleSectionInfo, FrameAddress, Module, Unwinder};
    use std::sync::{Mutex, OnceLock};

    /// Frames a walk must go on for to count.
    const MIN_WALK: usize = 3;
    /// Candidate starts tried.
    const STARTS: usize = 16;
    /// The most frames one walk counts.
    const MAX_WALK: usize = 2048;

    type Walker = (UnwinderX86_64<&'static [u8]>, CacheX86_64);

    /// Walks from (`pc`, `stack.sp`) and from each of the first candidate
    /// starts; the longest walk wins, with the stack slot it started from
    /// (`None`: the pc).
    pub(super) fn unwind(pc: u64, stack: &Stack<'_>, returns: impl Fn(u64) -> bool, candidates: impl Iterator<Item = (u64, u64)>) -> Option<(Frames, Option<u64>)> {
        static WALKER: OnceLock<Option<Mutex<Walker>>> = OnceLock::new();
        let walker = WALKER.get_or_init(|| modules().map(|unwinder| Mutex::new((unwinder, CacheX86_64::new())))).as_ref()?;
        let mut walker = walker.lock().unwrap_or_else(|poison| poison.into_inner());
        let (unwinder, cache) = &mut *walker;
        let mut best: Option<(usize, Frames, Option<u64>)> = None;
        let mut consider = |depth: usize, frames: Frames, start: Option<u64>| {
            if depth >= MIN_WALK && best.as_ref().is_none_or(|(most, _, _)| depth > *most) {
                best = Some((depth, frames, start));
            }
        };
        let mut frames = Frames { pcs: [0; MAX_FRAMES], len: 1 };
        frames.pcs[0] = pc;
        let mut regs = UnwindRegsX86_64::new(pc, stack.sp, 0);
        let depth = walk(unwinder, cache, stack, &returns, FrameAddress::from_instruction_pointer(pc), &mut regs, &mut frames);
        consider(depth, frames, None);
        for (slot, ret) in candidates.take(STARTS) {
            let Some(start) = FrameAddress::from_return_address(ret) else { continue };
            let mut frames = Frames { pcs: [0; MAX_FRAMES], len: 2 };
            frames.pcs[0] = pc;
            frames.pcs[1] = ret;
            let bp = slot.checked_sub(8).and_then(|below| stack.read(below).ok()).unwrap_or(0);
            let mut regs = UnwindRegsX86_64::new(ret, slot + 8, bp);
            let depth = walk(unwinder, cache, stack, &returns, start, &mut regs, &mut frames);
            consider(depth + 1, frames, Some(slot));
        }
        best.map(|(_, frames, start)| (frames, start))
    }

    /// Unwinds from `address` while each next frame returns right after a
    /// call, keeping the first [`MAX_FRAMES`] in `frames`; how many frames
    /// it walked (up to [`MAX_WALK`]). A walk that started on a stale word
    /// lands on a real frame further up and skips the ones in between: the
    /// real start walks more.
    fn walk(unwinder: &UnwinderX86_64<&'static [u8]>, cache: &mut CacheX86_64, stack: &Stack<'_>, returns: &impl Fn(u64) -> bool, mut address: FrameAddress, regs: &mut UnwindRegsX86_64, frames: &mut Frames) -> usize {
        let mut read = |at: u64| stack.read(at);
        let mut walked = 0;
        while walked < MAX_WALK {
            let Ok(Some(next)) = unwinder.unwind_frame(address, regs, cache, &mut read) else { break };
            let Some(at) = FrameAddress::from_return_address(next).filter(|_| returns(next)) else { break };
            if frames.len < MAX_FRAMES {
                frames.pcs[frames.len] = next;
                frames.len += 1;
            }
            walked += 1;
            address = at;
        }
        walked
    }

    /// The binary and every object [`super::text_ranges`] pinned as framehop
    /// modules: all stay mapped for the process's life.
    fn modules() -> Option<UnwinderX86_64<&'static [u8]>> {
        let mut found: Vec<Module<&'static [u8]>> = Vec::new();
        unsafe extern "C" fn each(info: *mut libc::dl_phdr_info, _: libc::size_t, data: *mut libc::c_void) -> libc::c_int {
            // SAFETY: the loader hands a valid info for the call's duration;
            // `data` is the `Vec` below.
            let (info, found) = unsafe { (&*info, &mut *(data as *mut Vec<Module<&'static [u8]>>)) };
            // SAFETY: as above, a NUL-terminated name or null.
            let name = if info.dlpi_name.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(info.dlpi_name) }.to_string_lossy().into_owned() };
            let is_exe = name.is_empty();
            // SAFETY: as above, `dlpi_phnum` headers.
            let headers = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
            let pinned = headers.iter().any(|h| h.p_type == libc::PT_LOAD && h.p_flags & libc::PF_X != 0 && super::in_text(super::text_ranges(), info.dlpi_addr + h.p_vaddr));
            if is_exe || pinned {
                // SAFETY: `dlpi_phdr` points at `dlpi_phnum` headers of an
                // object that stays mapped (the binary, libc).
                let module = unsafe { module(if is_exe { "exe".into() } else { name }, info.dlpi_addr, headers) };
                found.extend(module);
            }
            0
        }
        // SAFETY: `each` matches the callback's signature and only touches
        // `found` through `data`.
        unsafe { libc::dl_iterate_phdr(Some(each), (&mut found as *mut Vec<Module<&'static [u8]>>).cast()) };
        if found.is_empty() {
            return None;
        }
        let mut unwinder = UnwinderX86_64::new();
        for module in found {
            unwinder.add_module(module);
        }
        Some(unwinder)
    }

    /// One loaded object as a module: its executable segment, its
    /// `.eh_frame_hdr` (`PT_GNU_EH_FRAME`) and the `.eh_frame` that names,
    /// as slices of the mapped image.
    ///
    /// SAFETY: `base` and `headers` describe an object mapped for the
    /// process's life.
    unsafe fn module(name: String, base: u64, headers: &[libc::Elf64_Phdr]) -> Option<Module<&'static [u8]>> {
        let text = headers.iter().find(|h| h.p_type == libc::PT_LOAD && h.p_flags & libc::PF_X != 0)?;
        let hdr = headers.iter().find(|h| h.p_type == libc::PT_GNU_EH_FRAME)?;
        // SAFETY: segments of a mapped object (the caller's promise).
        let slice = |vaddr: u64, len: u64| -> &'static [u8] { unsafe { std::slice::from_raw_parts((base + vaddr) as *const u8, len as usize) } };
        let hdr_data = slice(hdr.p_vaddr, hdr.p_memsz);
        // eh_frame_hdr: version 1, the eh_frame_ptr encoding, then the
        // pointer; linkers write it pc-relative sdata4 (0x1b).
        if hdr_data.len() < 8 || hdr_data[0] != 1 || hdr_data[1] != 0x1b {
            return None;
        }
        let relative = i32::from_le_bytes(hdr_data[4..8].try_into().ok()?) as i64;
        let eh_frame = (hdr.p_vaddr as i64 + 4 + relative) as u64;
        // `.eh_frame`'s size is not in the header: up to its segment's end.
        let segment = headers.iter().find(|h| h.p_type == libc::PT_LOAD && eh_frame >= h.p_vaddr && eh_frame < h.p_vaddr + h.p_memsz)?;
        let eh_frame_len = segment.p_vaddr + segment.p_memsz - eh_frame;
        let info = ExplicitModuleSectionInfo {
            base_svma: 0,
            text_svma: Some(text.p_vaddr..text.p_vaddr + text.p_memsz),
            text: Some(slice(text.p_vaddr, text.p_memsz)),
            eh_frame_svma: Some(eh_frame..eh_frame + eh_frame_len),
            eh_frame: Some(slice(eh_frame, eh_frame_len)),
            eh_frame_hdr_svma: Some(hdr.p_vaddr..hdr.p_vaddr + hdr.p_memsz),
            eh_frame_hdr: Some(hdr_data),
            ..Default::default()
        };
        let loads = || headers.iter().filter(|h| h.p_type == libc::PT_LOAD);
        let low = loads().map(|h| h.p_vaddr).min()?;
        let high = loads().map(|h| h.p_vaddr + h.p_memsz).max()?;
        Some(Module::new(name, base + low..base + high, base, info))
    }
}

/// Linux: the most stack (from the stack pointer up) one sample copies.
#[cfg(target_os = "linux")]
const MAX_SCAN: usize = 512 * 1024;

/// The bytes before a return address [`follows_call`] reads.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const CALL_WINDOW: u64 = if cfg!(target_arch = "aarch64") { 4 } else { 7 };

/// Linux: the executable mappings of the binary and of every shared object
/// loaded when first asked (the first hang's first sample: after the GPU
/// driver loaded), each pinned so it can never be unmapped while the
/// watchdog reads its text and CFI. An object that cannot be pinned (not
/// one the loader knows) is left out.
#[cfg(target_os = "linux")]
fn text_ranges() -> &'static [TextRange] {
    static RANGES: std::sync::OnceLock<Vec<TextRange>> = std::sync::OnceLock::new();
    RANGES.get_or_init(|| {
        let Some(exe) = std::fs::read_link("/proc/self/exe").ok() else { return Vec::new() };
        let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
        let mut pinned: std::collections::HashMap<String, bool> = std::collections::HashMap::new();
        text_mappings(&maps, &exe.to_string_lossy())
            .into_iter()
            .filter(|(range, path)| range.exe || *pinned.entry(path.clone()).or_insert_with(|| pin(path)))
            .map(|(range, _)| range)
            .collect()
    })
}

/// Linux: keeps the loaded object at `path` mapped for the process's life
/// (`RTLD_NOLOAD`: never loads one; `RTLD_NODELETE`: never unloads it).
#[cfg(target_os = "linux")]
fn pin(path: &str) -> bool {
    let Ok(path) = std::ffi::CString::new(path) else { return false };
    // SAFETY: a NUL-terminated path; NOLOAD only finds an object already
    // loaded (no constructor runs), and the handle is deliberately kept.
    !unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD | libc::RTLD_NODELETE) }.is_null()
}

/// Pure: `/proc/<pid>/maps` → the executable ranges mapped from a file,
/// with the file (`exe`'s marked).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn text_mappings(maps: &str, exe: &str) -> Vec<(TextRange, String)> {
    maps.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let range = fields.next()?;
            let perms = fields.next()?;
            let path = fields.nth(3)?;
            if !perms.contains('x') || !path.starts_with('/') {
                return None;
            }
            let (low, high) = range.split_once('-')?;
            Some((TextRange { low: u64::from_str_radix(low, 16).ok()?, high: u64::from_str_radix(high, 16).ok()?, exe: path == exe }, path.to_string()))
        })
        .collect()
}

/// Pure: `at` lies in one of `text`'s ranges.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn in_text(text: &[TextRange], at: u64) -> bool {
    text.iter().any(|range| at >= range.low && at < range.high)
}

/// One executable mapping: `low .. high`, of the binary itself or of a
/// shared object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct TextRange {
    low: u64,
    high: u64,
    exe: bool,
}

/// Pure: `/proc/<pid>/task/<tid>/syscall` → (stack pointer, pc) of a thread
/// blocked in the kernel: `nr a1 … a6 sp pc` in a syscall, `-1 sp pc`
/// blocked outside one; `running` reads nothing.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn syscall_sp_pc(text: &str) -> Option<(u64, u64)> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    if fields.len() < 3 || fields[0] == "running" {
        return None;
    }
    let hex = |field: &str| u64::from_str_radix(field.strip_prefix("0x")?, 16).ok();
    let sp = hex(fields[fields.len() - 2])?;
    let pc = hex(fields[fields.len() - 1])?;
    (sp != 0 && pc != 0).then_some((sp, pc))
}

/// Pure: `before` (the [`CALL_WINDOW`] bytes ending at a candidate return
/// address) ends in a call instruction. x86_64: `call rel32` (`E8`) or
/// `call r/m` (`FF /2`, any addressing form, a REX prefix aside); aarch64:
/// `bl`, `blr` or `blraa`-family.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn follows_call(before: &[u8]) -> bool {
    if cfg!(target_arch = "aarch64") {
        let Some(word) = before.last_chunk::<4>() else { return false };
        let insn = u32::from_le_bytes(*word);
        return insn & 0xFC00_0000 == 0x9400_0000 || insn & 0xFFFF_FC1F == 0xD63F_0000 || insn & 0xFEFF_F800 == 0xD63F_0800;
    }
    let n = before.len();
    if n >= 5 && before[n - 5] == 0xE8 {
        return true;
    }
    (2..=7.min(n)).any(|len| {
        let at = n - len;
        before[at] == 0xFF && before.get(at + 1).is_some_and(|&modrm| modrm & 0x38 == 0x10 && call_rm_len(modrm, before.get(at + 2).copied()) == len)
    })
}

/// Pure: the length of an `FF /2` call from its ModRM (and SIB) byte.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn call_rm_len(modrm: u8, sib: Option<u8>) -> usize {
    let (mode, rm) = (modrm >> 6, modrm & 7);
    let sib_base_disp32 = sib.is_some_and(|sib| sib & 7 == 5);
    match (mode, rm) {
        (3, _) => 2,
        (0, 4) if sib_base_disp32 => 7,
        (0, 4) => 3,
        (0, 5) => 6,
        (0, _) => 2,
        (1, 4) => 4,
        (1, _) => 3,
        (2, 4) => 7,
        _ => 6,
    }
}

/// Pure: a frame record at `fp` lies wholly inside `stack` and is aligned.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn valid_frame(fp: u64, (low, high): (u64, u64)) -> bool {
    fp % 8 == 0 && fp >= low && fp.checked_add(16).is_some_and(|end| end <= high)
}

/// Pure: an arm64e return address may carry a pointer signature in its
/// high bits; user addresses fit in 47.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn strip_pac(pc: u64) -> u64 {
    pc & 0x0000_7fff_ffff_ffff
}

/// A sampled stack, named.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    /// Leaf first: `function (file:line) @ object+0xoffset`, or only
    /// `object+0xoffset` where no symbol names it (Linux; elsewhere the
    /// name alone, or the raw address).
    pub frames: Vec<String>,
    /// Each object a frame lies in, once, in order of first use:
    /// `object build-id <hex>` (Linux).
    pub modules: Vec<String>,
}

impl Named {
    /// The innermost frame of our own code (`ui::…`, `sync::…`): who did
    /// it, without its object offset.
    pub fn site(&self, ours: &[&str]) -> Option<&str> {
        self.frames.iter().map(String::as_str).find(|frame| is_ours(frame, ours)).map(bare)
    }

    /// The innermost named frame (the syscall it sits in: `__open`,
    /// `fsync`), without its object offset; a libc without symbols for its
    /// syscall wrappers (Ubuntu 26.04's `clock_nanosleep`, #EXP-2756) leaves
    /// an unnamed frame (`0x…`, `object+0x…`) first, so the first frame only
    /// when none has a name.
    pub fn leaf(&self) -> Option<&str> {
        self.frames.iter().map(String::as_str).find(|frame| !is_unnamed(frame)).or_else(|| self.frames.first().map(String::as_str)).map(bare)
    }
}

/// Pure: a frame no symbol names: a raw address or a lone
/// `object+0xoffset`.
fn is_unnamed(frame: &str) -> bool {
    frame.starts_with("0x") || (!frame.contains(" @ ") && !frame.contains(' ') && frame.rsplit_once("+0x").is_some_and(|(_, hex)| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())))
}

/// Pure: a named frame without its ` @ object+0xoffset`.
fn bare(frame: &str) -> &str {
    frame.split(" @ ").next().unwrap_or(frame)
}

/// Names `pcs` from the binary's symbols. Slow the first time (it reads the
/// symbol table): off the main thread only.
pub fn name(pcs: &[u64]) -> Named {
    let objects = loaded_objects();
    let mut used: Vec<usize> = Vec::new();
    let mut frames = Vec::with_capacity(pcs.len());
    for (i, pc) in pcs.iter().enumerate() {
        let place = objects.iter().position(|object| object.contains(*pc)).map(|index| {
            if !used.contains(&index) {
                used.push(index);
            }
            let object = &objects[index];
            format!("{}+{:#x}", object.file, pc - object.base)
        });
        // A return address points past the call: look up the call itself.
        let at = if i == 0 { *pc } else { pc.saturating_sub(1) };
        let mut names = Vec::new();
        backtrace::resolve(at as *mut std::ffi::c_void, |symbol| {
            let Some(name) = symbol.name() else { return };
            let mut text = format!("{name:#}");
            if let (Some(file), Some(line)) = (symbol.filename(), symbol.lineno()) {
                let file = file.to_string_lossy();
                // Our own files keep their crate dir (`ui/src/shell.rs`):
                // macOS debug info names a function without its module path.
                let short = match file.rsplit_once("/crates/") {
                    Some((_, ours)) => ours.to_string(),
                    None => file.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/"),
                };
                text.push_str(&format!(" ({short}:{line})"));
            }
            names.push(text);
        });
        match (names.first_mut(), place) {
            (Some(first), Some(place)) => first.push_str(&format!(" @ {place}")),
            (None, Some(place)) => names.push(place),
            (None, None) => names.push(format!("{pc:#x}")),
            (Some(_), None) => {}
        }
        frames.extend(names);
    }
    let modules = used.into_iter().map(|index| {
        let object = &objects[index];
        format!("{} build-id {}", object.file, object.build_id.as_deref().unwrap_or("none"))
    });
    Named { frames, modules: modules.collect() }
}

/// A loaded object: its file name, load bias (`dlpi_addr`: runtime address
/// minus the ELF's own), executable ranges and GNU build id.
#[derive(Clone, Debug, PartialEq)]
struct Object {
    file: String,
    base: u64,
    text: Vec<(u64, u64)>,
    build_id: Option<String>,
}

impl Object {
    fn contains(&self, at: u64) -> bool {
        self.text.iter().any(|(low, high)| at >= *low && at < *high)
    }
}

/// Linux: every object loaded now (the binary's file name from
/// `/proc/self/exe`).
#[cfg(target_os = "linux")]
fn loaded_objects() -> Vec<Object> {
    unsafe extern "C" fn each(info: *mut libc::dl_phdr_info, _: libc::size_t, data: *mut libc::c_void) -> libc::c_int {
        // SAFETY: the loader hands a valid info, whose headers and segments
        // stay mapped for the call; `data` is the `Vec` below.
        let (info, found) = unsafe { (&*info, &mut *(data as *mut Vec<Object>)) };
        // SAFETY: as above.
        let headers = unsafe { std::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
        // SAFETY: as above, a NUL-terminated name or null.
        let path = if info.dlpi_name.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(info.dlpi_name) }.to_string_lossy().into_owned() };
        let text: Vec<(u64, u64)> = headers.iter().filter(|h| h.p_type == libc::PT_LOAD && h.p_flags & libc::PF_X != 0).map(|h| (info.dlpi_addr + h.p_vaddr, info.dlpi_addr + h.p_vaddr + h.p_memsz)).collect();
        if text.is_empty() {
            return 0;
        }
        let build_id = headers.iter().filter(|h| h.p_type == libc::PT_NOTE).find_map(|h| {
            // SAFETY: a note segment of the object, mapped for the call.
            gnu_build_id(unsafe { std::slice::from_raw_parts((info.dlpi_addr + h.p_vaddr) as *const u8, h.p_memsz as usize) })
        });
        found.push(Object { file: path.rsplit('/').next().unwrap_or_default().to_string(), base: info.dlpi_addr, text, build_id });
        0
    }
    let mut found: Vec<Object> = Vec::new();
    // SAFETY: `each` matches the callback's signature and only touches
    // `found` through `data`.
    unsafe { libc::dl_iterate_phdr(Some(each), (&mut found as *mut Vec<Object>).cast()) };
    let exe = std::fs::read_link("/proc/self/exe").ok().and_then(|exe| exe.file_name().map(|file| file.to_string_lossy().into_owned()));
    for object in found.iter_mut().filter(|object| object.file.is_empty()) {
        object.file = exe.clone().unwrap_or_else(|| "exe".into());
    }
    found
}

#[cfg(not(target_os = "linux"))]
fn loaded_objects() -> Vec<Object> {
    Vec::new()
}

/// Pure: the GNU build id (`NT_GNU_BUILD_ID`) in an ELF note segment, as
/// lowercase hex.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn gnu_build_id(mut notes: &[u8]) -> Option<String> {
    let align = |n: usize| n.checked_add(3).map(|n| n & !3);
    while notes.len() >= 12 {
        let word = |at: usize| u32::from_ne_bytes(notes[at..at + 4].try_into().unwrap()) as usize;
        let (name_len, desc_len, kind) = (word(0), word(4), word(8));
        let name_end = align(name_len)?.checked_add(12)?;
        let desc_end = name_end.checked_add(align(desc_len)?)?;
        if desc_end > notes.len() {
            return None;
        }
        if kind == 3 && name_len == 4 && &notes[12..16] == b"GNU\0" {
            return Some(notes[name_end..name_end + desc_len].iter().map(|byte| format!("{byte:02x}")).collect());
        }
        notes = &notes[desc_end..];
    }
    None
}

/// Pure: whether a demangled frame name is in one of `ours` (module-path
/// prefixes), also as the `Self` of a trait impl (`<ui::Shell as …>`), or
/// its file lies in one of their crate dirs (`f (chat-store/src/x.rs:4)`).
fn is_ours(frame: &str, ours: &[&str]) -> bool {
    let path = frame.trim_start_matches('<');
    ours.iter().any(|crate_name| {
        path.strip_prefix(crate_name).is_some_and(|rest| rest.starts_with("::"))
            || frame.contains(&format!(" ({crate_name}/")) || frame.contains(&format!(" ({}/", crate_name.replace('_', "-")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_lies_inside_the_stack() {
        let stack = (0x1000, 0x2000);
        assert!(valid_frame(0x1000, stack));
        assert!(valid_frame(0x1ff0, stack));
        assert!(!valid_frame(0x1ff8, stack));
        assert!(!valid_frame(0x0ff8, stack));
        assert!(!valid_frame(0x1004, stack));
        assert!(!valid_frame(u64::MAX - 7, (0, u64::MAX)));
    }

    #[test]
    fn the_site_is_the_innermost_frame_of_ours() {
        let named = Named {
            frames: vec![
                "__open".into(),
                "std::fs::read_to_string::inner (fs.rs:300)".into(),
                "<ui::shell::Shell as gpui::Render>::render (shell.rs:12)".into(),
                "gpui::window::Window::draw".into(),
            ],
            modules: Vec::new(),
        };
        assert_eq!(named.leaf(), Some("__open"));
        // #EXP-2756: a libc syscall wrapper without a symbol is skipped.
        let unnamed = Named { frames: vec!["0x76796e0b4712".into(), "std::sys::thread::unix::sleep::nanosleep (thread/unix.rs:566)".into()], modules: Vec::new() };
        assert_eq!(unnamed.leaf(), Some("std::sys::thread::unix::sleep::nanosleep (thread/unix.rs:566)"));
        assert_eq!(Named { frames: vec!["0x1".into()], modules: Vec::new() }.leaf(), Some("0x1"));
        // #EXP-2731: the same with object offsets.
        let placed = Named { frames: vec!["libc.so.6+0xe8712".into(), "std::sys::thread::unix::sleep::nanosleep (thread/unix.rs:566) @ exp-desktop+0x1234".into()], modules: Vec::new() };
        assert_eq!(placed.leaf(), Some("std::sys::thread::unix::sleep::nanosleep (thread/unix.rs:566)"));
        assert_eq!(Named { frames: vec!["libc.so.6+0xe8712".into()], modules: Vec::new() }.leaf(), Some("libc.so.6+0xe8712"));
        assert_eq!(named.site(&["ui", "sync"]), Some("<ui::shell::Shell as gpui::Render>::render (shell.rs:12)"));
        assert_eq!(named.site(&["sync"]), None);
        // A crate name that is only a prefix of another is not ours.
        assert!(!is_ours("uicore_gpui::x::y", &["ui"]));
        // macOS debug info: no module path, the crate dir names it.
        assert!(is_ours("render (ui/src/shell.rs:12)", &["ui"]));
        assert!(is_ours("{closure#0} (chat-store/src/lib.rs:3)", &["chat_store"]));
        assert!(!is_ours("render (uicore-gpui/src/lib.rs:12)", &["ui"]));
        assert_eq!(strip_pac(0x8012_0000_1234_5678), 0x0000_0000_1234_5678);
    }

    #[test]
    fn the_syscall_file_reads_sp_and_pc() {
        let blocked = "230 0x0 0x0 0x7ffd1a2b3c40 0x0 0x0 0x0 0x7ffd1a2b3c28 0x7f1e2d3c4b5a\n";
        assert_eq!(syscall_sp_pc(blocked), Some((0x7ffd_1a2b_3c28, 0x7f1e_2d3c_4b5a)));
        assert_eq!(syscall_sp_pc("-1 0x7ffd00001000 0x55550000abcd\n"), Some((0x7ffd_0000_1000, 0x5555_0000_abcd)));
        assert_eq!(syscall_sp_pc("running\n"), None);
        assert_eq!(syscall_sp_pc(""), None);
    }

    #[test]
    fn the_text_is_the_binarys_executable_mappings() {
        let maps = "\
555500000000-555500100000 r--p 00000000 103:02 42 /opt/exp/exp-desktop
555500100000-555502000000 r-xp 00100000 103:02 42 /opt/exp/exp-desktop
7f0000000000-7f0000100000 r-xp 00000000 103:02 77 /usr/lib/x86_64-linux-gnu/libc.so.6
7ffd00000000-7ffd00021000 rw-p 00000000 00:00 0 [stack]
7ffd00100000-7ffd00102000 r-xp 00000000 00:00 0 [vdso]
";
        let lib = "/usr/lib/x86_64-linux-gnu/libnvidia-glcore.so.580.95.05";
        let maps = format!("{maps}7f1000000000-7f1002000000 r-xp 00000000 103:02 91 {lib}\n");
        assert_eq!(
            text_mappings(&maps, "/opt/exp/exp-desktop"),
            vec![
                (TextRange { low: 0x5555_0010_0000, high: 0x5555_0200_0000, exe: true }, "/opt/exp/exp-desktop".to_string()),
                (TextRange { low: 0x7f00_0000_0000, high: 0x7f00_0010_0000, exe: false }, "/usr/lib/x86_64-linux-gnu/libc.so.6".to_string()),
                (TextRange { low: 0x7f10_0000_0000, high: 0x7f10_0200_0000, exe: false }, lib.to_string()),
            ]
        );
        let text: Vec<TextRange> = text_mappings(&maps, "/opt/exp/exp-desktop").into_iter().map(|(range, _)| range).collect();
        assert!(in_text(&text, 0x7f10_0000_1234));
        assert!(!in_text(&text, 0x7f10_0200_0000));
    }

    #[test]
    fn a_note_segment_names_its_gnu_build_id() {
        let note = |kind: u32, name: &[u8], desc: &[u8]| {
            let mut out = Vec::new();
            out.extend((name.len() as u32).to_ne_bytes());
            out.extend((desc.len() as u32).to_ne_bytes());
            out.extend(kind.to_ne_bytes());
            out.extend(name);
            out.resize(out.len().next_multiple_of(4), 0);
            out.extend(desc);
            out.resize(out.len().next_multiple_of(4), 0);
            out
        };
        // An ABI tag first, then the build id.
        let mut notes = note(1, b"GNU\0", &[0, 0, 0, 0, 3, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0]);
        notes.extend(note(3, b"GNU\0", &[0xde, 0xad, 0xbe, 0xef, 0x01]));
        assert_eq!(gnu_build_id(&notes).as_deref(), Some("deadbeef01"));
        assert_eq!(gnu_build_id(&note(1, b"GNU\0", &[0; 16])), None);
        assert_eq!(gnu_build_id(&notes[..20]), None, "a cut note is no build id");
    }

    #[test]
    fn the_gap_below_a_walk_goes_between_the_leaf_and_the_walk() {
        let mut frames = Frames { pcs: [0; MAX_FRAMES], len: 3 };
        frames.pcs[..3].copy_from_slice(&[1, 10, 11]);
        assert_eq!(with_gap(&frames, [5, 6].into_iter()).as_slice(), [1, 5, 6, 10, 11]);
        assert_eq!(with_gap(&frames, std::iter::empty()).as_slice(), [1, 10, 11]);
        let full = with_gap(&frames, std::iter::repeat(7).take(MAX_FRAMES));
        assert_eq!(full.len, MAX_FRAMES);
        assert_eq!(full.pcs[0], 1);
    }

    /// #EXP-2731: every frame says which object it lies in and where, and
    /// each object comes with its build id, so a stripped release stack
    /// symbolizes against the uploaded debug file.
    #[cfg(target_os = "linux")]
    #[test]
    fn frames_name_their_object_offset_and_build_id() {
        #[inline(never)]
        fn exp_2731_here() -> u64 {
            exp_2731_here as fn() -> u64 as usize as u64
        }
        let pc = std::hint::black_box(exp_2731_here()) + 1;
        let named = name(&[pc, libc::getpid as unsafe extern "C" fn() -> libc::pid_t as usize as u64 + 1]);
        let exe = std::fs::read_link("/proc/self/exe").unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let objects = loaded_objects();
        let own = objects.iter().find(|object| object.contains(pc)).expect("the test binary");
        assert_eq!(own.file, exe);
        assert!(named.frames[0].ends_with(&format!(" @ {exe}+{:#x}", pc - own.base)), "{:#?}", named.frames);
        assert!(named.frames.iter().any(|frame| frame.contains("libc.so.6+0x")), "{:#?}", named.frames);
        assert_eq!(named.modules.len(), 2, "{:#?}", named.modules);
        assert!(named.modules[0].starts_with(&format!("{exe} build-id ")), "{:#?}", named.modules);
        assert!(named.modules[1].starts_with("libc.so.6 build-id ") && !named.modules[1].ends_with(" none"), "{:#?}", named.modules);
        assert_eq!(named.leaf(), named.frames[0].split(" @ ").next());
    }

    /// #EXP-2731: a stack that runs through another shared object (here
    /// libgcc_s's unwinder calling back into the binary, as a GPU driver
    /// sits between wgpu and libc's sleep) keeps that object's frames.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn a_stack_through_another_object_keeps_its_frames() {
        use std::sync::mpsc;
        #[inline(never)]
        fn exp_2731_asleep_under_libgcc(target: mpsc::Sender<Target>) {
            let mut once = Some(target);
            backtrace::trace(|_| {
                if let Some(target) = once.take() {
                    target.send(Target::current().unwrap()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(600));
                }
                false
            });
            std::hint::black_box(());
        }
        let (target_tx, target_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || exp_2731_asleep_under_libgcc(target_tx));
        let target = target_rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let frames = sample(target).expect("sampled");
        thread.join().unwrap();
        let named = name(frames.as_slice());
        assert!(named.leaf().is_some_and(|leaf| leaf.contains("nanosleep")), "{:#?}", named.frames);
        assert!(named.frames.iter().any(|frame| frame.contains("libgcc_s.so.1+0x")), "{:#?}", named.frames);
        assert!(named.modules.iter().any(|module| module.starts_with("libgcc_s.so.1 build-id ")), "{:#?}", named.modules);
        assert!(named.frames.iter().any(|frame| frame.contains("exp_2731_asleep_under_libgcc")), "{:#?}", named.frames);
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn a_return_address_follows_a_call() {
        // call rel32
        assert!(follows_call(&[0x90, 0x90, 0xE8, 1, 2, 3, 4]));
        // call rax / call r11 (REX)
        assert!(follows_call(&[0, 0, 0, 0, 0, 0xFF, 0xD0]));
        assert!(follows_call(&[0, 0, 0, 0, 0x41, 0xFF, 0xD3]));
        // call [rax]; call [rbx+8]; call [rip+disp32]; call [rax+rcx*8+disp32]
        assert!(follows_call(&[0, 0, 0, 0, 0, 0xFF, 0x10]));
        assert!(follows_call(&[0, 0, 0, 0, 0xFF, 0x53, 0x08]));
        assert!(follows_call(&[0, 0xFF, 0x15, 1, 2, 3, 4]));
        assert!(follows_call(&[0xFF, 0x94, 0xC8, 1, 2, 3, 4]));
        // jmp rax (FF /4) and plain data are no calls.
        assert!(!follows_call(&[0, 0, 0, 0, 0, 0xFF, 0xE0]));
        assert!(!follows_call(&[0x48, 0x89, 0xC7, 0x48, 0x89, 0xDE, 0x90]));
    }

    /// DESKTOP-2: a thread asleep in a named function reads that function
    /// as its site, from its own stack (Linux: no suspend, no frame
    /// pointers).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_thread_asleep_names_the_function_it_sleeps_in() {
        use std::sync::mpsc;
        #[inline(never)]
        fn desktop_2_asleep_in_here(target: mpsc::Sender<Target>) {
            target.send(Target::current().unwrap()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(600));
            std::hint::black_box(());
        }
        let (target_tx, target_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || desktop_2_asleep_in_here(target_tx));
        let target = target_rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let frames = sample(target).expect("sampled");
        thread.join().unwrap();
        let named = name(frames.as_slice());
        assert!(named.leaf().is_some_and(|leaf| leaf.contains("nanosleep")), "{:#?}", named.frames);
        assert!(named.site(&["observability"]).is_some_and(|f| f.contains("desktop_2_asleep_in_here")), "{:#?}", named.frames);
    }

    /// A running thread has no syscall to read: no sample, no guess.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_running_thread_is_not_sampled() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};
        let stop = Arc::new(AtomicBool::new(false));
        let (target_tx, target_rx) = mpsc::channel();
        let spinning = stop.clone();
        let thread = std::thread::spawn(move || {
            target_tx.send(Target::current().unwrap()).unwrap();
            while !spinning.load(Ordering::Relaxed) {
                std::hint::spin_loop();
            }
        });
        let target = target_rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let sampled = (0..20).filter(|_| sample(target).is_some()).count();
        stop.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        // A preempted spinner may read as blocked once in a while.
        assert!(sampled <= 2, "{sampled} of 20 samples of a running thread");
    }

    /// The sampler reads another thread's real stack while it blocks, and
    /// the names say where it blocked.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_blocked_thread_names_its_own_frames() {
        use std::sync::mpsc;
        #[inline(never)]
        fn exp_2653_blocked_in_here(target: mpsc::Sender<Target>, release: mpsc::Receiver<()>) {
            target.send(Target::current().unwrap()).unwrap();
            let _ = release.recv();
            std::hint::black_box(());
        }
        let (target_tx, target_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || exp_2653_blocked_in_here(target_tx, release_rx));
        let target = target_rx.recv().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let frames = sample(target).expect("sampled");
        release_tx.send(()).unwrap();
        thread.join().unwrap();
        assert!(frames.len >= 3, "{} frames", frames.len);
        let named = name(frames.as_slice());
        assert!(named.frames.iter().any(|f| f.contains("exp_2653_blocked_in_here")), "{:#?}", named.frames);
        assert!(named.site(&["observability"]).is_some_and(|f| f.contains("exp_2653_blocked_in_here")), "{:#?}", named.frames);
    }
}
