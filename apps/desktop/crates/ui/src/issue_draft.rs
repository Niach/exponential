//! EXP-760 — the SHARED half of "compose a new issue": the property state
//! behind the chip row (web `issue-editor/chips.tsx`) and the post-create
//! pipeline every composer runs.
//!
//! Two surfaces use it: the New issue PAGE ([`crate::issue_draft_screen`],
//! EXP-1170 — it replaced the create dialog) and the inline sub-issue
//! composer ([`crate::issue_composer`]). Everything that is genuinely shared
//! lives here — the chips, the wire input the picks build, and the create →
//! image-resolution → file-upload → row-visible sequence.
//!
//! What deliberately stays with each surface: layout, the title input, the
//! description editor and what happens AFTER the row exists (the page
//! replace-navigates to the issue; the composer clears itself and stays
//! open).

use std::rc::Rc;
use std::sync::Arc;

use chrono::NaiveDate;
use gpui::{
    div, px, AnyElement, App, AppContext as _, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled, Subscription, Window,
};
use gpui_component::{
    calendar::{CalendarEvent, CalendarState, Date},
    ActiveTheme as _, Icon, Sizable as _,
};

use domain::rows::{Label, User};
use domain::{IssuePriority, IssueStatus};

use crate::icons::{option_icon, registry, ExpIcon};
use crate::markdown::image_paste::{self, StagedImage};
use crate::pickers::chip_button;
use crate::queries;

/// The properties a new issue is composed with. An entity because every chip
/// is a popover whose pick lands asynchronously — the same shape the dialog
/// always had, lifted out of it.
pub(crate) struct IssueDraft {
    pub(crate) team_id: String,
    /// EXP-314: the picked status as a wire-ready pick (a synced row id, or
    /// the enum anchor of a constructed `builtin:<key>` fallback).
    pub(crate) status: crate::pickers::StatusPick,
    pub(crate) priority: IssuePriority,
    /// EXP-50: `Some(member)` when the team has exactly one human member at
    /// open time — the assignee chip hides and `assignee_id` defaults (and
    /// resets) to that member so the created issue is optimistically correct.
    pub(crate) solo_member_id: Option<String>,
    /// #EXP-1383: the team has agents at open time — someone to assign to,
    /// so a solo team keeps the assignee chip.
    has_agents: bool,
    pub(crate) assignee_id: Option<String>,
    /// #EXP-1383: an agent assignee (exclusive with `assignee_id`).
    pub(crate) assignee_agent_id: Option<String>,
    pub(crate) selected_label_ids: Vec<String>,
    // EXP-1021: the label picker used to make the draft hold its query
    // field and its keyboard cursor. The shared picker primitive owns both
    // now — the draft holds only the SET, which is what it writes.
    pub(crate) due_date: Option<NaiveDate>,
    due_calendar: Entity<CalendarState>,
    _subscriptions: Vec<Subscription>,
}

impl IssueDraft {
    pub(crate) fn new(team_id: String, window: &mut Window, cx: &mut gpui::Context<Self>) -> Self {
        let due_calendar = cx.new(|cx| CalendarState::new(window, cx));
        let mut subscriptions = Vec::new();
        // Due-date picks mirror into our state (web `onDueDateSelect`).
        subscriptions.push(
            cx.subscribe(&due_calendar, |this, _, event: &CalendarEvent, cx| {
                let CalendarEvent::Selected(Date::Single(date)) = event else {
                    return;
                };
                this.due_date = *date;
                cx.notify();
            }),
        );

        let solo_member_id = solo_member(&team_id, cx);

        let has_agents = !queries::team_agents(cx, &team_id).is_empty();

        Self {
            status: default_status(&team_id, cx),
            priority: IssuePriority::None,
            assignee_id: solo_member_id.clone(),
            assignee_agent_id: None,
            has_agents,
            solo_member_id,
            selected_label_ids: Vec::new(),
            due_date: None,
            due_calendar,
            team_id,
            _subscriptions: subscriptions,
        }
    }

