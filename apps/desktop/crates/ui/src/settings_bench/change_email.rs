use super::*;
use crate::settings::change_email_dialog::{ChangeEmailDialogView, EmailShot};
use crate::settings::step_up_dialog::{StepUpShot, StepUpView};
use domain::step_up::Method;

fn email_shot() -> EmailShot {
    EmailShot { code_for: None, email: "", code: "", busy: false, error: None }
}

fn change_email(name: &str, shot: EmailShot) {
    shoot_pane_acted(name, ChangeEmailDialogView::for_shots, |_, _| {}, None, &[], move |view, window, cx| view.show(shot, window, cx));
}

#[test]
#[ignore]
fn settings_change_email_empty() {
    change_email("change-email-empty", email_shot());
}

#[test]
#[ignore]
fn settings_change_email_typed() {
    change_email("change-email-typed", EmailShot { email: "dana@newmail.example", ..email_shot() });
}

#[test]
#[ignore]
fn settings_change_email_sending() {
    change_email("change-email-sending", EmailShot { email: "dana@newmail.example", busy: true, ..email_shot() });
}

#[test]
#[ignore]
fn settings_change_email_code() {
    change_email("change-email-code", EmailShot { code_for: Some("dana@newmail.example"), code: "1234", ..email_shot() });
}

#[test]
#[ignore]
fn settings_change_email_code_error() {
    change_email("change-email-code-error", EmailShot { code_for: Some("dana@newmail.example"), code: "123456", error: Some("That code is not valid. Check it or send a new one."), ..email_shot() });
}

fn step_up(name: &str, shot: StepUpShot) {
    shoot_pane_acted(name, StepUpView::new, |_, _| {}, None, &[], move |view, _, cx| view.show(shot, cx));
}

#[test]
#[ignore]
fn settings_step_up_email() {
    step_up("step-up-email", StepUpShot { method: Method::Email, methods: vec![Method::Email, Method::Password], secret: "1234", busy: false, error: None });
}

#[test]
#[ignore]
fn settings_step_up_password_error() {
    step_up("step-up-password-error", StepUpShot { method: Method::Password, methods: vec![Method::Password, Method::Email], secret: "hunter2", busy: false, error: Some("That password is not right.") });
}

#[test]
#[ignore]
fn settings_step_up_busy() {
    step_up("step-up-busy", StepUpShot { method: Method::Password, methods: vec![Method::Password], secret: "hunter2", busy: true, error: None });
}
