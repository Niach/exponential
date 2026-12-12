//! #VAPP-318: a LOCAL app's screen (`Screen::AppRun { app: "local:<id>" }`,
//! [`crate::local_apps`]). While the package waits for consent it shows the
//! consent sheet generated from its ports (a bottom Drawer: one Switch per
//! port, Allow); once installed, the package's main template painted by
//! genUI. Every `Event(name, context)` runs action `name` with the context
//! as its args (origin `gesture`); a `File` param the context lacks is
//! asked for with the open panel. A rollback or refusal is an error toast
//! with the package's message; `ui.toast` effects show as toasts.

use std::rc::Rc;

use eengine_core::run::Origin;
use eui_gpui::host::{ActionEvent, HostPlugin};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{div, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString, Styled as _, WeakEntity, Window};
use serde_json::{Map, Value};

use crate::local_apps::{package_id, LocalApps, Ran};
use crate::toast::{self, Toast};

/// Installs a package (`Install from file…`): pick, check, hold for consent, open.
pub(crate) fn install_from_file(window: &mut Window, cx: &mut App) {
    let Some(apps) = LocalApps::global(cx) else { return };
    let paths = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Install".into()) });
    let window_handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(paths))) = paths.await else { return };
        let Some(path) = paths.into_iter().next() else { return };
        let checked = cx
            .background_executor()
            .spawn(async move {
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let rt = apps.0.lock().unwrap();
                let candidate = rt.check(&text)?;
                drop(rt);
                Ok::<_, String>((apps, candidate))
            })
            .await;
        let _ = window_handle.update(cx, |_, window, cx| match checked {
            Ok((apps, candidate)) => {
                let id = candidate.id.clone();
                apps.0.lock().unwrap().hold(candidate);
                crate::navigation::navigate(window, cx, crate::navigation::Screen::AppRun { app: crate::local_apps::screen_id(&id) });
            }
            Err(error) => toast::show(Toast::error("Couldn't install the app").description(error), window, cx),
        });
    })
    .detach();
}

struct ActionHost {
    on_action: Rc<dyn Fn(ActionEvent, &mut App)>,
}

impl HostPlugin for ActionHost {
    fn icon(&self, name: &str) -> Option<SharedString> {
        crate::exponential_ui_host::icon_path(name)
    }

