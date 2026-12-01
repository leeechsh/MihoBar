//! The settings tab (ClashBar's `SystemTabView`): basic settings, core
//! settings, proxy ports and maintenance.

use std::rc::Rc;

use nsh_core::element::desktop::{MenuItem, popup_menu};
use nsh_core::element::{ImageSrc, input};
use nsh_core::prelude::*;

use crate::icons;
use crate::model::{Model, run_root};
use crate::settings::{AppLanguage, AppearanceMode, StatusBarDisplayMode};
use crate::settings_core::{self, Feedback, TaskState};
use crate::style::{self, font};
use crate::widgets;

fn icon_view(src: String, size: f32, color: impl Fn() -> AdaptiveColor + 'static) -> impl IntoElement {
    image(ImageSrc::from(src)).w(px(size)).h(px(size)).tint_color(move || color())
}

/// A card's title (System Settings' section title, inside the group).
fn card_header(_icon: String, title: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .px(px(style::SPACE6))
        .pt(px(style::SPACE4))
        .pb(px(style::SPACE2))
        .child(
            text(title)
                .text_size(px(font::CALLOUT))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(style::secondary_label()),
        )
}

/// A row's colored icon tile and title.
fn row_label(icon: String, title: impl Fn() -> String + 'static) -> impl IntoElement {
    let color = widgets::tile_color(&icon);
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(widgets::tile_sized(icon, color, 20.0))
        .child(text(title).text_size(px(font::BODY)).text_color(style::primary_label()))
}

/// A switch (AppKit's `NSSwitch`).
pub(crate) fn switch(on: impl Fn() -> bool + Clone + 'static, disabled: impl Fn() -> bool + Clone + 'static) -> impl IntoElement {
    widgets::switch(on, disabled)
}

fn toggle_row(
    icon: String,
    title: impl Fn() -> String + 'static,
    on: impl Fn() -> bool + Clone + 'static,
    disabled: impl Fn() -> bool + Clone + 'static,
    set: impl Fn(bool) + 'static,
) -> impl IntoElement {
    let (on1, d1) = (on.clone(), disabled.clone());
    view()
        .flex_row()
        .items_center()
        .px(px(style::SPACE6))
        .min_h(px(34.0))
        .rounded(px(style::ROW_RADIUS))
        .hover(|s| s.bg(style::fill(0.04)))
        .on_press(move || {
            if !d1() {
                set(!on1());
            }
        })
        .child(row_label(icon, title))
        .child(view().flex_1())
        .child(switch(on, disabled))
}

/// A row whose value is chosen from a menu (ClashBar's `settingsSelectionRow`).
fn selection_row<T: Copy + PartialEq + 'static>(
    m: &Model,
    icon: String,
    title_key: &'static str,
    options: &'static [T],
    current: impl Fn() -> T + 'static,
    label: impl Fn(&Model, T) -> String + Clone + 'static,
    on_select: impl Fn(T) + Clone + 'static,
) -> impl IntoElement {
    let current = Rc::new(current);
    let title_m = m.clone();
    let value_m = m.clone();
    let menu_m = m.clone();
    let (value_label, menu_label) = (label.clone(), label);
    let value_current = current.clone();
    view()
        .flex_row()
        .items_center()
        .px(px(style::SPACE6))
        .min_h(px(34.0))
        .child(row_label(icon, move || title_m.tr(title_key)))
        .child(view().flex_1())
        .child(
            widgets::popup_face(move || value_label(&value_m, value_current()))
                .on_press(move || {
                    let selected = current();
                    let items = options
                        .iter()
                        .map(|&o| {
                            let on_select = on_select.clone();
                            MenuItem::new(menu_label(&menu_m, o)).checked(o == selected).on_select(move || on_select(o))
                        })
                        .collect();
                    let _ = popup_menu(items);
                }),
        )
}

