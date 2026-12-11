//! #EXP-2653: the main thread's own native stack while it hangs (macOS).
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
//! lock: the main thread may hold the allocator's. Elsewhere [`Target`] is
//! never set and every call is a no-op.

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

/// The thread to sample: its Mach port and its stack's bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub port: u32,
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
        (port != 0 && top > size).then_some(Self { port, stack: (top - size, top) })
    }

    #[cfg(not(target_os = "macos"))]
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

    // SAFETY: a valid port of a thread of this process; resumed by `Resume`.
    if unsafe { mach::thread_suspend(target.port) } != 0 {
        return None;
    }
    let _resume = Resume(target.port);
    // (pc, the return address in a register if any, frame pointer).
    #[cfg(target_arch = "aarch64")]
    let (pc, lr, fp) = {
        // ARM_THREAD_STATE64: x0..x28, fp, lr, sp, pc (u64), cpsr, pad (u32).
        let mut state = [0u64; 34];
        let mut count = 68u32;
        // SAFETY: `state` holds ARM_THREAD_STATE64_COUNT u32s.
        if unsafe { mach::thread_get_state(target.port, 6, state.as_mut_ptr().cast(), &mut count) } != 0 {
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
        if unsafe { mach::thread_get_state(target.port, 4, state.as_mut_ptr().cast(), &mut count) } != 0 {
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

#[cfg(not(target_os = "macos"))]
pub fn sample(_: Target) -> Option<Frames> {
    None
}

/// Pure: a frame record at `fp` lies wholly inside `stack` and is aligned.
fn valid_frame(fp: u64, (low, high): (u64, u64)) -> bool {
    fp % 8 == 0 && fp >= low && fp.checked_add(16).is_some_and(|end| end <= high)
}

/// Pure: an arm64e return address may carry a pointer signature in its
/// high bits; user addresses fit in 47.
fn strip_pac(pc: u64) -> u64 {
    pc & 0x0000_7fff_ffff_ffff
}

/// A sampled stack, named.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    /// Leaf first: `function (file:line)` where known.
    pub frames: Vec<String>,
}

impl Named {
    /// The innermost frame of our own code (`ui::…`, `sync::…`): who did it.
    pub fn site(&self, ours: &[&str]) -> Option<&str> {
        self.frames.iter().map(String::as_str).find(|frame| is_ours(frame, ours))
    }

    /// The innermost frame (the syscall it sits in: `__open`, `fsync`).
    pub fn leaf(&self) -> Option<&str> {
        self.frames.first().map(String::as_str)
    }
}

/// Names `pcs` from the binary's symbols. Slow the first time (it reads the
/// symbol table): off the main thread only.
pub fn name(pcs: &[u64]) -> Named {
    let mut frames = Vec::with_capacity(pcs.len());
    for (i, pc) in pcs.iter().enumerate() {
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
        if names.is_empty() {
            names.push(format!("{pc:#x}"));
        }
        frames.extend(names);
    }
    Named { frames }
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
        };
        assert_eq!(named.leaf(), Some("__open"));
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
