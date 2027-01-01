//! #EDE-363: diffs in eDE's shell documents as genUI's `Diff` (#EDE-358),
//! one node per file: a chat's edit rows (`ede_chat_work`) and the issue
//! view's PR diff (`ede_issue`). The shared diff model
//! ([`domain::diff`]) reads the text; each file goes back out as the hunks
//! the component takes (`patch`), with its path, status and old path.

use domain::diff::{DiffFile, DiffLineKind};
use serde_json::{json, Value};

/// A file's hunks as unified text (`@@` lines + signed lines).
pub(crate) fn patch_of(file: &DiffFile) -> String {
    let mut out = String::new();
    for hunk in &file.hunks {
        out.push_str(&hunk.header);
        out.push('\n');
        for line in &hunk.lines {
            out.push(match line.kind {
                DiffLineKind::Add => '+',
                DiffLineKind::Del => '-',
                DiffLineKind::Context => ' ',
                DiffLineKind::Meta => '\\',
            });
            out.push_str(&line.text);
            out.push('\n');
        }
    }
    out
}

/// One file's `Diff` node (`max_lines` = lines before it scrolls; `flush` =
/// a card's row, no frame of its own).
pub(crate) fn file_node(id: &str, file: &DiffFile, max_lines: Option<u32>, flush: bool) -> Value {
    let mut props = json!({"path": file.path, "patch": patch_of(file), "status": file.status.as_str()});
    if let Some(previous) = &file.previous_path {
        props["previousPath"] = json!(previous);
    }
    if let Some(max) = max_lines {
        props["maxLines"] = json!(max);
    }
    if flush {
        props["flush"] = json!(true);
    }
    json!({"id": id, "component": "Diff", "props": props})
}

/// A unified diff's files as `Diff` nodes (`<id>_<n>`). Hunks-only text (no
/// file header) is the one file `path` names; nothing readable = no nodes.
pub(crate) fn nodes(id: &str, text: &str, path: Option<&str>, max_lines: Option<u32>) -> Vec<Value> {
    let mut files = domain::diff::merge_files_by_path(&domain::diff::parse_diff(text).files);
    for file in &mut files {
        if file.path.is_empty() {
            file.path = path.unwrap_or_default().to_string();
        }
    }
    files.retain(|file| !file.path.is_empty() && !file.hunks.is_empty());
    files.iter().enumerate().map(|(n, file)| file_node(&format!("{id}_{n}"), file, max_lines, false)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,2 +1,2 @@ fn a()\n-old\n+new\n same\ndiff --git a/b.md b/b.md\nnew file mode 100644\n--- /dev/null\n+++ b/b.md\n@@ -0,0 +1 @@\n+hi\n";

    #[test]
    fn every_file_is_a_diff_with_its_hunks() {
        let nodes = nodes("d", TWO, None, Some(16));
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0]["component"], "Diff");
        assert_eq!(nodes[0]["id"], "d_0");
        assert_eq!(nodes[0]["props"]["path"], "src/a.rs");
        assert_eq!(nodes[0]["props"]["patch"], "@@ -1,2 +1,2 @@ fn a()\n-old\n+new\n same\n");
        assert_eq!(nodes[0]["props"]["maxLines"], 16);
        assert_eq!(nodes[1]["props"]["status"], "added");
    }

    #[test]
    fn hunks_only_text_is_the_named_file() {
        let hunks = "@@ -3 +3 @@\n-a\n+b\n";
        assert_eq!(nodes("d", hunks, Some("lib/x.ts"), None)[0]["props"]["path"], "lib/x.ts");
        assert!(nodes("d", hunks, None, None).is_empty(), "no path: the caller keeps its fallback");
        assert!(nodes("d", "just words", Some("x"), None).is_empty());
    }

    #[test]
    fn a_pull_file_round_trips() {
        let file = domain::diff::from_pull_file("a.ts", Some("old.ts"), "renamed", 1, 1, Some("@@ -1 +1 @@\n-x\n+y"));
        let node = file_node("f", &file, None, true);
        assert_eq!(node["props"]["previousPath"], "old.ts");
        assert_eq!(node["props"]["status"], "renamed");
        assert_eq!(node["props"]["flush"], true);
        assert_eq!(node["props"]["patch"], "@@ -1 +1 @@\n-x\n+y\n");
    }
}
