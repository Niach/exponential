//! Nothing unmasked reaches disk: after the tailer ingests transcripts full
//! of planted secrets, none of their distinctive parts is in the index file,
//! its `-wal` / `-shm`, the FTS shadow tables or a `VACUUM INTO` copy; and
//! every one of those files is owner-only.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{planted, temp_dir, transcripts};
use history_index::{index_path, Scope, Tailer, TextMatch};

fn layout(dir: &Path) -> Vec<PathBuf> {
    let secrets = planted();
    let (claude, codex, journal) = transcripts(&secrets);
    let project = dir.join("agents/claude/store/projects/-w");
    fs::create_dir_all(&project).unwrap();
    let rollouts = dir.join("agents/codex/p1/sessions/2026/11/05");
    fs::create_dir_all(&rollouts).unwrap();
    fs::create_dir_all(dir.join("journal")).unwrap();
    let files = vec![
        project.join("c-secrets.jsonl"),
        rollouts.join("rollout-2026-11-05T12-00-00-cx.jsonl"),
        dir.join("journal/sess-secrets.jsonl"),
    ];
    for (path, text) in files.iter().zip([claude, codex, journal]) {
        fs::write(path, text).unwrap();
    }
    files
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn no_planted_secret_reaches_any_index_file() {
    let dir = temp_dir("disk");
    let raw_files = layout(&dir);
    let secrets = planted();
    // The control: every needle IS in the raw files the index reads, so a
    // scan that finds nothing in the index means masking, not a blind scan.
    let raw: Vec<u8> = raw_files.iter().flat_map(|p| fs::read(p).unwrap()).collect();
    for s in &secrets {
        assert!(contains(&raw, s.needle), "control: `{}` is not in the raw transcripts", s.name);
    }

    let mut tailer = Tailer::open(&dir).unwrap();
    let pass = tailer.pass();
    assert_eq!(pass.files, 3);
    assert!(pass.rows > 100, "{pass:?}");
    let counts = tailer.index.counts().unwrap();
    assert!(counts.turns > 0 && counts.tool_calls > 0 && counts.results > 0, "{counts:?}");

    let db = index_path(&dir);
    let wal = PathBuf::from(format!("{}-wal", db.display()));
    let shm = PathBuf::from(format!("{}-shm", db.display()));
    let backup = dir.join("history/backup.sqlite");
    tailer.index.backup_into(&backup).unwrap();
    // The connection stays open: the WAL still holds the fresh pages.
    assert!(wal.exists() && fs::metadata(&wal).unwrap().len() > 0, "the WAL is part of the scan");
    assert!(shm.exists());

    // 1. The raw bytes of every file the index writes.
    for file in [&db, &wal, &shm, &backup] {
        let bytes = fs::read(file).unwrap();
        for s in &secrets {
            assert!(!contains(&bytes, s.needle), "`{}` found in {}", s.name, file.display());
        }
    }

    // 2. Every stored text and every FTS shadow table, read back through
    // SQLite (a text spanning overflow pages is whole here).
    let conn = tailer.index.connection();
    let mut tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables.sort();
    for shadow in ["turns_fts_data", "turns_fts_idx", "turns_fts_docsize", "turns_fts_config", "tool_calls_fts_data"] {
        assert!(tables.contains(&shadow.to_string()), "{shadow} missing from {tables:?}");
    }
    for table in &tables {
        let columns: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        if columns.is_empty() {
            continue;
        }
        let select = columns.iter().map(|c| format!("CAST(\"{c}\" AS BLOB)")).collect::<Vec<_>>().join(", ");
        let mut stmt = conn.prepare(&format!("SELECT {select} FROM \"{table}\"")).unwrap();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns.len() {
                let value: Option<Vec<u8>> = row.get(i).unwrap();
                if let Some(value) = value {
                    for s in &secrets {
                        assert!(!contains(&value, s.needle), "`{}` found in {table}.{}", s.name, columns[i]);
                    }
                }
            }
        }
    }
    // No search answers a needle: the FTS indexes (trigram over turns: any
    // substring) nor the scoped scan over tool output (part of a word).
    for s in &secrets {
        assert!(tailer.index.search(s.needle, 10).unwrap().is_empty(), "`{}` is searchable", s.name);
        let (hits, _) = tailer
            .index
            .scan_tool_calls(&Scope::default(), &TextMatch::Substring(s.needle), 10)
            .unwrap();
        assert!(hits.is_empty(), "`{}` is in a tool call", s.name);
    }

    // 3. Owner-only: the dir 0700, the db, its -wal / -shm and the backup 0600.
    #[cfg(unix)]
    {
        assert_eq!(mode(db.parent().unwrap()), 0o700, "index dir");
        for file in [&db, &wal, &shm, &backup] {
            assert_eq!(mode(file), 0o600, "{}", file.display());
        }
    }
    let _ = fs::remove_dir_all(&dir);
}
