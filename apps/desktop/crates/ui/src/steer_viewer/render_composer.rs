//! Rendering the composer card and its launch options (MCP, Computer use, configure).

use super::*;

impl SteerSessionView {
    /// THE composer card (the notice above it) for THE Dock's band.
    pub(crate) fn render_composer_card(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        self.ensure_mcp_loaded(cx);
        self.ensure_design_loaded(cx);
        // #EXP-2370: the weekly limit stays fresh while the composer shows.
        crate::weekly_usage::watch(&self.session_id, cx.entity_id(), cx);
        Some(self.render_doc_composer(window, cx))
    }

    /// Host this view as a ROOT session's composer (the chat screen, the
    /// agent channel): its own placeholder and element ids, and Send⇄Stop
    /// following the whole TREE — Stop shows while any session of it works
    /// and interrupts every working one.
    pub(crate) fn host_root_composer(
        &mut self,
        placeholder: impl Into<SharedString>,
        ids: ComposerIds,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.tree_scope = true;
        self.composer_ids = ids;
        self.set_placeholder(placeholder, window, cx);
    }

    /// EXP-1650: the app editor's chat — no empty-replay banner.
    pub(crate) fn hide_empty_replay(&mut self, cx: &mut gpui::Context<Self>) {
        self.hide_empty_replay = true;
        cx.notify();
    }

