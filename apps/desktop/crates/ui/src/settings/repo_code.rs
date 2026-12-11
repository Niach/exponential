//! #EXP-2227 THE CODE TAB + THE COMMITS TAB on the desktop repo page
//! (fixtures/code-view.json, its `$comment` is the spec): the route state the
//! page keeps (kind / ref / path / selection / plain / expanded / query, the
//! Commits tab's ref and path), the tRPC reads it needs (`repositories.refs
//! / tree / blob / readme / lastCommits / log / blame / files`, cached per
//! ref and path), the builder inputs (`domain::code_view`) and what each
//! event of the trees does ([`CodeState::on_event`] → [`CodeEffect`]). The
//! page ([`super::repo_page::RepoPage`]) runs the reads and the effects.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use domain::code_view::{self as cv, events, CodeCommitsInput, CodeRoute, CodeRouteKind, CodeViewInput, CodeViewRepo};

/// One read the current route needs.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CodeRead {
    /// The cache key (`<procedure>|<ref>|<path>`).
    pub key: String,
    /// The procedure after `repositories.`.
    pub procedure: &'static str,
    pub input: Value,
}

/// What an event asks the page to do beyond the state change.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CodeEffect {
    None,
    /// Switch the repo page's tab (`branches`, `commits`, `code`).
    Tab(&'static str),
    /// Copy text; the toast title (a code-view.json `copy` key).
    Copy(String, &'static str),
    /// Open a URL in the browser.
    Open(String),
    /// Copy the web link of the current view (with the selection).
    CopyLink,
    /// Fetch the Commits tab's next page.
    More,
}

/// The repo page's Code + Commits state.
#[derive(Clone, Debug, Default)]
pub(crate) struct CodeState {
    /// `ref` empty = the default branch (refs' `defaultBranch`, else the repo's).
    pub route: CodeRoute,
    pub expanded: Vec<String>,
    pub query: String,
    /// #EXP-2236: the ref picker's typed query (blank = none): the server
    /// searches it (`repositories.refs {query}`), the picker shows the matches.
    pub ref_query: String,
    /// Where Go to file opened (Esc returns).
    pub back: Option<CodeRoute>,
    /// The Commits tab: its ref (empty = the Code tab's) and path.
    pub commits_ref: String,
    pub commits_path: String,
    cache: HashMap<String, Result<Value, String>>,
    inflight: HashSet<String>,
    /// The Commits tab's pages beyond the first: (log key, commits, next).
    more: Option<(String, Vec<Value>, Option<String>)>,
    pub loading_more: bool,
}

fn str_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl CodeState {
    /// The dev drive's / a request's start: `code`, `tree:<path>`,
    /// `blob:<path>`, `blame:<path>`, `find`, `commits[:<path>]`; the tab it
    /// opens (`None` = not a code drive).
    pub(crate) fn from_drive(spec: &str) -> Option<(Self, &'static str)> {
        let (head, path) = spec.split_once(':').map_or((spec, ""), |(head, path)| (head, path));
        // `blob:<path>#L16-L22` = the selection (the URL hash).
        let (path, selection) = match path.split_once('#') {
            Some((path, hash)) => (path, is_selection(hash).then(|| hash.to_string())),
            None => (path, None),
        };
        let path = path.trim_matches('/').to_string();
        let mut state = Self::default();
        let kind = match head {
            "code" | "tree" => CodeRouteKind::Tree,
            "blob" => CodeRouteKind::Blob,
            "blame" => CodeRouteKind::Blame,
            "find" => CodeRouteKind::Find,
            "commits" => {
                state.commits_path = path;
                return Some((state, "commits"));
            }
            _ => return None,
        };
        let file = matches!(kind, CodeRouteKind::Blob | CodeRouteKind::Blame);
        state.route = CodeRoute { kind, r#ref: String::new(), path: if kind == CodeRouteKind::Find { String::new() } else { path }, selection: selection.filter(|_| file), plain: false };
        Some((state, "code"))
    }

    fn cached(&self, key: &str) -> Option<&Result<Value, String>> {
        self.cache.get(key)
    }

    /// A read's answer: `(value, pending)` (a failure or `null` = no value).
    fn read(&self, key: &str) -> (Option<Value>, bool) {
        match self.cached(key) {
            None => (None, true),
            Some(Ok(value)) if !value.is_null() => (Some(value.clone()), false),
            Some(_) => (None, false),
        }
    }

    pub(crate) fn refs(&self) -> Option<Value> {
        self.read("refs").0
    }

    pub(crate) fn refs_loaded(&self) -> bool {
        self.cached("refs").is_some()
    }

    /// The ref the Code tab reads: the route's, else the default branch.
    pub(crate) fn code_ref(&self, repo_default: &str) -> String {
        if !self.route.r#ref.is_empty() {
            return self.route.r#ref.clone();
        }
        self.refs()
            .as_ref()
            .and_then(|refs| str_of(refs, "defaultBranch"))
            .filter(|branch| !branch.is_empty())
            .map(str::to_string)
            .or_else(|| self.refs().as_ref().and_then(|refs| refs["refs"].get(0)).and_then(|r| str_of(r, "name")).map(str::to_string))
            .unwrap_or_else(|| repo_default.to_string())
    }

    /// The ref picker's read for the typed query (`None` = no query).
    fn ref_search(&self, repository_id: &str) -> Option<CodeRead> {
        let query = self.ref_query.trim();
        (!query.is_empty()).then(|| CodeRead { key: format!("refs?{query}"), procedure: "refs", input: json!({"repositoryId": repository_id, "query": query}) })
    }

    /// The server's matches for the typed query, once answered.
    fn ref_matches(&self) -> Option<Vec<Value>> {
        let query = self.ref_query.trim();
        if query.is_empty() {
            return None;
        }
        self.read(&format!("refs?{query}")).0.and_then(|refs| refs["refs"].as_array().cloned())
    }

    fn commits_ref_or(&self, repo_default: &str) -> String {
        if self.commits_ref.is_empty() { self.code_ref(repo_default) } else { self.commits_ref.clone() }
    }

    fn at(procedure: &'static str, repository_id: &str, r#ref: &str, path: &str) -> CodeRead {
        CodeRead { key: format!("{procedure}|{ref}|{path}"), procedure, input: json!({"repositoryId": repository_id, "ref": r#ref, "path": path}) }
    }

    fn log_key(&self, repo_default: &str) -> String {
        format!("log|{}|{}", self.commits_ref_or(repo_default), self.commits_path)
    }

    /// The reads `tab` needs now (refs first: everything else waits for the
    /// default branch).
    pub(crate) fn reads(&self, repository_id: &str, repo_default: &str, tab: &str) -> Vec<CodeRead> {
        if tab != "code" && tab != "commits" {
            return Vec::new();
        }
        let refs = CodeRead { key: "refs".into(), procedure: "refs", input: json!({"repositoryId": repository_id}) };
        if !self.refs_loaded() {
            return vec![refs];
        }
        if self.refs().as_ref().is_some_and(|refs| refs["refs"].as_array().is_some_and(Vec::is_empty)) {
            return Vec::new();
        }
        let mut reads: Vec<CodeRead> = self.ref_search(repository_id).into_iter().collect();
        if tab == "commits" {
            let r#ref = self.commits_ref_or(repo_default);
            reads.push(CodeRead {
                key: self.log_key(repo_default),
                procedure: "log",
                input: json!({"repositoryId": repository_id, "ref": r#ref, "path": self.commits_path, "limit": 30}),
            });
            return reads;
        }
        let r#ref = self.code_ref(repo_default);
        let path = self.route.path.as_str();
        let files = CodeRead { key: format!("files|{ref}"), procedure: "files", input: json!({"repositoryId": repository_id, "ref": r#ref}) };
        match self.route.kind {
            CodeRouteKind::Tree => {
                reads.push(Self::at("tree", repository_id, &r#ref, path));
                reads.push(Self::at("lastCommits", repository_id, &r#ref, path));
                // The README = the folder's `readme.md` entry (any case), read
                // as a blob once the folder is known (web `RepoCodeTab`).
                if let Some(readme) = self.readme_path(&r#ref, path) {
                    reads.push(Self::at("blob", repository_id, &r#ref, &readme));
                }
                if !path.is_empty() {
                    reads.push(files);
                }
            }
            CodeRouteKind::Blob | CodeRouteKind::Blame => {
                reads.push(Self::at("blob", repository_id, &r#ref, path));
                reads.push(Self::at("lastCommits", repository_id, &r#ref, cv::parent_path(path)));
                if self.route.kind == CodeRouteKind::Blame {
                    reads.push(Self::at("blame", repository_id, &r#ref, path));
                }
                reads.push(files);
            }
            CodeRouteKind::Find => reads.push(files),
        }
        reads
    }

    /// The folder's `readme.md` entry (any case), once the folder loaded.
    fn readme_path(&self, r#ref: &str, path: &str) -> Option<String> {
        let folder = self.read(&format!("tree|{ref}|{path}")).0?;
        folder["entries"]
            .as_array()?
            .iter()
            .find(|entry| str_of(entry, "kind") == Some("file") && str_of(entry, "name").is_some_and(|name| name.to_lowercase() == "readme.md"))
            .and_then(|entry| str_of(entry, "path"))
            .map(str::to_string)
    }

    /// Reads not answered nor in flight, marked in flight.
    pub(crate) fn take_missing(&mut self, reads: Vec<CodeRead>) -> Vec<CodeRead> {
        reads
            .into_iter()
            .filter(|read| !self.cache.contains_key(&read.key) && self.inflight.insert(read.key.clone()))
            .collect()
    }

    /// Drop a read's in-flight mark (it never started).
    pub(crate) fn forget(&mut self, key: &str) {
        self.inflight.remove(key);
    }

    /// A read's answer; `origin` makes a blob's `rawUrl` / `downloadUrl`
    /// absolute.
    pub(crate) fn answer(&mut self, key: String, mut result: Result<Value, String>, origin: &str) {
        self.inflight.remove(&key);
        if let Ok(value) = &mut result {
            absolutize(value, origin);
        }
        self.cache.insert(key, result);
    }

    /// The Commits tab's next page arrived (`log`'s answer for `cursor`).
    pub(crate) fn answer_more(&mut self, key: String, result: Result<Value, String>) {
        self.loading_more = false;
        let Ok(page) = result else { return };
        let commits = page["commits"].as_array().cloned().unwrap_or_default();
        let next = str_of(&page, "next").map(str::to_string);
        if let Some((_, list, cursor)) = self.more.as_mut().filter(|(at, _, _)| *at == key) {
            list.extend(commits);
            *cursor = next;
        } else {
            self.more = Some((key, commits, next));
        }
    }

    /// The cursor of the Commits tab's next page (`None` = the end).
    pub(crate) fn next_page(&self, repository_id: &str, repo_default: &str) -> Option<CodeRead> {
        let key = self.log_key(repo_default);
        let cursor = match &self.more {
            Some((at, _, cursor)) if *at == key => cursor.clone(),
            _ => self.read(&key).0.as_ref().and_then(|log| str_of(log, "next")).map(str::to_string),
        }?;
        Some(CodeRead {
            key,
            procedure: "log",
            input: json!({"repositoryId": repository_id, "ref": self.commits_ref_or(repo_default), "path": self.commits_path, "cursor": cursor, "limit": 30}),
        })
    }

    /// The Code tab's builder input (`now` = ISO, minute-stable).
    pub(crate) fn input(&self, repo: CodeViewRepo, repo_default: &str, now: &str) -> CodeViewInput {
        let r#ref = self.code_ref(repo_default);
        let mut route = self.route.clone();
        route.r#ref = r#ref.clone();
        let mut pending = Vec::new();
        let mut take = |name: &str, key: Option<String>| -> Option<Value> {
            let key = key?;
            let (value, waiting) = self.read(&key);
            if waiting {
                pending.push(name.to_string());
            }
            value
        };
        let path = route.path.clone();
        let file = matches!(route.kind, CodeRouteKind::Blob | CodeRouteKind::Blame);
        let tree = route.kind == CodeRouteKind::Tree;
        let refs = take("refs", Some("refs".into()));
        let folder = take("folder", tree.then(|| format!("tree|{ref}|{path}")));
        let last_commits = take(
            "lastCommits",
            if tree { Some(format!("lastCommits|{ref}|{path}")) } else if file { Some(format!("lastCommits|{ref}|{}", cv::parent_path(&path))) } else { None },
        );
        let readme_key = if tree { self.readme_path(&r#ref, &path).map(|readme| format!("blob|{ref}|{readme}")) } else { None };
        let readme = take("readme", readme_key);
        let blob = take("blob", file.then(|| format!("blob|{ref}|{path}")));
        let blame = take("blame", (route.kind == CodeRouteKind::Blame).then(|| format!("blame|{ref}|{path}")));
        let files = take("files", (!(tree && path.is_empty())).then(|| format!("files|{ref}")));
        CodeViewInput {
            repo,
            route,
            phone: false,
            now: now.to_string(),
            refs,
            ref_matches: self.ref_matches(),
            folder,
            last_commits: last_commits.clone(),
            readme,
            blob,
            blame,
            files,
            expanded: self.expanded.clone(),
            query: self.query.clone(),
            // #EXP-2233: the folder's count from `lastCommits` (null = History).
            commit_count: last_commits.as_ref().and_then(|last| last["count"].as_i64()),
            pending,
        }
    }

    /// The Commits tab's builder input.
    pub(crate) fn commits_input(&self, repo: CodeViewRepo, repo_default: &str, utc_offset_minutes: i64) -> CodeCommitsInput {
        let key = self.log_key(repo_default);
        let (first, waiting) = self.read(&key);
        let mut pending = Vec::new();
        if !self.refs_loaded() {
            pending.push("refs".to_string());
        }
        if waiting {
            pending.push("log".to_string());
        }
        let log = first.map(|mut log| {
            if let Some((at, commits, next)) = &self.more {
                if *at == key {
                    if let Some(list) = log["commits"].as_array_mut() {
                        list.extend(commits.iter().cloned());
                    }
                    log["next"] = json!(next);
                }
            }
            log
        });
        // A failed log reads as none (its toast already showed).
        let log = log.or_else(|| (!waiting && self.cached(&key).is_some()).then(|| json!({"commits": [], "next": null})));
        CodeCommitsInput {
            repo,
            r#ref: self.commits_ref_or(repo_default),
            path: self.commits_path.clone(),
            phone: false,
            utc_offset_minutes,
            refs: self.refs(),
            ref_matches: self.ref_matches(),
            log,
            loading_more: self.loading_more,
            pending,
        }
    }

    /// The commit the shown view resolved its ref to (`y`).
    pub(crate) fn shown_commit(&self, repo_default: &str) -> Option<String> {
        let r#ref = self.code_ref(repo_default);
        let path = &self.route.path;
        let keys = match self.route.kind {
            CodeRouteKind::Tree => vec![format!("tree|{ref}|{path}")],
            CodeRouteKind::Blob | CodeRouteKind::Blame => vec![format!("blob|{ref}|{path}")],
            CodeRouteKind::Find => vec![],
        };
        keys.into_iter()
            .chain([format!("files|{ref}")])
            .find_map(|key| self.read(&key).0.and_then(|value| str_of(&value, "commit").filter(|c| !c.is_empty()).map(str::to_string)))
    }

    /// The shown blob (text, raw / download URLs).
    pub(crate) fn shown_blob(&self, repo_default: &str) -> Option<Value> {
        let r#ref = self.code_ref(repo_default);
        self.read(&format!("blob|{ref}|{}", self.route.path)).0
    }

    fn is_file(&self, path: &str, repo_default: &str) -> bool {
        let r#ref = self.code_ref(repo_default);
        self.read(&format!("files|{ref}")).0.is_some_and(|files| files["paths"].as_array().is_some_and(|paths| paths.iter().any(|p| p.as_str() == Some(path))))
    }

    fn go(&mut self, kind: CodeRouteKind, path: &str) {
        self.route.kind = kind;
        self.route.path = path.trim_matches('/').to_string();
        self.route.selection = None;
        self.route.plain = false;
        self.back = None;
    }

    /// `t`: Go to file (remembers where it opened).
    pub(crate) fn open_find(&mut self) {
        if self.route.kind != CodeRouteKind::Find {
            self.back = Some(self.route.clone());
            self.route = CodeRoute { kind: CodeRouteKind::Find, r#ref: self.route.r#ref.clone(), path: String::new(), selection: None, plain: false };
        }
    }

    /// Esc: back to where Go to file opened.
    pub(crate) fn close_find(&mut self) -> bool {
        if self.route.kind != CodeRouteKind::Find {
            return false;
        }
        let r#ref = self.route.r#ref.clone();
        self.query.clear();
        self.route = self.back.take().unwrap_or_default();
        self.route.r#ref = r#ref;
        true
    }

    /// `y`: the same view at the commit sha.
    pub(crate) fn pin_commit(&mut self, repo_default: &str) -> bool {
        match self.shown_commit(repo_default) {
            Some(sha) if sha != self.route.r#ref => {
                self.route.r#ref = sha;
                true
            }
            _ => false,
        }
    }

    /// `b`: Blame of the shown file.
    pub(crate) fn blame(&mut self) -> bool {
        if self.route.kind == CodeRouteKind::Blob {
            self.route.kind = CodeRouteKind::Blame;
            return true;
        }
        false
    }

    /// One tree event (code-view.json `$comment` Events) on the `tab` shown.
    pub(crate) fn on_event(&mut self, name: &str, context: &Value, tab: &str, repo_default: &str, clone_url: &str) -> CodeEffect {
        let value = str_of(context, "value");
        match name {
            events::REF => {
                // The Select's open / close fires `change` without a value.
                let Some(r#ref) = value.filter(|v| !v.is_empty()) else { return CodeEffect::None };
                if tab == "commits" {
                    self.commits_ref = r#ref.to_string();
                } else {
                    self.route.r#ref = r#ref.to_string();
                    self.route.selection = None;
                }
                self.ref_query.clear();
                CodeEffect::None
            }
            events::OPEN => {
                let path = str_of(context, "path").or(value).unwrap_or_default().to_string();
                match str_of(context, "kind").unwrap_or("file") {
                    "dir" => self.go(CodeRouteKind::Tree, &path),
                    "file" => self.go(CodeRouteKind::Blob, &path),
                    _ => {}
                }
                CodeEffect::None
            }
            events::GOTO => {
                self.open_find();
                CodeEffect::None
            }
            events::CLONE => CodeEffect::Copy(clone_url.to_string(), "copiedClone"),
            events::BRANCHES => CodeEffect::Tab("branches"),
            events::HISTORY => {
                self.commits_path = str_of(context, "path").unwrap_or_default().to_string();
                self.commits_ref = self.code_ref(repo_default);
                CodeEffect::Tab("commits")
            }
            events::MODE => {
                match value {
                    Some("blame") => self.route.kind = CodeRouteKind::Blame,
                    Some("preview") => {
                        self.route.kind = CodeRouteKind::Blob;
                        self.route.plain = false;
                    }
                    Some("code") => {
                        self.route.kind = CodeRouteKind::Blob;
                        self.route.plain = cv::is_markdown_path(&self.route.path);
                    }
                    _ => {}
                }
                CodeEffect::None
            }
            events::FILE => {
                let action = str_of(context, "action").or(value).unwrap_or_default();
                let blob = self.shown_blob(repo_default);
                let url = |key: &str| blob.as_ref().and_then(|blob| str_of(blob, key)).filter(|u| !u.is_empty()).map(str::to_string);
                match action {
                    "raw" => url("rawUrl").map_or(CodeEffect::None, CodeEffect::Open),
                    "download" => url("downloadUrl").map_or(CodeEffect::None, CodeEffect::Open),
                    "copy" => blob.as_ref().and_then(|blob| str_of(blob, "text")).map_or(CodeEffect::None, |text| CodeEffect::Copy(text.to_string(), "copiedFile")),
                    "link" => CodeEffect::CopyLink,
                    "history" => {
                        self.commits_path = self.route.path.clone();
                        self.commits_ref = self.code_ref(repo_default);
                        CodeEffect::Tab("commits")
                    }
                    _ => CodeEffect::None,
                }
            }
            events::COPY_PATH => CodeEffect::Copy(str_of(context, "path").unwrap_or_default().to_string(), "copiedPath"),
            events::SELECT => {
                self.route.selection = str_of(context, "anchor").filter(|a| !a.is_empty()).map(str::to_string);
                CodeEffect::None
            }
            events::TREE_SELECT => {
                let Some(id) = str_of(context, "id").or(value).map(str::to_string) else { return CodeEffect::None };
                let kind = if self.is_file(&id, repo_default) { CodeRouteKind::Blob } else { CodeRouteKind::Tree };
                self.go(kind, &id);
                CodeEffect::None
            }
            events::TREE_TOGGLE => {
                let Some(id) = str_of(context, "id").or(value).map(str::to_string) else { return CodeEffect::None };
                let open_now = cv::code_tree_open(&self.route, &self.expanded).contains(&id);
                // `load` = open; a toggle without `open` flips.
                let open = context.get("open").and_then(Value::as_bool).unwrap_or(if str_of(context, "event") == Some("load") { true } else { !open_now });
                let below = format!("{id}/");
                self.expanded.retain(|folder| *folder != id && (open || !folder.starts_with(&below)));
                if open {
                    self.expanded.push(id);
                }
                CodeEffect::None
            }
            events::COMMIT => {
                let Some(sha) = str_of(context, "sha").filter(|s| !s.is_empty()) else { return CodeEffect::None };
                self.route = CodeRoute { kind: CodeRouteKind::Tree, r#ref: sha.to_string(), path: String::new(), selection: None, plain: false };
                self.back = None;
                CodeEffect::Tab("code")
            }
            events::REF_SEARCH => {
                // #EXP-2236: the page reads `refs?<query>` next (`reads`).
                self.ref_query = str_of(context, "query").unwrap_or_default().to_string();
                CodeEffect::None
            }
            events::GOTO_SEARCH => {
                // The host ranks Go to file's paths (code-view.json rankGotoPaths).
                let query = str_of(context, "query").unwrap_or_default().to_string();
                if query == self.query {
                    return CodeEffect::None;
                }
                self.query = query;
                CodeEffect::None
            }
            events::MORE => {
                if self.loading_more {
                    return CodeEffect::None;
                }
                CodeEffect::More
            }
            _ => CodeEffect::None,
        }
    }

    /// Tests: answer every read the route needs from code-view.json's
    /// `world` (the server's answers, no commit count).
    #[cfg(test)]
    pub(crate) fn load_fixture_world(&mut self) {
        self.load_fixture_world_of("r1", "main");
    }

    /// [`Self::load_fixture_world`] as repository `repo_id`'s reads.
    pub(crate) fn load_fixture_world_of(&mut self, repo_id: &str, default_branch: &str) {
        let world = domain::code_view::CODE_VIEW["world"].clone();
        for _ in 0..3 {
            for read in self.take_missing(self.reads(repo_id, default_branch, "code")) {
                let path = read.input["path"].as_str().unwrap_or_default().to_string();
                let value = match read.procedure {
                    "refs" => world["refs"].clone(),
                    "tree" => world["folders"][&path].clone(),
                    "lastCommits" => world["lastCommits"][&path].clone(),
                    "blob" => world["blobs"][&path].clone(),
                    "blame" => world["blame"][&path].clone(),
                    "files" => world["files"].clone(),
                    _ => Value::Null,
                };
                self.answer(read.key, Ok(value), "https://x.test");
            }
        }
    }

    /// The URL tail Copy link copies: the shown file at its commit sha (a
    /// permalink, else the ref) with the selection (web `fileAction` link).
    pub(crate) fn link_href(&self, repo_default: &str) -> String {
        let r#ref = self.shown_commit(repo_default).unwrap_or_else(|| self.code_ref(repo_default));
        cv::code_href("blob", &r#ref, &self.route.path, self.route.selection.as_deref())
    }

}

/// The repo page's eUI host: the IDE's plugin, plus the Code tab's pictures.
/// An image blob shows `rawUrl` (made absolute on this instance,
/// `/api/repos/<id>/raw/<ref>/<path>`), which answers members only, so its
/// load carries the account's bearer (as a card's `/api/attachments`).
pub(crate) struct RepoCodeHost {
    inner: crate::exponential_ui_host::IdePlugin,
    instance: Option<String>,
    token: Option<std::sync::Arc<dyn api::TokenProvider>>,
}

impl RepoCodeHost {
    pub(crate) fn new(inner: crate::exponential_ui_host::IdePlugin, cx: &gpui::App) -> Self {
        let account = sync::Store::try_global(cx).and_then(|_| crate::queries::active_account(cx));
        let token = account.as_ref().and_then(|account| cx.try_global::<crate::session::AuthContext>().map(|auth| auth.auth.token_provider(&account.id)));
        Self { inner, instance: account.map(|account| account.instance_url), token }
    }

    /// `src` is this instance's raw file endpoint.
    fn is_raw(&self, src: &str) -> bool {
        let (Some(instance), Ok(url)) = (self.instance.as_deref().and_then(|i| url::Url::parse(i).ok()), url::Url::parse(src)) else { return false };
        url.origin() == instance.origin() && url.path().starts_with("/api/repos/") && url.path().contains("/raw/")
    }

    /// The instance's own scheme and (private) host, for the raw endpoint.
    fn raw_options(&self) -> eui_core::host::MediaOptions {
        let mut schemes = vec!["https".to_string()];
        if self.instance.as_deref().is_some_and(|url| url.starts_with("http://")) {
            schemes.push("http".to_string());
        }
        let host = self.instance.as_deref().and_then(|i| url::Url::parse(i).ok()).and_then(|url| url.host_str().map(str::to_lowercase));
        eui_core::host::MediaOptions { base_url: self.instance.clone(), schemes: Some(schemes), allow_private: host.map(|host| vec![host]), ..Default::default() }
    }
}

impl eui_gpui::host::HostPlugin for RepoCodeHost {
    fn icon(&self, name: &str) -> Option<gpui::SharedString> {
        self.inner.icon(name)
    }

    fn on_unknown(&self, node: &eui_core::surface::PlacedNode) {
        self.inner.on_unknown(node)
    }

    fn on_upload(&self, event: &eui_gpui::host::UploadEvent, cx: &mut gpui::App) {
        self.inner.on_upload(event, cx)
    }

    /// The loader re-checks every request against these: the instance's
    /// own scheme and host (a local `http://localhost` instance too).
    fn media_options(&self) -> eui_core::host::MediaOptions {
        self.raw_options()
    }

    fn media_allowed(&self, src: &str) -> bool {
        self.is_raw(src) || self.inner.media_allowed(src)
    }

    fn media_request(&self, src: &str) -> Option<eui_core::host::MediaRequest> {
        if !self.is_raw(src) {
            if !self.inner.media_allowed(src) {
                return None;
            }
            return eui_core::host::media_request(&self.resolve_url(src), &eui_core::host::MediaOptions::default());
        }
        let mut request = eui_core::host::media_request(src, &self.raw_options())?;
        if let Some(token) = self.token.as_ref().and_then(|provider| provider.token()) {
            request.headers.insert("Authorization".into(), format!("Bearer {token}"));
        }
        Some(request)
    }
}

/// #EXP-2234: a selection's first line (`L16-L22` → 16).
pub(crate) fn selection_start(selection: &str) -> Option<u64> {
    if !is_selection(selection) {
        return None;
    }
    let (start, end) = selection.split_once('-').unwrap_or((selection, selection));
    let (start, end): (u64, u64) = (start[1..].parse().ok()?, end[1..].parse().ok()?);
    Some(start.min(end))
}

/// #EXP-2234: the page scroll (px from the top) that shows a line at
/// content `top` (`size` high): kept while the line is in view, else the
/// line a third down the viewport, within `0..=max` (CodeBlock's
/// `ciRevealOffset`, the web's anchor jump).
pub(crate) fn reveal_scroll(top: f32, size: f32, scroll: f32, viewport: f32, max: f32) -> f32 {
    if top >= scroll && top + size <= scroll + viewport {
        return scroll;
    }
    (top - viewport / 3.0).clamp(0.0, max.max(0.0))
}

/// `L16` / `L16-L22` (the web's `/^L\d+(-L\d+)?$/`).
fn is_selection(hash: &str) -> bool {
    let line = |part: &str| part.strip_prefix('L').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    match hash.split_once('-') {
        Some((start, end)) => line(start) && line(end),
        None => line(hash),
    }
}

/// A blob's `rawUrl` / `downloadUrl` (`/api/repos/…`) made absolute.
fn absolutize(value: &mut Value, origin: &str) {
    let origin = origin.trim_end_matches('/');
    if origin.is_empty() {
        return;
    }
    for key in ["rawUrl", "downloadUrl"] {
        if let Some(url) = value.get(key).and_then(Value::as_str).filter(|url| url.starts_with('/')) {
            value[key] = json!(format!("{origin}{url}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> Value {
        domain::code_view::CODE_VIEW["world"].clone()
    }

    fn repo() -> CodeViewRepo {
        serde_json::from_value(world()["repo"].clone()).unwrap()
    }

    /// A state with every read the fixture world answers.
    fn loaded(state: &mut CodeState) {
        state.load_fixture_world();
    }

    /// The page's input after every read equals the fixture's (the replay's
    /// route, `ref` named).
    #[test]
    fn the_loaded_input_builds_the_fixture_screen() {
        let fixture = &domain::code_view::CODE_VIEW;
        for case in fixture["cases"].as_array().unwrap() {
            if case["phone"].as_bool() == Some(true) || case["world"].is_string() || case["pending"].is_array() || case["expanded"].is_array() || case["refMatches"].is_array() {
                continue;
            }
            let mut state = CodeState { route: serde_json::from_value(case["route"].clone()).unwrap(), query: case["query"].as_str().unwrap_or_default().into(), ..Default::default() };
            loaded(&mut state);
            let mut input = state.input(repo(), "main", world()["now"].as_str().unwrap());
            input.commit_count = world()["commitCount"].as_i64();
            assert!(input.pending.is_empty(), "{}: {:?}", case["name"], input.pending);
            // The image's URLs went absolute; the fixture keeps them relative.
            for blob in [&mut input.blob, &mut input.readme].into_iter().flatten() {
                for key in ["rawUrl", "downloadUrl"] {
                    if let Some(url) = blob[key].as_str().and_then(|u| u.strip_prefix("https://x.test")).map(str::to_string) {
                        blob[key] = json!(url);
                    }
                }
            }
            let screen = serde_json::to_value(domain::code_view::code_view_screen(&input)).unwrap();
            assert_eq!(screen, case["screen"], "{}", case["name"]);
        }
    }

    /// #EXP-2233: the root's `lastCommits.count` labels History `N commits`
    /// (a folder keeps History; no count = History).
    #[test]
    fn the_last_commits_count_labels_history() {
        let label = |state: &CodeState| {
            let screen = serde_json::to_value(domain::code_view::code_view_screen(&state.input(repo(), "main", world()["now"].as_str().unwrap()))).unwrap();
            fn find(node: &Value) -> Option<Value> {
                if node["id"] == "code-commit.history" {
                    return Some(node["props"]["label"].clone());
                }
                let children = node["children"].as_array().and_then(|list| list.iter().find_map(find));
                children.or_else(|| node["slots"].as_object().and_then(|slots| slots.values().find_map(find)))
            }
            find(&screen["tree"])
        };
        let mut state = CodeState::default();
        loaded(&mut state);
        assert_eq!(label(&state), Some(json!("History")));
        let mut last = world()["lastCommits"][""].clone();
        last["count"] = json!(1284);
        state.answer("lastCommits|main|".into(), Ok(last), "https://x.test");
        assert_eq!(state.input(repo(), "main", "2026-11-29T12:00:00.000Z").commit_count, Some(1284));
        assert_eq!(label(&state), Some(json!("1,284 commits")));
        let mut one = world()["lastCommits"][""].clone();
        one["count"] = json!(1);
        state.answer("lastCommits|main|".into(), Ok(one), "https://x.test");
        assert_eq!(label(&state), Some(json!("1 commit")));
        // A folder's row keeps History.
        state.on_event(events::OPEN, &json!({"path": "src/pack", "kind": "dir"}), "code", "main", "u");
        loaded(&mut state);
        let mut pack = world()["lastCommits"]["src/pack"].clone();
        pack["count"] = json!(300);
        state.answer("lastCommits|main|src/pack".into(), Ok(pack), "https://x.test");
        assert_eq!(label(&state), Some(json!("History")));
    }

    /// #EXP-2234: a deep link's first line, and the scroll that shows it.
    #[test]
    fn a_selection_reveals_its_first_line() {
        assert_eq!(selection_start("L16-L22"), Some(16));
        assert_eq!(selection_start("L22-L16"), Some(16));
        assert_eq!(selection_start("L7"), Some(7));
        assert_eq!(selection_start("nope"), None);
        // In view: kept.
        assert_eq!(reveal_scroll(100.0, 20.0, 0.0, 400.0, 2000.0), 0.0);
        // Below the fold: a third down the viewport.
        assert_eq!(reveal_scroll(900.0, 20.0, 0.0, 300.0, 2000.0), 800.0);
        // Above: the same rule; clamped at both ends.
        assert_eq!(reveal_scroll(50.0, 20.0, 500.0, 300.0, 2000.0), 0.0);
        assert_eq!(reveal_scroll(1990.0, 20.0, 0.0, 300.0, 1500.0), 1500.0);
    }

    #[test]
    fn events_move_the_route() {
        let mut state = CodeState::default();
        loaded(&mut state);
        assert_eq!(state.on_event(events::OPEN, &json!({"path": "src/pack", "kind": "dir"}), "code", "main", "u"), CodeEffect::None);
        assert_eq!((state.route.kind, state.route.path.as_str()), (CodeRouteKind::Tree, "src/pack"));
        state.on_event(events::OPEN, &json!({"value": "", "kind": "dir"}), "code", "main", "u");
        assert_eq!(state.route.path, "");
        state.on_event(events::OPEN, &json!({"value": "src/pack/reader.ts", "kind": "file"}), "code", "main", "u");
        assert_eq!(state.route.kind, CodeRouteKind::Blob);
        state.on_event(events::SELECT, &json!({"anchor": "L16-L22"}), "code", "main", "u");
        assert_eq!(state.route.selection.as_deref(), Some("L16-L22"));
        assert!(state.blame());
        assert_eq!(state.route.kind, CodeRouteKind::Blame);
        state.on_event(events::MODE, &json!({"value": "code"}), "code", "main", "u");
        assert_eq!((state.route.kind, state.route.plain), (CodeRouteKind::Blob, false));
        state.open_find();
        assert_eq!(state.route.kind, CodeRouteKind::Find);
        assert!(state.close_find());
        assert_eq!(state.route.path, "src/pack/reader.ts");
        assert_eq!(state.on_event(events::HISTORY, &json!({"path": "src"}), "code", "main", "u"), CodeEffect::Tab("commits"));
        assert_eq!((state.commits_path.as_str(), state.commits_ref.as_str()), ("src", "main"));
        state.on_event(events::TREE_TOGGLE, &json!({"id": "crates", "open": true}), "code", "main", "u");
        assert_eq!(state.expanded, ["crates"]);
        state.on_event(events::TREE_TOGGLE, &json!({"id": "crates", "open": false}), "code", "main", "u");
        assert!(state.expanded.is_empty());
        state.on_event(events::REF, &json!({"open": true}), "code", "main", "u");
        assert_eq!(state.route.r#ref, "");
        assert_eq!(state.on_event(events::CLONE, &json!({}), "code", "main", "exp://acme/engine"), CodeEffect::Copy("exp://acme/engine".into(), "copiedClone"));
        assert_eq!(state.on_event(events::COMMIT, &json!({"sha": "abc"}), "commits", "main", "u"), CodeEffect::Tab("code"));
        assert_eq!((state.route.r#ref.as_str(), state.route.kind), ("abc", CodeRouteKind::Tree));
    }

    /// #EXP-2236: typing in the ref picker reads `refs {query}` from the
    /// server and the picker shows the matches (the fixture's searching case).
    #[test]
    fn the_ref_picker_searches_the_server() {
        let fixture = &domain::code_view::CODE_VIEW;
        let case = fixture["cases"].as_array().unwrap().iter().find(|case| case["name"] == "wide, ref picker searching").unwrap();
        let mut state = CodeState { route: serde_json::from_value(case["route"].clone()).unwrap(), ..Default::default() };
        loaded(&mut state);
        state.on_event(events::REF_SEARCH, &json!({"query": "phones-12"}), "code", "main", "u");
        let reads = state.take_missing(state.reads("r1", "main", "code"));
        let search = reads.iter().find(|read| read.key == "refs?phones-12").expect("the search read");
        assert_eq!(search.input, json!({"repositoryId": "r1", "query": "phones-12"}));
        state.answer(search.key.clone(), Ok(json!({"defaultBranch": "main", "refs": case["refMatches"].clone(), "branchCount": 2, "tagCount": 1})), "https://x.test");
        let mut input = state.input(repo(), "main", world()["now"].as_str().unwrap());
        input.commit_count = world()["commitCount"].as_i64();
        assert_eq!(serde_json::to_value(domain::code_view::code_view_screen(&input)).unwrap(), case["screen"]);
        // A blank query = the first page again; picking a ref clears it.
        state.on_event(events::REF_SEARCH, &json!({"query": "  "}), "code", "main", "u");
        assert!(state.input(repo(), "main", "").ref_matches.is_none());
        state.on_event(events::REF_SEARCH, &json!({"query": "phones-12"}), "code", "main", "u");
        state.on_event(events::REF, &json!({"value": "shepherd/phones-121"}), "code", "main", "u");
        assert_eq!((state.route.r#ref.as_str(), state.ref_query.as_str()), ("shepherd/phones-121", ""));
    }

    /// Every code-view.json tree mounts on the eUI surface the page uses
    /// (no unknown component or prop).
    #[test]
    fn every_fixture_tree_mounts() {
        let fixture = &domain::code_view::CODE_VIEW;
        let trees = fixture["cases"].as_array().unwrap().iter().map(|case| &case["screen"]["tree"]).chain(fixture["commitsCases"].as_array().unwrap().iter().map(|case| &case["tree"]));
        for tree in trees {
            let nested: eui_core::NestedNode = serde_json::from_value(tree.clone()).expect("a nested node");
            let mut surface = eui_core::surface::Surface::new("settings-repo", Default::default());
            let outcome = surface.set_nested(nested);
            let errors: Vec<_> = outcome.issues.iter().filter(|issue| format!("{issue:?}").contains("nknown")).collect();
            assert!(errors.is_empty(), "{}: {errors:?}", tree["id"]);
        }
    }

    /// An image blob's absolute `rawUrl` on this instance loads (its own
    /// http host opted in); another origin or path is the IDE plugin's call.
    #[test]
    fn the_raw_endpoint_loads_on_the_instance() {
        use eui_gpui::host::HostPlugin as _;
        let host = RepoCodeHost { inner: super::super::doc::ide_plugin(), instance: Some("http://localhost:5187".into()), token: None };
        let raw = "http://localhost:5187/api/repos/r1/raw/3f50c42/docs/logo.png";
        assert!(host.is_raw(raw));
        assert!(host.media_allowed(raw));
        assert_eq!(host.media_request(raw).map(|request| request.url), Some(raw.to_string()));
        assert!(!host.is_raw("http://localhost:9999/api/repos/r1/raw/main/a.png"));
        assert!(!host.is_raw("http://localhost:5187/api/attachments/a1"));
    }

    /// The view-catalog's desktop drives (views.json `repo:engine:…`).
    #[test]
    fn the_view_catalog_drives_parse() {
        let none = |spec: &str| CodeState::from_drive(spec).is_none();
        assert!(none("pulls"));
        let (state, tab) = CodeState::from_drive("code").unwrap();
        assert_eq!((tab, state.route.kind, state.route.path.as_str(), state.route.selection.as_deref()), ("code", CodeRouteKind::Tree, "", None));
        let (state, tab) = CodeState::from_drive("blob:src/pack/reader.ts#L16-L22").unwrap();
        assert_eq!((tab, state.route.kind, state.route.path.as_str(), state.route.selection.as_deref()), ("code", CodeRouteKind::Blob, "src/pack/reader.ts", Some("L16-L22")));
        let (state, tab) = CodeState::from_drive("blame:src/pack/reader.ts").unwrap();
        assert_eq!((tab, state.route.kind, state.route.path.as_str(), state.route.selection.as_deref()), ("code", CodeRouteKind::Blame, "src/pack/reader.ts", None));
        let (state, tab) = CodeState::from_drive("find").unwrap();
        assert_eq!((tab, state.route.kind, state.route.path.as_str()), ("code", CodeRouteKind::Find, ""));
        let (state, tab) = CodeState::from_drive("commits").unwrap();
        assert_eq!((tab, state.commits_path.as_str()), ("commits", ""));
        assert_eq!(CodeState::from_drive("blob:a.ts#nope").unwrap().0.route.selection, None);
        // The non-code drives fall through to `repo_tab`.
        assert_eq!(domain::repo_page::repo_tab(Some("pulls"), None), "pulls");
        assert_eq!(domain::repo_page::repo_tab(Some("runs"), None), "runs");
    }

    #[test]
    fn drives_parse() {
        let (state, tab) = CodeState::from_drive("blob:src/pack/reader.ts").unwrap();
        assert_eq!((tab, state.route.kind, state.route.path.as_str()), ("code", CodeRouteKind::Blob, "src/pack/reader.ts"));
        let (state, tab) = CodeState::from_drive("commits:src").unwrap();
        assert_eq!((tab, state.commits_path.as_str()), ("commits", "src"));
        assert_eq!(CodeState::from_drive("find").unwrap().0.route.kind, CodeRouteKind::Find);
        assert!(CodeState::from_drive("runs").is_none());
    }
}
