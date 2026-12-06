//! The kill switch: a pf anchor that lets only root's connections (the
//! core runs setuid root; Tailscale's extension), the LAN and DHCP leave
//! the physical interfaces, so that with the core gone nothing else reaches
//! the internet. Apps reach it through mihomo: its TUN (`utun*`) and its
//! proxy ports (`lo0`), neither filtered.
//!
//! The anchor sits under Apple's (`com.apple/250.MihoBarKillSwitch`), which
//! macOS's main ruleset (`/etc/pf.conf`, loaded at boot) evaluates: the
//! main ruleset is never replaced. pf is enabled with a token (`pfctl -E`)
//! and released with it (`pfctl -X`), as /etc/pf.conf asks, so pf stays on
//! for whoever else enabled it. The rules come from settings (the LAN
//! allowed or not), never from text the app sends.
//!
//! "Always" survives a reboot: a launch daemon, installed only while it is
//! chosen, runs `dev.mihobar.helper --restore-killswitch` at boot, which
//! loads the anchor again from the state kept in a root-owned file.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub const ANCHOR: &str = "com.apple/250.MihoBarKillSwitch";
const PFCTL: &str = "/sbin/pfctl";
const STATE_DIR: &str = "/Library/Application Support/MihoBar";
const STATE_PATH: &str = "/Library/Application Support/MihoBar/killswitch.state";
pub const BOOT_LABEL: &str = "dev.mihobar.killswitch";
pub const BOOT_PLIST_PATH: &str = "/Library/LaunchDaemons/dev.mihobar.killswitch.plist";

pub type Result<T> = std::result::Result<T, String>;

/// What the rules are made from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The LAN (private, link-local, multicast addresses) stays reachable.
    pub allow_lan: bool,
    /// Kept across reboots ("always"): the boot daemon restores it.
    pub persist: bool,
}

/// The interfaces that reach networks directly: Ethernet and Wi‑Fi (`en*`,
/// tethered iPhones and USB adapters among them) and bridges. Loopback,
/// tunnels (`utun*`: mihomo, Tailscale, VPNs) and Apple's peer-to-peer
/// links (`awdl*`, `llw*`) are left alone.
pub fn physical_interfaces(all: &str) -> Vec<String> {
    let mut names: Vec<String> = all
        .split_whitespace()
        .filter(|n| (n.starts_with("en") || n.starts_with("bridge")) && n[n.trim_end_matches(|c: char| c.is_ascii_digit()).len()..].parse::<u32>().is_ok())
        .map(str::to_owned)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The anchor's rules.
pub fn rules(interfaces: &[String], settings: &Settings) -> String {
    if interfaces.is_empty() {
        return "# no physical interface\n".into();
    }
    let phys = format!("{{ {} }}", interfaces.join(" "));
    let mut out = String::from("# MihoBar kill switch (dev.mihobar.helper)\n");
    out.push_str(&format!("phys = \"{phys}\"\n"));
    out.push_str("pass out quick on $phys proto udp from any port 68 to any port 67\n");
    out.push_str("pass out quick on $phys inet6 proto udp from any port 546 to any port 547\n");
    if settings.allow_lan {
        out.push_str("pass out quick on $phys inet to { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255 }\n");
        out.push_str("pass out quick on $phys inet6 to { fe80::/10, ff00::/8 }\n");
        // Connections from the LAN (remote desktops, file sharing): a pass
        // rule matches only a connection's first packet (`flags S/SA`), so
        // the reply to one let in by no rule would be dropped below; kept
        // state lets it out.
        out.push_str("pass in quick on $phys inet from { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16 }\n");
        out.push_str("pass in quick on $phys inet6 from fe80::/10\n");
    }
    out.push_str("pass out quick on $phys proto { tcp udp } user root\n");
    out.push_str("block drop out quick on $phys all\n");
    out
}

fn pfctl(args: &[&str], stdin: Option<&str>) -> Result<String> {
    let mut command = Command::new(PFCTL);
    command.args(args).stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| format!("pfctl: {e}"))?;
    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        pipe.write_all(text.as_bytes()).map_err(|e| format!("pfctl: {e}"))?;
    }
    let output = child.wait_with_output().map_err(|e| format!("pfctl: {e}"))?;
    // pfctl reports on stderr, the useful parts (a token) included.
    let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    if output.status.success() { Ok(text) } else { Err(format!("pfctl {}: {}", args.join(" "), text.trim())) }
}

/// The token `pfctl -E` prints (`Token : 123…`).
pub fn parse_token(output: &str) -> Option<String> {
    output.lines().find_map(|l| l.trim().strip_prefix("Token").map(|t| t.trim_start_matches([' ', ':']).trim().to_owned())).filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
}

/// The state kept for the boot daemon and for releasing pf: settings and
/// the pf token, as `key=value` lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub settings: Settings,
    pub token: Option<String>,
}

impl State {
    pub fn parse(text: &str) -> Self {
        let mut state = State::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("allow_lan", v)) => state.settings.allow_lan = v.trim() == "1",
                Some(("persist", v)) => state.settings.persist = v.trim() == "1",
                Some(("token", v)) if !v.trim().is_empty() => state.token = Some(v.trim().to_owned()),
                _ => {}
            }
        }
        state
    }

    pub fn render(&self) -> String {
        format!(
            "allow_lan={}\npersist={}\ntoken={}\n",
            u8::from(self.settings.allow_lan),
            u8::from(self.settings.persist),
            self.token.as_deref().unwrap_or("")
        )
    }
}

fn read_state() -> Option<State> {
    std::fs::read_to_string(STATE_PATH).ok().map(|t| State::parse(&t))
}

