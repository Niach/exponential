//! #EXP-2742: `inline-refs` (capture only) — agent prose through THE
//! tokenizer (`domain::inline_refs`, inline-refs.json) in the REAL
//! [`MarkdownView`] at the chat rhythm: every chip kind (issue, PR by state,
//! branch, commit, CI run and job, repo, session, mention) over a world like
//! the fixture's, and a link to nothing synced left plain. iOS's
//! `InlineRefsSpecimens` line for line. No store here: the world and the
//! resolver are stand-ins for the synced rows.

use std::rc::Rc;

use domain::ci_run::CiRunStatus;
use domain::inline_refs::{InlineCiJob, InlineCiRun, InlinePull, InlineRefWorld};
use domain::repo_page::PullLinkRepo;
use gpui::{div, px, App, Div, ParentElement as _, Styled as _, Window};
use gpui_component::v_flex;

use crate::markdown::{InlineWorld, IssueChipData, MarkdownView, RefResolver};

pub(crate) const ID: &str = "inline-refs";
pub(crate) const OWNER: &str = "EXP-2742";

struct World;

impl InlineRefWorld for World {
    fn issue(&self, identifier: &str) -> Option<(String, String)> {
        (identifier == "EXP-42").then(|| ("EXP-42".to_string(), "Fix the flicker".to_string()))
    }
    fn member(&self, email: &str) -> Option<String> {
        (email == "ana@acme.dev").then(|| "Ana".to_string())
    }
    fn session(&self, id: &str) -> Option<Option<String>> {
        (id == "s1").then(|| Some("Fix the flicker".to_string()))
    }
    fn repos(&self) -> Vec<PullLinkRepo> {
        vec![PullLinkRepo { slug: "tools".into(), full_name: "acme/tools".into(), provider: "ecode".into() }]
    }
    fn pull(&self, _repo: &PullLinkRepo, number: u64) -> Option<InlinePull> {
        let (title, state) = match number {
            106 => ("Inline refs", "open"),
            7 => ("Old work", "merged"),
            8 => ("Dropped", "closed"),
            _ => return None,
        };
        Some(InlinePull { title: Some(title.into()), state: state.into() })
    }
    fn ci_run(&self, id: &str) -> Option<InlineCiRun> {
        (id == "r1").then(|| InlineCiRun { name: "test".into(), number: 42, status: CiRunStatus::Failed })
    }
    fn ci_job(&self, id: &str) -> Option<InlineCiJob> {
        (id == "j1").then(|| InlineCiJob { run_id: "r1".into(), name: "gate".into(), status: CiRunStatus::Failed })
    }
}

const LINES: [&str; 4] = [
    "Opened ~/repos/tools/pulls/106 for #EXP-42 on ~/repos/tools/tree/exp/inline-refs, at ~/repos/tools/commits/9c72e28c6f.",
    "CI: ~/ci/r1?job=j1 failed in ~/ci/r1; ~/repos/tools/pulls/7 landed, ~/repos/tools/pulls/8 was dropped.",
    "Everything lives in ~/repos/tools, picked up from ~/sessions/s1. cc @ana@acme.dev",
    "Not synced here, so a plain link: ~/repos/tools/pulls/404",
];

fn resolver() -> RefResolver {
    RefResolver {
        member_name: Rc::new(|email, _| email.eq_ignore_ascii_case("ana@acme.dev").then(|| "Ana".to_string())),
        issue_chip: Rc::new(|identifier, _| {
            identifier.eq_ignore_ascii_case("EXP-42").then(|| IssueChipData {
                issue_id: "i42".into(),
                title: "Fix the flicker".into(),
                icon_path: crate::icons::glyph_svg_path(domain::options::IconGlyph::Circle),
                icon_color: theme::tokens::YELLOW.to_hsla(),
            })
        }),
        bare: true,
    }
}

pub(crate) fn render(_window: &mut Window, _cx: &mut App) -> Div {
    let world = InlineWorld { team_slug: "acme".into(), origin: "https://app.exponential.at".into(), world: Rc::new(World) };
    let mut lines = v_flex().gap(px(12.));
    for (index, line) in LINES.iter().enumerate() {
        lines = lines.child(MarkdownView::new(format!("sg-inline-refs-{index}"), *line).chat(true).resolver(resolver()).inline_world(world.clone()));
    }
    div().w(px(560.)).child(lines)
}

#[cfg(test)]
mod tests {
    /// The capture: `EXP_INLINE_REFS_SHOTS=<dir> cargo test -p ui -- --ignored
    /// inline_refs_capture` writes `desktop-inline-refs.png` there (gpui's
    /// offscreen renderer: no display).
    #[test]
    #[ignore]
    fn inline_refs_capture() {
        use gpui::{px, AppContext as _, IntoElement, ParentElement as _, Render, Styled as _};
        let dir = std::env::var("EXP_INLINE_REFS_SHOTS").expect("EXP_INLINE_REFS_SHOTS = the output folder");
        struct Page;
        impl Render for Page {
            fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
                gpui::div().size_full().p(px(20.)).bg(gpui::rgb(0x0a0a0a)).child(super::render(window, cx))
            }
        }
        let mut cx = gpui::HeadlessAppContext::with_platform(crate::test_text_system(), std::sync::Arc::new(crate::shell_bench::Assets), gpui_platform::current_headless_renderer);
        cx.update(|cx| {
            gpui_component::init(cx);
            theme::init(cx);
        });
        let window = cx.open_window(gpui::size(px(600.), px(300.)), |_, cx| cx.new(|_| Page)).expect("a headless window");
        for _ in 0..4 {
            cx.update_window(window.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame draws");
            cx.run_until_parked();
        }
        cx.capture_screenshot(window.into()).expect("a capture").save(format!("{dir}/desktop-inline-refs.png")).expect("saved");
        std::mem::forget(cx);
    }
}