    /// EXP-878: adopt a saved DRAFT's picks (the New issue page reopened from
    /// the Drafts page). Everything the chip row shows comes from the row, so
    /// the reopened page is the one that was left — including an empty
    /// assignee on a solo team, which is a deliberate unassign the defaults
    /// must not undo.
    pub(crate) fn apply_seed(
        &mut self,
        seed: &crate::drafts::DraftSeed,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.status = seed.status.clone();
        self.priority = seed.priority;
        self.assignee_id = seed.assignee_id.clone();
        self.assignee_agent_id = seed.assignee_agent_id.clone();
        self.selected_label_ids = seed.label_ids.clone();
        self.due_date = seed.due_date;
        // Keep the popover's calendar on the stored day, not on today.
        self.due_calendar.update(cx, |calendar, cx| {
            calendar.set_date(Date::Single(seed.due_date), window, cx);
        });
        cx.notify();
    }

    /// #EXP-2125 (issue-draft.json `picks`): a board of another team was
    /// picked: what belongs to a team goes (status, labels, assignee), the
    /// priority and the due date stay.
    pub(crate) fn move_team(&mut self, team_id: String, cx: &mut gpui::Context<Self>) {
        self.status = default_status(&team_id, cx);
        self.solo_member_id = solo_member(&team_id, cx);
        self.has_agents = !queries::team_agents(cx, &team_id).is_empty();
        self.assignee_id = self.solo_member_id.clone();
        self.assignee_agent_id = None;
        self.selected_label_ids.clear();
        self.team_id = team_id;
        cx.notify();
    }

    /// Back to the open-time defaults, KEEPING the team. The sub-issue
    /// composer stays open after a create, so the next child starts clean.
    pub(crate) fn reset(&mut self, cx: &mut gpui::Context<Self>) {
        self.status = default_status(&self.team_id, cx);
        self.priority = IssuePriority::None;
        self.assignee_id = self.solo_member_id.clone();
        self.assignee_agent_id = None;
        self.selected_label_ids.clear();
        self.due_date = None;
        cx.notify();
    }

    /// Write the picks onto an `issues.create` input (web
    /// `create-issue-dialog.tsx` `handleSubmit`). The board, title,
    /// description and `parent_id` stay the caller's.
    pub(crate) fn apply_to_create(&self, input: &mut api::issues::IssuesCreateInput) {
        self.status.apply_to_create(input);
        input.priority = Some(self.priority);
        // #EXP-1383: an agent assignee wins and clears the person.
        let assignee = api::issues::Assignee::of(self.assignee_id.as_deref(), self.assignee_agent_id.as_deref());
        input.assignee_id = assignee.user_id().map(str::to_string);
        input.assignee_agent_id = assignee.agent_id().map(str::to_string);
        input.due_date = self
            .due_date
            .map(|date| date.format("%Y-%m-%d").to_string());
        if !self.selected_label_ids.is_empty() {
            input.label_ids = Some(self.selected_label_ids.clone());
        }
    }

    /// The chip row (web `IssueEditorChips`): status · priority · assignee ·
    /// labels · due date. `prefix` namespaces the element ids, so two
    /// composers can be on screen at once.
    ///
    /// EXP-50: the assignee chip is dropped on a solo team.
    pub(crate) fn chips(
        &self,
        prefix: &'static str,
        cx: &mut gpui::Context<Self>,
    ) -> Vec<AnyElement> {
        let mut chips = vec![
            self.status_chip(prefix, cx).into_any_element(),
            self.priority_chip(prefix, cx).into_any_element(),
        ];
        // #EXP-1383: a solo team with agents keeps the chip.
        if self.solo_member_id.is_none() || self.has_agents || self.assignee_agent_id.is_some() {
            chips.push(self.assignee_chip(prefix, cx).into_any_element());
        }
        chips.push(self.labels_chip(prefix, cx).into_any_element());
        chips.push(self.due_chip(prefix, cx).into_any_element());
        chips
    }

