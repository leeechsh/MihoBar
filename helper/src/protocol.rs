#![allow(dead_code)]
//! What the app and the helper share (ClashBar's `ProxyHelperShared`):
//! names, paths and the message keys of the XPC protocol. Messages are
//! XPC dictionaries: `op` names the request; replies carry `ok` and, on
//! failure, `error`.

pub const MACH_SERVICE_NAME: &str = "dev.mihobar.helper";
pub const DAEMON_PLIST_NAME: &str = "dev.mihobar.helper.plist";
pub const HELPER_BUNDLE_PROGRAM: &str = "Contents/Library/HelperTools/dev.mihobar.helper";
pub const HELPER_BUNDLE_PLIST: &str = "Contents/Library/LaunchDaemons/dev.mihobar.helper.plist";
pub const INSTALLED_HELPER_PATH: &str = "/Library/PrivilegedHelperTools/dev.mihobar.helper";
pub const INSTALLED_PLIST_PATH: &str = "/Library/LaunchDaemons/dev.mihobar.helper.plist";
pub const INSTALLED_VERSION_PATH: &str = "/Library/PrivilegedHelperTools/dev.mihobar.helper.version";
pub const HELPER_VERSION: u32 = 4;
/// Only the app may talk to the helper (checked by XPC on each connection).
pub const ALLOWED_CLIENT_REQUIREMENT: &str = "identifier \"dev.mihobar.app\"";
/// The app only talks to the helper.
pub const HELPER_REQUIREMENT: &str = "identifier \"dev.mihobar.helper\"";

pub mod op {
    pub const PING: &str = "ping";
    pub const SET_PROXY: &str = "set_proxy";
    pub const CLEAR_PROXY: &str = "clear_proxy";
    pub const GET_STATE: &str = "get_state";
    pub const GET_ACTIVE_TARGET: &str = "get_active_target";
    pub const IS_CONFIGURED: &str = "is_configured";
    pub const GET_EXCEPTIONS: &str = "get_exceptions";
    pub const SET_EXCEPTIONS: &str = "set_exceptions";
    /// What this helper can do beyond the version it records (`capabilities`
    /// newline-separated): the app asks before using a newer request, so an
    /// older helper need not be replaced for those who never use it.
    pub const CAPABILITIES: &str = "capabilities";
    /// The kill switch (`killswitch.rs`): `allow_lan`, `persist`; replies
    /// the filtered `interfaces`.
    pub const KILLSWITCH_ENABLE: &str = "killswitch_enable";
    pub const KILLSWITCH_DISABLE: &str = "killswitch_disable";
    /// Replies `active` and the anchor's `rules`.
    pub const KILLSWITCH_STATUS: &str = "killswitch_status";
}

/// What `capabilities` lists.
pub mod capability {
    pub const KILLSWITCH: &str = "killswitch";
}

pub mod key {
    pub const OP: &str = "op";
    pub const OK: &str = "ok";
    pub const ERROR: &str = "error";
    pub const HOST: &str = "host";
    pub const HTTP_PORT: &str = "http_port";
    pub const HTTPS_PORT: &str = "https_port";
    pub const SOCKS_PORT: &str = "socks_port";
    pub const ENABLED: &str = "enabled";
    pub const CONFIGURED: &str = "configured";
    pub const PORT: &str = "port";
    /// Newline-separated, as ClashBar serializes them.
    pub const EXCEPTIONS: &str = "exceptions";
    pub const CAPABILITIES: &str = "capabilities";
    pub const ALLOW_LAN: &str = "allow_lan";
    pub const PERSIST: &str = "persist";
    pub const ACTIVE: &str = "active";
    pub const RULES: &str = "rules";
    pub const INTERFACES: &str = "interfaces";
}

/// The launchd job (ClashBar's `com.clashbar.helper.plist`).
pub fn launchd_plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{MACH_SERVICE_NAME}</string>
    <key>MachServices</key>
    <dict>
        <key>{MACH_SERVICE_NAME}</key>
        <true/>
    </dict>
    <key>Program</key>
    <string>{INSTALLED_HELPER_PATH}</string>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}
