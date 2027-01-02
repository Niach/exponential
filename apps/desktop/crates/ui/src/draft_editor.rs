//! EXP-1170 — the ISSUE DRAFT behind the New issue page
//! ([`crate::issue_draft_screen`]): its identity, its eager uploads, its
//! files and its AUTOSAVE.
//!
//! Lifted out of the retired create dialog (EXP-878, `issue_composer`), which
//! wrote its draft exactly once, on close. A page has no close, so the row is
//! kept current instead — ONE coalesced `issueDrafts.upsert` of the FULL row,
//! single-flight ([`WriteQueue`]: one request at a time, and while it runs
//! ONE queued snapshot that every later one REPLACES):
//!
//! * [`DraftEditor::schedule_save`] — [`AUTOSAVE_DEBOUNCE_MS`] after the last
//!   title/description edit;
//! * [`DraftEditor::save_now`] — at once (a chip or board pick, a blur);
//! * [`DraftEditor::leave`] — leaving the page (any navigation, a team switch,
//!   the view dropping): content saves, an emptied draft that EXISTS is
//!   deleted, an untouched blank page writes nothing ([`leave_action`]);
//! * [`DraftEditor::flush_for_create`] — before Create: the timer is dropped,
//!   in-flight writes and uploads settle, and the answer is whether the row
//!   exists (the create's `draftId`).
//!
//! Content is [`crate::drafts::has_content`] — a title, a description or an
//! attachment; chips alone never create a row. Uploads are EAGER and run one
//! at a time: the first one ensures the row (one upsert through the same
//! queue), then every file lands on the DRAFT, so Create carries only
//! `draftId` and the server reparents them in the create's own transaction.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use api::attachment_upload::FailedUpload;
use gpui::{AnyWindowHandle, EventEmitter, Task, WeakEntity};

use crate::drafts::DraftSave;
use crate::markdown::image_paste::{StagedImage, UploadedImage};
use crate::wysiwyg::WysiwygDescription;

/// The autosave debounce — the contract's (`fixtures/issue-draft.json`).
pub(crate) const AUTOSAVE_DEBOUNCE_MS: u64 = domain::issue_draft::AUTOSAVE_DEBOUNCE_MS;

/// How often [`DraftEditor::flush_for_create`] re-checks for settled writes.
const SETTLE_POLL: Duration = Duration::from_millis(40);

/// What the page tells the draft to do as it is LEFT. Pure, so the whole
/// table is a unit test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LeaveAction {
    Save,
    Delete,
    Nothing,
}

/// The ONE leave rule: a draft that owes nothing (filed, discarded) writes
/// nothing; content saves; an emptied draft that exists (opened from a row,
/// or ensured by an earlier write) is deleted; a blank page that never wrote
/// anything stays free.
pub(crate) fn leave_action(
    has_content: bool,
    from_existing: bool,
    ensured: bool,
    owed: bool,
) -> LeaveAction {
    if !owed {
        LeaveAction::Nothing
    } else if has_content {
        LeaveAction::Save
    } else if from_existing || ensured {
        LeaveAction::Delete
    } else {
        LeaveAction::Nothing
    }
}

/// Single-flight write coalescing: at most ONE request in flight, and at
/// most ONE queued behind it — a later push REPLACES the queued one (the
/// full row wins, never a stale one). Pure, so the rule is a unit test.
#[derive(Debug)]
pub(crate) struct WriteQueue<T> {
    in_flight: bool,
    queued: Option<T>,
}

impl<T> Default for WriteQueue<T> {
    fn default() -> Self {
        Self {
            in_flight: false,
            queued: None,
        }
    }
}

impl<T> WriteQueue<T> {
    /// Offer `item`: `Some(item)` = send it NOW (nothing was in flight), else
    /// it is parked as the queued one.
    pub(crate) fn push(&mut self, item: T) -> Option<T> {
        if self.in_flight {
            self.queued = Some(item);
            None
        } else {
            self.in_flight = true;
            Some(item)
        }
    }

    /// The in-flight request returned: the queued one (if any) goes next and
    /// stays in flight, else the queue is idle.
    pub(crate) fn finish(&mut self) -> Option<T> {
        match self.queued.take() {
            Some(next) => Some(next),
            None => {
                self.in_flight = false;
                None
            }
        }
    }

    /// Drop the queued write (a create or a discard supersedes it).
    pub(crate) fn clear_queued(&mut self) {
        self.queued = None;
    }

    pub(crate) fn is_idle(&self) -> bool {
        !self.in_flight && self.queued.is_none()
    }

    pub(crate) fn has_queued(&self) -> bool {
        self.queued.is_some()
    }
}

/// Can an upsert of a snapshot be skipped? Only when the row exists, the
/// snapshot equals the last one SENT, and nothing else is queued behind it —
/// a queued different snapshot would otherwise land LAST and win (pick L,
/// pick M queued, unpick M back to L: L must replace the queued M).
pub(crate) fn skip_identical_save(row_exists: bool, same_as_sent: bool, has_queued: bool) -> bool {
    row_exists && same_as_sent && !has_queued
}

/// What a failed ensuring upsert does to the upload queue: with the row
/// still missing nothing can land, so the uploads FAIL (no retry loop — the
/// next successful write is what re-ensures); with the row in place the
/// uploads carry on.
pub(crate) fn uploads_fail_after_write_error(row_exists: bool, uploads_waiting: bool) -> bool {
    !row_exists && uploads_waiting
}

/// One write of the draft row.
#[derive(Clone, Debug)]
enum DraftWrite {
    Upsert(DraftSave),
    Delete,
}

