//! MihoBar's runtime config: the selected profile, the user's
//! `override.yaml` and the panel's settings, merged in that order.
//!
//! `override.yaml` follows Mihomo Party's override syntax:
//!
//! - `key:` merges a mapping key by key (at any depth); any other value,
//!   lists included, replaces the profile's.
//! - `+key:` puts a list before the profile's; `key+:` after it (`rules+:`
//!   goes before the profile's final `MATCH` rule).
//! - `key!:` replaces the profile's value whole, without merging.
//! - `<key>` is `key` taken as it is, for a key that starts or ends with
//!   `+` (`<+.google.cn>:`). A key starting with `+.` (a domain pattern,
//!   as in `nameserver-policy`) is taken as it is too.
//!
//! What the panel manages (mode, ports, LAN, IPv6, TCP concurrency, log
//! level, the TUN switch and stack, and the controller) is dropped from the
//! override and reported, so the panel's settings and the profile's
//! controller always win.

use serde::{Deserialize, Serialize};
use serde_yaml_ng::{Mapping, Value};

/// mihomo's mixed port MihoBar gives a profile without any proxy port (the
/// app's `DEFAULT_MIXED_PORT`).
pub const DEFAULT_MIXED_PORT: u16 = 7897;

/// Top-level keys the panel manages.
const PANEL_KEYS: [&str; 14] = [
    "mode",
    "port",
    "socks-port",
    "mixed-port",
    "redir-port",
    "tproxy-port",
    "allow-lan",
    "ipv6",
    "tcp-concurrent",
    "log-level",
    "external-controller",
    "external-controller-cors",
    "external-controller-tls",
    "secret",
];
/// `tun.dns-mode` when neither the profile nor the override sets one.
pub const DEFAULT_TUN_DNS_MODE: &str = "native";

/// Keys of `tun` the panel manages.
const PANEL_TUN_KEYS: [&str; 2] = ["enable", "stack"];

/// The ports the panel keeps, as its settings name them, with their keys.
const PORT_KEYS: [&str; 5] = ["port", "socks-port", "mixed-port", "redir-port", "tproxy-port"];

/// The comment-only file written when there is no `override.yaml` yet.
pub const OVERRIDE_TEMPLATE: &str = "\
# MihoBar override: laid over every profile when the core starts or reloads.
# The profile file itself is never changed.
#
#   key:      override (mappings merge key by key; lists and values replace)
#   +key:     put a list before the profile's        (+rules: your rules first)
#   key+:     put a list after the profile's         (rules+: before MATCH)
#   key!:     replace the whole key, without merging (dns!:)
#   <key>:    a key that starts or ends with + as it is (<+.google.cn>:)
#
# Mode, ports, allow-lan, ipv6, tcp-concurrent, log-level, tun.enable,
# tun.stack and the controller are the panel's settings: they are ignored here.
# tun.dns-mode is native unless set (here, or in the profile).
#
# Example:
#
# dns:
#   nameserver:
#     - https://dns.alidns.com/dns-query
# +rules:
#   - DOMAIN-SUFFIX,example.com,DIRECT
";

/// The panel's settings, as the app keeps them (its `CoreSettings`): an
/// empty port or mode follows the profile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSettings {
    pub mode: String,
    pub allow_lan: bool,
    pub ipv6: bool,
    pub tcp_concurrent: bool,
    pub log_level: String,
    pub port: String,
    pub socks_port: String,
    pub mixed_port: String,
    pub redir_port: String,
    pub tproxy_port: String,
}

impl PanelSettings {
    fn port(&self, key: &str) -> &str {
        match key {
            "port" => &self.port,
            "socks-port" => &self.socks_port,
            "mixed-port" => &self.mixed_port,
            "redir-port" => &self.redir_port,
            _ => &self.tproxy_port,
        }
    }
}

/// What the app passes in (stdin, one JSON object).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    /// The kept settings; none yet (a fresh install): the profile's own.
    pub panel: Option<PanelSettings>,
    /// TUN on (kept on and the core may run it).
    pub tun: bool,
    /// The TUN stack, when TUN is on.
    pub tun_stack: Option<String>,
    /// `override.yaml` is laid over the profile.
    pub override_enabled: bool,
}

