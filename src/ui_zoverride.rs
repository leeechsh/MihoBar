//! The advanced window's override page: `override.yaml`, laid over every
//! profile (`runtime`), edited as YAML or through its DNS and rules forms,
//! with a preview of what the core would run. Saving checks the draft
//! (`mihobar-runtime`, `mihomo -t`), writes it and asks the panel's
//! process to apply it (`ipc`), which reloads the core; the switch turns
//! the override on and off there. All of it lives in this window's
//! process: the panel's only reloads.

use nsh_base::{EditorDiagnostic, EditorPosition, EditorRange, editor};
use nsh_core::element::input;
use nsh_core::prelude::*;

use crate::model::Model;
use crate::override_text::{self as ot, DnsForm};
use crate::style::z;
use crate::ui_zconns::{segment, segments};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Yaml,
    Dns,
    Rules,
    Preview,
}

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Idle,
    Working,
    Checked,
    Saved { applied: bool },
    Error(String),
}

/// What the DNS form shows: the profile's DNS (no `dns:` in the
/// override), the form's, or one written by hand.
#[derive(Clone, Copy, PartialEq)]
enum DnsMode {
    Profile,
    Form,
    Custom,
}

#[derive(Clone, PartialEq)]
enum Preview {
    Loading,
    Ready { yaml: String, notes: Vec<String> },
    Failed(String),
}

#[derive(Clone, Copy)]
struct State {
    tab: Signal<Tab>,
    text: Signal<String>,
    /// The editor's copy of the text: set only when the forms or Revert
    /// change the text, so typing does not reset the editor.
    shown: Signal<String>,
    saved: Signal<String>,
    status: Signal<Status>,
    /// What the last check or save said besides its outcome (ignored keys,
    /// fallbacks, the profile it ran over).
    notes: Signal<Vec<String>>,
    enabled: Signal<bool>,
    preview: Signal<Preview>,
    dns_mode: Signal<DnsMode>,
    dns_enhanced: Signal<String>,
    dns_default: Signal<String>,
    dns_servers: Signal<String>,
    dns_filter: Signal<String>,
    rules: Signal<String>,
    /// The rules editor's copy, set only as the form reads the YAML (as
    /// `shown` is the YAML editor's).
    rules_shown: Signal<String>,
    rules_custom: Signal<bool>,
}

impl State {
    fn dirty(&self) -> bool {
        self.text.with(|t| self.saved.with(|s| t != s))
    }

    /// The forms read what the YAML holds now; without rules of the
    /// user's, the rules form shows commented examples (`examples`).
    fn load_forms(&self, examples: &str) {
        let text = self.text.get_untracked();
        match ot::read_dns(&text) {
            Ok(None) => {
                self.dns_mode.set(DnsMode::Profile);
                self.fill_dns(&DnsForm::default());
            }
            Ok(Some(form)) => {
                self.dns_mode.set(DnsMode::Form);
                self.fill_dns(&form);
            }
            Err(()) => self.dns_mode.set(DnsMode::Custom),
        }
        match ot::read_rules(&text) {
            Ok(None) => {
                self.rules_custom.set(false);
                self.set_rules(examples.to_owned());
            }
            Ok(Some(rules)) => {
                self.rules_custom.set(false);
                self.set_rules(rules.join("\n"));
            }
            Err(()) => self.rules_custom.set(true),
        }
    }

    fn set_rules(&self, rules: String) {
        self.rules.set(rules.clone());
        self.rules_shown.set(rules);
    }

    fn fill_dns(&self, form: &DnsForm) {
        self.dns_enhanced.set(form.enhanced_mode.clone());
        self.dns_default.set(form.default_nameserver.join("\n"));
        self.dns_servers.set(form.nameserver.join("\n"));
        self.dns_filter.set(form.fake_ip_filter.join("\n"));
    }

    fn dns_form(&self) -> DnsForm {
        let lines = |s: Signal<String>| s.get_untracked().lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
        DnsForm {
            enhanced_mode: self.dns_enhanced.get_untracked(),
            default_nameserver: lines(self.dns_default),
            nameserver: lines(self.dns_servers),
            fake_ip_filter: lines(self.dns_filter),
        }
    }