    /// #EXP-2696 (new-composer.json `bottomRow.issue`): status · priority ·
    /// assignee · labels as THE genUI Select with the `subtle` trigger,
    /// like every other bottom-row value (the team > board pick leads them,
    /// the host's; the due date is not the New composer's). `prefix`
    /// namespaces the kept Selects.
    pub(crate) fn property_selects(&self, prefix: &str, disabled: bool, cx: &mut gpui::Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        // Status: the team's own rows (no duplicate row on a new issue).
        let statuses = crate::queries::team_status_options(cx, &self.team_id);
        let current = self.status.clone();
        let resolved = statuses
            .iter()
            .find(|status| status.row_id.is_some() && status.row_id == current.status_id || (current.status_id.is_none() && status.anchor() == current.anchor))
            .cloned()
            .unwrap_or_else(|| domain::statuses::constructed_default(current.anchor));
        let offered: Vec<domain::statuses::ResolvedStatus> =
            crate::pickers::status_menu_options(&statuses, crate::pickers::StatusMenuScope::Assignable).into_iter().cloned().collect();
        let mut props = domain::issue_property_select::status_select_props(&crate::property_select::status_rows(&offered), Some(&resolved.group_key), false, None);
        let view = cx.entity().downgrade();
        let picks = offered.clone();
        out.push(subtle_select(prefix, "status", props.take(), disabled, Rc::new(move |value, _window, cx| {
            let Some(status) = picks.iter().find(|status| status.group_key == value) else { return };
            let pick = crate::pickers::StatusPick::from_resolved(status);
            let _ = view.update(cx, |this, cx| {
                this.status = pick;
                cx.notify();
            });
        })));
        // Priority.
        let props = domain::issue_property_select::priority_select_props(self.priority.as_wire(), None);
        let view = cx.entity().downgrade();
        out.push(subtle_select(prefix, "priority", props, disabled, Rc::new(move |value, _window, cx| {
            let priority = IssuePriority::from_wire(&value);
            if priority == IssuePriority::Unknown {
                return;
            }
            let _ = view.update(cx, |this, cx| {
                this.priority = priority;
                cx.notify();
            });
        })));
        // Assignee (#EXP-1383: a solo team with agents keeps it).
        if self.solo_member_id.is_none() || self.has_agents || self.assignee_agent_id.is_some() {
            let users = queries::team_users(cx, &self.team_id);
            let agents = queries::team_agents(cx, &self.team_id);
            let props = assignee_props(&users, &agents, self.assignee_id.as_deref(), self.assignee_agent_id.as_deref());
            let view = cx.entity().downgrade();
            out.push(subtle_select(prefix, "assignee", props, disabled, Rc::new(move |value, _window, cx| {
                let value = (value != UNASSIGNED_OPTION).then_some(value);
                let assignee = crate::picker::assignee_picker::assignee_from_value(value.as_deref());
                let _ = view.update(cx, |this, cx| {
                    this.assignee_id = assignee.user_id().map(str::to_string);
                    this.assignee_agent_id = assignee.agent_id().map(str::to_string);
                    cx.notify();
                });
            })));
        }
        // Labels (several).
        let labels = queries::team_labels(cx, &self.team_id);
        let props = labels_props(&labels, &self.selected_label_ids);
        let view = cx.entity().downgrade();
        let known: Vec<String> = labels.iter().map(|label| label.id.clone()).collect();
        out.push(subtle_select(prefix, "labels", props, disabled, Rc::new(move |raw, _window, cx| {
            let next: Vec<String> = raw.split(',').filter(|id| known.iter().any(|known| known == id)).map(str::to_string).collect();
            let _ = view.update(cx, |this, cx| {
                this.selected_label_ids = next;
                cx.notify();
            });
        })));
        out
    }