/// A port field: the port MihoBar keeps and lays over the config, or,
/// left empty, the config's own port as the core reports it (its
/// placeholder; "Off" for 0).
fn port_row(m: &Model, key: &'static str, label_key: &'static str, icon: String) -> impl IntoElement {
    let (title_m, value_m, edit_m, hint_m) = (m.clone(), m.clone(), m.clone(), m.clone());
    view()
        .flex_row()
        .items_center()
        .px(px(style::SPACE6))
        .min_h(px(34.0))
        .child(row_label(icon, move || title_m.tr(label_key)))
        .child(view().flex_1())
        .child(
            input()
                .w(px(84.0))
                .h(px(22.0))
                .px(px(style::SPACE6))
                .rounded(px(6.0))
                .bg(style::control_track())
                .value(move || settings_core::port_value(&value_m.core_settings(), key).to_owned())
                .on_change(move |v: &str| edit_m.edit_port(key, v.to_owned()))
                .placeholder(move || {
                    let live = hint_m.runtime_config.with(|r| match key {
                        "port" => r.port,
                        "socks-port" => r.socks_port,
                        "mixed-port" => r.mixed_port,
                        "redir-port" => r.redir_port,
                        _ => r.tproxy_port,
                    });
                    match live.filter(|p| *p > 0) {
                        Some(p) if hint_m.is_live() => p.to_string(),
                        _ => hint_m.tr("ui.placeholder.port"),
                    }
                })
                .text_size(px(font::BODY))
                .text_right()
                .text_color(style::primary_label()),
        )
}

fn action_button(label: impl Fn() -> String + 'static, icon: impl Fn() -> String + 'static, tint: impl Fn() -> AdaptiveColor + 'static, on_press: impl Fn() + 'static) -> impl IntoElement {
    widgets::push_button(label, icon, tint, on_press)
}

fn card() -> View {
    widgets::card().pb(px(style::SPACE4))
}

/// The settings tab (ClashBar's): basic settings with the bypass list,
/// then the core's settings, ports and maintenance.
pub fn settings_tab(m: Model) -> impl IntoElement {
    let basic = {
        let (l1, l2, a1, a2, a3) = (m.clone(), m.clone(), m.clone(), m.clone(), m.clone());
        card()
            .child(card_header(icons::sliders(), {
                let m = m.clone();
                move || m.tr("ui.section.basic_settings")
            }))
            .child(toggle_row(
                icons::person_check(),
                {
                    let m = m.clone();
                    move || m.tr("ui.settings.launch_at_login")
                },
                move || l1.launch_at_login.get(),
                || false,
                move |on| {
                    let m = l2.clone();
                    run_root(async move { m.apply_launch_at_login(on).await });
                },
            ))
            .child(toggle_row(
                icons::power_circle(),
                {
                    let m = m.clone();
                    move || m.tr("ui.settings.auto_start_core")
                },
                move || a1.settings.with(|s| s.auto_start_core),
                || false,
                move |on| a2.settings.update(|s| s.auto_start_core = on),
            ))
            .child(selection_row(
                &m,
                icons::menubar(),
                "ui.settings.menu_bar_style",
                &[StatusBarDisplayMode::IconAndSpeed, StatusBarDisplayMode::IconOnly, StatusBarDisplayMode::SpeedOnly],
                {
                    let m = m.clone();
                    move || m.settings.with(|s| s.status_bar_display_mode)
                },
                |m, mode| {
                    m.tr(match mode {
                        StatusBarDisplayMode::IconAndSpeed => "ui.settings.display_mode.icon_and_speed",
                        StatusBarDisplayMode::IconOnly => "ui.settings.display_mode.icon_only",
                        StatusBarDisplayMode::SpeedOnly => "ui.settings.display_mode.speed_only",
                    })
                },
                {
                    let m = m.clone();
                    move |mode| m.settings.update(|s| s.status_bar_display_mode = mode)
                },
            ))
            .child(selection_row(
                &m,
                icons::book(),
                "ui.settings.language",
                &[AppLanguage::System, AppLanguage::ZhHans, AppLanguage::En],
                {
                    let m = m.clone();
                    move || m.settings.with(|s| s.ui_language)
                },
                |m, l| {
                    m.tr(match l {
                        AppLanguage::System => "ui.language.system",
                        AppLanguage::ZhHans => "ui.language.zh_hans",
                        AppLanguage::En => "ui.language.en",
                    })
                },
                {
                    let m = m.clone();
                    move |l| m.settings.update(|s| s.ui_language = l)
                },
            ))
            .child(selection_row(
                &m,
                icons::half_circle(),
                "ui.settings.appearance",
                &[AppearanceMode::System, AppearanceMode::Light, AppearanceMode::Dark],
                move || a3.settings.with(|s| s.appearance_mode),
                |m, a| {
                    m.tr(match a {
                        AppearanceMode::System => "ui.settings.appearance.system",
                        AppearanceMode::Light => "ui.settings.appearance.light",
                        AppearanceMode::Dark => "ui.settings.appearance.dark",
                    })
                },
                {
                    let m = m.clone();
                    move |a| m.settings.update(|s| s.appearance_mode = a)
                },
            ))
    };
    view()
        .gap(px(style::SPACE6))
        .child(feedback_banner(m.clone()))
        .child(basic.child(log_level_row(&m)).child(update_rows(&m)).child(kill_switch_row(&m)).child(exceptions_section(m.clone())))
        .child(core_sections(m))
}