    /// The DNS form's state, written into the YAML.
    fn write_dns(&self) {
        let block = match self.dns_mode.get_untracked() {
            DnsMode::Profile => None,
            DnsMode::Form => Some(ot::dns_block(&self.dns_form())),
            DnsMode::Custom => return,
        };
        self.text.update(|t| *t = ot::set_block(t, &ot::DNS_NAMES, block.as_deref()));
        self.shown.set(self.text.get_untracked());
    }

    fn write_rules(&self) {
        let rules: Vec<String> = self.rules.get_untracked().lines().map(str::to_owned).collect();
        let block = ot::rules_block(&rules);
        self.text.update(|t| *t = ot::set_block(t, &ot::RULES_NAMES, block.as_deref()));
        self.shown.set(self.text.get_untracked());
    }
}

pub fn override_page(m: Model) -> impl IntoElement {
    m.reread_settings();
    let saved = std::fs::read_to_string(m.override_file()).unwrap_or_default();
    let state = State {
        tab: signal(Tab::Yaml),
        text: signal(saved.clone()),
        shown: signal(saved.clone()),
        saved: signal(saved),
        status: signal(Status::Idle),
        notes: signal(Vec::new()),
        enabled: signal(m.settings.with_untracked(|s| s.override_enabled)),
        preview: signal(Preview::Loading),
        dns_mode: signal(DnsMode::Profile),
        dns_enhanced: signal(String::new()),
        dns_default: signal(String::new()),
        dns_servers: signal(String::new()),
        dns_filter: signal(String::new()),
        rules: signal(String::new()),
        rules_shown: signal(String::new()),
        rules_custom: signal(false),
    };
    state.load_forms(&m.tr("z.override.rules.examples"));
    // The window keeps this page while it has edits not saved.
    {
        let m = m.clone();
        effect(move || {
            let dirty = state.dirty();
            if m.override_unsaved.get_untracked() != dirty {
                m.override_unsaved.set(dirty);
            }
        });
    }
    view()
        .flex_1()
        .pt(px(30.0))
        .child(controls(m.clone(), state))
        .child(status_line(m.clone(), state))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .mx(px(12.0))
                .mb(px(12.0))
                .bg(z::card())
                .rounded(px(12.0))
                .border_1()
                .border_color(z::base300(0.35))
                .shadow_xs()
                .overflow_hidden()
                .child(dynamic(move || match state.tab.get() {
                    Tab::Yaml => yaml_tab(m.clone(), state).into_element(),
                    Tab::Dns => dns_tab(m.clone(), state).into_element(),
                    Tab::Rules => rules_tab(m.clone(), state).into_element(),
                    Tab::Preview => preview_tab(m.clone(), state).into_element(),
                })),
        )
}

/// A text button (zashboard's `btn btn-sm`; `primary`: the dark one).
fn button(label: impl Fn() -> String + Clone + 'static, primary: bool, enabled: impl Fn() -> bool + Clone + 'static, on_press: impl Fn() + 'static) -> impl IntoElement {
    let (a11y, on) = (label.clone(), enabled.clone());
    view()
        .flex_row()
        .items_center()
        .h(px(30.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .bg(move || if primary { z::primary(1.0) } else { z::base200(1.0) })
        .border_1()
        .border_color(z::base300(0.6))
        .opacity(move || if enabled() { 1.0_f32 } else { 0.45_f32 })
        .label(move || a11y())
        .on_press(move || {
            if on() {
                on_press();
            }
        })
        .child(text(label).text_size(px(13.0)).font_weight(FontWeight::MEDIUM).text_color(move || if primary { z::primary_content() } else { z::text(0.85) }))
}

fn controls(m: Model, state: State) -> impl IntoElement {
    let tab = |m: &Model, t: Tab, key: &'static str| {
        let (m, press_m) = (m.clone(), m.clone());
        segment(move || m.tr(key), move || state.tab.get() == t, move || {
            if t == Tab::Dns || t == Tab::Rules {
                state.load_forms(&press_m.tr("z.override.rules.examples"));
            }
            state.tab.set(t);
        })
        .into_element()
    };
    let tabs = segments(vec![
        tab(&m, Tab::Yaml, "z.override.tab.yaml"),
        tab(&m, Tab::Dns, "z.override.tab.dns"),
        tab(&m, Tab::Rules, "z.override.tab.rules"),
        tab(&m, Tab::Preview, "z.override.tab.preview"),
    ]);
    let idle = move || state.status.get() != Status::Working;
    let (check_m, save_m, switch_m, label_m, revert_m) = (m.clone(), m.clone(), m.clone(), m.clone(), m.clone());
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .px(px(12.0))
        .pb(px(8.0))
        .child(tabs)
        .child(view().flex_1())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .label(move || label_m.tr("z.override.enabled"))
                .on_press(move || toggle_enabled(switch_m.clone(), state))
                .child(text({
                    let m = m.clone();
                    move || m.tr("z.override.enabled")
                })
                .text_size(px(13.0))
                .text_color(z::text(0.75)))
                .child(crate::widgets::switch(move || state.enabled.get(), move || state.status.get() == Status::Working)),
        )
        .child(button({
            let m = m.clone();
            move || m.tr("z.override.check")
        }, false, idle, move || check(check_m.clone(), state)))
        .child(button({
            let m = m.clone();
            move || m.tr("z.override.revert")
        }, false, move || idle() && state.dirty(), move || {
            state.text.set(state.saved.get_untracked());
            state.shown.set(state.saved.get_untracked());
            state.load_forms(&revert_m.tr("z.override.rules.examples"));
            state.status.set(Status::Idle);
        }))
        .child(button({
            let m = m.clone();
            move || m.tr("z.override.save")
        }, true, idle, move || save(save_m.clone(), state)))
}