    fn status_chip(&self, prefix: &'static str, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        // EXP-314: the chip renders the picked TEAM status; the menu lists the
        // team's own vocabulary (constructed defaults before the shape syncs).
        let statuses = crate::queries::team_status_options(cx, &self.team_id);
        let current = self.status.clone();
        let resolved = statuses
            .iter()
            .find(|status| {
                status.row_id.is_some() && status.row_id == current.status_id
                    || (current.status_id.is_none() && status.anchor() == current.anchor)
            })
            .cloned()
            .unwrap_or_else(|| domain::statuses::constructed_default(current.anchor));
        let current_key = resolved.group_key.clone();
        let view = cx.entity().clone();
        let trigger = chip_button(SharedString::from(format!("{prefix}-status-chip")), cx)
            .accessibility_label(format!("Change status (current: {})", resolved.name))
            .icon(crate::icons::resolved_status_icon(&resolved, cx))
            .child(crate::pickers::chip_label(resolved.name.clone(), false, cx))
            .into_any_element();
        // A brand-new issue can't be a duplicate of anything yet — no
        // duplicate row here (web `creatableStatusOptions`).
        let offered: Vec<domain::statuses::ResolvedStatus> =
            crate::pickers::status_menu_options(&statuses, crate::pickers::StatusMenuScope::Assignable)
                .into_iter()
                .cloned()
                .collect();
        // #EXP-2628: THE genUI Select under the chip.
        crate::property_select::status_select(
            SharedString::from(format!("{prefix}-status-picker")),
            &offered,
            Some(&current_key),
            crate::select_host::Hosted::Trigger(trigger),
            false,
            Rc::new(move |pick, _window, cx| {
                view.update(cx, |this, cx| {
                    this.status = pick;
                    cx.notify();
                });
            }),
        )
    }

    fn priority_chip(
        &self,
        prefix: &'static str,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let config = domain::options::get_issue_priority_config(self.priority);
        let current = self.priority;
        let view = cx.entity().clone();
        let trigger = chip_button(SharedString::from(format!("{prefix}-priority-chip")), cx)
            .accessibility_label(format!("Change priority (current: {})", config.label))
            .icon(option_icon(config, cx))
            .child(crate::pickers::chip_label(config.label, false, cx))
            .into_any_element();
        crate::property_select::priority_select(
            SharedString::from(format!("{prefix}-priority-picker")),
            Some(current),
            crate::select_host::Hosted::Trigger(trigger),
            false,
            Rc::new(move |value, _window, cx| {
                view.update(cx, |this, cx| {
                    this.priority = value;
                    cx.notify();
                });
            }),
        )
    }

    /// Web `AssigneePicker`: "Assignee" or the selected member's name;
    /// options = team members + Unassign, then the team's agents
    /// (#EXP-1383: an agent pick reads as its mark + name).
    fn assignee_chip(
        &self,
        prefix: &'static str,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let users = queries::team_users(cx, &self.team_id);
        let agents = queries::team_agents(cx, &self.team_id);
        let selected_agent = self
            .assignee_agent_id
            .as_deref()
            .and_then(|id| agents.iter().find(|agent| agent.id == id))
            .cloned();
        let selected = self
            .assignee_id
            .as_deref()
            .and_then(|id| users.iter().find(|user| user.id == id));
        let label: SharedString = match (&selected_agent, selected) {
            (Some(agent), _) => SharedString::from(agent.name.clone()),
            (None, Some(user)) => SharedString::from(display_name(user)),
            (None, None) => "Assignee".into(),
        };
        let unset = selected_agent.is_none() && selected.is_none();
        let current = crate::picker::assignee_picker::assignee_value(
            self.assignee_id.as_deref(),
            self.assignee_agent_id.as_deref(),
        );
        let view = cx.entity().clone();

        let chip = chip_button(SharedString::from(format!("{prefix}-assignee-chip")), cx)
            .accessibility_label(label.clone());
        let chip = match &selected_agent {
            Some(agent) => chip.child(crate::user_avatar::agent_avatar(
                agent.icon.as_deref(),
                agent.color.as_deref(),
                gpui_component::Size::XSmall,
                cx,
            )),
            None => chip.icon(
                Icon::new(registry::UI_ASSIGNEE)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            ),
        };
        let trigger = chip
            .child(crate::pickers::chip_label(label, unset, cx))
            .into_any_element();
        crate::picker::deferred(move |window, cx| {
            crate::picker::assignee_picker::assignee_picker(
                &users,
                &agents,
                crate::picker::PickerMode::Single,
                // Unassigned is a real ROW with a real value, so an
                // unassigned draft PICKS it — an empty set would leave the
                // picker with nothing marked at all.
                vec![current.clone()],
                true,
                trigger,
                Rc::new(move |picked, _window, cx| {
                    let assignee = crate::picker::assignee_picker::assignee_from_value(
                        picked.first().map(String::as_str),
                    );
                    view.update(cx, |this, cx| {
                        this.assignee_id = assignee.user_id().map(str::to_string);
                        this.assignee_agent_id = assignee.agent_id().map(str::to_string);
                        cx.notify();
                    });
                }),
            )
            .id(SharedString::from(format!("{prefix}-assignee-picker")))
            .render(window, cx)
        })
    }