/// The draft this page composes. The id is minted at click time
/// (`api::issue_drafts::new_draft_id`) or carried over from the row it was
/// reopened from, and every write is keyed by it.
#[derive(Clone, Debug)]
struct DraftIdentity {
    id: String,
    /// Opened FROM a synced draft row (emptying it on leave deletes it).
    from_existing: bool,
    /// EXP-1272: the row existed when the page opened ([`Self::from_existing`]
    /// at construction, never cleared by a later delete): leaving keeps the
    /// draft without asking ([`domain::issue_draft::exit_prompt`]).
    reopened: bool,
    /// The page still owes writes. Cleared once the draft is filed (the
    /// server deleted the row in the create's transaction) or discarded.
    owed: bool,
    /// An upsert for this id has landed, so the row exists server-side and
    /// uploads may target it.
    ensured: bool,
}

impl DraftIdentity {
    fn row_exists(&self) -> bool {
        self.from_existing || self.ensured
    }
}

/// One eager draft upload, queued so they run ONE at a time: the first job
/// is what creates the row, and a second racing it would 404.
struct DraftUpload {
    filename: String,
    content_type: String,
    bytes: Arc<Vec<u8>>,
    kind: DraftUploadKind,
    /// EXP-1247: a file button's pick: uploaded `as_file`, never embedded.
    as_file: bool,
}

impl DraftUpload {
    /// Does it still belong to the draft: a picture the person deleted from
    /// the text again does not (it comes back with an undo).
    fn wanted(&self, description: &str) -> bool {
        match &self.kind {
            DraftUploadKind::Image(staged) => description.contains(&staged.draft_url),
            DraftUploadKind::File(_) => true,
        }
    }
}

enum DraftUploadKind {
    /// A pasted/dropped inline image, still a `draft://` block in the editor.
    Image(StagedImage),
    /// A file picked through an attach button, a pending row until it lands.
    File(u64),
}

/// One attachment already uploaded onto the draft — what
/// `issueDrafts.listAttachments` repopulates when a draft is reopened.
#[derive(Clone, Debug)]
pub(crate) struct DraftFile {
    pub(crate) id: String,
    pub(crate) filename: String,
    pub(crate) content_type: Option<String>,
    pub(crate) size_bytes: i64,
}

/// A picked file still going up, or that failed to.
#[derive(Clone, Debug)]
pub(crate) struct PendingDraftFile {
    pub(crate) key: u64,
    pub(crate) filename: String,
    pub(crate) failed: bool,
}

/// What the draft tells the page — everything that touches the description
/// editor needs the page's window, so it rides an event.
pub(crate) enum DraftEditorEvent {
    /// A pasted image is a real attachment now: swap its `draft://` source.
    ImageUploaded { staged: StagedImage, url: String },
    /// Every queued upload was tried and at least one failed: they stay (a
    /// file's row, an image in the description) until a Retry or a Create
    /// sends them again. The toast is the draft's own.
    UploadsFailed,
    /// That toast's Retry.
    RetryPressed,
    /// Every queued upload landed.
    UploadsLanded,
    /// A non-media file joined the Files list.
    FileUploaded,
    /// EXP-824: a video/audio file joins the description as a link paragraph.
    MediaUploaded { fragment: String },
    /// `issueDrafts.listAttachments` answered.
    FilesLoaded,
    /// A row write landed.
    Saved,
}

pub(crate) struct DraftEditor {
    identity: DraftIdentity,
    /// Attachments already uploaded onto the draft.
    files: Vec<DraftFile>,
    /// `issueDrafts.listAttachments` has answered, so [`Self::files`] is the
    /// truth. Until it does, a REOPENED draft is assumed to hold files —
    /// leaving it fast must never delete a row whose only content is an
    /// attachment we had not heard about yet.
    files_loaded: bool,
    pending: Vec<PendingDraftFile>,
    next_key: u64,
    uploads: Vec<DraftUpload>,
    /// The uploads that failed, kept for [`Self::retry_failed`].
    failed: Vec<DraftUpload>,
    /// What the running queue could not send, told once it is through.
    failures: Vec<FailedUpload>,
    /// The toast about them: the next try takes it down.
    failed_toast: Option<crate::toast::ShownToast>,
    uploading: bool,
    /// `draft://` urls already queued, so each pasted image is claimed once.
    claimed_images: HashSet<String>,
    writes: WriteQueue<DraftWrite>,
    /// The latest snapshot the page handed over (the debounce saves it, the
    /// first upload ensures the row with it).
    latest: Option<DraftSave>,
    /// The last upsert SENT — an identical snapshot is not written twice.
    last_written: Option<DraftSave>,
    debounce: Option<Task<()>>,
    /// A create is running: autosave pauses (a write landing after the
    /// create would resurrect the row the server just deleted) and no upload
    /// starts.
    creating: bool,
    /// The window failures toast in — held so a draft the page already left
    /// (its subscription gone) can still say a write failed.
    window: Option<AnyWindowHandle>,
    /// The description the images are in: one that is not in it any more is
    /// not sent again.
    description: WeakEntity<WysiwygDescription>,
    /// The last create got no answer: the next one checks first whether the
    /// issue is there.
    pub(crate) create_unanswered: bool,
    /// A write failure was already toasted; quiet until a write succeeds
    /// (offline autosave must not toast every keystroke).
    failing: bool,
    /// EXP-1231: the synced row went (discarded elsewhere?) and the page is
    /// waiting out the grace: nothing is written — no save, no leave, no
    /// ensuring upsert — until [`Self::hold`] lets go (the row came back).
    held: bool,
}

impl EventEmitter<DraftEditorEvent> for DraftEditor {}