/// The core's settings, its ports and maintenance.
fn core_sections(m: Model) -> impl IntoElement {
    // Core settings.
    let core = {
        let syncing = {
            let m = m.clone();
            move || m.settings_syncing.with(|s| s.is_some())
        };
        let toggle = |icon: String, key: &'static str, title_key: &'static str, get: fn(&crate::settings::CoreSettings) -> bool| {
            let (t, g, s) = (m.clone(), m.clone(), m.clone());
            toggle_row(icon, move || t.tr(title_key), move || get(&g.core_settings()), syncing.clone(), move |on| {
                let m = s.clone();
                run_root(async move { m.set_core_bool(key, on).await });
            })
        };
        card()
            .child(card_header(icons::gears(), {
                let m = m.clone();
                move || m.tr("ui.section.core_settings")
            }))
            .child(toggle(icons::network(), "allow-lan", "ui.settings.allow_lan", |s| s.allow_lan))
            .child(toggle(icons::globe(), "ipv6", "ui.settings.ipv6", |s| s.ipv6))
            .child(toggle(icons::nodes_graph(), "tcp-concurrent", "ui.settings.tcp_concurrent", |s| s.tcp_concurrent))
    };

    // Proxy ports.
    let port_icons = [icons::network(), icons::wave(), icons::merge(), icons::turn_right(), icons::shield()];
    let ports = card()
        .child(card_header(icons::nodes_graph(), {
            let m = m.clone();
            move || m.tr("ui.section.proxy_ports")
        }))
        .child(
            view().children(
                settings_core::PORT_FIELDS
                    .iter()
                    .zip(port_icons)
                    .map(|(&(key, label), icon)| port_row(&m, key, label, icon))
                    .collect::<Vec<_>>(),
            ),
        )
        // The terminal's proxy variables for these ports (moved here from
        // the panel: most users never need it, issue #1).
        .child(
            view()
                .flex_row()
                .items_center()
                .px(px(style::SPACE6))
                .min_h(px(34.0))
                .child(row_label(icons::terminal(), {
                    let m = m.clone();
                    move || m.tr("ui.quick.copy_terminal")
                }))
                .child(view().flex_1())
                .child(crate::ui_proxy::copy_command_pill(&m)),
        );

    // Maintenance.
    let maintenance = {
        let (f1, f2, g1, g2, g3, d1) = (m.clone(), m.clone(), m.clone(), m.clone(), m.clone(), m.clone());
        card()
            .child(card_header(icons::wrench(), {
                let m = m.clone();
                move || m.tr("ui.section.maintenance")
            }))
            .child(
                view()
                    .gap(px(style::SPACE4))
                    .px(px(style::SPACE4))
                    .py(px(style::SPACE4))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(style::SPACE6))
                            .child(action_button(
                                {
                                    let m = m.clone();
                                    move || m.tr("ui.action.flush_fakeip_cache")
                                },
                                icons::drive_minus,
                                style::secondary_label,
                                move || {
                                    let m = f1.clone();
                                    run_root(async move { m.flush_fakeip_cache().await });
                                },
                            ))
                            .child(action_button(
                                {
                                    let m = m.clone();
                                    move || m.tr("ui.action.flush_dns_cache")
                                },
                                icons::shield_network,
                                style::secondary_label,
                                move || {
                                    let m = f2.clone();
                                    run_root(async move { m.flush_dns_cache().await });
                                },
                            )),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap(px(style::SPACE6))
                            .child(action_button(
                                {
                                    let m = m.clone();
                                    move || m.tr("ui.action.update_geo_database")
                                },
                                move || match g1.geo_update.get() {
                                    TaskState::Running => icons::timer(),
                                    TaskState::Succeeded => icons::checkmark_circle_fill(),
                                    TaskState::Failed(_) => icons::warning_triangle(),
                                    _ => icons::arrow_down_circle_line(),
                                },
                                move || match g2.geo_update.get() {
                                    TaskState::Succeeded => style::positive(),
                                    TaskState::Failed(_) => style::negative(),
                                    _ => style::secondary_label(),
                                },
                                move || {
                                    if g3.is_live_untracked() {
                                        let m = g3.clone();
                                        run_root(async move { m.upgrade_geo().await });
                                    }
                                },
                            ))
                            .child(action_button(
                                {
                                    let m = m.clone();
                                    move || m.tr("ui.action.open_core_directory")
                                },
                                icons::folder,
                                style::secondary_label,
                                move || d1.show_core_dir(),
                            )),
                    ),
            )
    };

    view().gap(px(style::SPACE6)).child(core).child(ports).child(maintenance)
}
/// The core's log level (a basic setting, as in ClashBar).
/// Automatic updates: one row whose menu ticks MihoBar and the core apart
/// (the versions, checks and updates by hand are in the panel's footer).
/// MihoBar ticked: checked at launch and daily, NSH's window offering a
/// newer one; the core ticked: a newer one installs by itself. Unticked:
/// only by hand.
fn update_rows(m: &Model) -> impl IntoElement + use<> {
    use crate::settings::CoreUpdateMode;
    let m = m.clone();
    let (title_m, value_m, menu_m) = (m.clone(), m.clone(), m.clone());
    let app_on = |m: &Model| m.settings.with(|s| s.auto_check_updates);
    let core_on = |m: &Model| m.settings.with(|s| s.core_updates()) == CoreUpdateMode::Auto;
    view()
        .flex_row()
        .items_center()
        .px(px(style::SPACE6))
        .min_h(px(34.0))
        .child(row_label(icons::arrow_down_circle_line(), move || title_m.tr("ui.updates.auto")))
        .child(view().flex_1())
        .child(
            widgets::popup_face(move || {
                let m = &value_m;
                match (app_on(m), core_on(m)) {
                    (true, true) => m.tr("ui.updates.auto.both"),
                    (true, false) => m.tr("ui.updates.auto.app"),
                    (false, true) => m.tr("ui.updates.auto.core"),
                    (false, false) => m.tr("ui.updates.auto.off"),
                }
            })
            .on_press(move || {
                let m = menu_m.clone();
                let (app, core) = (m.settings.with_untracked(|s| s.auto_check_updates), m.settings.with_untracked(|s| s.core_updates()) == CoreUpdateMode::Auto);
                let (app_m, core_m) = (m.clone(), m.clone());
                let items = vec![
                    MenuItem::new(m.tr("ui.updates.auto.app")).checked(app).on_select(move || app_m.settings.update(|s| s.auto_check_updates = !app)),
                    MenuItem::new(m.tr("ui.updates.auto.core")).checked(core).on_select(move || {
                        core_m.settings.update(|s| s.core_update_mode = Some(if core { CoreUpdateMode::Manual } else { CoreUpdateMode::Auto }))
                    }),
                ];
                let _ = popup_menu(items);
            }),
        )
}