/// A runtime config and what went into it.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub yaml: String,
    /// The override's keys the panel manages (dropped), as `tun.enable`.
    pub ignored: Vec<String>,
    /// What MihoBar added because the result lacked it.
    pub fallbacks: Vec<String>,
    /// The result's `proxy-groups` names, in order: the panel lists the
    /// groups so (the controller's `/proxies` is unordered).
    pub groups: Vec<String>,
}

/// Builds the runtime config from a profile's and an override's text.
pub fn build(profile: &str, override_text: Option<&str>, input: &Input) -> Result<Built, String> {
    let mut config = parse_mapping(profile).map_err(|e| format!("profile: {e}"))?;
    let mut ignored = Vec::new();
    if input.override_enabled {
        if let Some(text) = override_text {
            let mut over = parse_mapping(text).map_err(|e| format!("override.yaml: {e}"))?;
            strip_panel_keys(&mut over, &mut ignored);
            merge_into(&mut config, over, &[]).map_err(|e| format!("override.yaml: {e}"))?;
        }
    }
    if let Some(panel) = &input.panel {
        apply_panel(&mut config, panel, input);
    }
    let fallbacks = apply_fallbacks(&mut config, input.tun && input.panel.is_some());
    let groups = group_names(&config);
    let yaml = serde_yaml_ng::to_string(&Value::Mapping(config)).map_err(|e| e.to_string())?;
    Ok(Built { yaml, ignored, fallbacks, groups })
}

/// The `name`s of `proxy-groups`, in order.
fn group_names(config: &Mapping) -> Vec<String> {
    config
        .get("proxy-groups")
        .and_then(Value::as_sequence)
        .map(|groups| groups.iter().filter_map(|g| g.get("name").and_then(Value::as_str).map(str::to_owned)).collect())
        .unwrap_or_default()
}