    /// The composer field's placeholder.
    pub(crate) fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let placeholder = placeholder.into();
        self.composer_placeholder = placeholder.clone();
        self.input
            .update(cx, |input, cx| input.set_placeholder(placeholder, window, cx));
    }

    /// #EXP-1535 / #EXP-2668 — the context row's Account (composer-menu.json
    /// `conditions.account`): the session is live, its device online (or
    /// hosted here) and the viewer steers it; then THE switch decision the
    /// usage wall's "Switch account" offers ([`Self::switch_account_control`]'s
    /// context, [`crate::account_switch::SwitchContext::resolve`]: the host's
    /// logins for the session's agent, each refusal on its row). `None` =
    /// no row (no builtin agent, or the host reported no login).
    pub(super) fn composer_account_switch(
        &self,
        cx: &App,
    ) -> Option<(crate::account_switch::SwitchContext, Vec<crate::account_switch::SwitchTarget>)> {
        let row = self.row.as_ref()?;
        // #EXP-1729: an app editor's composer offers Account › always (an
        // offline machine disables its rows instead).
        let device_online = row.device_id.is_some()
            && (self.is_local() || self.editor_device.is_some() || !self.device(cx).offline);
        if !crate::account_switch::composer_offers_account(self.run_open(), device_online, self.may_message) {
            return None;
        }
        let context = crate::account_switch::SwitchContext {
            session_id: self.session_id.to_string(),
            device_id: row.device_id.clone(),
            local: self.is_local(),
            agent: self.builtin_agent()?,
            working: self.working_now(),
        };
        let targets = context.resolve(cx)?;
        Some((context, targets))
    }

    /// #EXP-2668: the login the run is on, read-only (the context row's
    /// `read` account): THE switch's current target, whatever the gate.
    pub(crate) fn composer_account_caption(&self, cx: &App) -> Option<String> {
        let row = self.row.as_ref()?;
        let context = crate::account_switch::SwitchContext {
            session_id: self.session_id.to_string(),
            device_id: row.device_id.clone(),
            local: self.is_local(),
            agent: self.builtin_agent()?,
            working: self.working_now(),
        };
        crate::account_switch::current_caption(&context.resolve(cx)?)
    }

    /// EXP-1334: whether this viewer may change the run's options mid-session
    /// (`sessions.configure`): a live run it may message.
    pub(super) fn configurable(&self) -> bool {
        self.may_message && self.run_open() && self.row.is_some()
    }

    /// EXP-1334: load the "+" menu's MCP row once per view — the team's
    /// servers (`mcpServers.list`) and the session's pick
    /// (`sessions.mcpPicks`), only while the run may be configured. A load
    /// that fails re-arms after [`MCP_RETRY_AFTER`], [`MCP_LOAD_ATTEMPTS`]
    /// times in all, so one bad request does not hide the row for the life
    /// of the view.
    pub(super) fn ensure_mcp_loaded(&mut self, cx: &mut gpui::Context<Self>) {
        // #EXP-1793: an agent chat's "+" › MCP servers reads them too.
        let agent_pick = self.agent_chat() && self.may_message;
        if self.mcp_requested || self.mcp_attempts >= MCP_LOAD_ATTEMPTS || !(self.configurable() || agent_pick) {
            return;
        }
        // #EXP-2079 (agent-settings.json `assistant.chatTeams` (3)): the
        // servers of the CHAT TEAMS, team by team; with more than one each
        // row names its team.
        let teams: Vec<(String, Option<String>)> = {
            let Some(row) = self.row.as_ref().filter(|row| row.team_id.is_some()) else {
                return;
            };
            let ids = crate::chat_teams::session_team_ids(row, cx);
            let named = ids.len() > 1;
            let rows = sync::Store::try_global(cx).map(|store| store.collections().teams.read(cx));
            ids.into_iter()
                .map(|id| {
                    let name = rows.as_ref().filter(|_| named).and_then(|rows| rows.get(&id)).map(|team| team.name.clone());
                    (id, name)
                })
                .collect()
        };
        if teams.is_empty() {
            return;
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            return;
        };
        self.mcp_requested = true;
        let session_id = self.session_id.to_string();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let mut servers = Vec::new();
                    for (team_id, team_name) in teams {
                        let listed = api::mcp_servers::list(&trpc, &team_id)
                            .inspect_err(|err| log::debug!("[steer] mcpServers.list: {err}"))
                            .ok()?;
                        servers.extend(listed.into_iter().map(|entry| (entry, team_name.clone())));
                    }
                    let picks = api::session_device::mcp_picks(&trpc, &session_id)
                        .inspect_err(|err| log::debug!("[steer] sessions.mcpPicks: {err}"))
                        .ok()?;
                    let options: Vec<crate::launch_options::McpServerOption> = servers
                        .into_iter()
                        .map(|(entry, team_name)| crate::launch_options::McpServerOption {
                            team_name,
                            blocked: crate::launch_options::mcp_block_reason(&entry.connection),
                            enabled_by_default: entry.config.enabled_by_default,
                            id: entry.config.id,
                            name: entry.config.name,
                            url: entry.config.url,
                            command: entry.config.command,
                        })
                        .collect();
                    Some(SessionMcp {
                        servers: options.iter().map(|option| (option.id.clone(), option.name.clone(), option.blocked.is_some())).collect(),
                        options,
                        picks,
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| match loaded {
                Some(loaded) => {
                    this.mcp = Some(loaded);
                    cx.notify();
                }
                None => {
                    this.mcp_attempts = this.mcp_attempts.saturating_add(1);
                    if this.mcp_attempts >= MCP_LOAD_ATTEMPTS {
                        return;
                    }
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(MCP_RETRY_AFTER).await;
                        let _ = this.update(cx, |this, cx| {
                            this.mcp_requested = false;
                            cx.notify();
                        });
                    })
                    .detach();
                }
            });
        })
        .detach();
    }

    /// #EXP-2772 (composer-context-row.json `design`): a chat's (not an
    /// agent chat's, not an app editor's) design system for its context
    /// row, `sessions.designSystem` once per view; a failed read shows none.
    fn ensure_design_loaded(&mut self, cx: &mut gpui::Context<Self>) {
        if self.design_requested || self.row.is_none() || self.agent_chat() || self.editor_device.is_some() {
            return;
        }
        let Some(trpc) = crate::queries::trpc_client(cx) else {
            return;
        };
        self.design_requested = true;
        let session_id = self.session_id.to_string();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    api::session_device::design_system(&trpc, &session_id)
                        .inspect_err(|err| log::debug!("[steer] sessions.designSystem: {err}"))
                        .ok()
                        .flatten()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if loaded.is_some() {
                    this.design_system = loaded;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// #EXP-2772: the context row's read-only design value (leads the row).
    pub(crate) fn design_value(&self) -> Option<crate::composer_context_row::ContextSelect> {
        let design = self.design_system.as_ref().filter(|_| !self.agent_chat() && self.editor_device.is_none())?;
        Some(crate::composer_context_row::design_select(format!("steer-{}", self.session_id), design))
    }

    /// #EXP-1793: an agent's conversation (the composer's `agent` surface).
    pub(crate) fn agent_chat(&self) -> bool {
        self.row.as_ref().and_then(|row| row.agent_id.as_deref()).is_some_and(|id| !id.is_empty())
    }

    /// #EXP-1793: the agent chat's MCP servers pick as the "+" shows it
    /// (the draft, else the conversation's own), team list order.
    pub(crate) fn mcp_pick(&self) -> Vec<String> {
        let Some(mcp) = self.mcp.as_ref() else { return Vec::new() };
        let picked = self.mcp_draft.as_ref().unwrap_or(&mcp.picks);
        mcp.servers.iter().filter(|(id, _, _)| picked.contains(id)).map(|(id, _, _)| id.clone()).collect()
    }

    /// #EXP-1793: toggle `id` in the agent chat's pick; a pick equal to the
    /// conversation's drops the draft.
    pub(crate) fn toggle_mcp_pick(&mut self, id: &str) {
        let Some(mcp) = self.mcp.as_ref() else { return };
        let mut next = self.mcp_pick();
        match next.iter().position(|picked| picked == id) {
            Some(at) => {
                next.remove(at);
            }
            None if mcp.servers.iter().any(|(server, _, _)| server == id) => next.push(id.to_string()),
            None => return,
        }
        let next: Vec<String> = mcp.servers.iter().filter(|(server, _, _)| next.contains(server)).map(|(server, _, _)| server.clone()).collect();
        self.mcp_draft = (!same_ids(&next, &mcp.picks)).then_some(next);
    }

    /// #FEED-316 (composer-menu.json `conditions.computerUse`): an agent
    /// chat's Computer use toggle `(on, seed)` while THE agent's device (the
    /// conversation's) offers it; seeded from the conversation's
    /// `computer_use`. A pick the synced row now holds is the seed again.
    pub(crate) fn agent_computer_use(&self, cx: &App) -> Option<(bool, bool)> {
        if !self.agent_chat() {
            return None;
        }
        let row = self.row.as_ref()?;
        let agent_id = row.agent_id.as_deref()?;
        let state = crate::launch_options::agent_computer_use_seed(agent_id, Some(row), cx);
        if self.computer_use_draft.get() == Some(state.seed) {
            self.computer_use_draft.set(None);
        }
        state.offered.then(|| (self.computer_use_draft.get().unwrap_or(state.seed), state.seed))
    }

    /// #FEED-316: the "+" › Computer use toggle flipped.
    pub(crate) fn toggle_agent_computer_use(&mut self, cx: &App) {
        if let Some((on, _)) = self.agent_computer_use(cx) {
            self.computer_use_draft.set(Some(!on));
        }
    }

    /// #FEED-316 (`computerUse.sendCases`): what the next send carries as
    /// `computerUse`: the pick only where it differs from the conversation's.
    pub(super) fn computer_use_send(&self, cx: &App) -> Option<bool> {
        let (on, seed) = self.agent_computer_use(cx)?;
        crate::launch_options::computer_use_send_key(crate::launch_options::ComputerUseTarget::Agent, true, on, Some(seed))
    }

    /// #EXP-1793: what the next send carries as `mcpServerIds`: the pick
    /// while it differs from the conversation's (`[]` clears), else nothing.
    pub(super) fn mcp_send_ids(&self) -> Option<Vec<String>> {
        let mcp = self.mcp.as_ref()?;
        self.mcp_draft.clone().filter(|draft| !same_ids(draft, &mcp.picks))
    }

    /// #EXP-1793: a send carried `ids`: they are the conversation's now.
    pub(super) fn mcp_sent(&mut self, ids: Vec<String>) {
        if let Some(mcp) = self.mcp.as_mut() {
            mcp.picks = ids;
        }
        if self.mcp_draft.as_ref().zip(self.mcp.as_ref()).is_some_and(|(draft, mcp)| same_ids(draft, &mcp.picks)) {
            self.mcp_draft = None;
        }
    }

    /// EXP-1334 — `sessions.configure` from outside the view (a menu row):
    /// see [`Self::configure_now`]. A view that is gone drops the pick.
    pub(super) fn configure(view: gpui::WeakEntity<Self>, input: api::sessions::ConfigureInput, cx: &mut App) {
        let _ = view.update(cx, |this, cx| this.configure_now(input, cx));
    }

    /// EXP-1334 — `sessions.configure`: a running session's options, changed
    /// mid-session (the host device applies them; the synced row confirms).
    /// The pick shows AT ONCE — [`OptionPicks`] ahead of the row, the MCP
    /// pick on the row itself — and the request joins the queue: one in
    /// flight at a time, in pick order, so two quick picks land in the order
    /// they were made. A refusal puts the pick back and toasts.
    pub(super) fn configure_now(&mut self, input: api::sessions::ConfigureInput, cx: &mut gpui::Context<Self>) {
        if crate::queries::trpc_client(cx).is_none() {
            crate::action_error::failed_action("change", "the session", None, cx);
            return;
        }
        let mut picks = OptionPicks::default();
        picks.apply(&input);
        self.option_picks.apply(&input);
        let previous_mcp = match (input.mcp_server_ids.as_ref(), self.mcp.as_mut()) {
            (Some(next), Some(mcp)) => Some(std::mem::replace(&mut mcp.picks, next.clone())),
            _ => None,
        };
        self.configure_queue.push_back(QueuedConfigure {
            input,
            picks,
            previous_mcp,
        });
        cx.notify();
        self.drain_configures(cx);
    }

    /// The ONE worker behind [`Self::configure_now`]: pops the queue until
    /// it is empty, one request at a time.
    pub(super) fn drain_configures(&mut self, cx: &mut gpui::Context<Self>) {
        if self.configure_busy {
            return;
        }
        self.configure_busy = true;
        cx.spawn(async move |this, cx| {
            loop {
                let Some(next) = this.update(cx, |this, _| this.configure_queue.pop_front()).ok().flatten() else {
                    break;
                };
                let QueuedConfigure {
                    input,
                    picks,
                    previous_mcp,
                } = next;
                let trpc = cx.update(|cx| crate::queries::trpc_client(cx));
                let outcome: Result<(), Option<api::ApiError>> = match trpc {
                    Some(trpc) => cx
                        .background_executor()
                        .spawn(async move { api::sessions::configure(&trpc, &input).map(|_| ()) })
                        .await
                        .map_err(Some),
                    // Signed out between the pick and its turn.
                    None => Err(None),
                };
                if let Err(err) = outcome {
                    if let Some(err) = err.as_ref() {
                        log::warn!("[steer] configure the session failed: {err}");
                    }
                    let _ = this.update(cx, |this, cx| {
                        this.option_picks.drop_settled(&picks);
                        if let (Some(previous), Some(mcp)) = (previous_mcp, this.mcp.as_mut()) {
                            mcp.picks = previous;
                        }
                        cx.notify();
                    });
                    let _ = cx.update(|cx| match err.as_ref() {
                        Some(err) => crate::action_error::failed_action_err("change", "the session", err, cx),
                        None => crate::action_error::failed_action("change", "the session", None, cx),
                    });
                }
            }
            let _ = this.update(cx, |this, _| this.configure_busy = false);
        })
        .detach();
    }

    /// EXP-877 — the context ring, and the usage sheet it opens. Hidden on a
    /// replay and once the run is over (a finished run's window is a number
    /// about a machine that is no longer working) and whenever the run has
    /// published no window at all.
    pub(super) fn render_context_ring(&self, cx: &mut gpui::Context<Self>) -> Option<AnyElement> {
        if self.source.read_only() || self.session_over() {
            return None;
        }
        // EXP-1051: the sheet is a pure render — the layout and the legend's
        // fold are read off the view HERE (the popover's content closure runs
        // while this view is leased, so it can never read the entity back) and
        // the toggle flips the field and notifies, which rebuilds the popover
        // with the rest of this view's tree.
        let view = cx.entity();
        let on_toggle_legend: std::rc::Rc<dyn Fn(&mut Window, &mut gpui::App)> = std::rc::Rc::new(move |_window, cx| {
            view.update(cx, |view, cx| {
                view.context_legend_open = !view.context_legend_open;
                cx.notify();
            });
        });
        crate::composer::session_context_ring(
            crate::composer::ContextRingProps {
                id: self.composer_ids.context.clone(),
                session_id: self.session_id.to_string(),
                device_id: self.session_row().and_then(|row| row.device_id.clone()),
                agent: self.builtin_agent(),
                local: self.is_local(),
                working: self.working_now(),
                usage: self.usage(),
                layout: self.context_layout(),
                legend_open: self.context_legend_open,
                on_toggle_legend,
            },
            cx,
        )
    }
}