/// The kill switch: off (the default), on an unexpected exit, or always;
/// the LAN let through or not (`killswitch`).
fn kill_switch_row(m: &Model) -> impl IntoElement + use<> {
    use crate::settings::KillSwitchMode;
    let m = m.clone();
    let label = |m: &Model, mode: KillSwitchMode| {
        m.tr(match mode {
            KillSwitchMode::Off => "ui.killswitch.off",
            KillSwitchMode::OnUnexpectedExit => "ui.killswitch.on_exit",
            KillSwitchMode::Always => "ui.killswitch.always",
        })
    };
    let (title_m, value_m, menu_m) = (m.clone(), m.clone(), m.clone());
    view()
        .flex_row()
        .items_center()
        .px(px(style::SPACE6))
        .min_h(px(34.0))
        .child(row_label(icons::shield(), move || title_m.tr("ui.killswitch.title")))
        .child(view().flex_1())
        .child(
            widgets::popup_face(move || label(&value_m, value_m.settings.with(|s| s.kill_switch)))
                .on_press(move || {
                    let m = menu_m.clone();
                    let (current, lan) = m.settings.with_untracked(|s| (s.kill_switch, s.kill_switch_allow_lan));
                    let mut items: Vec<MenuItem> = [KillSwitchMode::Off, KillSwitchMode::OnUnexpectedExit, KillSwitchMode::Always]
                        .into_iter()
                        .map(|mode| {
                            let m2 = m.clone();
                            MenuItem::new(label(&m, mode)).checked(current == mode).on_select(move || m2.set_kill_switch_mode(mode))
                        })
                        .collect();
                    if current != KillSwitchMode::Off {
                        let lan_m = m.clone();
                        items.push(MenuItem::separator());
                        items.push(MenuItem::new(m.tr("ui.killswitch.allow_lan")).checked(lan).on_select(move || lan_m.set_kill_switch_allow_lan(!lan)));
                    }
                    let _ = popup_menu(items);
                }),
        )
}