    /// Web `LabelPicker` trigger: "Label" or the joined selected names.
    /// EXP-288: the shared SEARCHABLE multi-toggle popover (the properties
    /// panel recipe) — toggles no longer close/reopen the picker per pick.
    fn labels_chip(&self, prefix: &'static str, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let labels = queries::team_labels(cx, &self.team_id);
        let selected: Vec<&Label> = labels
            .iter()
            .filter(|label| self.selected_label_ids.contains(&label.id))
            .collect();
        let unset = selected.is_empty();
        let label: SharedString = if unset {
            "Label".into()
        } else {
            selected
                .iter()
                .map(|label| label.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
                .into()
        };
        let view = cx.entity().clone();

        let trigger = chip_button(SharedString::from(format!("{prefix}-labels-chip")), cx)
            .accessibility_label(label.clone())
            .icon(
                Icon::from(ExpIcon::Tag)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(crate::pickers::chip_label(label, unset, cx));
        let trigger = trigger.into_any_element();
        let selected_ids = self.selected_label_ids.clone();
        crate::picker::deferred(move |window, cx| {
            crate::picker::label_picker::label_picker(
                &labels,
                selected_ids.clone(),
                trigger,
                // The draft holds the whole SET, which is exactly what the
                // primitive reports — no per-toggle bookkeeping left.
                Rc::new(move |next, _window, cx| {
                    let next = next.clone();
                    view.update(cx, |this, cx| {
                        this.selected_label_ids = next;
                        cx.notify();
                    });
                }),
            )
            .id(SharedString::from(format!("{prefix}-labels-picker")))
            .render(window, cx)
        })
    }

    /// Web due chip: `CalendarDays` + "Jul 3" or "Due date"; the popover hosts
    /// the calendar (date only — REV2-49 deleted the time-of-day fields, §4.2).
    fn due_chip(&self, prefix: &'static str, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let label: SharedString = match self.due_date {
            Some(date) => {
                domain::board::format_short_date(&date.format("%Y-%m-%d").to_string()).into()
            }
            None => "Due date".into(),
        };

        crate::pickers::due_date_popover(
            SharedString::from(format!("{prefix}-due-popover")),
            chip_button(SharedString::from(format!("{prefix}-due-chip")), cx)
                .accessibility_label(label.clone())
                .icon(
                    Icon::from(ExpIcon::CalendarDays).xsmall().text_color(
                        crate::issue_list::due_glyph_color(
                            self.due_date
                                .map(|date| date.format("%Y-%m-%d").to_string())
                                .as_deref(),
                            cx,
                        ),
                    ),
                )
                .child(crate::pickers::chip_label(
                    label,
                    self.due_date.is_none(),
                    cx,
                )),
            self.due_calendar.clone(),
            Some(px(280.)),
            None,
        )
    }
}

/// #EXP-2696: the assignee Select's `Unassigned` row (a Select reports no
/// empty value).
pub(crate) const UNASSIGNED_OPTION: &str = "unassigned";

/// One bottom-row value: THE genUI Select, `subtle`, its own trigger.
fn subtle_select(prefix: &str, slot: &str, mut props: serde_json::Value, disabled: bool, on_change: crate::select_host::OnSelectChange) -> AnyElement {
    props["triggerVariant"] = serde_json::json!("subtle");
    props["name"] = serde_json::json!(format!("{prefix}-{slot}"));
    if disabled {
        props["disabled"] = serde_json::json!(true);
    }
    let key = SharedString::from(format!("{prefix}-{slot}"));
    crate::select_host::SelectHost { key: key.clone(), element_id: key, props, mount: None, style: None, open: false, open_on_mount: false, on_change }.render()
}

/// The assignee Select's props: Unassigned, the members, then the team's
/// agents (an agent's value is its `agent:` key). Pure.
pub(crate) fn assignee_props(users: &[User], agents: &[domain::agent_settings::AgentActorRow], assignee_id: Option<&str>, assignee_agent_id: Option<&str>) -> serde_json::Value {
    let mut options = vec![serde_json::json!({"label": "Unassigned", "value": UNASSIGNED_OPTION, "icon": "ui-assignee"})];
    options.extend(users.iter().map(|user| {
        let mut option = serde_json::json!({"label": display_name(user), "value": user.id});
        match user.image.as_deref().filter(|image| !image.is_empty()) {
            Some(image) => option["image"] = serde_json::json!(image),
            None => option["icon"] = serde_json::json!("ui-assignee"),
        }
        option
    }));
    options.extend(agents.iter().map(|agent| {
        let mut option = serde_json::json!({
            "label": agent.name,
            "value": crate::picker::assignee_picker::agent_value(&agent.id),
            "icon": crate::icons::agent_icon_name(agent.icon.as_deref()),
            "section": "Agents",
        });
        if let Some(color) = agent.color.as_deref().filter(|color| !color.is_empty()) {
            option["iconColor"] = serde_json::json!(color);
        }
        option
    }));
    let value = match crate::picker::assignee_picker::assignee_value(assignee_id, assignee_agent_id) {
        value if value.is_empty() => UNASSIGNED_OPTION.to_string(),
        value => value,
    };
    serde_json::json!({"name": "assignee", "label": "Assignee", "title": "Assignee", "placeholder": "Assignee", "searchable": true, "value": value, "options": options})
}

/// The labels Select's props (several, searchable). Pure.
pub(crate) fn labels_props(labels: &[Label], selected: &[String]) -> serde_json::Value {
    let options: Vec<serde_json::Value> = labels
        .iter()
        .map(|label| {
            let mut option = serde_json::json!({"label": label.name, "value": label.id, "icon": "tag"});
            if let Some(color) = label.color.as_deref().filter(|color| !color.is_empty()) {
                option["iconColor"] = serde_json::json!(color);
            }
            option
        })
        .collect();
    let value = selected.iter().filter(|id| labels.iter().any(|label| &label.id == *id)).cloned().collect::<Vec<_>>().join(",");
    serde_json::json!({"name": "labels", "label": "Labels", "title": "Labels", "placeholder": "Labels", "multiple": true, "searchable": true, "countLabel": "{count} labels", "value": value, "options": options})
}

/// The entity never paints itself — the host arranges [`Self::chips`].
impl Render for IssueDraft {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let _span = tracing::trace_span!("render", view = "IssueDraft").entered();
        div()
    }
}

