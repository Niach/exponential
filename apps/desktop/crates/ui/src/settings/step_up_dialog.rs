//! "Confirm it's you" (`domain::step_up`, fixtures/step-up.json): the sheet
//! an account action opens over itself when the server wants a proof first.
//! Web parity: `components/account/step-up-dialog.tsx` + `lib/step-up.ts`.
//!
//! [`ask`] reads the account's ways to confirm, opens the sheet (a dialog
//! over whatever dialog is up, or eDE's Settings page `step-up`) and answers
//! with an [`Outcome`]: `Proved` = run the action again (with `proved`, so a
//! second refusal ends it), `Failed` = say this. A sheet that is closed
//! answers nothing: the action is dropped quietly and the form under it
//! keeps what was typed.
//!
//! The desktop runs no passkey ceremony, so a passkey is never offered here.

use std::rc::Rc;

use domain::step_up::{self, Action, Event, Method, Sheet, State};
use eui_gpui::{binding::Binding, view::SurfaceView};
use gpui::{div, px, size, AnyWindowHandle, App, AppContext as _, Entity, Global, IntoElement, ParentElement, Render, Styled, Window};
use serde_json::{json, Value};

use crate::native_dialog::{self, DialogContent, DialogSpec};

use super::change_email_dialog::{credentials, error_line, field, footer, text_link, Chrome, FOCUS_TRIES};
use super::doc::{path, IdeToasts, Ink, SM};
use super::ede::{Go, GoTo};

/// Where the sheet opens.
#[derive(Clone)]
pub(crate) enum Place {
    /// A dialog over this window (`None` = the active one).
    Window(Option<AnyWindowHandle>),
    /// #EDE-359: a page of eDE's Settings window.
    Page(Go),
}

/// What [`ask`] came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The sheet is up: the form under it is not busy meanwhile.
    Asked,
    /// Another account is active by now: nothing opened, nothing runs.
    Dropped,
    /// Confirmed: run the action again.
    Proved,
    /// It cannot be confirmed here: the action failed with this sentence.
    Failed(String),
}

type Done = Rc<dyn Fn(Outcome, &mut App)>;

/// The active account's id: a proof and the action behind it belong to one
/// account.
fn account_id(cx: &App) -> Option<String> {
    cx.try_global::<crate::session::AuthContext>()?;
    Some(crate::queries::active_account(cx)?.id)
}

/// An action was refused because the session is not fresh
/// ([`api::login::is_not_fresh`]). `proved` = this was its run after a proof.
pub(crate) fn ask(place: Place, proved: bool, cx: &mut App, done: impl Fn(Outcome, &mut App) + 'static) {
    let done: Done = Rc::new(done);
    let creds = (!proved).then(|| credentials(cx)).flatten();
    let Some((instance_url, token, client)) = creds else {
        let state = refused(proved, &[]);
        done(Outcome::Failed(failed_with(&state)), cx);
        return;
    };
    let account = account_id(cx);
    cx.spawn(async move |cx| {
        let answer = cx.background_executor().spawn(async move { client.step_up_methods(&instance_url, &token) }).await;
        let _ = cx.update(|cx| {
            if account_id(cx) != account {
                done(Outcome::Dropped, cx);
                return;
            }
            let (methods, email) = match answer {
                Ok(answer) => (answer.methods, answer.email),
                Err(err) => {
                    log::warn!("[ui] step-up/methods failed: {err}");
                    (Vec::new(), String::new())
                }
            };
            let state = refused(false, &methods);
            if state.action == Action::Failed || !open(place, state.clone(), email, account, done.clone(), cx) {
                done(Outcome::Failed(failed_with(&state)), cx);
            } else {
                done(Outcome::Asked, cx);
            }
        });
    })
    .detach();
}

/// The reducer after a refusal, with what this client can prove.
fn refused(proved: bool, methods: &[Method]) -> State {
    let state = State { retried: proved, ..State::default() };
    step_up::reduce(&state, &Event::Refused { code: step_up::NOT_FRESH.to_string(), methods: step_up::provable(methods) })
}