/// A YAML document as a mapping, with its aliases and `<<` merge keys
/// resolved; an empty document is an empty mapping.
fn parse_mapping(text: &str) -> Result<Mapping, String> {
    if text.trim().is_empty() {
        return Ok(Mapping::new());
    }
    let mut value: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    value.apply_merge().map_err(|e| e.to_string())?;
    match value {
        Value::Mapping(m) => Ok(m),
        // Only comments.
        Value::Null => Ok(Mapping::new()),
        _ => Err("the top level is not a mapping".into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Merge,
    Prepend,
    Append,
    Replace,
}

/// An override key's name and what it does.
fn parse_key(raw: &str) -> (String, Op) {
    // A domain pattern (`+.google.cn`), not a list to prepend to.
    if raw.starts_with("+.") {
        return (raw.to_owned(), Op::Merge);
    }
    let (mut name, mut op) = (raw, Op::Merge);
    if let Some(rest) = name.strip_prefix('+') {
        (name, op) = (rest, Op::Prepend);
    } else if let Some(rest) = name.strip_suffix('+') {
        (name, op) = (rest, Op::Append);
    } else if let Some(rest) = name.strip_suffix('!') {
        (name, op) = (rest, Op::Replace);
    }
    let name = name.strip_prefix('<').and_then(|n| n.strip_suffix('>')).unwrap_or(name);
    (name.to_owned(), op)
}

/// The name an override key stands for (`+rules` → `rules`).
fn key_name(key: &Value) -> Option<String> {
    key.as_str().map(|k| parse_key(k).0)
}

/// Drops the keys the panel manages from an override, noting each.
fn strip_panel_keys(over: &mut Mapping, ignored: &mut Vec<String>) {
    over.retain(|key, _| match key_name(key) {
        Some(name) if PANEL_KEYS.contains(&name.as_str()) => {
            ignored.push(name);
            false
        }
        _ => true,
    });
    for (key, value) in over.iter_mut() {
        if key_name(key).as_deref() != Some("tun") {
            continue;
        }
        if let Value::Mapping(tun) = value {
            tun.retain(|k, _| match key_name(k) {
                Some(name) if PANEL_TUN_KEYS.contains(&name.as_str()) => {
                    ignored.push(format!("tun.{name}"));
                    false
                }
                _ => true,
            });
        }
    }
}

/// Lays `over` over `base` (`path`: where `base` is, for messages).
fn merge_into(base: &mut Mapping, over: Mapping, path: &[String]) -> Result<(), String> {
    for (key, value) in over {
        let Some(raw) = key.as_str() else {
            // A number or other plain key: as it is.
            base.insert(key, value);
            continue;
        };
        let (name, op) = parse_key(raw);
        let here = || [path, &[name.clone()]].concat().join(".");
        let name_key = Value::String(name.clone());
        match op {
            Op::Replace => {
                let value = normalized(value, &[path, &[name.clone()]].concat())?;
                base.insert(name_key, value);
            }
            Op::Prepend | Op::Append => {
                let items = match value {
                    Value::Sequence(items) => items,
                    // Nothing in it but comments.
                    Value::Null => Vec::new(),
                    _ => return Err(format!("`{raw}` needs a list ({})", here())),
                };
                let entry = base.entry(name_key).or_insert_with(|| Value::Sequence(Vec::new()));
                let Value::Sequence(existing) = entry else {
                    return Err(format!("`{raw}`: the profile's {} is not a list", here()));
                };
                if op == Op::Prepend {
                    existing.splice(0..0, items);
                } else if path.is_empty() && name == "rules" {
                    // Before the final MATCH rule(s), which would catch
                    // everything first.
                    let at = existing.iter().rposition(|r| !is_match_rule(r)).map_or(0, |i| i + 1);
                    existing.splice(at..at, items);
                } else {
                    existing.extend(items);
                }
            }
            Op::Merge => match (base.get_mut(&name_key), value) {
                (Some(Value::Mapping(existing)), Value::Mapping(inner)) => {
                    let inner_path = [path, &[name.clone()]].concat();
                    merge_into(existing, inner, &inner_path)?;
                }
                (_, value) => {
                    let value = normalized(value, &[path, &[name.clone()]].concat())?;
                    base.insert(name_key, value);
                }
            },
        }
    }
    Ok(())
}

/// An override's mapping taken in whole (nothing of the profile's under
/// it), its keys read as everywhere: `<+.local>` is `+.local`.
fn normalized(value: Value, path: &[String]) -> Result<Value, String> {
    match value {
        Value::Mapping(inner) => {
            let mut out = Mapping::new();
            merge_into(&mut out, inner, path)?;
            Ok(Value::Mapping(out))
        }
        other => Ok(other),
    }
}

fn is_match_rule(rule: &Value) -> bool {
    rule.as_str().is_some_and(|r| {
        let head = r.trim().split(',').next().unwrap_or("").trim();
        head.eq_ignore_ascii_case("MATCH")
    })
}

/// Lays the panel's settings over the config, as the app's settings
/// overlay patches them into a running core.
fn apply_panel(config: &mut Mapping, panel: &PanelSettings, input: &Input) {
    let mut set = |key: &str, value: Value| {
        config.insert(Value::String(key.to_owned()), value);
    };
    if !panel.mode.trim().is_empty() {
        set("mode", Value::String(panel.mode.trim().to_owned()));
    }
    if !panel.log_level.trim().is_empty() {
        set("log-level", Value::String(panel.log_level.trim().to_owned()));
    }
    set("allow-lan", Value::Bool(panel.allow_lan));
    set("ipv6", Value::Bool(panel.ipv6));
    set("tcp-concurrent", Value::Bool(panel.tcp_concurrent));
    for key in PORT_KEYS {
        // Empty (or not a port): the profile's.
        if let Ok(port) = panel.port(key).trim().parse::<u16>() {
            set(key, Value::Number(port.into()));
        }
    }
    let tun = config.entry(Value::String("tun".into())).or_insert_with(|| Value::Mapping(Mapping::new()));
    if !tun.is_mapping() {
        *tun = Value::Mapping(Mapping::new());
    }
    if let Value::Mapping(tun) = tun {
        tun.insert(Value::String("enable".into()), Value::Bool(input.tun));
        if let (true, Some(stack)) = (input.tun, &input.tun_stack) {
            tun.insert(Value::String("stack".into()), Value::String(stack.clone()));
        }
        // The system's own lookups go to mihomo too (mihomo's macOS default,
        // `disabled`, leaves them to the system's resolvers, which TUN mode
        // routes around fake-ip). Set with TUN off too: turning it on later
        // patches only `enable` and `stack`. A profile's or override's own
        // `dns-mode` stays.
        if !tun.contains_key("dns-mode") {
            tun.insert(Value::String("dns-mode".into()), Value::String(DEFAULT_TUN_DNS_MODE.into()));
        }
    }
}

fn port_of(config: &Mapping, key: &str) -> u64 {
    match config.get(key) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// What the result needs and lacks: a proxy port (the system proxy points
/// at one), and DNS while TUN is on (TUN hands it the system's lookups).
fn apply_fallbacks(config: &mut Mapping, tun: bool) -> Vec<String> {
    let mut added = Vec::new();
    if ["port", "socks-port", "mixed-port"].iter().all(|k| port_of(config, k) == 0) {
        config.insert(Value::String("mixed-port".into()), Value::Number(DEFAULT_MIXED_PORT.into()));
        added.push("mixed-port".into());
    }
    if tun {
        match config.get_mut("dns") {
            Some(Value::Mapping(dns)) => {
                if dns.get("enable").and_then(Value::as_bool) != Some(true) {
                    dns.insert(Value::String("enable".into()), Value::Bool(true));
                    added.push("dns.enable".into());
                }
                if !dns.get("nameserver").is_some_and(|n| n.as_sequence().is_some_and(|s| !s.is_empty())) {
                    if let Value::Mapping(defaults) = default_dns() {
                        for (k, v) in defaults {
                            if !dns.contains_key(&k) {
                                dns.insert(k, v);
                            }
                        }
                    }
                    added.push("dns.nameserver".into());
                }
            }
            _ => {
                config.insert(Value::String("dns".into()), default_dns());
                added.push("dns".into());
            }
        }
    }
    added
}

/// The DNS a TUN run gets when the result has none.
fn default_dns() -> Value {
    serde_yaml_ng::from_str(
        "enable: true
ipv6: false
enhanced-mode: fake-ip
fake-ip-range: 198.18.0.1/16
fake-ip-filter: ['*.lan', '*.local', '+.msftconnecttest.com', '+.msftncsi.com']
default-nameserver: [223.5.5.5, 119.29.29.29]
nameserver: ['https://dns.alidns.com/dns-query', 'https://doh.pub/dns-query']
",
    )
    .expect("the default DNS is valid YAML")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Input {
        Input { override_enabled: true, ..Default::default() }
    }

    fn parsed(built: &Built) -> Mapping {
        parse_mapping(&built.yaml).unwrap()
    }

    fn get<'a>(m: &'a Mapping, path: &str) -> Option<&'a Value> {
        let mut parts = path.split('.');
        let mut value = m.get(parts.next()?)?;
        for part in parts {
            value = value.as_mapping()?.get(part)?;
        }
        Some(value)
    }

    fn strings(v: Option<&Value>) -> Vec<String> {
        v.and_then(Value::as_sequence).map(|s| s.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect()).unwrap_or_default()
    }

    const PROFILE: &str = "\
mixed-port: 7890
mode: rule
dns:
  enable: true
  nameserver: [1.1.1.1]
  nameserver-policy:
    'geosite:cn': 223.5.5.5
sniffer:
  enable: false
rules:
  - DOMAIN,a.com,DIRECT
  - MATCH,PROXY
";

    #[test]
    fn merges_mappings_and_replaces_lists() {
        let over = "dns:\n  nameserver: [8.8.8.8]\n  nameserver-policy:\n    '+.example.com': 1.0.0.1\nsniffer:\n  enable: true\n";
        let built = build(PROFILE, Some(over), &input()).unwrap();
        let c = parsed(&built);
        assert_eq!(strings(get(&c, "dns.nameserver")), ["8.8.8.8"]);
        assert_eq!(get(&c, "dns.enable"), Some(&Value::Bool(true)));
        // `+.` keys are domain patterns, merged with the profile's.
        let policy = get(&c, "dns.nameserver-policy").and_then(Value::as_mapping).unwrap();
        assert!(policy.contains_key("geosite:cn"));
        assert!(policy.contains_key("+.example.com"));
        assert_eq!(get(&c, "sniffer.enable"), Some(&Value::Bool(true)));
        assert!(built.ignored.is_empty());
    }

    #[test]
    fn prepends_and_appends_rules_before_match() {
        let over = "+rules:\n  - DOMAIN,first.com,DIRECT\nrules+:\n  - DOMAIN,last.com,DIRECT\n";
        let c = parsed(&build(PROFILE, Some(over), &input()).unwrap());
        assert_eq!(strings(get(&c, "rules")), ["DOMAIN,first.com,DIRECT", "DOMAIN,a.com,DIRECT", "DOMAIN,last.com,DIRECT", "MATCH,PROXY"]);
    }

    #[test]
    fn appends_to_a_missing_list_and_nested_lists() {
        let over = "proxies+:\n  - {name: x, type: direct}\ndns:\n  fake-ip-filter+: ['*.lan']\n";
        let c = parsed(&build(PROFILE, Some(over), &input()).unwrap());
        assert_eq!(get(&c, "proxies").and_then(Value::as_sequence).map(Vec::len), Some(1));
        assert_eq!(strings(get(&c, "dns.fake-ip-filter")), ["*.lan"]);
    }

    #[test]
    fn replaces_whole_and_escapes_keys() {
        let over = "dns!:\n  enable: false\nhosts:\n  <+.local>: 127.0.0.1\n";
        let c = parsed(&build(PROFILE, Some(over), &input()).unwrap());
        assert_eq!(get(&c, "dns.enable"), Some(&Value::Bool(false)));
        assert!(get(&c, "dns.nameserver").is_none());
        assert!(c.get("hosts").and_then(Value::as_mapping).is_some_and(|h| h.contains_key("+.local")));
    }

    #[test]
    fn lists_need_lists() {
        assert!(build(PROFILE, Some("+rules: oops\n"), &input()).is_err());
        // A list of comments only adds nothing.
        let only_comments = build(PROFILE, Some("+rules:\n  # DOMAIN,x.com,DIRECT\n"), &input()).unwrap();
        assert_eq!(only_comments.yaml, build(PROFILE, None, &input()).unwrap().yaml);
        assert!(build(PROFILE, Some("+mode: [x]\n"), &input()).is_ok(), "a panel key is dropped, not merged");
        assert!(build(PROFILE, Some("+sniffer: [x]\n"), &input()).is_err());
        assert!(build(PROFILE, Some("not: [valid"), &input()).is_err());
    }

    #[test]
    fn drops_the_panels_keys() {
        let over = "mode: global\nmixed-port: 1\nsecret: x\ntun:\n  enable: true\n  stack: gvisor\n  mtu: 1400\n";
        let built = build(PROFILE, Some(over), &input()).unwrap();
        let c = parsed(&built);
        assert_eq!(get(&c, "mode").and_then(Value::as_str), Some("rule"));
        assert_eq!(port_of(&c, "mixed-port"), 7890);
        assert!(c.get("secret").is_none());
        assert_eq!(get(&c, "tun.mtu").and_then(Value::as_u64), Some(1400));
        assert!(get(&c, "tun.enable").is_none());
        assert_eq!(built.ignored, ["mode", "mixed-port", "secret", "tun.enable", "tun.stack"]);
    }

    #[test]
    fn the_override_can_be_off_or_empty() {
        let off = Input { override_enabled: false, ..Default::default() };
        let a = build(PROFILE, Some("sniffer:\n  enable: true\n"), &off).unwrap();
        let b = build(PROFILE, Some("# only comments\n"), &input()).unwrap();
        let c = build(PROFILE, Some(OVERRIDE_TEMPLATE), &input()).unwrap();
        let profile = build(PROFILE, None, &input()).unwrap();
        assert_eq!(a.yaml, profile.yaml);
        assert_eq!(b.yaml, profile.yaml);
        assert_eq!(c.yaml, profile.yaml);
    }

    #[test]
    fn resolves_anchors_and_merge_keys() {
        let profile = "mixed-port: 7890\nbase: &b {type: select, proxies: [DIRECT]}\nproxy-groups:\n  - <<: *b\n    name: G\n";
        let c = parsed(&build(profile, None, &input()).unwrap());
        let group = get(&c, "proxy-groups").and_then(Value::as_sequence).and_then(|s| s.first()).and_then(Value::as_mapping).unwrap();
        assert_eq!(group.get("type").and_then(Value::as_str), Some("select"));
        assert_eq!(group.get("name").and_then(Value::as_str), Some("G"));
    }

    #[test]
    fn lists_the_groups_in_order() {
        let profile = "proxy-groups:\n  - {name: B, type: select, proxies: [DIRECT]}\n  - {name: GLOBAL, type: select, proxies: [DIRECT]}\n  - {name: A, type: select, proxies: [DIRECT]}\n";
        let over = "+proxy-groups:\n  - {name: Z, type: select, proxies: [DIRECT]}\n";
        assert_eq!(build(profile, Some(over), &input()).unwrap().groups, ["Z", "B", "GLOBAL", "A"]);
        assert!(build("mixed-port: 7890\n", None, &input()).unwrap().groups.is_empty());
    }

    #[test]
    fn lays_the_panel_over() {
        let panel = PanelSettings { mode: "global".into(), allow_lan: true, log_level: "warning".into(), socks_port: "7891".into(), ..Default::default() };
        let with_tun = Input { panel: Some(panel.clone()), tun: true, tun_stack: Some("mixed".into()), override_enabled: true };
        let c = parsed(&build(PROFILE, None, &with_tun).unwrap());
        assert_eq!(get(&c, "mode").and_then(Value::as_str), Some("global"));
        assert_eq!(get(&c, "log-level").and_then(Value::as_str), Some("warning"));
        assert_eq!(get(&c, "allow-lan"), Some(&Value::Bool(true)));
        // An empty port follows the profile.
        assert_eq!(port_of(&c, "mixed-port"), 7890);
        assert_eq!(port_of(&c, "socks-port"), 7891);
        assert_eq!(get(&c, "tun.enable"), Some(&Value::Bool(true)));
        assert_eq!(get(&c, "tun.stack").and_then(Value::as_str), Some("mixed"));
        assert_eq!(get(&c, "tun.dns-mode").and_then(Value::as_str), Some("native"));
        let no_tun = Input { panel: Some(panel.clone()), ..input() };
        let c = parsed(&build(PROFILE, None, &no_tun).unwrap());
        assert_eq!(get(&c, "tun.enable"), Some(&Value::Bool(false)));
        // Kept with TUN off too, for a later switch on.
        assert_eq!(get(&c, "tun.dns-mode").and_then(Value::as_str), Some("native"));
        // The override's (or profile's) own dns-mode stays.
        let c = parsed(&build(PROFILE, Some("tun:\n  dns-mode: disabled\n"), &with_tun).unwrap());
        assert_eq!(get(&c, "tun.dns-mode").and_then(Value::as_str), Some("disabled"));
        // No kept settings yet: the profile's own.
        let c = parsed(&build(PROFILE, None, &input()).unwrap());
        assert!(c.get("tun").is_none());
        assert!(c.get("allow-lan").is_none());
    }

    #[test]
    fn adds_a_proxy_port_and_dns_for_tun() {
        let bare = "proxies: []\n";
        let built = build(bare, None, &input()).unwrap();
        assert_eq!(port_of(&parsed(&built), "mixed-port"), u64::from(DEFAULT_MIXED_PORT));
        assert_eq!(built.fallbacks, ["mixed-port"]);
        // Without TUN, a profile without DNS keeps the system's.
        assert!(parsed(&built).get("dns").is_none());
        let tun = Input { panel: Some(PanelSettings::default()), tun: true, ..input() };
        let built = build(bare, None, &tun).unwrap();
        assert_eq!(get(&parsed(&built), "dns.enhanced-mode").and_then(Value::as_str), Some("fake-ip"));
        assert_eq!(built.fallbacks, ["mixed-port", "dns"]);
        // A profile's DNS stays; off, TUN turns it on.
        let built = build(PROFILE, Some("dns:\n  enable: false\n"), &tun).unwrap();
        let c = parsed(&built);
        assert_eq!(get(&c, "dns.enable"), Some(&Value::Bool(true)));
        assert_eq!(strings(get(&c, "dns.nameserver")), ["1.1.1.1"]);
        assert_eq!(built.fallbacks, ["dns.enable"]);
    }
}