impl DraftEditor {
    /// `from_existing` = opened from a synced row (its files load at once).
    pub(crate) fn new(
        id: String,
        from_existing: bool,
        window: Option<AnyWindowHandle>,
        description: WeakEntity<WysiwygDescription>,
        cx: &mut gpui::Context<Self>,
    ) -> Self {
        let mut this = Self {
            identity: DraftIdentity {
                id: id.clone(),
                from_existing,
                reopened: from_existing,
                owed: true,
                ensured: false,
            },
            files: Vec::new(),
            files_loaded: !from_existing,
            pending: Vec::new(),
            next_key: 0,
            uploads: Vec::new(),
            failed: Vec::new(),
            failures: Vec::new(),
            failed_toast: None,
            uploading: false,
            claimed_images: HashSet::new(),
            writes: WriteQueue::default(),
            latest: None,
            last_written: None,
            debounce: None,
            creating: false,
            window,
            description,
            create_unanswered: false,
            failing: false,
            held: false,
        };
        if from_existing {
            this.load_files(cx);
        }
        this
    }

    /// EXP-1272: the draft's row existed when the page opened (a Drafts row,
    /// a link to a saved draft): its leave keeps it without asking.
    pub(crate) fn reopened(&self) -> bool {
        self.identity.reopened
    }

    pub(crate) fn files(&self) -> &[DraftFile] {
        &self.files
    }

    pub(crate) fn pending(&self) -> &[PendingDraftFile] {
        &self.pending
    }

    /// An upload is queued or running — Create waits for it (web, iOS and
    /// Android disable Create the same way).
    pub(crate) fn uploads_busy(&self) -> bool {
        self.uploading
            || !self.uploads.is_empty()
    }

    /// An upload that failed and still counts: a file's, or an image that is
    /// still in `description`.
    pub(crate) fn has_failed(&self, description: &str) -> bool {
        self.failed.iter().any(|job| job.wanted(description))
    }

    /// Send what failed once more.
    pub(crate) fn retry_failed(&mut self, description: &str, cx: &mut gpui::Context<Self>) {
        let (again, rest) = std::mem::take(&mut self.failed).into_iter().partition(|job| job.wanted(description));
        self.failed = rest;
        self.uploads.extend::<Vec<DraftUpload>>(again);
        for file in &mut self.pending {
            file.failed = false;
        }
        self.clear_failed_toast(cx);
        cx.notify();
        self.pump_uploads(cx);
    }

    fn clear_failed_toast(&mut self, cx: &mut gpui::Context<Self>) {
        if let Some(toast) = self.failed_toast.take() {
            toast.dismiss(cx);
        }
    }

    fn description_text(&self, cx: &gpui::App) -> String {
        self.description.upgrade().map(|description| description.read(cx).markdown(cx)).unwrap_or_default()
    }

    /// The X on a file that did not upload.
    pub(crate) fn remove_failed(&mut self, key: u64, cx: &mut gpui::Context<Self>) {
        self.pending.retain(|file| file.key != key || !file.failed);
        self.failed.retain(|job| !matches!(job.kind, DraftUploadKind::File(file) if file == key));
        if self.failed.is_empty() {
            self.clear_failed_toast(cx);
        }
        cx.notify();
    }

