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
use crate::override_text::{self as ot, DnsValues, Kind};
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
    /// The DNS form's values (a key not there: the profile's).
    dns: Signal<DnsValues>,
    rules: Signal<String>,
    /// The rules editor's copy, set only as the form reads the YAML (as
    /// `shown` is the YAML editor's).
    rules_shown: Signal<String>,
    rules_custom: Signal<bool>,
    /// The selected profile's own `dns:` block (none: it has none), and
    /// the form's keys in it (the fields' hints).
    profile_dns: Signal<Option<String>>,
    profile_values: Signal<DnsValues>,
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
                self.dns.set(DnsValues::new());
            }
            Ok(Some(values)) => {
                self.dns_mode.set(DnsMode::Form);
                self.dns.set(values);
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

    /// A DNS key's value in the form ("": the profile's).
    fn dns_value(&self, key: &str) -> String {
        self.dns.with(|v| v.get(key).cloned().unwrap_or_default())
    }

    /// Sets a DNS key ("": back to the profile's) and writes the form.
    fn set_dns(&self, key: &str, value: String) {
        self.dns.update(|v| {
            if value.is_empty() {
                v.remove(key);
            } else {
                v.insert(key.to_owned(), value);
            }
        });
        self.write_dns();
    }

    fn set_rules(&self, rules: String) {
        self.rules.set(rules.clone());
        self.rules_shown.set(rules);
    }

    /// The DNS form's state, written into the YAML.
    fn write_dns(&self) {
        let block = match self.dns_mode.get_untracked() {
            DnsMode::Profile => None,
            // Nothing set: the profile's DNS, no block.
            DnsMode::Form => self.dns.with(ot::dns_block),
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
    let profile_dns = m
        .selected_config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| ot::profile_dns_block(&text).map(str::to_owned));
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
        dns: signal(DnsValues::new()),
        rules: signal(String::new()),
        rules_shown: signal(String::new()),
        rules_custom: signal(false),
        profile_dns: signal(profile_dns.clone()),
        profile_values: signal(profile_dns.as_deref().map(|b| ot::parse_dns_block(b).0).unwrap_or_default()),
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
        .child(off_banner(m.clone(), state))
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

/// While the override is off: what is saved does not apply, and a way to
/// turn it on.
fn off_banner(m: Model, state: State) -> impl IntoElement {
    when(move || !state.enabled.get(), move || {
        let (text_m, button_m, press_m) = (m.clone(), m.clone(), m.clone());
        view()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .mx(px(12.0))
            .mb(px(8.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .bg(z::warning().opacity(0.14))
            .child(text(move || text_m.tr("z.override.off_banner")).flex_1().text_size(px(12.0)).text_color(z::text(0.8)))
            .child(button(move || button_m.tr("z.override.turn_on"), false, move || state.status.get() != Status::Working, move || toggle_enabled(press_m.clone(), state)))
    })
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

/// A list field of the DNS form (`key`): a line an item, a few lines high;
/// empty, it shows what the profile has.
fn list_field(m: &Model, state: State, key: &'static str) -> impl IntoElement {
    view()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(4.0))
        // In a column: the label, its key under it (no room beside it).
        .child(text(m.tr(&format!("z.override.dns.k.{key}"))).text_size(px(12.0)).font_weight(FontWeight::MEDIUM).text_color(z::text(0.8)))
        .child(text(key).font_family("Menlo").text_size(px(11.0)).text_color(z::text(0.45)))
        // A fixed height (the input fills a box; it does not take one).
        .child(
            view().h(px(104.0)).child(
                code_input(move || state.dns_value(key), move |v| state.set_dns(key, v.to_owned()))
                    .placeholder(keep_hint(m, state, key, true)),
            ),
        )
}

/// A key's label: what it does, and its YAML name.
fn field_label(m: &Model, key: &'static str) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(text(m.tr(&format!("z.override.dns.k.{key}"))).text_size(px(12.0)).font_weight(FontWeight::MEDIUM).text_color(z::text(0.8)))
        .child(text(key).font_family("Menlo").text_size(px(11.0)).text_color(z::text(0.45)))
}

/// What an empty field means: the profile's value (shown), or none.
fn keep_hint(m: &Model, state: State, key: &str, lines: bool) -> String {
    let value = state.profile_values.with(|v| v.get(key).cloned());
    match value {
        Some(v) if lines => format!("{}\n{}", m.tr("z.override.dns.keep"), v),
        Some(v) => format!("{} {}", m.tr("z.override.dns.keep"), v.replace('\n', ", ")),
        None => m.tr("z.override.dns.keep_none"),
    }
}

/// A one-line text field (`listen`, `fake-ip-range`).
fn text_row(m: &Model, state: State, key: &'static str) -> impl IntoElement {
    row(m, key).child(
        input()
            .w(px(260.0))
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(7.0))
            .bg(z::base200(1.0))
            .border_1()
            .border_color(z::base300(0.6))
            .font_family("Menlo")
            .text_size(px(12.0))
            .text_color(z::text(1.0))
            .auto_correct(false)
            .value(move || state.dns_value(key))
            .on_change(move |v: &str| state.set_dns(key, v.trim().to_owned()))
            .placeholder(keep_hint(m, state, key, false)),
    )
}

/// A row: the key's label, then its control.
fn row(m: &Model, key: &'static str) -> View {
    view().flex_row().items_center().gap(px(12.0)).min_h(px(32.0)).child(view().w(px(380.0)).child(field_label(m, key)))
}

/// One of a key's values, or the profile's (the first segment, naming it).
fn choice_row(m: &Model, state: State, key: &'static str) -> impl IntoElement {
    let options: Vec<(String, String)> = match ot::kind_of(key) {
        Some(Kind::Choice(values)) => values.iter().map(|v| (v.to_string(), v.to_string())).collect(),
        _ => vec![("true".into(), m.tr("z.override.dns.on")), ("false".into(), m.tr("z.override.dns.off"))],
    };
    let profile = state.profile_values.with(|v| v.get(key).cloned());
    let keep = match profile {
        Some(v) => {
            let shown = options.iter().find(|(o, _)| *o == v).map_or(v.clone(), |(_, l)| l.clone());
            format!("{} ({shown})", m.tr("z.override.dns.keep_short"))
        }
        None => m.tr("z.override.dns.keep_short"),
    };
    let mut segs = vec![segment(move || keep.clone(), move || state.dns_value(key).is_empty(), move || state.set_dns(key, String::new())).into_element()];
    for (value, label) in options {
        let v = value.clone();
        segs.push(segment(move || label.clone(), move || state.dns_value(key) == v, move || state.set_dns(key, value.clone())).into_element());
    }
    row(m, key).child(segments(segs))
}

fn section(title: String) -> impl IntoElement {
    text(title).text_size(px(13.0)).font_weight(FontWeight::SEMIBOLD).text_color(z::text(0.9)).pt(px(6.0))
}

fn dns_tab(m: Model, state: State) -> impl IntoElement {
    let mode_seg = |m: &Model, mode: DnsMode, key: &'static str| {
        let m = m.clone();
        segment(move || m.tr(key), move || state.dns_mode.get() == mode, move || {
            let current = state.dns_mode.get_untracked();
            if current == DnsMode::Custom || current == mode {
                return;
            }
            state.dns_mode.set(mode);
            state.write_dns();
        })
        .into_element()
    };
    let (custom_m, form_m, hint_m, profile_m) = (m.clone(), m.clone(), m.clone(), m.clone());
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
        .child(when(move || state.dns_mode.get() == DnsMode::Profile, move || {
            let m = profile_m.clone();
            // What the profile has, as it writes it.
            match state.profile_dns.get() {
                Some(block) => view()
                    .flex_1()
                    .gap(px(6.0))
                    .child(hint(m.tr("z.override.dns.profile_shows")))
                    .child(yaml_editor(move || block.clone(), true, Vec::new, |_| {}))
                    .into_element(),
                None => hint(m.tr("z.override.dns.profile_none")).into_element(),
            }
        }))
        .child(when(move || state.dns_mode.get() == DnsMode::Custom, move || {
            let m = custom_m.clone();
            view().flex_row().child(button(move || m.tr("z.override.use_form"), false, || true, move || {
                state.dns_mode.set(DnsMode::Form);
                state.dns.set(DnsValues::new());
                state.write_dns();
            }))
        }))
        .child(when(move || state.dns_mode.get() == DnsMode::Form, move || dns_form(form_m.clone(), state)))
}

/// The custom DNS form: every key mihomo's DNS has but `fallback-filter`,
/// each empty (the profile's) until set.
fn dns_form(m: Model, state: State) -> impl IntoElement {
    let respect_m = m.clone();
    // `respect-rules` needs `proxy-server-nameserver` (mihomo's DNS page).
    let respect_warning = move || {
        let on = state.dns_value("respect-rules") == "true" || (state.dns_value("respect-rules").is_empty() && state.profile_values.with(|v| v.get("respect-rules").is_some_and(|r| r == "true")));
        let has = !state.dns_value("proxy-server-nameserver").is_empty() || state.profile_values.with(|v| v.contains_key("proxy-server-nameserver"));
        on && !has
    };
    scroll().flex_1().child(
        view()
            .gap(px(8.0))
            .pb(px(12.0))
            .child(hint(m.tr("z.override.dns.empty_keeps")))
            .child(section(m.tr("z.override.dns.sec.basic")))
            .child(choice_row(&m, state, "enhanced-mode"))
            .child(text_row(&m, state, "fake-ip-range"))
            .child(choice_row(&m, state, "ipv6"))
            .child(choice_row(&m, state, "respect-rules"))
            .child(when(respect_warning, move || text(respect_m.tr("z.override.dns.respect_warn")).text_size(px(12.0)).text_color(z::warning())))
            .child(choice_row(&m, state, "use-hosts"))
            .child(choice_row(&m, state, "use-system-hosts"))
            .child(choice_row(&m, state, "prefer-h3"))
            .child(choice_row(&m, state, "cache-algorithm"))
            .child(text_row(&m, state, "listen"))
            .child(section(m.tr("z.override.dns.sec.upstream")))
            .child(view().flex_row().gap(px(10.0)).child(list_field(&m, state, "default-nameserver")).child(list_field(&m, state, "nameserver")).child(list_field(&m, state, "fallback")))
            .child(view().flex_row().gap(px(10.0)).child(list_field(&m, state, "proxy-server-nameserver")).child(list_field(&m, state, "direct-nameserver")))
            .child(choice_row(&m, state, "direct-nameserver-follow-policy"))
            .child(section(m.tr("z.override.dns.sec.policy")))
            .child(hint(m.tr("z.override.dns.policy_hint")))
            .child(view().flex_row().gap(px(10.0)).child(list_field(&m, state, "nameserver-policy")).child(list_field(&m, state, "proxy-server-nameserver-policy")))
            .child(section(m.tr("z.override.dns.sec.fakeip")))
            .child(choice_row(&m, state, "fake-ip-filter-mode"))
            .child(hint(m.tr("z.override.dns.filter_hint")))
            .child(view().flex_row().child(list_field(&m, state, "fake-ip-filter")))
            .child(hint(m.tr("z.override.dns.yaml_only"))),
    )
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
