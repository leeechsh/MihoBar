//! The kill switch, the app's side (the rules are the helper's:
//! `helper/src/killswitch.rs`). Off by default: then nothing here calls the
//! helper. On, it decides when the rules should be loaded:
//!
//! - **On unexpected exit**: while the core runs (loaded as it starts),
//!   lifted when the user stops the core or quits MihoBar; a crash, a kill
//!   or a stop for a lost network leave them, so the internet stays blocked.
//! - **Always**: whenever the mode is chosen, and restored at boot by the
//!   helper's boot daemon.
//!
//! A pause (five minutes, for a Wi‑Fi that asks to sign in on a web page)
//! lifts them meanwhile.

use std::time::Duration;

use nsh_core::prelude::*;

use crate::model::{Model, run_root};
use crate::settings::KillSwitchMode;

/// How long a pause lasts.
pub const PAUSE: Duration = Duration::from_secs(5 * 60);

impl Model {
    pub fn kill_switch_mode(&self) -> KillSwitchMode {
        self.settings.with_untracked(|s| s.kill_switch)
    }

    /// The rules should be loaded now.
    fn kill_switch_wanted(&self) -> bool {
        let paused = self.kill_switch_paused_until.get_untracked().is_some_and(|until| until > crate::format::now_secs());
        match self.kill_switch_mode() {
            KillSwitchMode::Off => false,
            _ if paused => false,
            KillSwitchMode::Always => true,
            KillSwitchMode::OnUnexpectedExit => self.services_core_running(),
        }
    }

    /// Loads or lifts the rules as the mode and the core's state ask (the
    /// interfaces read again). With the mode off and nothing loaded by this
    /// run, the helper is not called.
    pub(crate) async fn apply_kill_switch(&self) {
        let wanted = self.kill_switch_wanted();
        if self.kill_switch_mode() == KillSwitchMode::Off && !self.kill_switch_active.get_untracked() {
            return;
        }
        self.apply_kill_switch_to(wanted).await;
    }

    async fn apply_kill_switch_to(&self, on: bool) {
        let allow_lan = self.settings.with_untracked(|s| s.kill_switch_allow_lan);
        let persist = self.kill_switch_mode() == KillSwitchMode::Always;
        let result = blocking(move || {
            if on {
                crate::sysproxy::killswitch_enable(allow_lan, persist).map(Some)
            } else {
                crate::sysproxy::killswitch_disable().map(|_| None)
            }
        })
        .await;
        match result {
            Ok(Ok(Some(interfaces))) => {
                if !self.kill_switch_active.get_untracked() {
                    self.log_app("info", format!("Kill switch on ({interfaces}; LAN {})", if allow_lan { "allowed" } else { "blocked" }));
                }
                self.kill_switch_active.set(true);
            }
            Ok(Ok(None)) => {
                if self.kill_switch_active.get_untracked() {
                    self.log_app("info", "Kill switch lifted");
                }
                self.kill_switch_active.set(false);
            }
            Ok(Err(e)) => {
                let message = self.tr_args("ui.killswitch.failed", &[&self.sp_error_text(&e)]);
                self.log_app("error", message.clone());
                self.feedback_error(message);
            }
            Err(e) => self.log_app("error", format!("Kill switch: {e}")),
        }
    }

    /// At launch: what the helper has loaded (a crash may have left the
    /// rules), then as the mode asks. Off: nothing.
    pub(crate) fn start_kill_switch(&self) {
        if self.kill_switch_mode() == KillSwitchMode::Off {
            return;
        }
        let m = self.clone();
        run_root(async move {
            if let Ok(Ok(active)) = blocking(crate::sysproxy::killswitch_active).await {
                m.kill_switch_active.set(active);
            }
            // "On unexpected exit" keeps what a crash left until the core
            // starts (its start loads the rules again).
            if m.kill_switch_mode() == KillSwitchMode::Always {
                m.apply_kill_switch().await;
            }
        });
        // A network or interface change: the rules follow the interfaces.
        let m = self.clone();
        let last = std::cell::Cell::new(None);
        effect(move || {
            let kind = network().kind;
            untracked(|| {
                if last.replace(Some(kind)).is_some_and(|k| k != kind) && m.kill_switch_active.get_untracked() {
                    let m = m.clone();
                    run_root(async move { m.apply_kill_switch().await });
                }
            });
        });
    }

    /// The settings menu's choice: the first time on, after its
    /// explanation.
    pub fn set_kill_switch_mode(&self, mode: KillSwitchMode) {
        let m = self.clone();
        run_root(async move {
            if mode != KillSwitchMode::Off && !m.settings.with_untracked(|s| s.kill_switch_explained) {
                let answer = nsh_base::alert_dialog()
                    .title(m.tr("ui.killswitch.explain.title"))
                    .description(m.tr("ui.killswitch.explain.body"))
                    .action("on", m.tr("ui.killswitch.explain.ok"))
                    .cancel("cancel", m.tr("ui.action.cancel"))
                    .show()
                    .await;
                if answer.ok().and_then(|a| a.action).as_deref() != Some("on") {
                    return;
                }
                m.settings.update(|s| s.kill_switch_explained = true);
            }
            m.settings.update(|s| s.kill_switch = mode);
            m.kill_switch_paused_until.set(None);
            m.apply_kill_switch().await;
        });
    }

    pub fn set_kill_switch_allow_lan(&self, allow: bool) {
        self.settings.update(|s| s.kill_switch_allow_lan = allow);
        let m = self.clone();
        run_root(async move { m.apply_kill_switch().await });
    }

    /// Lifts the rules for `PAUSE`, then loads them again as the mode asks.
    pub fn pause_kill_switch(&self) {
        let until = crate::format::now_secs() + PAUSE.as_secs() as i64;
        self.kill_switch_paused_until.set(Some(until));
        let m = self.clone();
        run_root(async move {
            m.apply_kill_switch().await;
            timer(PAUSE).await;
            if m.kill_switch_paused_until.get_untracked() == Some(until) {
                m.kill_switch_paused_until.set(None);
                m.apply_kill_switch().await;
            }
        });
    }

    pub fn resume_kill_switch(&self) {
        self.kill_switch_paused_until.set(None);
        let m = self.clone();
        run_root(async move { m.apply_kill_switch().await });
    }

    /// The user stopped the core or quits: "on unexpected exit" lifts the
    /// rules (an exit of the user's is no unexpected one).
    pub(crate) async fn kill_switch_on_user_stop(&self) {
        if self.kill_switch_mode() == KillSwitchMode::OnUnexpectedExit && self.kill_switch_active.get_untracked() {
            self.apply_kill_switch_to(false).await;
        }
    }

    /// The panel's notice: the internet is blocked now (the core is not
    /// running and the rules are loaded), or the switch is paused.
    pub fn kill_switch_blocking(&self) -> bool {
        self.settings.with(|s| s.kill_switch) != KillSwitchMode::Off && !self.is_live() && self.kill_switch_active.get()
    }
}
