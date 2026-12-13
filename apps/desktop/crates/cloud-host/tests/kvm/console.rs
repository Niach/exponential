//! The KVM tests' console reader (#EXP-2651), shared by `kvm.rs` and its
//! ungated unit test `kvm_console.rs`.

/// The first WHOLE console line at or after byte `from` that contains
/// `needle`, and the byte just past it. A line counts only once its `\n`
/// is in the log: the serial console reaches the file in pieces, and a read
/// mid-line handed `mmds_of` a JSON document cut short (#EXP-2651).
pub fn complete_line(text: &str, from: usize, needle: &str) -> Option<(String, usize)> {
    let tail = text.get(from..)?;
    let pos = tail.find(needle)?;
    let line_end = pos + tail[pos..].find('\n')?;
    let start = tail[..pos].rfind('\n').map(|s| s + 1).unwrap_or(0);
    Some((tail[start..line_end].trim_end().to_string(), from + line_end))
}