    /// Show a failed action's toast (FEED-79) in the page's window, deferred
    /// (this runs inside an entity update).
    fn toast(&self, verb: &'static str, thing: String, description: Option<String>, cx: &mut gpui::Context<Self>) {
        let Some(window) = self.window else {
            return;
        };
        let toast = crate::action_error::failed_toast(verb, &thing, description);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| crate::toast::show(toast, window, cx));
        });
    }

    /// The page's state as of opening — what an unedited page must never
    /// write back (a reopened draft is already saved).
    pub(crate) fn prime(&mut self, snapshot: DraftSave) {
        if self.identity.from_existing {
            self.last_written = Some(snapshot.clone());
        }
        self.latest = Some(snapshot);
    }

    /// Tests: the last upsert sent.
    #[cfg(test)]
    pub(crate) fn sent_for_test(&self) -> Option<DraftSave> {
        self.last_written.clone()
    }

    /// The attachment count [`crate::drafts::has_content`] reads: uploaded,
    /// pending and queued files all count (the first upload ensures the row
    /// anyway), and a reopened draft whose list has not landed counts as
    /// holding one.
    fn content_files(&self) -> usize {
        let known = self.files.len()
            + self.pending.len()
            + self.uploads.len()
            + usize::from(self.uploading);
        if self.files_loaded {
            known
        } else {
            known.max(1)
        }
    }

    /// Whether `snapshot` plus this draft's files is content — the autosave's
    /// rule, and (EXP-1212) whether leaving or discarding asks first.
    pub(crate) fn has_content(&self, snapshot: &DraftSave) -> bool {
        crate::drafts::has_content(&snapshot.title, &snapshot.description, self.content_files())
    }

    // -- autosave ---------------------------------------------------------------

    /// A title/description edit: save [`AUTOSAVE_DEBOUNCE_MS`] after the LAST
    /// one. A snapshot identical to the latest one is a repaint, not an edit,
    /// and leaves the running timer alone.
    pub(crate) fn schedule_save(&mut self, snapshot: DraftSave, cx: &mut gpui::Context<Self>) {
        if !self.identity.owed || self.creating || self.held {
            return;
        }
        if self.latest.as_ref() == Some(&snapshot) {
            return;
        }
        self.latest = Some(snapshot);
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(AUTOSAVE_DEBOUNCE_MS))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.debounce = None;
                if let Some(latest) = this.latest.clone() {
                    this.save_now(latest, cx);
                }
            });
        }));
    }

    /// Save at once (a chip pick, a blur, the debounce firing). Nothing is
    /// written without content, nor twice for the same snapshot.
    pub(crate) fn save_now(&mut self, snapshot: DraftSave, cx: &mut gpui::Context<Self>) {
        self.debounce = None;
        if !self.identity.owed || self.creating || self.held {
            return;
        }
        self.latest = Some(snapshot.clone());
        if !self.has_content(&snapshot) {
            return;
        }
        if skip_identical_save(
            self.identity.row_exists(),
            self.last_written.as_ref() == Some(&snapshot),
            self.writes.has_queued(),
        ) {
            return;
        }
        self.enqueue(DraftWrite::Upsert(snapshot), cx);
    }

    /// Leaving the page: the ONE [`leave_action`], returned so the page can
    /// remember what it left behind. The page keeps its state (a Back and
    /// Forward resumes it), so a leave never forgets anything.
    pub(crate) fn leave(&mut self, snapshot: DraftSave, cx: &mut gpui::Context<Self>) -> LeaveAction {
        self.debounce = None;
        if self.creating {
            return LeaveAction::Nothing; // the create deletes the row (or, failing, re-saves)
        }
        if self.held {
            return LeaveAction::Nothing; // EXP-1231: the row may be consumed elsewhere
        }
        self.latest = Some(snapshot.clone());
        let action = leave_action(
            self.has_content(&snapshot),
            self.identity.from_existing,
            self.identity.ensured || !self.writes.is_idle(),
            self.identity.owed,
        );
        match action {
            LeaveAction::Save => self.save_now(snapshot, cx),
            LeaveAction::Delete => self.enqueue(DraftWrite::Delete, cx),
            LeaveAction::Nothing => {}
        }
        action
    }

    /// EXP-1212 (R3): the leave dialog's "Save draft" — save NOW and answer,
    /// once the write queue has drained, whether the last write succeeded
    /// (`false` = the page stays; the failure toasted as the normal "Could
    /// not save the draft" error, even after a quiet autosave failure). A
    /// snapshot already written (nothing to send) answers `true` at once.
    /// It waits for every upload, what failed before included, and for the
    /// save of the text a picture landed in: only the page can put it there.
    /// The page stays while one fails (its toast names it), so that no file
    /// is left behind unsaid.
    pub(crate) fn save_for_leave(
        &mut self,
        snapshot: DraftSave,
        cx: &mut gpui::Context<Self>,
    ) -> Task<bool> {
        self.failing = false;
        let description = self.description_text(cx);
        if self.has_failed(&description) {
            self.retry_failed(&description, cx);
        }
        self.save_now(snapshot, cx);
        cx.spawn(async move |this, cx| loop {
            let settled = this
                .update(cx, |this, cx| {
                    if this.uploads_busy() {
                        return None;
                    }
                    // A landed picture's text still waits for the autosave.
                    if this.debounce.is_some() {
                        if let Some(latest) = this.latest.clone() {
                            this.save_now(latest, cx);
                        }
                    }
                    this.writes
                        .is_idle()
                        .then(|| !this.failing && !this.has_failed(&this.description_text(cx)))
                })
                .ok();
            match settled {
                None => return false,
                Some(Some(ok)) => return ok,
                Some(None) => cx.background_executor().timer(SETTLE_POLL).await,
            }
        })
    }

    /// The draft was FILED: the server deleted the row in the create's own
    /// transaction, so nothing may write it again.
    pub(crate) fn mark_filed(&mut self, cx: &mut gpui::Context<Self>) {
        self.identity.owed = false;
        self.creating = false;
        self.debounce = None;
        self.writes.clear_queued();
        self.uploads.clear();
        self.drop_failed(cx);
    }

    /// The draft is done: nothing that failed is sent again, and its toast's
    /// Retry goes with it.
    fn drop_failed(&mut self, cx: &mut gpui::Context<Self>) {
        self.failed.clear();
        self.pending.retain(|file| !file.failed);
        self.clear_failed_toast(cx);
    }

    /// EXP-1231: hold (or release) every write while the page waits out the
    /// `discardedGraceMs` grace of a synced row that went. A release writes
    /// nothing itself — the page saves its current state after it.
    pub(crate) fn hold(&mut self, held: bool, cx: &mut gpui::Context<Self>) {
        if self.held == held {
            return;
        }
        self.held = held;
        if held {
            self.debounce = None;
            self.writes.clear_queued();
        } else {
            self.pump_uploads(cx);
        }
    }

    /// The create failed: autosave resumes, and the page's current state is
    /// written (a flush may have dropped a queued snapshot).
    pub(crate) fn create_failed(&mut self, snapshot: DraftSave, cx: &mut gpui::Context<Self>) {
        self.creating = false;
        self.save_now(snapshot, cx);
    }

    /// "Discard draft": the row goes (if it exists, or a write that would
    /// create it is in flight) and nothing is written again.
    pub(crate) fn discard(&mut self, cx: &mut gpui::Context<Self>) {
        let delete = self.identity.row_exists() || !self.writes.is_idle();
        self.identity.owed = false;
        self.debounce = None;
        self.uploads.clear();
        self.drop_failed(cx);
        self.writes.clear_queued();
        if delete {
            self.enqueue(DraftWrite::Delete, cx);
        }
    }

    /// Before Create: drop the timer and any queued write, wait for the
    /// in-flight write and uploads to settle, then answer whether the row
    /// exists (the create's `draftId`). Autosave stays paused until
    /// [`Self::mark_filed`] or [`Self::create_failed`].
    pub(crate) fn flush_for_create(&mut self, cx: &mut gpui::Context<Self>) -> Task<bool> {
        self.debounce = None;
        self.creating = true;
        self.writes.clear_queued();
        cx.spawn(async move |this, cx| loop {
            let settled = this
                .update(cx, |this, _| {
                    (this.writes.is_idle() && !this.uploading && this.uploads.is_empty())
                        .then(|| this.identity.row_exists())
                })
                .ok();
            match settled {
                None => return false,
                Some(Some(exists)) => return exists,
                Some(None) => cx.background_executor().timer(SETTLE_POLL).await,
            }
        })
    }

    fn enqueue(&mut self, write: DraftWrite, cx: &mut gpui::Context<Self>) {
        if let Some(write) = self.writes.push(write) {
            self.send(write, cx);
        }
    }

    fn send(&mut self, write: DraftWrite, cx: &mut gpui::Context<Self>) {
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            // Signed out: nothing to write through. Release the queue.
            self.writes = WriteQueue::default();
            return;
        };
        let id = self.identity.id.clone();
        if let DraftWrite::Upsert(save) = &write {
            self.last_written = Some(save.clone());
        }
        // STRONG on purpose: the page re-points its one view at the next
        // draft and drops this editor, and a queued snapshot (or Delete)
        // behind this write must still go out — the editor lives until its
        // queue drains.
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let is_upsert = matches!(write, DraftWrite::Upsert(_));
            let result = cx
                .background_executor()
                .spawn(async move {
                    match write {
                        DraftWrite::Upsert(save) => {
                            api::issue_drafts::issue_drafts_upsert(&trpc, &save.to_input())
                                .map(|_| ())
                        }
                        DraftWrite::Delete => {
                            api::issue_drafts::issue_drafts_delete(&trpc, &id).map(|_| ())
                        }
                    }
                })
                .await;
            this.update(cx, |this, cx| this.finish_write(is_upsert, result, cx));
        })
        .detach();
    }

    fn finish_write(
        &mut self,
        is_upsert: bool,
        result: Result<(), api::ApiError>,
        cx: &mut gpui::Context<Self>,
    ) {
        let ok = result.is_ok();
        match (is_upsert, result) {
            (true, Ok(())) => {
                self.identity.ensured = true;
                cx.emit(DraftEditorEvent::Saved);
            }
            (false, Ok(())) => {
                self.identity.ensured = false;
                self.identity.from_existing = false;
                self.last_written = None;
            }
            (true, Err(err)) => {
                log::warn!("[ui] issueDrafts.upsert({}) failed: {err}", self.identity.id);
                // Let the next save retry the same snapshot.
                self.last_written = None;
                // EXP-1231: CONFLICT = the server refusing a draft another
                // client already created or discarded. No "could not save":
                // the shape delivers the issue (or the row's absence) and the
                // page follows it.
                if !self.failing && !err.is_conflict() {
                    self.toast("save", "the draft".into(), crate::action_error::action_error_description(&err), cx);
                }
            }
            (false, Err(err)) => {
                log::warn!("[ui] issueDrafts.delete({}) failed: {err}", self.identity.id);
                if !self.failing {
                    self.toast("discard", "the draft".into(), crate::action_error::action_error_description(&err), cx);
                }
            }
        }
        self.failing = !ok;
        if let Some(next) = self.writes.finish() {
            self.send(next, cx);
        }
        if ok {
            // The first upload waits for the row to exist.
            self.pump_uploads(cx);
        } else if uploads_fail_after_write_error(
            self.identity.row_exists(),
            !self.uploads.is_empty(),
        ) {
            // No row, no uploads: fail them rather than re-ensuring in a loop.
            self.fail_all_uploads("Could not save the draft.".to_string(), cx);
        }
        cx.notify();
    }

    // -- uploads ----------------------------------------------------------------

    /// A freshly pasted image joins the eager-upload queue, exactly once.
    pub(crate) fn queue_image(
        &mut self,
        staged: StagedImage,
        snapshot: DraftSave,
        cx: &mut gpui::Context<Self>,
    ) {
        // During a create the image stays staged: the create uploads it.
        if !self.identity.owed
            || self.creating
            || !self.claimed_images.insert(staged.draft_url.clone())
        {
            return;
        }
        self.latest = Some(snapshot);
        self.uploads.push(DraftUpload {
            filename: staged.filename.clone(),
            content_type: staged.content_type.clone(),
            bytes: staged.bytes.clone(),
            kind: DraftUploadKind::Image(staged),
            as_file: false,
        });
        self.pump_uploads(cx);
    }

    /// A picked file (already read off disk) goes up NOW, onto the draft; it
    /// shows as a pending row while it runs. EXP-1247: `as_file` = a file
    /// button's pick (a Files row whatever its type); `false` = a drop.
    pub(crate) fn queue_file(
        &mut self,
        filename: String,
        content_type: String,
        bytes: Vec<u8>,
        as_file: bool,
        snapshot: DraftSave,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self.identity.owed {
            return;
        }
        if self.creating {
            self.toast("attach", filename, Some("The issue is being created.".into()), cx);
            return;
        }
        self.latest = Some(snapshot);
        let key = self.next_key;
        self.next_key += 1;
        self.pending.push(PendingDraftFile {
            key,
            filename: filename.clone(),
            failed: false,
        });
        self.uploads.push(DraftUpload {
            filename,
            content_type,
            bytes: Arc::new(bytes),
            kind: DraftUploadKind::File(key),
            as_file,
        });
        cx.notify();
        self.pump_uploads(cx);
    }

    /// Run the queue ONE job at a time. The row must exist first: when it
    /// does not, ONE upsert of the latest snapshot goes through the write
    /// queue, and its completion pumps again.
    fn pump_uploads(&mut self, cx: &mut gpui::Context<Self>) {
        if self.uploading
            || self.uploads.is_empty()
            || !self.identity.owed
            || self.creating
            || self.held
        {
            return;
        }
        let Some(transport) = crate::queries::attachment_transport(cx) else {
            self.fail_all_uploads("Not signed in.".to_string(), cx);
            return;
        };
        if !self.identity.row_exists() {
            if self.writes.is_idle() {
                let Some(snapshot) = self.latest.clone() else {
                    return;
                };
                self.enqueue(DraftWrite::Upsert(snapshot), cx);
            }
            return;
        }
        let job = self.uploads.remove(0);
        self.uploading = true;
        let draft_id = self.identity.id.clone();
        let filename = job.filename.clone();
        let content_type = job.content_type.clone();
        let bytes = job.bytes.clone();
        let as_file = job.as_file;
        // STRONG: an upload outlives a re-point like a write does.
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let uploaded = if as_file {
                        transport.upload_draft_as_file(&draft_id, &filename, &content_type, &bytes)
                    } else {
                        transport.upload_draft(&draft_id, &filename, &content_type, &bytes)
                    };
                    uploaded.map_err(|err| api::attachment_upload::upload_failure_reason(&err))
                })
                .await;
            this.update(cx, |this, cx| this.finish_upload(job, result, cx));
        })
        .detach();
    }

    /// Land one eager upload: an image swaps its `draft://` source for the
    /// canonical one, a video/audio file joins the description as a plain
    /// link paragraph (EXP-824), everything else joins the Files list.
    fn finish_upload(
        &mut self,
        job: DraftUpload,
        result: Result<UploadedImage, String>,
        cx: &mut gpui::Context<Self>,
    ) {
        self.uploading = false;
        let result = match result {
            Ok(uploaded) => uploaded,
            Err(message) => {
                self.keep_failed(job, message);
                self.pump_uploads(cx);
                self.settle_uploads(cx);
                cx.notify();
                return;
            }
        };
        match (job.kind, result) {
            (DraftUploadKind::Image(staged), uploaded) => {
                self.claimed_images.remove(&staged.draft_url);
                cx.emit(DraftEditorEvent::ImageUploaded {
                    staged,
                    url: uploaded.url,
                });
            }
            (DraftUploadKind::File(key), uploaded) => {
                self.pending.retain(|file| file.key != key);
                match crate::issue_files::description_embed_for(&job.content_type, job.as_file) {
                    Some(embed) => {
                        let fragment = crate::issue_files::description_fragment(
                            embed,
                            uploaded.filename.as_deref(),
                            &uploaded.url,
                        );
                        cx.emit(DraftEditorEvent::MediaUploaded { fragment });
                    }
                    None => {
                        self.files.push(DraftFile {
                            id: uploaded.id,
                            filename: uploaded.filename.unwrap_or(job.filename),
                            content_type: uploaded.content_type.or(Some(job.content_type)),
                            size_bytes: uploaded.size_bytes.unwrap_or(job.bytes.len() as i64),
                        });
                        cx.emit(DraftEditorEvent::FileUploaded);
                    }
                }
            }
        }
        cx.notify();
        self.pump_uploads(cx);
        self.settle_uploads(cx);
    }

    fn keep_failed(&mut self, job: DraftUpload, reason: String) {
        if let DraftUploadKind::File(key) = job.kind {
            for file in self.pending.iter_mut().filter(|file| file.key == key) {
                file.failed = true;
            }
        }
        self.failures.push(FailedUpload { filename: job.filename.clone(), reason });
        self.failed.push(job);
    }

    /// The queue is through: say what failed, all of it at once.
    fn settle_uploads(&mut self, cx: &mut gpui::Context<Self>) {
        if self.uploads_busy() {
            return;
        }
        let failures = std::mem::take(&mut self.failures);
        if failures.is_empty() {
            cx.emit(DraftEditorEvent::UploadsLanded);
            return;
        }
        cx.emit(DraftEditorEvent::UploadsFailed);
        let Some(window) = self.window else {
            return;
        };
        // Strong: the Retry outlives the page, like an upload does.
        let draft = cx.entity();
        let retry = move |_: &mut gpui::Window, cx: &mut gpui::App| {
            draft.update(cx, |draft, cx| {
                cx.emit(DraftEditorEvent::RetryPressed);
                let description = draft.description_text(cx);
                draft.retry_failed(&description, cx);
            });
        };
        let toast = crate::action_error::failed_uploads(&failures, retry, cx);
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            if let Ok(shown) = window.update(cx, |_, window, cx| crate::toast::show_dismissible(toast, window, cx)) {
                let _ = this.update(cx, |this, _| this.failed_toast = Some(shown));
            }
        });
    }

    /// Nothing to upload through (signed out, no draft row): every queued
    /// job failed.
    fn fail_all_uploads(&mut self, message: String, cx: &mut gpui::Context<Self>) {
        for job in std::mem::take(&mut self.uploads) {
            self.keep_failed(job, message.clone());
        }
        self.settle_uploads(cx);
        cx.notify();
    }

    // -- files ------------------------------------------------------------------

    /// Repopulate the files of a REOPENED draft. Draft-owned attachments are
    /// server-only rows (the `attachments` shape excludes them), so this is
    /// the only way to see them again.
    pub(crate) fn load_files(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            return;
        };
        let draft_id = self.identity.id.clone();
        cx.spawn(async move |this, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move {
                    api::issue_drafts::issue_drafts_list_attachments(&trpc, &draft_id)
                })
                .await;
            let rows = match rows {
                Ok(rows) => rows,
                Err(err) => {
                    log::warn!("[ui] issueDrafts.listAttachments failed: {err}");
                    let description = crate::action_error::action_error_description(&err);
                    let _ = this.update(cx, |this, cx| {
                        this.toast("load", "the draft's files".into(), description, cx)
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                let listed: Vec<DraftFile> = rows
                    .into_iter()
                    // Inline images and media live IN the description, not in
                    // the Files list — the issue detail's row-aware split
                    // (EXP-1247: an `as_file` upload is a file whatever its
                    // type). The server filters too; an older one does not.
                    .filter(|row| {
                        crate::issue_files::is_file_row(row.content_type.as_deref(), row.as_file)
                    })
                    .map(|row| DraftFile {
                        id: row.id,
                        filename: row.filename.unwrap_or_else(|| "file".to_string()),
                        content_type: row.content_type,
                        size_bytes: row.size_bytes.unwrap_or(0),
                    })
                    .collect();
                this.files = merge_files(listed, std::mem::take(&mut this.files));
                this.files_loaded = true;
                cx.emit(DraftEditorEvent::FilesLoaded);
                cx.notify();
            });
        })
        .detach();
    }

    /// Delete one uploaded draft attachment. The row is server-only, so the
    /// file is dropped locally — there is no echo.
    pub(crate) fn remove_file(&mut self, attachment_id: String, cx: &mut gpui::Context<Self>) {
        let Some(index) = self.files.iter().position(|file| file.id == attachment_id) else {
            return;
        };
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            return;
        };
        let removed = self.files.remove(index);
        cx.notify();
        let this = cx.entity();
        cx.spawn(async move |_, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::attachments::attachments_delete(&trpc, &attachment_id) })
                .await;
            if let Err(err) = result {
                log::warn!("[ui] draft attachment delete failed: {err}");
                // The file is still there — put its row back.
                this.update(cx, |this, cx| {
                    let thing = removed.filename.clone();
                    let at = index.min(this.files.len());
                    this.files.insert(at, removed);
                    this.toast("delete", thing, crate::action_error::action_error_description(&err), cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

/// `issueDrafts.listAttachments` answered: its rows, plus any file this page
/// uploaded before the answer that the list does not carry yet (merged by
/// id, the listed row winning).
pub(crate) fn merge_files(listed: Vec<DraftFile>, local: Vec<DraftFile>) -> Vec<DraftFile> {
    let mut merged = listed;
    for file in local {
        if !merged.iter().any(|known| known.id == file.id) {
            merged.push(file);
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::AppContext as _;

    /// The ONE leave rule, every row of it.
    #[test]
    fn leave_action_table() {
        use LeaveAction::*;
        // (has_content, from_existing, ensured, owed) → action
        let rows = [
            ((true, false, false, true), Save),
            ((true, true, false, true), Save),
            ((true, false, true, true), Save),
            // An emptied draft that exists is deleted…
            ((false, true, false, true), Delete),
            ((false, false, true, true), Delete),
            ((false, true, true, true), Delete),
            // …a blank page that never wrote anything stays free.
            ((false, false, false, true), Nothing),
            // A filed or discarded draft owes nothing at all.
            ((true, true, true, false), Nothing),
            ((false, true, true, false), Nothing),
            ((true, false, false, false), Nothing),
        ];
        for ((content, existing, ensured, owed), expected) in rows {
            assert_eq!(
                leave_action(content, existing, ensured, owed),
                expected,
                "content={content} existing={existing} ensured={ensured} owed={owed}"
            );
        }
    }

    /// Single-flight: one request at a time, ONE queued snapshot that every
    /// later one replaces, sent when the request returns.
    #[test]
    fn writes_coalesce_to_one_in_flight_and_one_queued() {
        let mut queue = WriteQueue::default();
        assert!(queue.is_idle());
        assert_eq!(queue.push(1), Some(1), "an idle queue sends at once");
        assert!(!queue.is_idle());
        assert_eq!(queue.push(2), None, "a second write waits");
        assert_eq!(queue.push(3), None, "and a third replaces it");
        assert_eq!(queue.finish(), Some(3), "the latest queued one goes next");
        assert!(!queue.is_idle(), "still in flight while it runs");
        assert_eq!(queue.finish(), None);
        assert!(queue.is_idle());
        // A create/discard drops the queued snapshot, never the in-flight one.
        assert_eq!(queue.push(4), Some(4));
        assert_eq!(queue.push(5), None);
        queue.clear_queued();
        assert_eq!(queue.finish(), None);
        assert!(queue.is_idle());
    }

    /// S2: an identical snapshot is skipped only when nothing different is
    /// queued behind the last one sent.
    #[test]
    fn an_identical_save_is_skipped_only_with_nothing_queued() {
        assert!(skip_identical_save(true, true, false));
        // pick L (sent), pick M (queued), unpick M == L: L must replace M.
        assert!(!skip_identical_save(true, true, true));
        assert!(!skip_identical_save(true, false, false));
        // No row yet: the write is what creates it.
        assert!(!skip_identical_save(false, true, false));
    }

    /// B2: a failed ensuring upsert fails the waiting uploads instead of
    /// re-ensuring forever; with the row in place they carry on.
    #[test]
    fn a_failed_ensure_fails_the_uploads_instead_of_retrying() {
        assert!(uploads_fail_after_write_error(false, true));
        assert!(!uploads_fail_after_write_error(true, true));
        assert!(!uploads_fail_after_write_error(false, false));
    }

    fn file(id: &str, name: &str) -> DraftFile {
        DraftFile {
            id: id.into(),
            filename: name.into(),
            content_type: None,
            size_bytes: 1,
        }
    }

    /// A file uploaded before `listAttachments` answered survives the answer.
    #[test]
    fn listed_files_merge_with_local_uploads_by_id() {
        let merged = merge_files(
            vec![file("a", "listed-a"), file("b", "listed-b")],
            vec![file("b", "local-b"), file("c", "local-c")],
        );
        let ids: Vec<(&str, &str)> = merged
            .iter()
            .map(|file| (file.id.as_str(), file.filename.as_str()))
            .collect();
        assert_eq!(ids, [("a", "listed-a"), ("b", "listed-b"), ("c", "local-c")]);
    }

    #[test]
    fn the_queue_reports_a_queued_write() {
        let mut queue = WriteQueue::default();
        assert!(!queue.has_queued());
        queue.push(1);
        assert!(!queue.has_queued());
        queue.push(2);
        assert!(queue.has_queued());
        queue.finish();
        assert!(!queue.has_queued());
    }

    #[test]
    fn autosave_debounce_is_the_contracts() {
        assert_eq!(AUTOSAVE_DEBOUNCE_MS, domain::issue_draft::AUTOSAVE_DEBOUNCE_MS);
        assert_eq!(AUTOSAVE_DEBOUNCE_MS, 800);
    }

    fn save() -> DraftSave {
        DraftSave {
            id: "d1".into(),
            team_id: "t1".into(),
            board_id: "b1".into(),
            title: "T".into(),
            description: String::new(),
            status_id: None,
            priority: domain::enums::IssuePriority::None,
            assignee_id: None,
            assignee_agent_id: None,
            label_ids: Vec::new(),
            due_date: None,
            chat_id: None,
        }
    }

    fn up(id: &str, name: &str) -> UploadedImage {
        serde_json::from_value(serde_json::json!({ "id": id, "url": format!("/api/attachments/{id}"), "filename": name })).unwrap()
    }

    /// A file that did not upload stays, a try again sends only it, and the
    /// X drops it. (Signed out, so every upload of the queue fails.)
    #[gpui::test]
    fn failed_uploads_stay_until_sent_or_removed(cx: &mut gpui::TestAppContext) {
        let editor = cx.new(|cx| DraftEditor::new("d1".into(), false, None, WeakEntity::new_invalid(), cx));
        editor.update(cx, |editor, cx| {
            for name in ["a.pdf", "b.pdf"] {
                editor.queue_file(name.into(), "application/pdf".into(), vec![1], true, save(), cx);
            }
            assert!(!editor.uploads_busy() && editor.has_failed(""));
            assert!(editor.files().is_empty());
            assert!(editor.pending().iter().all(|file| file.failed));

            // One of them lands on the next try, the other fails again.
            let (job, rest) = { let mut jobs = std::mem::take(&mut editor.failed); (jobs.remove(0), jobs) };
            editor.failed = rest;
            editor.finish_upload(job, Ok(up("att-1", "a.pdf")), cx);
            assert_eq!(editor.files().iter().map(|file| file.id.as_str()).collect::<Vec<_>>(), ["att-1"]);
            editor.retry_failed("", cx);
            let left: Vec<_> = editor.failed.iter().map(|job| job.filename.clone()).collect();
            assert_eq!(left, ["b.pdf"], "what landed is not sent twice");

            let key = editor.pending()[0].key;
            editor.remove_failed(key, cx);
            assert!(editor.pending().is_empty() && !editor.has_failed(""));
            assert_eq!(editor.files().len(), 1);
        });
    }

    /// "Save draft" stays while a file still fails; a discarded draft has
    /// nothing to send again.
    #[gpui::test]
    async fn saving_never_leaves_a_failed_file_behind(cx: &mut gpui::TestAppContext) {
        let editor = cx.new(|cx| DraftEditor::new("d1".into(), false, None, WeakEntity::new_invalid(), cx));
        let pick = |editor: &mut DraftEditor, cx: &mut gpui::Context<DraftEditor>| {
            editor.queue_file("a.pdf".into(), "application/pdf".into(), vec![1], true, save(), cx);
        };
        let saving = editor.update(cx, |editor, cx| {
            pick(editor, cx);
            editor.save_for_leave(save(), cx)
        });
        assert!(!saving.await, "the page stays");
        let saving = editor.update(cx, |editor, cx| {
            assert!(editor.has_failed(""), "the file too");
            let key = editor.pending()[0].key;
            editor.remove_failed(key, cx);
            editor.save_for_leave(save(), cx)
        });
        assert!(saving.await);
        editor.update(cx, |editor, cx| {
            pick(editor, cx);
            editor.discard(cx);
            assert!(!editor.has_failed("") && editor.pending().is_empty());
        });
    }

    /// "Save draft" waits for an upload that is still running, and for the
    /// text it lands in; the page stays when it fails.
    #[gpui::test]
    async fn saving_waits_for_a_running_upload(cx: &mut gpui::TestAppContext) {
        let editor = cx.new(|cx| DraftEditor::new("d1".into(), false, None, WeakEntity::new_invalid(), cx));
        let job = || DraftUpload {
            filename: "p.png".into(),
            content_type: "image/png".into(),
            bytes: Arc::new(vec![1]),
            kind: DraftUploadKind::File(7),
            as_file: true,
        };
        for lands in [true, false] {
            let answer = std::rc::Rc::new(std::cell::Cell::new(None));
            let saving = editor.update(cx, |editor, cx| {
                editor.uploading = true;
                editor.save_for_leave(save(), cx)
            });
            let told = answer.clone();
            cx.spawn(async move |_| told.set(Some(saving.await))).detach();
            cx.executor().advance_clock(Duration::from_secs(30));
            cx.run_until_parked();
            assert_eq!(answer.get(), None, "the upload still runs");

            editor.update(cx, |editor, cx| {
                let result = if lands { Ok(up("att-1", "p.png")) } else { Err("No connection".to_string()) };
                editor.finish_upload(job(), result, cx);
                // What the page does with a picture that landed.
                let text = DraftSave { description: format!("with the picture: {lands}"), ..save() };
                editor.schedule_save(text, cx);
                assert!(editor.debounce.is_some());
            });
            // Less than the autosave would take by itself.
            cx.executor().advance_clock(SETTLE_POLL * 2);
            cx.run_until_parked();
            assert_eq!(answer.get(), Some(lands));
            editor.update(cx, |editor, _| assert!(editor.debounce.is_none(), "its text is saved first"));
        }
    }

    /// A picture that failed counts only while it is in the description.
    #[gpui::test]
    fn a_failed_picture_counts_while_the_text_has_it(cx: &mut gpui::TestAppContext) {
        let editor = cx.new(|cx| DraftEditor::new("d1".into(), false, None, WeakEntity::new_invalid(), cx));
        editor.update(cx, |editor, cx| {
            let staged = StagedImage { draft_url: "draft://one".into(), filename: "p.png".into(), content_type: "image/png".into(), bytes: Arc::new(vec![1]) };
            editor.queue_image(staged.clone(), save(), cx);
            editor.queue_image(staged, save(), cx);
            assert_eq!(editor.failed.len(), 1, "a picture is queued once");
            assert!(editor.has_failed("x ![p](draft://one)"));
            assert!(!editor.has_failed("x"));
            editor.retry_failed("x", cx);
            assert_eq!(editor.failed.len(), 1, "an undo brings it back");
        });
    }
}