fn failed_with(state: &State) -> String {
    state.error.clone().unwrap_or_else(|| step_up::NOT_FRESH_COPY.to_string())
}

/// `false` = there is no window to open it on.
fn open(place: Place, state: State, email: String, account: Option<String>, done: Done, cx: &mut App) -> bool {
    match place {
        Place::Page(go) => {
            let page = page(cx);
            page.update(cx, |view, cx| view.begin(state, email, account, done, cx));
            go(GoTo::StepUp, cx);
            true
        }
        Place::Window(handle) => {
            let Some(handle) = handle.or_else(|| crate::navigation::active_or_primary_window(cx)) else { return false };
            handle
                .update(cx, |_, window, cx| {
                    let spec = DialogSpec::new(step_up::TITLE, size(px(420.), px(270.)));
                    native_dialog::open_dialog_over(window, cx, spec, move |window, cx| {
                        let view = cx.new(|cx| StepUpView::new(window, cx));
                        view.update(cx, |view, cx| view.begin(state, email, account, done, cx));
                        let (busy, submit) = (view.clone(), view.clone());
                        DialogContent::new(view)
                            .can_close(move |cx| busy.read(cx).state.sheet != Sheet::Busy)
                            .on_enter(move |_, cx| submit.update(cx, |view, cx| view.submit(cx)))
                    });
                })
                .is_ok()
        }
    }
}

/// The page eDE's Settings window shows (one, used again by every ask).
struct StepUpPage(Entity<StepUpView>);

impl Global for StepUpPage {}

fn page(cx: &mut App) -> Entity<StepUpView> {
    if let Some(page) = cx.try_global::<StepUpPage>() {
        return page.0.clone();
    }
    let view = cx.new(StepUpView::build);
    cx.set_global(StepUpPage(view.clone()));
    view
}

/// #EDE-359: the page `settings:step-up`; `close` leaves it. `None` = nothing
/// asked for it yet.
#[cfg(target_os = "linux")]
pub(crate) fn headless(close: Rc<dyn Fn(&mut App)>, cx: &mut App) -> Option<Entity<StepUpView>> {
    let view = cx.try_global::<StepUpPage>()?.0.clone();
    view.update(cx, |view, _| view.close = Some(close));
    Some(view)
}

/// A state the pictures show (`settings_bench`).
#[cfg(test)]
pub(crate) struct StepUpShot {
    pub method: Method,
    pub methods: Vec<Method>,
    pub secret: &'static str,
    pub busy: bool,
    pub error: Option<&'static str>,
}

pub(crate) struct StepUpView {
    state: State,
    /// The account's own address (where the code goes).
    email: String,
    /// The account that asked ([`account_id`]).
    account: Option<String>,
    /// The shown field as typed.
    secret: String,
    done: Option<Done>,
    /// Counts the asks: a late answer to an earlier one is dropped.
    ask: u64,
    want_focus: Option<&'static str>,
    focus_tries: u8,
    binding: Entity<Binding<Value>>,
    /// `None` = a page of eDE's Settings window.
    view: Option<Entity<SurfaceView>>,
    window: Option<AnyWindowHandle>,
    close: Option<Rc<dyn Fn(&mut App)>>,
}

impl StepUpView {
    pub(crate) fn new(window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let mut this = Self::build(cx);
        this.window = Some(window.window_handle());
        this.view = Some(super::doc::mount_with(SURFACE_ID, Self::document(cx), &this.binding, Rc::new(super::doc::ide_plugin()), true, window, cx));
        this
    }