/// EXP-50: exactly one human member ⇒ no assignment choice (0 members =
/// membership not synced yet, keep the picker).
pub(crate) fn solo_member(team_id: &str, cx: &App) -> Option<String> {
    match queries::team_users(cx, team_id).as_slice() {
        [only] => Some(only.id.clone()),
        _ => None,
    }
}

/// EXP-314: a new issue starts in the team's BACKLOG BUILTIN row (web
/// parity). Before the statuses shape syncs this is the constructed
/// `builtin:backlog` fallback, which writes the enum anchor instead of a
/// `statusId`.
pub(crate) fn default_status(team_id: &str, cx: &App) -> crate::pickers::StatusPick {
    crate::pickers::StatusPick::from_resolved(
        &queries::team_status_options(cx, team_id)
            .into_iter()
            .find(|status| status.builtin_key.as_deref() == Some("backlog"))
            .unwrap_or_else(|| domain::statuses::constructed_default(IssueStatus::Backlog)),
    )
}

pub(crate) fn display_name(user: &User) -> String {
    // Filter blanks before each fallback: a name-less Apple-ID user has
    // `name = ""` (Better Auth stores empty, not null), which must fall through
    // to the email rather than render as an empty label (EXP-228).
    user.name
        .clone()
        .filter(|name| !name.is_empty())
        .or_else(|| user.email.clone().filter(|email| !email.is_empty()))
        .unwrap_or_else(|| domain::member_fallback_label(&user.id))
}

