//! #EXP-2975 — a person's private viewed marks on a pull request's files. The
//! spec is `packages/domain-contract/fixtures/diff/viewed.json`; mirrors: TS
//! `diff-viewed.ts`, iOS `DiffViewed.swift`, Android `DiffViewed.kt`.

use std::collections::HashMap;

use crate::contract::{
    DIFF_UI_FILE_POSITION, DIFF_UI_VIEWED, DIFF_UI_VIEWED_COUNT, DIFF_UI_VIEWED_NEXT, DIFF_UI_VIEWED_PROGRESS,
};

/// One file's row of `pullRequests.files`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewedFile {
    /// `viewKey`; `None` = it can't be marked.
    pub key: Option<String>,
    pub viewed: bool,
}

/// Each file's state: the reader's mark still on its way, else the row's.
pub fn resolve_viewed(files: &[ViewedFile], overrides: &HashMap<String, bool>) -> Vec<bool> {
    files
        .iter()
        .map(|file| match &file.key {
            Some(key) => overrides.get(key).copied().unwrap_or(file.viewed),
            None => false,
        })
        .collect()
}

fn count(viewed: &[bool]) -> usize {
    viewed.iter().filter(|viewed| **viewed).count()
}

pub fn viewed_label(viewed: &[bool], complete: bool) -> String {
    let template = if complete { DIFF_UI_VIEWED_PROGRESS } else { DIFF_UI_VIEWED_COUNT };
    template
        .replace("{n}", &count(viewed).to_string())
        .replace("{total}", &viewed.len().to_string())
}

pub fn all_viewed(viewed: &[bool], complete: bool) -> bool {
    complete && !viewed.is_empty() && count(viewed) == viewed.len()
}

/// The first unread file after `from`, wrapping round, never `from` itself.
pub fn next_unread(viewed: &[bool], from: Option<usize>) -> Option<usize> {
    let start = from.map_or(0, |from| from + 1);
    (0..viewed.len())
        .map(|step| (start + step) % viewed.len())
        .find(|index| Some(*index) != from && !viewed[*index])
}

/// The button under the file `from`.
pub fn viewed_action(viewed: &[bool], from: Option<usize>) -> &'static str {
    match next_unread(viewed, from) {
        Some(_) => DIFF_UI_VIEWED_NEXT,
        None => DIFF_UI_VIEWED,
    }
}

/// Where the page opens: the first unread file once some file is viewed.
pub fn resume_file(viewed: &[bool]) -> Option<usize> {
    if count(viewed) == 0 {
        return None;
    }
    next_unread(viewed, None)
}

/// `2 of 3`: a card's place in the list.
pub fn file_position(index: usize, total: usize) -> String {
    DIFF_UI_FILE_POSITION
        .replace("{n}", &(index + 1).to_string())
        .replace("{total}", &total.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    const FIXTURE: &str = include_str!("../../../../../packages/domain-contract/fixtures/diff/viewed.json");

    #[derive(Deserialize)]
    struct Fixture {
        cases: Vec<Case>,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        files: Vec<Row>,
        overrides: HashMap<String, bool>,
        complete: bool,
        from: Option<usize>,
        expected: Expected,
    }

    #[derive(Deserialize)]
    struct Row {
        key: Option<String>,
        viewed: bool,
    }

    #[derive(Deserialize, Debug, PartialEq)]
    struct Expected {
        viewed: Vec<bool>,
        label: String,
        all: bool,
        next: Option<usize>,
        action: String,
        resume: Option<usize>,
    }

    #[test]
    fn every_fixture_case_replays() {
        let fixture: Fixture = serde_json::from_str(FIXTURE).expect("the viewed fixture parses");
        assert!(!fixture.cases.is_empty());
        for case in fixture.cases {
            let files: Vec<ViewedFile> =
                case.files.into_iter().map(|row| ViewedFile { key: row.key, viewed: row.viewed }).collect();
            let viewed = resolve_viewed(&files, &case.overrides);
            let actual = Expected {
                label: viewed_label(&viewed, case.complete),
                all: all_viewed(&viewed, case.complete),
                next: next_unread(&viewed, case.from),
                action: viewed_action(&viewed, case.from).to_string(),
                resume: resume_file(&viewed),
                viewed,
            };
            assert_eq!(actual, case.expected, "{}", case.name);
        }
        assert_eq!(file_position(1, 3), "2 of 3");
    }
}
