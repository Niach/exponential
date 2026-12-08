//! #EXP-2584 — claude's auto-memory index, watched by the launcher.
//!
//! claude keeps a per-project memory under the login's tree:
//! `{projects root}/<project>/memory/MEMORY.md` is an INDEX (one line per
//! memory file beside it) that every run loads, and only its first
//! [`INDEX_MAX_LINES`] lines. The store is per device and nothing trims it,
//! so a busy repo's index grows past that cut and the newest memories stop
//! reaching any run. The launcher cannot judge which lines matter, so it
//! never rewrites the file: a run launched over the limit is TOLD, in one
//! paragraph after its system append ([`with_memory_note`]), and compacts the
//! index itself before it saves anything new.

use std::fs;
use std::path::{Path, PathBuf};

/// The lines claude loads from `MEMORY.md`; later lines never reach a run.
pub const INDEX_MAX_LINES: usize = 200;

/// The byte cap the launcher holds an index to as well: a few very long
/// lines cost as much context as many short ones.
pub const INDEX_MAX_BYTES: usize = 25 * 1024;

/// claude's project dir name for `root`: every character that is not an
/// ASCII letter or digit becomes `-` (`/Users/a/repo` → `-Users-a-repo`).
pub fn project_dir_name(root: &Path) -> String {
    root.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Where claude keeps the memory index of a run rooted at `repo_root` (the
/// main clone: claude keys a linked worktree's memory to its repository).
pub fn index_path(projects_root: &Path, repo_root: &Path) -> PathBuf {
    projects_root.join(project_dir_name(repo_root)).join("memory").join("MEMORY.md")
}

/// The note for an index over its limit, `None` when it is within it (or
/// missing, or unreadable: a note is never worth a failed launch).
pub fn over_limit_note(index: &Path) -> Option<String> {
    let text = fs::read_to_string(index).ok()?;
    let lines = text.lines().count();
    if lines <= INDEX_MAX_LINES && text.len() <= INDEX_MAX_BYTES {
        return None;
    }
    Some(format!(
        "# Memory index over its limit\n\nYour memory index `{}` is {lines} lines ({} KB); a run loads only its first \
{INDEX_MAX_LINES} lines ({} KB), so the rest never reaches you. Before you save a memory this session, compact it: \
fold related lines into topic hub files (one index line each), drop stale ones, until it is within the limit.\n",
        index.display(),
        text.len().div_ceil(1024),
        INDEX_MAX_BYTES / 1024,
    ))
}

/// `append` plus the over-limit note of the index at `index`, if any.
pub fn with_memory_note(append: String, index: Option<&Path>) -> String {
    match index.and_then(over_limit_note) {
        Some(note) => format!("{}\n\n{note}", append.trim_end()),
        None => append,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_index(lines: usize, width: usize) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("exp-memory-index-{}-{lines}-{width}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let index = index_path(&root, Path::new("/Users/a/repo"));
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        let line = format!("- [x](x.md) {}\n", "y".repeat(width));
        fs::write(&index, line.repeat(lines)).unwrap();
        (root, index)
    }

    #[test]
    fn the_project_dir_is_claudes_dash_form() {
        assert_eq!(project_dir_name(Path::new("/Users/niach/Exponential/repos/Niach/exponential")), "-Users-niach-Exponential-repos-Niach-exponential");
        assert_eq!(project_dir_name(Path::new("/home/a/my repo.git")), "-home-a-my-repo-git");
        assert!(index_path(Path::new("/p"), Path::new("/a/b")).ends_with("-a-b/memory/MEMORY.md"));
    }

    #[test]
    fn an_index_within_its_limit_adds_nothing() {
        let (root, index) = temp_index(INDEX_MAX_LINES, 10);
        assert_eq!(over_limit_note(&index), None);
        assert_eq!(with_memory_note("book\n".into(), Some(&index)), "book\n");
        assert_eq!(with_memory_note("book\n".into(), Some(&root.join("missing.md"))), "book\n");
        assert_eq!(with_memory_note("book\n".into(), None), "book\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_index_over_its_lines_or_bytes_is_told_to_compact() {
        let (root, index) = temp_index(INDEX_MAX_LINES + 1, 10);
        let append = with_memory_note("book\n".into(), Some(&index));
        assert!(append.starts_with("book\n\n# Memory index over its limit\n\n"), "{append}");
        assert!(append.contains(&format!("is {} lines", INDEX_MAX_LINES + 1)), "{append}");
        assert!(append.contains("compact it"), "{append}");
        assert!(!append.contains('\u{2014}'), "no em dashes");
        fs::remove_dir_all(root).unwrap();

        let (root, index) = temp_index(20, 2_000);
        assert!(over_limit_note(&index).is_some_and(|note| note.contains("is 20 lines")));
        fs::remove_dir_all(root).unwrap();
    }
}