// ---------------------------------------------------------------------------
// The post-create pipeline
// ---------------------------------------------------------------------------

/// Everything one create needs after the form is read. Built on the UI
/// thread, consumed on the background executor.
pub(crate) struct CreateJob {
    /// The wire input, images already STRIPPED from `description`.
    pub(crate) input: api::issues::IssuesCreateInput,
    /// The description as typed, `draft://` images included — the source the
    /// post-create rewrite runs over.
    pub(crate) markdown: String,
    /// What `input.description` actually carries; a rewrite that comes back
    /// identical skips the follow-up update.
    pub(crate) stripped_description: String,
    pub(crate) staged_images: Vec<StagedImage>,
    /// EXP-335: queued draft files, uploaded post-create: `(filename,
    /// content type, bytes, as_file)`; EXP-1247: `as_file` = picked through
    /// the FILE button, stamped so an image stays a Files row.
    pub(crate) staged_files: Vec<(String, String, Arc<Vec<u8>>, bool)>,
}

/// Create the issue, then resolve its staged content, then wait for the row
/// to be VISIBLE in the synced collection (§4.1) before calling `on_done`
/// with its id. Per-item upload failures are logged and tolerated — they
/// never fail the created issue (web parity).
///
/// `on_done` receives `Err(user message)` when the create itself failed; the
/// caller owns what happens next (the dialog navigates, the inline composer
/// clears itself and stays open).
pub(crate) fn spawn_create(
    job: CreateJob,
    window: &mut Window,
    cx: &mut App,
    on_done: impl FnOnce(Result<String, SharedString>, &mut Window, &mut App) + 'static,
) {
    let Some(trpc) = queries::trpc_client(cx) else {
        // Deliberately synchronous: there is nothing to await.
        on_done(Err("Not signed in.".into()), window, cx);
        return;
    };
    // `TrpcClient` is not `Clone` — a second one for the post-create
    // description update (cheap: an `Agent` + two `Arc`s, §5.7).
    let trpc_update = queries::trpc_client(cx);
    let transport = queries::attachment_transport(cx);
    let transport_files = transport.clone();
    let CreateJob {
        input,
        markdown,
        stripped_description,
        staged_images,
        staged_files,
    } = job;

    window
        .spawn(cx, async move |window| {
            let result = window
                .background_executor()
                .spawn(async move { api::issues::issues_create(&trpc, &input) })
                .await;
            let output = match result {
                Ok(output) => output,
                Err(err) => {
                    let message: SharedString = err.user_message().into();
                    let _ = window.update(|window, cx| on_done(Err(message), window, cx));
                    return;
                }
            };
            let issue_id = output.issue.id.clone();

            // Post-create image resolution (web parity: per-image failures
            // are tolerated — failed drafts drop out of the description).
            if let (false, Some(transport), Some(trpc_update)) =
                (staged_images.is_empty(), transport, trpc_update)
            {
                let upload_issue = issue_id.clone();
                window
                    .background_executor()
                    .spawn(async move {
                        let mut resolved = std::collections::HashMap::new();
                        for image in &staged_images {
                            match transport.upload(
                                &upload_issue,
                                &image.filename,
                                &image.content_type,
                                &image.bytes,
                            ) {
                                Ok(uploaded) => {
                                    resolved.insert(image.draft_url.clone(), uploaded.url);
                                }
                                Err(err) => {
                                    log::warn!("[ui] draft image upload failed: {err}");
                                }
                            }
                        }
                        // Rewrite the uploads in, drop the failures.
                        let rewritten = image_paste::rewrite_image_urls(&markdown, &resolved);
                        let final_description = image_paste::strip_draft_images(&rewritten);
                        if final_description == stripped_description {
                            return; // nothing survived — no update
                        }
                        let mut update =
                            api::issues::IssuesUpdateInput::new(upload_issue.clone());
                        update.description = if final_description.is_empty() {
                            api::Patch::Null
                        } else {
                            api::Patch::Set(final_description)
                        };
                        if let Err(err) = api::issues::issues_update(&trpc_update, &update) {
                            log::warn!("[ui] draft description update failed: {err}");
                        }
                    })
                    .await;
            }

            // EXP-335: the queued non-image files (web draftFiles parity).
            if let (false, Some(transport)) = (staged_files.is_empty(), transport_files) {
                let upload_issue = issue_id.clone();
                window
                    .background_executor()
                    .spawn(async move {
                        for (filename, content_type, bytes, as_file) in &staged_files {
                            let uploaded = if *as_file {
                                transport.upload_as_file(&upload_issue, filename, content_type, bytes)
                            } else {
                                transport.upload(&upload_issue, filename, content_type, bytes)
                            };
                            if let Err(err) = uploaded {
                                log::warn!("[ui] draft file upload failed: {err}");
                            }
                        }
                    })
                    .await;
            }

            // Gated path (§4.1): hand the id back only once the row is
            // visible in the synced collection.
            let issues = window
                .update(|_, cx| sync::Store::global(cx).collections().issues.clone())
                .ok();
            if let Some(issues) = issues {
                queries::await_row_visible(&issues, &issue_id, window).await;
            }
            let _ = window.update(|window, cx| on_done(Ok(issue_id), window, cx));
        })
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #EXP-2696: the assignee Select: Unassigned (a real value), the
    /// members, then the agents under their own header.
    #[test]
    fn the_assignee_select_lists_unassigned_members_then_agents() {
        let users: Vec<User> = vec![serde_json::from_value(serde_json::json!({"id": "u1", "name": "Ada"})).unwrap()];
        let agents = vec![domain::agent_settings::AgentActorRow { id: "a1".into(), name: "Builder".into(), icon: None, color: Some("#ff0000".into()) }];
        let props = assignee_props(&users, &agents, None, None);
        assert_eq!(props["value"], UNASSIGNED_OPTION);
        let values: Vec<&str> = props["options"].as_array().unwrap().iter().map(|o| o["value"].as_str().unwrap()).collect();
        assert_eq!(values, [UNASSIGNED_OPTION, "u1", crate::picker::assignee_picker::agent_value("a1").as_str()]);
        assert_eq!(props["options"][2]["section"], "Agents");
        assert_eq!(assignee_props(&users, &agents, None, Some("a1"))["value"], crate::picker::assignee_picker::agent_value("a1"));
    }

    /// #EXP-2696: the labels Select is several, its value the picked ids
    /// the team still has.
    #[test]
    fn the_labels_select_is_multiple() {
        let labels: Vec<Label> = vec![
            serde_json::from_value(serde_json::json!({"id": "l1", "team_id": "t", "name": "bug", "color": "#f00"})).unwrap(),
            serde_json::from_value(serde_json::json!({"id": "l2", "team_id": "t", "name": "ui"})).unwrap(),
        ];
        let props = labels_props(&labels, &["l2".into(), "gone".into()]);
        assert_eq!(props["multiple"], true);
        assert_eq!(props["value"], "l2");
        assert_eq!(props["options"][0]["iconColor"], "#f00");
    }
}
