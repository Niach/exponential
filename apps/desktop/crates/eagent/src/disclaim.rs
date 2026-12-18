//! #EXP-2820: the `disclaim` crate, and its PTY half over [`crate::spawn::SpawnSpec`].

pub use ::disclaim::*;

/// #EXP-2820: `spec` as a PTY spawn that starts disclaimed on macOS (an
/// agent CLI in a terminal tab, an agent sign-in): the host's own binary in
/// trampoline mode, which execs the program in place. Err = refused: this
/// macOS cannot disclaim, or this binary never called
/// [`run_trampoline_if_asked`]. Unchanged elsewhere.
pub fn pty_spec(spec: &crate::spawn::SpawnSpec) -> std::io::Result<crate::spawn::SpawnSpec> {
    #[cfg(target_os = "macos")]
    {
        require()?;
        let Some(exe) = trampoline_host() else {
            return Err(std::io::Error::other("this binary cannot start a program without its privacy permissions (no trampoline): refused"));
        };
        let mut wrapped = spec.clone();
        wrapped.program = exe.to_string_lossy().into_owned();
        wrapped.args = std::iter::once(TRAMPOLINE_ARG.to_string()).chain(std::iter::once(spec.program.clone())).chain(spec.args.iter().cloned()).collect();
        Ok(wrapped)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Ok(spec.clone())
    }
}