    fn on_action(&self, event: &ActionEvent, cx: &mut App) {
        let (on_action, event) = (self.on_action.clone(), event.clone());
        cx.defer(move |cx| on_action(event, cx));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shown {
    Nothing,
    Consent,
    App,
}

pub(crate) struct LocalAppView {
    id: String,
    view: Entity<SurfaceView>,
    shown: Shown,
    /// The data last handed to the surface (`ui.setSurface` writes since).
    data: Value,
    busy: bool,
    /// The capture script ran (once per view).
    scripted: bool,
    /// #VAPP-325: the webhook ports the sheet shows (a change repaints).
    hooks: Vec<crate::local_apps::HookView>,
    /// Repaint with the sheet open (after a save).
    keep_open: bool,
}

impl LocalAppView {
    pub(crate) fn new(app: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let weak: WeakEntity<Self> = cx.entity().downgrade();
        let on_action: Rc<dyn Fn(ActionEvent, &mut App)> = Rc::new(move |event, cx| {
            let _ = weak.update(cx, |this, cx| this.on_action(event, cx));
        });
        let options = SurfaceViewOptions {
            surface_id: format!("local-app-{}", cx.entity_id()),
            theme: eui_core::themes::builtin_theme(crate::exponential_ui_host::THEME_ID),
            mode: eui_core::theme::Mode::Dark,
            host: Rc::new(ActionHost { on_action }),
            width: None,
            settings: Some(eui_core::surface::SurfaceSettings {
                mode: eui_core::theme::ModeSetting::Dark,
                reduced_motion: theme::motion::reduce_motion(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let view = cx.new(|cx| SurfaceView::new(options, window, cx));
        let mut this = Self { id: package_id(app).unwrap_or_default().to_string(), view, shown: Shown::Nothing, data: Value::Null, busy: false, scripted: false, hooks: Vec::new(), keep_open: std::env::var("EXP_DEV_LOCAL_APP_HOOKS").is_ok_and(|v| v == "open") };
        this.refresh(true, cx);
        // Schedules and the outbox: the runtime's beat while the screen is open.
        cx.spawn(async move |this: WeakEntity<Self>, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
            let Some(apps) = this.update(cx, |_, cx| LocalApps::global(cx)).ok().flatten() else { return };
            cx.background_executor().spawn(async move { apps.0.lock().unwrap().tick() }).await;
            if this.update(cx, |this, cx| this.refresh(false, cx)).is_err() {
                return;
            }
        })
        .detach();
        this
    }

    pub(crate) fn shows(&self, app: &str) -> bool {
        package_id(app) == Some(self.id.as_str())
    }

    /// Repaint from the runtime: the consent sheet while pending, else the
    /// app (`open` = the screen just opened: `event("screen.open")`).
    fn refresh(&mut self, open: bool, cx: &mut Context<Self>) {
        let Some(apps) = LocalApps::global(cx) else { return };
        let public = crate::local_app_hooks::public_base(cx);
        let mut rt = apps.0.lock().unwrap();
        if let Some((components, data)) = rt.consent(&self.id) {
            if self.shown != Shown::Consent {
                self.paint(components, data, cx);
                self.shown = Shown::Consent;
            }
            return;
        }
        if open && rt.is_installed(&self.id) {
            rt.open(&self.id);
        }
        let mut failures = Vec::new();
        if !self.scripted && rt.is_installed(&self.id) {
            self.scripted = true;
            if let Some(steps) = crate::local_apps::dev_script() {
                failures = rt.run_script(&self.id, &steps);
            }
        }
        let Some((mut components, mut data)) = rt.screen(&self.id) else { return };
        let hooks = rt.hooks_view(&self.id, public.as_ref().map(|(i, d)| (i.as_str(), d.as_str())));
        let toasts = rt.take_toasts();
        drop(rt);
        // The sheet's state is the host's: keep it out of the package's diff.
        let sheet_open = self.keep_open || self.view.read(cx).surface().get_data(&format!("/{}/open", crate::local_app_hooks::DATA_KEY)).and_then(Value::as_bool).unwrap_or(false);
        self.keep_open = false;
        crate::local_app_hooks::augment(&mut components, &mut data, &hooks, sheet_open);
        if hooks != self.hooks {
            self.hooks = hooks;
            if self.shown == Shown::App {
                self.shown = Shown::Nothing;
            }
        }
        if self.shown != Shown::App {
            self.paint(components, data, cx);
            self.shown = Shown::App;
        } else if data != self.data {
            if let Value::Object(top) = &data {
                self.view.update(cx, |view, cx| {
                    for (k, v) in top {
                        if k != crate::local_app_hooks::DATA_KEY && self.data.get(k) != Some(v) {
                            let _ = view.assign_data(&format!("/{k}"), Some(v.clone()), cx);
                        }
                    }
                });
            }
            self.data = data;
        }
        for failed in failures {
            if let Ran::Failed { code, message } = failed {
                toast::show_in_active_window(failure_toast(&code, message.as_deref()), cx);
            }
        }
        for (_, message, tone) in toasts {
            let t = match tone.as_str() {
                "success" => Toast::success(message),
                "warning" => Toast::warning(message),
                "danger" | "error" => Toast::error(message),
                _ => Toast::info(message),
            };
            toast::show_in_active_window(t, cx);
        }
        cx.notify();
    }

    fn paint(&mut self, components: Vec<Value>, data: Value, cx: &mut Context<Self>) {
        let flat: Vec<eui_core::FlatComponent> = components.into_iter().filter_map(|c| serde_json::from_value(c).ok()).collect();
        self.view.update(cx, |view, cx| {
            let outcome = view.set_components(flat, cx);
            if !outcome.issues.is_empty() {
                log::debug!("[local-app] component issues: {:?}", outcome.issues);
            }
            let _ = view.set_data("/", Some(data.clone()), cx);
        });
        self.data = data;
    }

    fn on_action(&mut self, event: ActionEvent, cx: &mut Context<Self>) {
        if event.name == "ports.consent" {
            return self.on_consent(&event.context, cx);
        }
        if event.name == crate::local_app_hooks::COPY {
            let text = event.context["text"].as_str().unwrap_or_default().to_string();
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            toast::show_in_active_window(Toast::success(domain::apps::APPS.copy.webhooks.copied.clone()), cx);
            return;
        }
        if event.name == crate::local_app_hooks::SAVE {
            let Some(apps) = LocalApps::global(cx) else { return };
            let (name, secret) = (event.context["name"].as_str().unwrap_or_default(), event.context["secret"].as_str().unwrap_or_default());
            let saved = apps.0.lock().unwrap().set_hook_secret(&self.id, name, secret);
            match saved {
                Ok(()) => {
                    // Repaint (Ready / No secret) with the sheet still open, the input cleared.
                    self.keep_open = true;
                    self.hooks.clear();
                    self.refresh(false, cx);
                }
                Err(e) => toast::show_in_active_window(Toast::error("Couldn't save the secret").description(e), cx),
            }
            return;
        }
        if self.busy {
            return;
        }
        let Some(apps) = LocalApps::global(cx) else { return };
        let args: Map<String, Value> = event.context.as_object().cloned().unwrap_or_default();
        let missing = apps.0.lock().unwrap().missing_files(&self.id, &event.name, &args);
        match missing.as_slice() {
            [] => self.run(event.name, args, cx),
            [param] => {
                let paths = crate::file_picker::prompt_for_paths(cx, gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
                let (param, action, id) = (param.clone(), event.name, self.id.clone());
                cx.spawn(async move |this: WeakEntity<Self>, cx| {
                    let Ok(Ok(Some(paths))) = paths.await else { return };
                    let Some(path) = paths.into_iter().next() else { return };
                    let _ = this.update(cx, |this, cx| {
                        let file = apps.0.lock().unwrap().file(&id, &path);
                        match file {
                            Ok(file) => {
                                let mut args = args;
                                args.insert(param, file);
                                this.run(action, args, cx);
                            }
                            Err(e) => toast::show_in_active_window(Toast::error("Couldn't read the file").description(e), cx),
                        }
                    });
                })
                .detach();
            }
            _ => {}
        }
    }

    fn on_consent(&mut self, context: &Value, cx: &mut Context<Self>) {
        let Some(apps) = LocalApps::global(cx) else { return };
        if context.get("dismissed").and_then(Value::as_bool) == Some(true) {
            apps.0.lock().unwrap().drop_pending(&self.id);
            crate::navigation::on_active_window(cx, |window, cx| crate::navigation::navigate(window, cx, crate::navigation::Screen::Home));
            return;
        }
        let answers = context.get("grants").cloned().unwrap_or(Value::Null);
        let installed = apps.0.lock().unwrap().install(&self.id, &answers);
        match installed {
            Ok(()) => {
                self.shown = Shown::Nothing;
                self.refresh(true, cx);
            }
            Err(e) => toast::show_in_active_window(Toast::error("Couldn't install the app").description(e), cx),
        }
    }

    fn run(&mut self, action: String, args: Map<String, Value>, cx: &mut Context<Self>) {
        let Some(apps) = LocalApps::global(cx) else { return };
        self.busy = true;
        let id = self.id.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx| {
            let ran = cx.background_executor().spawn(async move { apps.0.lock().unwrap().run(&id, &action, args, Origin::Gesture) }).await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if let Ran::Failed { code, message } = ran {
                    toast::show_in_active_window(failure_toast(&code, message.as_deref()), cx);
                }
                this.refresh(false, cx);
            });
        })
        .detach();
    }
}

/// A rollback's toast: the package's own message (a `require … else`), else the code.
fn failure_toast(code: &str, message: Option<&str>) -> Toast {
    let title = match code {
        "requires" => "Not possible right now",
        "disabled" => "Not allowed: its port was not granted",
        _ => "Nothing was changed",
    };
    Toast::error(title).description(message.map_or_else(|| code.to_string(), str::to_string))
}

impl Render for LocalAppView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "LocalAppView").entered();
        div().size_full().child(self.view.clone())
    }
}

/// The tab title of a `local:` app.
pub(crate) fn title(app: &str, cx: &App) -> Option<SharedString> {
    let id = package_id(app)?;
    let apps = LocalApps::global(cx)?;
    let name = apps.0.lock().unwrap().name(id);
    name.map(SharedString::from)
}
