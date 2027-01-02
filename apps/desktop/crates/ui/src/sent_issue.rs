//! An issue the New composer was closed on: its files and its create go on
//! without the view, what goes wrong is told, and the composer's draft ends
//! as if the composer were still there (gone once the issue exists, kept with
//! the files that are up when it does not). A composer closed without Create
//! while its files go up does the same for its draft.

use std::{cell::RefCell, rc::Rc};

use domain::composer_draft::ComposerDraftState;
use gpui::{App, AsyncApp};
use serde_json::Value;

use crate::{action_error, composer_drafts, composer_images, toast::Toast};

/// What Create was pressed on.
#[derive(Clone)]
pub(crate) struct SentIssue {
    /// `None` = Create was not pressed: the draft only gets its files.
    pub(crate) input: Option<api::issues::IssuesCreateInput>,
    /// The composer draft's key, its team, text and state.
    pub(crate) key: String,
    pub(crate) team_id: String,
    pub(crate) text: String,
    pub(crate) state: ComposerDraftState,
}

/// A Create pressed while the composer's own upload ran: the files it waits
/// for, and the team they go to.
pub(crate) struct AfterUpload {
    pub(crate) sent: SentIssue,
    pub(crate) team_id: String,
    pub(crate) jobs: Vec<composer_images::UploadJob>,
}

pub(crate) type AfterUploadSlot = Rc<RefCell<Option<AfterUpload>>>;

impl AfterUpload {
    /// The composer is gone and its upload is through (`landed`, in
    /// `team_id`): the rest goes up, then the issue is created.
    pub(crate) async fn go_on(mut self, team_id: &str, landed: &[composer_images::Uploaded], cx: &mut AsyncApp) {
        for job in self.jobs.iter_mut().filter(|job| job.uploaded_id.is_none() && self.team_id == team_id) {
            if let Some((_, id, name)) = landed.iter().find(|(key, _, _)| *key == job.key) {
                (job.uploaded_id, job.uploaded_name) = (Some(id.clone()), Some(name.clone()));
            }
        }
        let Some(transport) = cx.update(|cx| crate::queries::attachment_transport(cx)) else {
            if self.sent.input.is_none() {
                return;
            }
            cx.update(|cx| self.sent.not_created(action_error::failed_toast("create", "the issue", Some("Not signed in.".into())), cx));
            return;
        };
        let (team, jobs) = (self.team_id, self.jobs);
        let (landed, failed) = cx
            .background_executor()
            .spawn(async move { composer_images::upload_every(jobs, |filename, content_type, bytes| transport.upload_team_session_file(&team, filename, content_type, bytes)) })
            .await;
        self.sent.create(landed, failed, cx).await;
    }
}

impl SentIssue {
    /// Every file was tried: all of them up = the issue, else nothing is
    /// created and the draft keeps those that are.
    pub(crate) async fn create(mut self, landed: Vec<composer_images::Uploaded>, failed: Vec<api::attachment_upload::FailedUpload>, cx: &mut AsyncApp) {
        let ids: Vec<String> = landed.into_iter().map(|(_, id, _)| id).collect();
        let Some(mut input) = self.input.take() else {
            cx.update(|cx| {
                self.keep_files(ids, cx);
                if !failed.is_empty() {
                    crate::toast::show_in_active_window(action_error::failed_uploads_named(&failed, cx).until_closed(), cx);
                }
            });
            return;
        };
        if !failed.is_empty() {
            cx.update(|cx| {
                self.keep_files(ids, cx);
                self.not_created(action_error::failed_uploads_named(&failed, cx), cx);
            });
            return;
        }
        input.attachment_ids = Some(ids.clone()).filter(|ids| !ids.is_empty());
        let Some(trpc) = cx.update(|cx| crate::queries::trpc_client(cx)) else {
            cx.update(|cx| self.not_created(action_error::failed_toast("create", "the issue", Some("Not signed in.".into())), cx));
            return;
        };
        let created = cx.background_executor().spawn(async move { api::issues::issues_create(&trpc, &input) }).await;
        cx.update(|cx| match created {
            Ok(_) => self.created(&ids, cx),
            Err(err) => self.not_created(action_error::failed_toast("create", "the issue", action_error::action_error_description(&err)), cx),
        });
    }

    /// The draft has the files that are up, unless it is another one by now.
    fn keep_files(&mut self, ids: Vec<String>, cx: &mut App) {
        if self.still_the_draft(&ids, cx) {
            self.state.attachment_ids = ids;
            composer_drafts::write_now_with_state(&self.key, &self.team_id, &self.text, Some(self.state.clone()), cx);
        }
    }

    /// The issue exists: its draft goes, unless it is another one by now.
    pub(crate) fn created(&self, uploaded: &[String], cx: &mut App) {
        if self.still_the_draft(uploaded, cx) {
            composer_drafts::write_now_with_state(&self.key, &self.team_id, "", Some(ComposerDraftState::default()), cx);
        }
    }

    /// Nobody looks at the composer any more: why there is no issue stays up
    /// until it is closed, with the way back to the draft.
    pub(crate) fn not_created(&self, why: Toast, cx: &mut App) {
        if composer_drafts::has_draft(&self.key, cx) {
            crate::new_composer::draft_saved_toast(cx);
        }
        crate::toast::show_in_active_window(why.until_closed(), cx);
    }

    fn still_the_draft(&self, uploaded: &[String], cx: &App) -> bool {
        let state = composer_drafts::local_state(&self.key, cx).map(|state| state.to_json()).or_else(|| composer_drafts::synced_state(&self.key, cx));
        let files: Vec<&String> = self.state.attachment_ids.iter().chain(uploaded).collect();
        same_draft((&self.text, &self.state, &files), (&composer_drafts::shown(&self.key, cx), state.as_ref()))
    }
}

/// Does the draft `now` still hold what was sent: its text, its title and no
/// file that was not?
fn same_draft(sent: (&str, &ComposerDraftState, &[&String]), now: (&str, Option<&Value>)) -> bool {
    let (text, state, files) = sent;
    let (now_text, Some(now_state)) = now else { return false };
    let title = |state: &Value| state["issue"]["title"].as_str().unwrap_or_default().trim().to_string();
    let more = now_state["attachmentIds"].as_array().into_iter().flatten().any(|id| !files.iter().any(|file| Some(file.as_str()) == id.as_str()));
    text == now_text && title(&state.to_json()) == title(now_state) && !more
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::composer_draft::DraftIssue;

    fn state(title: &str, files: &[&str]) -> ComposerDraftState {
        ComposerDraftState {
            issue: Some(DraftIssue { title: title.into(), ..Default::default() }),
            attachment_ids: files.iter().map(|id| id.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn only_the_draft_that_was_sent_goes() {
        let (one, two) = ("one".to_string(), "two".to_string());
        let sent = state("Water the plants", &["one"]);
        let files = [&one, &two];
        let same = |text: &str, now: Option<ComposerDraftState>| {
            let now = now.map(|state| state.to_json());
            same_draft(("The tomatoes", &sent, &files), (text, now.as_ref()))
        };
        assert!(same("The tomatoes", Some(state("Water the plants", &["one"]))));
        assert!(same("The tomatoes", Some(state("Water the plants", &["one", "two"]))), "a file of the same create");
        assert!(!same("The tomatoes and more", Some(state("Water the plants", &["one"]))));
        assert!(!same("The tomatoes", Some(state("Repot the plants", &["one"]))));
        assert!(!same("The tomatoes", Some(state("Water the plants", &["one", "three"]))), "a file added since");
        assert!(!same("The tomatoes", None), "it is gone already");
    }
}