/// The last outcome (or the draft unsaved) and its notes.
fn status_line(m: Model, state: State) -> impl IntoElement {
    let text_m = m.clone();
    let tone = move || match state.status.get() {
        Status::Error(_) => z::error(),
        Status::Checked | Status::Saved { .. } => z::success(),
        _ => z::text(0.6),
    };
    let line = move || {
        let m = &text_m;
        let outcome = match state.status.get() {
            Status::Idle => String::new(),
            Status::Working => m.tr("z.override.working"),
            Status::Checked => m.tr("z.override.checked"),
            Status::Saved { applied: true } => m.tr("z.override.saved_applied"),
            Status::Saved { applied: false } => m.tr("z.override.saved_later"),
            Status::Error(e) => e,
        };
        let unsaved = (state.dirty() && state.status.get() != Status::Working).then(|| m.tr("z.override.unsaved"));
        [Some(outcome).filter(|o| !o.is_empty()), unsaved].into_iter().flatten().chain(state.notes.get()).collect::<Vec<_>>().join(" · ")
    };
    view()
        .px(px(16.0))
        .pb(px(8.0))
        .child(text(line).text_size(px(12.0)).text_color(tone))
}

fn hint(text_value: String) -> impl IntoElement {
    text(text_value).text_size(px(12.0)).text_color(z::text(0.6))
}