    fn build(cx: &mut gpui::Context<Self>) -> Self {
        let me = cx.weak_entity();
        let binding = cx.new(|_| {
            let mut binding = Binding::new("/pane", Value::Null, |state: &Value, _| state.clone());
            binding.set_toasts(Rc::new(IdeToasts));
            for name in ["edit", "submit", "cancel", "resend", CHOOSE_EMAIL, CHOOSE_PASSWORD] {
                let me = me.clone();
                binding.on_action(name, move |_, event, cx| {
                    let value = event.payload.as_ref().and_then(|p| p.get("value")).and_then(Value::as_str).unwrap_or_default().to_string();
                    let me = me.clone();
                    cx.defer(move |cx| {
                        let _ = me.update(cx, |view, cx| view.action(name, value, cx));
                    });
                    None
                });
            }
            binding
        });
        Self { state: State::default(), email: String::new(), account: None, secret: String::new(), done: None, ask: 0, want_focus: None, focus_tries: 0, binding, view: None, window: None, close: None }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn binding(&self) -> &Entity<Binding<Value>> {
        &self.binding
    }

    /// The document.
    pub(crate) fn document(cx: &App) -> Value {
        document(&Ink::of(cx), &Chrome::of(cx))
    }

    /// The projection, written (its window's render and eDE's page run it).
    pub(crate) fn sync(&mut self, cx: &mut gpui::Context<Self>) {
        let projection = self.project();
        self.binding.update(cx, |binding, cx| binding.update_state(|state| *state = projection, cx));
    }

    /// The sheet for `state` (just refused, open on its first method).
    fn begin(&mut self, state: State, email: String, account: Option<String>, done: Done, cx: &mut gpui::Context<Self>) {
        self.ask += 1;
        (self.state, self.email, self.account, self.done) = (state, email, account, Some(done));
        self.method_shown(cx);
    }

    /// A method came up: its field is empty and focused, `email` mails a code.
    fn method_shown(&mut self, cx: &mut gpui::Context<Self>) {
        self.secret.clear();
        let field = match self.state.method {
            Some(Method::Email) => Some("code.field"),
            Some(Method::Password) => Some("password.field"),
            _ => None,
        };
        (self.want_focus, self.focus_tries) = (field, FOCUS_TRIES);
        if self.state.method == Some(Method::Email) {
            self.send_code(cx);
        }
        cx.notify();
    }

    fn on(&mut self, event: Event) {
        self.state = step_up::reduce(&self.state, &event);
    }

    fn rejected(&mut self, refusal: api::login::StepUpRefusal) {
        self.on(Event::Rejected { code: refusal.code, message: refusal.message });
    }

    fn action(&mut self, name: &str, value: String, cx: &mut gpui::Context<Self>) {
        match name {
            "edit" => self.secret = value,
            "submit" => self.submit(cx),
            "cancel" => self.cancel(cx),
            "resend" if self.state.sheet == Sheet::Open => self.send_code(cx),
            CHOOSE_EMAIL => self.choose(Method::Email, cx),
            CHOOSE_PASSWORD => self.choose(Method::Password, cx),
            _ => {}
        }
        cx.notify();
    }

    fn choose(&mut self, method: Method, cx: &mut gpui::Context<Self>) {
        let before = self.state.method;
        self.on(Event::Choose { method });
        if self.state.method != before {
            self.method_shown(cx);
        }
    }

    fn cancel(&mut self, cx: &mut gpui::Context<Self>) {
        if self.state.sheet == Sheet::Busy {
            return;
        }
        self.drop_ask(cx);
    }

    /// The sheet closes and the action behind it never runs.
    fn drop_ask(&mut self, cx: &mut gpui::Context<Self>) {
        self.on(Event::Cancel);
        self.on(Event::Done);
        self.done = None;
        self.leave(|_| {}, cx);
    }

    /// Whether the account that asked is still the active one; when it is
    /// not, the sheet closes.
    fn same_account(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        let same = account_id(cx) == self.account;
        if !same {
            self.drop_ask(cx);
        }
        same
    }

    /// The sheet closes, then `then` runs.
    fn leave(&mut self, then: impl FnOnce(&mut App) + 'static, cx: &mut gpui::Context<Self>) {
        self.secret.clear();
        if let Some(close) = self.close.clone() {
            close(cx);
            #[cfg(target_os = "linux")]
            crate::ede_docs::left(PAGE_KEY, cx);
            cx.defer(then);
        } else if let Some(handle) = self.window {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| native_dialog::close_then(window, cx, |_, cx| then(cx)));
            });
        }
    }

    /// Mail a code to the account's address; a failure reads under the field.
    fn send_code(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.same_account(cx) {
            return;
        }
        let Some((instance_url, token, client)) = credentials(cx) else { return };
        let ask = self.ask;
        cx.spawn(async move |this, cx| {
            let sent = cx.background_executor().spawn(async move { client.step_up_send_code(&instance_url, &token) }).await;
            let _ = this.update(cx, |this, cx| {
                // Only while the sheet still waits on that code.
                if let Err(refusal) = sent {
                    if this.ask == ask && this.state.sheet == Sheet::Open && this.state.method == Some(Method::Email) {
                        this.on(Event::Submit);
                        this.rejected(refusal);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Enter / the primary button: prove it with the shown field.
    fn submit(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(method) = self.state.method.filter(|_| self.state.sheet == Sheet::Open) else { return };
        if self.secret.trim().is_empty() || !self.same_account(cx) {
            return;
        }
        let creds = credentials(cx);
        let (secret, ask) = (self.secret.clone(), self.ask);
        self.on(Event::Submit);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let proof = cx
                .background_executor()
                .spawn(async move {
                    let unproven = |code: &str| api::login::StepUpRefusal { code: code.to_string(), message: None };
                    let (instance_url, token, client) = creds.ok_or_else(|| unproven("INTERNAL"))?;
                    match method {
                        Method::Email => client.step_up_code(&instance_url, &token, secret.trim()),
                        Method::Password => client.step_up_password(&instance_url, &token, &secret),
                        Method::Passkey => Err(unproven("PASSKEY_FAILED")),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.ask != ask || !this.same_account(cx) {
                    return;
                }
                match proof {
                    Ok(()) => {
                        this.on(Event::Proved);
                        if let Some(done) = this.done.take() {
                            this.leave(move |cx| done(Outcome::Proved, cx), cx);
                        }
                    }
                    Err(refusal) => this.rejected(refusal),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The state as the document binds it.
    fn project(&self) -> Value {
        let method = self.state.method.unwrap_or(Method::Email);
        let busy = self.state.sheet == Sheet::Busy;
        let (email, password) = (method == Method::Email, method == Method::Password);
        let offered = |other: Method| other != method && self.state.methods.contains(&other);
        json!({
            "page": self.view.is_none(),
            "description": method.description(&self.email),
            "email": email,
            "password": password,
            "chooseEmail": offered(Method::Email),
            "choosePassword": offered(Method::Password),
            "fields": {"code": if email { self.secret.as_str() } else { "" }, "password": if password { self.secret.as_str() } else { "" }},
            "hasError": self.state.error.is_some(),
            "error": self.state.error.clone().unwrap_or_default(),
            "primary": step_up::CONFIRM,
            "on": !busy,
            "off": false,
            "busy": busy,
        })
    }

    #[cfg(test)]
    pub(crate) fn show(&mut self, shot: StepUpShot, cx: &mut gpui::Context<Self>) {
        self.email = "dana@example.com".into();
        self.secret = shot.secret.into();
        self.state = State {
            sheet: if shot.busy { Sheet::Busy } else { Sheet::Open },
            method: Some(shot.method),
            methods: shot.methods,
            error: shot.error.map(str::to_string),
            action: Action::Waiting,
            retried: false,
        };
        cx.notify();
    }
}

/// #EDE-359: the surface id the document runs under.
pub(crate) const SURFACE_ID: &str = "step-up";

/// Its page's key on the bus.
#[cfg(target_os = "linux")]
const PAGE_KEY: &str = "settings:step-up";

const CHOOSE_EMAIL: &str = "chooseEmail";
const CHOOSE_PASSWORD: &str = "choosePassword";

impl Render for StepUpView {
    fn render(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "StepUpView").entered();
        self.sync(cx);
        if let Some((id, view)) = self.want_focus.filter(|_| self.focus_tries > 0).zip(self.view.clone()) {
            self.focus_tries -= 1;
            cx.defer_in(window, move |this, window, cx| {
                // Once the field holds its bound text (see the email change's).
                let ready = view.read(cx).field_text(id, cx).as_ref() == Some(&this.secret);
                if ready && view.update(cx, |view, cx| view.focus_field(id, window, cx)) {
                    this.want_focus = None;
                } else if this.focus_tries > 0 {
                    cx.notify();
                }
            });
        }
        div().w_full().min_w_0().children(self.view.clone())
    }
}

/// The sheet's tree: the method's line, its field, the inline error, the
/// other methods as links, then Cancel and Continue. A page of eDE's has no
/// dialog header, so it says the title itself.
fn document(ink: &Ink, chrome: &Chrome) -> Value {
    let mut title = ink.text("title", json!(step_up::TITLE), SM, &ink.foreground);
    title["style"]["fontWeight"] = json!(600);
    title["visible"] = path("/pane/page");
    let description = ink.text("description", path("/pane/description"), SM, &ink.muted);
    let mut password = field(ink, "password", Method::Password.field().unwrap_or_default(), "", path("/pane/password"));
    password["children"][1]["props"]["type"] = json!("password");
    let code = field(ink, "code", Method::Email.field().unwrap_or_default(), "", path("/pane/email"));
    let link = |id: &str, label: &str, event: &str, visible: &str| {
        let mut link = text_link(ink, id, label, event);
        link["visible"] = path(visible);
        link
    };
    let links = json!({"id": "links", "component": "Box", "style": {"display": "flex", "flexDirection": "row", "flexWrap": "wrap", "gap": ink.r(1.)}, "children": [
        link("resend", step_up::RESEND, "resend", "/pane/email"),
        link("choose_email", Method::Email.switch(), CHOOSE_EMAIL, "/pane/chooseEmail"),
        link("choose_password", Method::Password.switch(), CHOOSE_PASSWORD, "/pane/choosePassword"),
    ]});
    let body = json!({"id": "body", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(0.75), "width": "100%"},
        "children": [title, description, code, password, error_line(chrome), links]});
    json!({"id": "root", "component": "Box", "style": {"display": "flex", "flexDirection": "column", "gap": ink.r(1.), "width": "100%", "minWidth": 0}, "children": [body, footer(ink, chrome)]})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn the_document_raises_no_unexpected_issue() {
        let (ink, chrome) = super::super::change_email_dialog::tests::ink_and_chrome();
        let tree = document(&ink, &chrome);
        let bound = super::super::doc::bound_values(&tree);
        let mut surface = eui_core::surface::Surface::new("step-up", Default::default());
        let outcome = surface.set_nested(serde_json::from_value(tree).expect("parses"));
        let issues = super::super::doc::unexpected_issues(&bound, &outcome.issues);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn a_refusal_opens_on_what_the_desktop_can_prove() {
        let state = refused(false, &[Method::Passkey, Method::Email, Method::Password]);
        assert_eq!((state.sheet, state.method), (Sheet::Open, Some(Method::Email)));
        assert_eq!(state.methods, [Method::Email, Method::Password]);
        // Nothing to prove with here, or refused again after a proof.
        for state in [refused(false, &[Method::Passkey]), refused(true, &[Method::Email])] {
            assert_eq!((state.sheet, state.action), (Sheet::Closed, Action::Failed));
            assert_eq!(failed_with(&state), step_up::NOT_FRESH_COPY);
        }
    }

    /// The sheet on the password, over a view without a window.
    fn sheet(cx: &mut gpui::TestAppContext) -> (Entity<StepUpView>, Rc<RefCell<Vec<Outcome>>>, Rc<RefCell<usize>>) {
        let (outcomes, closed) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(0)));
        let view = cx.update(|cx| cx.new(StepUpView::build));
        view.update(cx, |view, cx| {
            let closed = closed.clone();
            view.close = Some(Rc::new(move |_| *closed.borrow_mut() += 1));
            let outcomes = outcomes.clone();
            let state = refused(false, &[Method::Password, Method::Email]);
            view.begin(state, "dana@example.com".into(), None, Rc::new(move |outcome, _| outcomes.borrow_mut().push(outcome)), cx);
        });
        (view, outcomes, closed)
    }

    #[gpui::test]
    fn switching_the_method_empties_the_field_and_cancel_is_quiet(cx: &mut gpui::TestAppContext) {
        let (view, outcomes, closed) = sheet(cx);
        view.update(cx, |view, cx| {
            view.action("edit", "hunter2".into(), cx);
            let shown = view.project();
            assert_eq!((&shown["password"], &shown["fields"]["password"], &shown["chooseEmail"]), (&json!(true), &json!("hunter2"), &json!(true)));
            assert_eq!(shown["description"], "Enter your password to continue.");
            view.action(CHOOSE_EMAIL, String::new(), cx);
            let shown = view.project();
            assert_eq!((&shown["email"], &shown["fields"]["code"], &shown["choosePassword"]), (&json!(true), &json!(""), &json!(true)));
            assert_eq!(shown["description"], "Enter the code we sent to dana@example.com.");
            // A code may have more than six characters.
            view.action("edit", "12345678".into(), cx);
            assert_eq!(view.project()["fields"]["code"], "12345678");
            view.action("cancel", String::new(), cx);
        });
        cx.run_until_parked();
        assert_eq!(*closed.borrow(), 1);
        assert!(outcomes.borrow().is_empty());
    }

    /// The account that asked is not the active one any more: the sheet
    /// closes, no proof is sent and the action never runs.
    #[gpui::test]
    fn another_account_ends_the_ask(cx: &mut gpui::TestAppContext) {
        let (view, outcomes, closed) = sheet(cx);
        view.update(cx, |view, cx| {
            view.account = Some("acc-1".into());
            view.action("edit", "hunter2".into(), cx);
            view.action("submit", String::new(), cx);
            assert_eq!(view.state.sheet, Sheet::Closed);
            assert!(view.done.is_none());
        });
        cx.run_until_parked();
        assert_eq!(*closed.borrow(), 1);
        assert!(outcomes.borrow().is_empty());
    }

    #[gpui::test]
    fn a_refused_proof_reads_under_the_field_and_keeps_it(cx: &mut gpui::TestAppContext) {
        let (view, outcomes, closed) = sheet(cx);
        view.update(cx, |view, cx| {
            // An empty field proves nothing.
            view.action("submit", String::new(), cx);
            assert_eq!(view.state.sheet, Sheet::Open);
            view.action("edit", "hunter2".into(), cx);
            view.action("submit", String::new(), cx);
            assert_eq!(view.project()["busy"], true);
        });
        // Signed out here: the proof cannot be sent.
        cx.run_until_parked();
        view.update(cx, |view, _| {
            let shown = view.project();
            assert_eq!((&shown["busy"], &shown["error"]), (&json!(false), &json!("Couldn't confirm it's you. Try again.")));
            assert_eq!(shown["fields"]["password"], "hunter2");
            view.on(Event::Submit);
            view.rejected(api::login::StepUpRefusal { code: step_up::TOO_MANY_TRIES.into(), message: Some("Wait 9 minutes.".into()) });
            assert_eq!(view.project()["error"], "Wait 9 minutes.");
        });
        assert_eq!(*closed.borrow(), 0);
        assert!(outcomes.borrow().is_empty());
    }
}