/// While the kill switch blocks the internet (the core not running) or is
/// paused: why, and the way out.
pub(crate) fn kill_switch_banner(m: Model) -> impl IntoElement {
    let shown = {
        let m = m.clone();
        move || m.kill_switch_blocking() || (m.settings.with(|s| s.kill_switch) != crate::settings::KillSwitchMode::Off && m.kill_switch_paused_until.get().is_some())
    };
    when(shown, move || {
        let (text_m, start_m, pause_m, paused_m) = (m.clone(), m.clone(), m.clone(), m.clone());
        let paused = move || paused_m.kill_switch_paused_until.get().is_some();
        let p1 = paused.clone();
        view()
            .gap(px(style::SPACE4))
            .px(px(style::SPACE8))
            .py(px(style::SPACE6))
            .rounded(px(style::CORNER_RADIUS))
            .bg(style::warning().opacity(0.14))
            .child(
                text(move || match text_m.kill_switch_paused_until.get() {
                    Some(until) => text_m.tr_args("ui.killswitch.paused", &[&crate::format::clock_time(until)]),
                    None => text_m.tr("ui.killswitch.blocked"),
                })
                .text_size(px(font::CAPTION))
                .text_color(style::primary_label()),
            )
            .child(dynamic(move || {
                if p1() {
                    let m = pause_m.clone();
                    view().flex_row().child(widgets::push_button(
                        { let m = m.clone(); move || m.tr("ui.killswitch.resume") },
                        icons::shield,
                        style::info,
                        move || m.resume_kill_switch(),
                    )).into_element()
                } else {
                    let (a, b) = (start_m.clone(), pause_m.clone());
                    view()
                        .flex_row()
                        .gap(px(style::SPACE4))
                        .child(widgets::push_button(
                            { let a = a.clone(); move || a.tr("app.primary.start") },
                            icons::shield,
                            style::positive,
                            move || {
                                let m = a.clone();
                                run_root(async move { m.start_core(crate::model::StartTrigger::Manual).await });
                            },
                        ))
                        .child(widgets::push_button({ let b = b.clone(); move || b.tr("ui.killswitch.pause") }, icons::shield, style::warning, move || b.pause_kill_switch()))
                        .into_element()
                }
            }))
    })
}