/// A YAML editor (several lines, monospace, no smart quotes).
fn code_input(value: impl Fn() -> String + 'static, on_change: impl Fn(&str) + 'static) -> nsh_core::element::Input {
    input()
        .multiline(true)
        .auto_correct(false)
        .flex_1()
        .min_h(px(0.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(z::base200(1.0))
        .border_1()
        .border_color(z::base300(0.6))
        .font_family("Menlo")
        .text_size(px(12.0))
        .text_color(z::text(1.0))
        .value(value)
        .on_change(move |v: &str| on_change(v))
}

/// A YAML editor of NSH's (highlighting, line numbers, folding), in a
/// frame like the inputs'.
fn yaml_editor(value: impl Fn() -> String + 'static, read_only: bool, diagnostics: impl Fn() -> Vec<EditorDiagnostic> + 'static, on_change: impl Fn(String) + 'static) -> impl IntoElement {
    view()
        .flex_1()
        .min_h(px(0.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(z::base300(0.6))
        .overflow_hidden()
        .child(
            editor()
                .flex_1()
                .language("yaml")
                .tab_size(2)
                .read_only(read_only)
                .value(move || SharedString::from(value()))
                .diagnostics(diagnostics)
                .on_change(move |value: &SharedString| on_change(value.to_string())),
        )
}

/// A check's YAML error, marked where it is in the override.
fn error_marks(state: State) -> Vec<EditorDiagnostic> {
    let Status::Error(message) = state.status.get() else { return Vec::new() };
    let Some((line, column)) = ot::error_position(&message) else { return Vec::new() };
    let mut mark = EditorDiagnostic::default();
    mark.range = EditorRange::new(EditorPosition::new(line, column), EditorPosition::new(line, column + 1));
    mark.message = message.into();
    vec![mark]
}

fn yaml_tab(m: Model, state: State) -> impl IntoElement {
    view()
        .flex_1()
        .gap(px(8.0))
        .p(px(12.0))
        .child(hint(m.tr("z.override.yaml_hint")))
        .child(yaml_editor(move || state.shown.get(), false, move || error_marks(state), move |v| state.text.set(v)))
}

fn field(label: String, value: Signal<String>, on_change: impl Fn() + 'static) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(6.0))
        .child(text(label).text_size(px(12.0)).font_weight(FontWeight::MEDIUM).text_color(z::text(0.75)))
        .child(code_input(move || value.get(), move |v| {
            value.set(v.to_owned());
            on_change();
        }))
}

fn dns_tab(m: Model, state: State) -> impl IntoElement {
    let mode_seg = |m: &Model, mode: DnsMode, key: &'static str| {
        let m = m.clone();
        segment(move || m.tr(key), move || state.dns_mode.get() == mode, move || {
            if state.dns_mode.get_untracked() == DnsMode::Custom {
                return;
            }
            state.dns_mode.set(mode);
            state.write_dns();
        })
        .into_element()
    };
    let enhanced_seg = move |value: &'static str| {
        segment(move || value.to_owned(), move || state.dns_enhanced.get() == value, move || {
            state.dns_enhanced.set(value.to_owned());
            state.write_dns();
        })
        .into_element()
    };
    let (custom_m, form_m, hint_m) = (m.clone(), m.clone(), m.clone());
    view()
        .flex_1()
        .gap(px(10.0))
        .p(px(12.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(segments(vec![mode_seg(&m, DnsMode::Profile, "z.override.dns.profile"), mode_seg(&m, DnsMode::Form, "z.override.dns.form")]))
                .child(text(move || match state.dns_mode.get() {
                    DnsMode::Profile => hint_m.tr("z.override.dns.hint_profile"),
                    DnsMode::Form => hint_m.tr("z.override.dns.hint_form"),
                    DnsMode::Custom => hint_m.tr("z.override.dns.custom"),
                })
                .flex_1()
                .text_size(px(12.0))
                .text_color(z::text(0.6))),
        )
        .child(when(move || state.dns_mode.get() == DnsMode::Custom, move || {
            let m = custom_m.clone();
            view().flex_row().child(button(move || m.tr("z.override.use_form"), false, || true, move || {
                state.dns_mode.set(DnsMode::Form);
                state.fill_dns(&DnsForm::default());
                state.write_dns();
            }))
        }))
        .child(when(move || state.dns_mode.get() == DnsMode::Form, move || {
            let m = form_m.clone();
            view()
                .flex_1()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(text(m.tr("z.override.dns.mode")).text_size(px(12.0)).font_weight(FontWeight::MEDIUM).text_color(z::text(0.75)))
                        .child(segments(vec![enhanced_seg("fake-ip"), enhanced_seg("redir-host")])),
                )
                .child(
                    view()
                        .flex_1()
                        .flex_row()
                        .gap(px(10.0))
                        .child(field(m.tr("z.override.dns.default_nameserver"), state.dns_default, move || state.write_dns()))
                        .child(field(m.tr("z.override.dns.nameserver"), state.dns_servers, move || state.write_dns()))
                        .child(field(m.tr("z.override.dns.fake_ip_filter"), state.dns_filter, move || state.write_dns())),
                )
        }))
}

fn rules_tab(m: Model, state: State) -> impl IntoElement {
    let (custom_m, hint_m) = (m.clone(), m.clone());
    view()
        .flex_1()
        .gap(px(8.0))
        .p(px(12.0))
        .child(text(move || if state.rules_custom.get() { hint_m.tr("z.override.rules.custom") } else { hint_m.tr("z.override.rules.hint") }).text_size(px(12.0)).text_color(z::text(0.6)))
        .child(dynamic(move || {
            if state.rules_custom.get() {
                let m = custom_m.clone();
                view()
                    .flex_row()
                    .child(button(move || m.tr("z.override.use_form"), false, || true, move || {
                        state.rules_custom.set(false);
                        state.set_rules(String::new());
                        state.write_rules();
                    }))
                    .into_element()
            } else {
                // YAML's highlighting: the `#` lines read as comments.
                yaml_editor(move || state.rules_shown.get(), false, Vec::new, move |v| {
                    state.rules.set(v);
                    state.write_rules();
                })
                .into_element()
            }
        }))
}

fn preview_tab(m: Model, state: State) -> impl IntoElement {
    state.preview.set(Preview::Loading);
    {
        let m = m.clone();
        let text = state.text.get_untracked();
        spawn(async move {
            let result = m.check_override_draft(text, true).await;
            state.preview.set(match result {
                Ok(built) => Preview::Ready { notes: notes(&m, &built), yaml: built.yaml.unwrap_or_default() },
                Err(e) => Preview::Failed(e),
            });
        });
    }
    let (body_m, hint_m) = (m.clone(), m);
    view()
        .flex_1()
        .gap(px(8.0))
        .p(px(12.0))
        .child(hint(hint_m.tr("z.override.preview.hint")))
        .child(dynamic(move || match state.preview.get() {
            Preview::Loading => hint(body_m.tr("z.override.preview.loading")).into_element(),
            Preview::Failed(e) => text(e).text_size(px(12.0)).text_color(z::error()).into_element(),
            Preview::Ready { yaml, notes } => view()
                .flex_1()
                .gap(px(8.0))
                .children((!notes.is_empty()).then(|| hint(notes.join(" · "))))
                .child(yaml_editor(move || yaml.clone(), true, Vec::new, |_| {}))
                .into_element(),
        }))
}

/// What a check reports besides passing: the panel's keys it ignored,
/// what MihoBar added, the profile it ran over.
fn notes(m: &Model, built: &crate::runtime::Built) -> Vec<String> {
    let mut out = Vec::new();
    if !built.ignored.is_empty() {
        out.push(m.tr_args("z.override.ignored", &[&built.ignored.join(", ")]));
    }
    if !built.fallbacks.is_empty() {
        out.push(m.tr_args("z.override.fallbacks", &[&built.fallbacks.join(", ")]));
    }
    match m.selected_config_name() {
        Some(name) => out.push(m.tr_args("z.override.profile", &[&m.profile_label(&name)])),
        None => out.push(m.tr("z.override.no_profile")),
    }
    out
}

fn check(m: Model, state: State) {
    state.status.set(Status::Working);
    state.notes.set(Vec::new());
    let text = state.text.get_untracked();
    spawn(async move {
        match m.check_override_draft(text, false).await {
            Ok(built) => {
                state.notes.set(notes(&m, &built));
                state.status.set(Status::Checked);
            }
            Err(e) => state.status.set(Status::Error(e)),
        }
    });
}

/// Checks the draft, saves it (then it is `override.yaml`) and asks the
/// panel's process to apply it.
fn save(m: Model, state: State) {
    state.status.set(Status::Working);
    state.notes.set(Vec::new());
    let text = state.text.get_untracked();
    spawn(async move {
        let built = match m.check_override_draft(text.clone(), false).await {
            Ok(built) => built,
            Err(e) => {
                state.status.set(Status::Error(e));
                return;
            }
        };
        state.notes.set(notes(&m, &built));
        let path = m.override_file();
        let tmp = path.with_extension("yaml.tmp");
        if let Err(e) = std::fs::write(&tmp, &text).and_then(|_| std::fs::rename(&tmp, &path)) {
            state.status.set(Status::Error(e.to_string()));
            return;
        }
        state.saved.set(text);
        state.status.set(match m.ask_panel(crate::ipc::APPLY_OVERRIDES, serde_json::Value::Null).await {
            Ok(v) => Status::Saved { applied: v.get("applied").and_then(serde_json::Value::as_bool).unwrap_or(false) },
            Err(e) => Status::Error(m.tr_args("z.override.not_applied", &[&e])),
        });
    });
}

fn toggle_enabled(m: Model, state: State) {
    if state.status.get_untracked() == Status::Working {
        return;
    }
    let on = !state.enabled.get_untracked();
    state.status.set(Status::Working);
    spawn(async move {
        match m.ask_panel(crate::ipc::SET_OVERRIDE_ENABLED, serde_json::Value::Bool(on)).await {
            Ok(v) => {
                state.enabled.set(on);
                // This process checks drafts with the panel's settings.
                m.settings.update(|s| s.override_enabled = on);
                state.status.set(Status::Saved { applied: v.get("applied").and_then(serde_json::Value::as_bool).unwrap_or(false) });
            }
            Err(e) => state.status.set(Status::Error(m.tr_args("z.override.not_applied", &[&e]))),
        }
    });
}