/// Writes a root-owned file, readable by all, written by root only.
fn write_root_file(path: &str, text: &str) -> Result<()> {
    if let Some(dir) = Path::new(path).parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = format!("{path}.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{tmp}: {e}"))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).map_err(|e| format!("{tmp}: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{path}: {e}"))
}

fn interfaces_now() -> Result<Vec<String>> {
    let output = Command::new("/sbin/ifconfig").arg("-l").output().map_err(|e| format!("ifconfig: {e}"))?;
    Ok(physical_interfaces(&String::from_utf8_lossy(&output.stdout)))
}

/// The boot daemon's job (as launchd reads it).
pub fn boot_plist(helper: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{BOOT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{helper}</string>
        <string>--restore-killswitch</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}

/// Loads the anchor for `settings` (again: the interfaces are read now),
/// enables pf if this switch has not, and keeps the state. Installs or
/// removes the boot daemon as `settings.persist` asks.
pub fn enable(settings: Settings, helper_path: &str) -> Result<Vec<String>> {
    let interfaces = interfaces_now()?;
    pfctl(&["-a", ANCHOR, "-f", "-"], Some(&rules(&interfaces, &settings)))?;
    let mut token = read_state().and_then(|s| s.token);
    if token.is_none() {
        token = parse_token(&pfctl(&["-E"], None)?);
    }
    std::fs::create_dir_all(STATE_DIR).map_err(|e| format!("{STATE_DIR}: {e}"))?;
    write_root_file(STATE_PATH, &State { settings, token }.render())?;
    if settings.persist {
        write_root_file(BOOT_PLIST_PATH, &boot_plist(helper_path))?;
    } else {
        let _ = std::fs::remove_file(BOOT_PLIST_PATH);
    }
    Ok(interfaces)
}

/// Removes the anchor's rules, releases this switch's pf token, and forgets
/// the state and the boot daemon.
pub fn disable() -> Result<()> {
    pfctl(&["-a", ANCHOR, "-F", "all"], None)?;
    if let Some(token) = read_state().and_then(|s| s.token) {
        // A token gone already (a reboot) is no failure.
        let _ = pfctl(&["-X", &token], None);
    }
    let _ = std::fs::remove_file(STATE_PATH);
    let _ = std::fs::remove_file(BOOT_PLIST_PATH);
    Ok(())
}

/// Whether the anchor has rules now, and its rules as pf shows them.
pub fn status() -> Result<(bool, String)> {
    let rules = pfctl(&["-a", ANCHOR, "-s", "rules"], None).unwrap_or_default();
    let active = rules.lines().any(|l| l.starts_with("block") || l.starts_with("pass"));
    Ok((active, rules))
}

/// At boot (the launch daemon): loads the kept state's anchor once macOS
/// has loaded its main ruleset, which, loaded after it, could replace
/// Apple's anchors; checks again a little later.
pub fn restore(helper_path: &str) -> Result<()> {
    let Some(state) = read_state() else { return Ok(()) };
    // The token was the previous boot's: pf starts disabled.
    write_root_file(STATE_PATH, &State { settings: state.settings, token: None }.render())?;
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_secs(5));
        enable(state.settings, helper_path)?;
        std::thread::sleep(std::time::Duration::from_secs(5));
        if status()?.0 {
            return Ok(());
        }
    }
    Err("the kill switch's rules did not stay loaded".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_physical_interfaces() {
        let all = "lo0 gif0 stf0 anpi1 anpi0 en2 en3 en1 en4 bridge0 ap1 en0 utun0 awdl0 llw0 utun5 nan0 utun4 bridge100 enx";
        assert_eq!(physical_interfaces(all), ["bridge0", "bridge100", "en0", "en1", "en2", "en3", "en4"]);
        assert!(physical_interfaces("lo0 utun4").is_empty());
    }

    #[test]
    fn writes_the_rules() {
        let ifs = vec!["en0".to_owned(), "en1".to_owned()];
        let with_lan = rules(&ifs, &Settings { allow_lan: true, persist: false });
        assert!(with_lan.contains("phys = \"{ en0 en1 }\""));
        assert!(with_lan.contains("192.168.0.0/16"));
        assert!(with_lan.contains("pass in quick on $phys inet from { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16 }"));
        assert!(with_lan.contains("user root"));
        assert!(with_lan.trim_end().ends_with("block drop out quick on $phys all"));
        let without = rules(&ifs, &Settings { allow_lan: false, persist: true });
        assert!(!without.contains("192.168.0.0/16"));
        assert!(!without.contains("pass in"));
        assert!(without.contains("port 67"));
        // No interface: nothing to block.
        assert!(!rules(&[], &Settings::default()).contains("block"));
    }

    #[test]
    fn reads_tokens_and_state() {
        assert_eq!(parse_token("No ALTQ support in kernel\npf enabled\nToken : 13950293757812734331\n").as_deref(), Some("13950293757812734331"));
        assert_eq!(parse_token("pf enabled\n"), None);
        let state = State { settings: Settings { allow_lan: true, persist: true }, token: Some("42".into()) };
        assert_eq!(State::parse(&state.render()), state);
        assert_eq!(State::parse("allow_lan=0\npersist=0\ntoken=\n"), State::default());
    }

    #[test]
    fn the_boot_job_runs_the_helper() {
        let plist = boot_plist("/Library/PrivilegedHelperTools/dev.mihobar.helper");
        assert!(plist.contains("<string>dev.mihobar.killswitch</string>"));
        assert!(plist.contains("<string>--restore-killswitch</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
    }
}