fn log_level_row(m: &Model) -> impl IntoElement + use<> {
    let m = m.clone();
    view().child(selection_row(
        &m,
        icons::text_alignleft(),
        "ui.settings.log_level",
        &crate::data::LOG_LEVELS,
        {
            let m = m.clone();
            move || {
                let level = m.core_settings().log_level;
                crate::data::LOG_LEVELS.iter().copied().find(|l| *l == level).unwrap_or("info")
            }
        },
        |_, l| l.to_owned(),
        {
            let m = m.clone();
            move |l: &'static str| {
                let m = m.clone();
                run_root(async move { m.set_core_log_level(l).await });
            }
        },
    ))
}


/// Feedback over the cards (ClashBar's `settingsFeedbackBanner`).
pub(crate) fn feedback_banner(m: Model) -> impl IntoElement {
    let feedback_m = m.clone();
    when(
        {
            let m = m.clone();
            move || m.settings_feedback.with(|f| f.is_some())
        },
        move || {
            let m = feedback_m.clone();
            let is_error = {
                let m = m.clone();
                move || matches!(m.settings_feedback.get(), Some(Feedback::Error(_)))
            };
            let e2 = is_error.clone();
            let e3 = is_error.clone();
            view()
                .flex_row()
                .items_center()
                .gap(px(style::SPACE6))
                .px(px(style::SPACE8))
                .py(px(style::SPACE6))
                .rounded(px(style::CORNER_RADIUS))
                .bg(move || if is_error() { style::negative().opacity(0.14) } else { style::positive().opacity(0.14) })
                .child(image(move || ImageSrc::from(if e2() { icons::warning_triangle() } else { icons::checkmark_circle_fill() })).w(px(12.0)).h(px(12.0)).tint_color(move || if e3() { style::negative() } else { style::positive() }))
                .child(
                    text(move || match m.settings_feedback.get() {
                        Some(Feedback::Saved(t)) | Some(Feedback::Error(t)) => t,
                        None => String::new(),
                    })
                    .flex_1()
                    .text_size(px(font::CALLOUT))
                    .text_color(style::primary_label()),
                )
        },
    )
}

