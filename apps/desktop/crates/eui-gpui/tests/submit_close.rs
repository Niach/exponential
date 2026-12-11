//! `packages/exponential-ui/fixtures/round4-contract.json` `closeOnSubmit`
//! through the gpui painter: a valid Form submit closes the nearest
//! dismissible Dialog or Drawer; #VAPP-330: a submit that calls a host
//! function closes only once the host's FunctionOutcome came back without
//! failing, so a rollback keeps the overlay open with the typed input.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use eui_core::theme::Mode;
use eui_core::themes::builtin_theme;
use eui_core::NestedNode;
use eui_gpui::host::{ActionEvent, FunctionCallEvent, HostPlugin};
use eui_gpui::view::{SurfaceView, SurfaceViewOptions};
use gpui::{App, Entity, TestAppContext, VisualTestContext};
use serde_json::Value;

fn fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/exponential-ui/fixtures/round4-contract.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

/// A host that answers every function call with `outcome` on a later turn,
/// running `then` only when it did not fail (`runtime::host_plugin`'s rule).
struct Answering {
    outcome: Option<Value>,
    calls: RefCell<Vec<String>>,
    actions: RefCell<Vec<String>>,
}

impl HostPlugin for Answering {
    fn on_action(&self, event: &ActionEvent, _cx: &mut App) {
        self.actions.borrow_mut().push(event.name.clone());
    }

    fn on_function_call(&self, event: &FunctionCallEvent, _cx: &mut App) {
        self.calls.borrow_mut().push(event.name.clone());
    }

    fn on_function_call_then(&self, event: &FunctionCallEvent, then: Box<dyn FnOnce(&mut App)>, cx: &mut App) {
        self.calls.borrow_mut().push(event.name.clone());
        let outcome = self.outcome.clone().unwrap_or(Value::Null);
        let failed = outcome.get("error").is_some() || matches!(outcome["decision"].as_str(), Some("deny" | "not_found"));
        if !failed {
            cx.defer(then);
        }
    }
}

fn open(view: &Entity<SurfaceView>, cx: &mut VisualTestContext, form: &str) -> bool {
    view.read_with(cx, |v, _| v.index_of(form).is_some())
}

#[gpui::test]
fn close_on_submit_waits_for_the_host_functions_outcome(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
    let f = fixture();
    for c in f["closeOnSubmit"].as_array().unwrap() {
        let name = c["name"].as_str().unwrap();
        let form = c["form"].as_str().unwrap().to_string();
        let host = Rc::new(Answering { outcome: c.get("outcome").cloned(), calls: RefCell::default(), actions: RefCell::default() });
        let options = SurfaceViewOptions { theme: builtin_theme("neutral"), mode: Mode::Light, host: host.clone(), ..Default::default() };
        let (view, vcx) = cx.add_window_view(move |window, cx| SurfaceView::new(options, window, cx));
        view.update(vcx, |v, cx| {
            v.set_data("", Some(c["data"].clone()), cx).unwrap();
            let out = v.set_nested(serde_json::from_value::<NestedNode>(c["input"].clone()).unwrap(), cx);
            assert!(out.issues.is_empty(), "{name}: {:?}", out.issues);
        });
        draw(vcx);
        draw(vcx);
        assert!(open(&view, vcx, &form), "{name}: the form shows");
        let go = format!("{form}_go");
        vcx.update(|window, cx| {
            view.update(cx, |v, cx| {
                let i = v.index_of(&go).unwrap_or_else(|| panic!("{name}: no {go}"));
                v.press(i, window, cx);
            })
        });
        draw(vcx);
        draw(vcx);
        assert_eq!(host.calls.borrow().len(), usize::from(c.get("outcome").is_some()), "{name}: the host call");
        assert_eq!(Value::from(host.actions.borrow().clone()), c["actions"], "{name}: actions");
        assert_eq!(open(&view, vcx, &form), c["expected"]["overlay"].is_null(), "{name}: open");
        for (k, want) in c["expected"]["data"].as_object().unwrap() {
            let got = view.read_with(vcx, |v, _| v.surface().get_data(&format!("/{k}")).cloned());
            assert_eq!(got.as_ref(), Some(want), "{name}: /{k}");
        }
    }
}