/// The system proxy's bypass list (ClashBar's exceptions editor in the
/// basic settings card).
fn exceptions_section(m: Model) -> impl IntoElement {
    let expanded = signal(false);
    let (count_m, list_m, input_m, add_m, restore_m, save_m) = (m.clone(), m.clone(), m.clone(), m.clone(), m.clone(), m.clone());
    let header = view()
        .flex_row()
        .items_center()
        .px(px(style::SPACE6))
        .min_h(px(34.0))
        .rounded(px(style::ROW_RADIUS))
        .hover(|s| s.bg(style::fill(0.04)))
        .on_press(move || expanded.set(!expanded.get()))
        .child(row_label(icons::turn_right(), {
            let m = m.clone();
            move || m.tr("ui.section.system_proxy_exceptions")
        }))
        .child(view().flex_1())
        .child(
            text(move || {
                let n = count_m.exceptions_draft.with(|d| d.len());
                if n > 0 { n.to_string() } else { String::new() }
            })
            .mr(px(style::SPACE2))
            .text_size(px(font::CAPTION))
            .text_color(style::secondary_label()),
        )
        .child(image(move || ImageSrc::from(if expanded.get() { icons::chevron_down() } else { icons::chevron_right() })).w(px(8.0)).h(px(8.0)).tint_color(style::tertiary_label()));
    let body = move || {
        let (list_m, input_m, add_m, restore_m, save_m) = (list_m.clone(), input_m.clone(), add_m.clone(), restore_m.clone(), save_m.clone());
        let hint_m = list_m.clone();
        let empty_m = list_m.clone();
        let add_label = add_m.clone();
        view()
            .gap(px(style::SPACE4))
            .pl(px(style::SPACE6 + 30.0))
            .pr(px(style::SPACE6))
            .pb(px(style::SPACE4))
            .child(text(move || hint_m.tr("ui.settings.system_proxy_exceptions_hint")).text_size(px(font::CAPTION)).text_color(style::secondary_label()))
            .child(when(
                {
                    let m = list_m.clone();
                    move || m.exceptions_draft.with(|d| d.is_empty())
                },
                move || text({
                    let m = empty_m.clone();
                    move || m.tr("ui.settings.system_proxy_exceptions_empty")
                }).text_size(px(font::BODY)).text_color(style::secondary_label()),
            ))
            .child(view().gap(px(style::SPACE2)).child(each(
                {
                    let m = list_m.clone();
                    move || m.exceptions_draft.with(|d| d.iter().cloned().enumerate().collect::<Vec<_>>())
                },
                |(i, v): &(usize, String)| format!("{i}:{v}"),
                move |row, _| {
                    let m = list_m.clone();
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(style::SPACE4))
                        .px(px(style::SPACE6))
                        .h(px(22.0))
                        .rounded(px(5.0))
                        .bg(style::fill(0.05))
                        .child(text(move || row.with(|(_, v)| v.clone())).flex_1().truncate().text_size(px(font::BODY)).text_color(style::primary_label()))
                        .child(
                            view()
                                .tooltip(crate::widgets::tip({
                                    let m = m.clone();
                                    move || m.tr("ui.action.remove_exception")
                                }))
                                .on_press(move || m.remove_exception_draft(row.with_untracked(|(i, _)| *i)))
                                .child(icon_view(icons::xmark(), 9.0, style::tertiary_label)),
                        )
                },
            )))
            .child(
                view()
                    .flex_row()
                    .gap(px(style::SPACE4))
                    .child(
                        input()
                            .flex_1()
                            .h(px(22.0))
                            .px(px(style::SPACE6))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(style::separator())
                            .value(move || input_m.new_exception.get())
                            .on_change({
                                let m = input_m.clone();
                                move |v: &str| m.new_exception.set(v.to_owned())
                            })
                            .on_submit({
                                let m = input_m.clone();
                                move |_: &str| m.add_exception_draft()
                            })
                            .placeholder(input_m.tr("ui.placeholder.system_proxy_exception"))
                            .text_size(px(font::BODY))
                            .text_color(style::primary_label()),
                    )
                    .child(action_button(move || add_label.tr("ui.action.add_exception"), icons::checkmark, style::secondary_label, move || add_m.add_exception_draft())),
            )
            .child(
                view()
                    .flex_row()
                    .gap(px(style::SPACE4))
                    .child(action_button(
                        {
                            let m = restore_m.clone();
                            move || m.tr("ui.action.restore_defaults")
                        },
                        icons::arrow_clockwise,
                        style::secondary_label,
                        move || restore_m.restore_default_exceptions_draft(),
                    ))
                    .child(action_button(
                        {
                            let m = save_m.clone();
                            move || m.tr("ui.action.save_exceptions")
                        },
                        icons::checkmark_circle_fill,
                        style::positive,
                        move || {
                            let m = save_m.clone();
                            run_root(async move { m.save_exceptions().await });
                        },
                    )),
            )
    };
    view().child(header).child(when(move || expanded.get(), body))
}
