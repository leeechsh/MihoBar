//! The dashboard's DNS and rules forms edit `override.yaml` as text: each
//! owns one top-level block (`dns:`, `+rules:`), read back only when it is
//! in the plain shape the form writes, and replaced as a whole, so the
//! rest of the file, comments and all, stays as the user wrote it. No YAML
//! parser here: `mihobar-runtime` checks what is saved.

use std::ops::Range;

/// Where a top-level block is: from its `name:` line (at column 0) to the
/// next line at column 0 that is not blank. `names`: the key's spellings
/// (`dns`, `dns!`).
pub fn find_block(text: &str, names: &[&str]) -> Option<Range<usize>> {
    let mut offset = 0;
    let mut start = None;
    for line in text.split_inclusive('\n') {
        let at_column_0 = !line.starts_with([' ', '\t', '\n', '\r']) && !line.trim().is_empty();
        if let Some(begin) = start {
            if at_column_0 {
                return Some(begin..offset);
            }
        } else if at_column_0 && names.iter().any(|n| key_of(line) == Some(n)) {
            start = Some(offset);
        }
        offset += line.len();
    }
    start.map(|begin| begin..text.len())
}

/// A column-0 line's key (`dns` of `dns: …`), quotes off.
fn key_of(line: &str) -> Option<&str> {
    let (key, _) = line.split_once(':')?;
    Some(key.trim().trim_matches(['\'', '"']))
}

/// `text` with the block of `names` replaced by `block` (a whole block,
/// its key line first), or removed (`None`); a new block goes at the end.
pub fn set_block(text: &str, names: &[&str], block: Option<&str>) -> String {
    let block = block.map(|b| if b.ends_with('\n') { b.to_owned() } else { format!("{b}\n") });
    match (find_block(text, names), block) {
        (Some(range), block) => format!("{}{}{}", &text[..range.start], block.unwrap_or_default(), &text[range.end..]),
        (None, Some(block)) => {
            let sep = if text.is_empty() || text.ends_with("\n\n") {
                ""
            } else if text.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            format!("{text}{sep}{block}")
        }
        (None, None) => text.to_owned(),
    }
}

/// A list item or value as YAML: single-quoted unless plain text would
/// read the same.
pub fn scalar(value: &str) -> String {
    let plain = !value.is_empty()
        && !value.starts_with(|c: char| "-?:,[]{}#&*!|>'\"%@`+ ".contains(c))
        && !value.ends_with(' ')
        && !value.contains(": ")
        && !value.contains(" #")
        && !matches!(value.to_ascii_lowercase().as_str(), "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "~");
    if plain { value.to_owned() } else { format!("'{}'", value.replace('\'', "''")) }
}

/// A scalar as the form shows it: quotes off.
fn unquote(value: &str) -> String {
    let v = value.trim();
    if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].replace("''", "'")
    } else if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1].to_owned()
    } else {
        v.to_owned()
    }
}

/// What a key of the DNS form holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One of a few values (`choices`); empty: the profile's.
    Choice(&'static [&'static str]),
    /// A string (`listen`, `fake-ip-range`).
    Text,
    /// On or off (`true` / `false`).
    Bool,
    /// A list, a line an item.
    List,
    /// Domains to servers (`nameserver-policy`), a line `pattern = a, b`.
    Policy,
}

/// The keys of `dns:` the form edits, in the order it writes them
/// (mihomo's DNS page); others (`fallback-filter`) are edited as YAML.
pub const DNS_KEYS: [(&str, Kind); 19] = [
    ("enhanced-mode", Kind::Choice(&["fake-ip", "redir-host"])),
    ("fake-ip-range", Kind::Text),
    ("ipv6", Kind::Bool),
    ("respect-rules", Kind::Bool),
    ("use-hosts", Kind::Bool),
    ("use-system-hosts", Kind::Bool),
    ("prefer-h3", Kind::Bool),
    ("listen", Kind::Text),
    ("cache-algorithm", Kind::Choice(&["lru", "arc"])),
    ("default-nameserver", Kind::List),
    ("nameserver", Kind::List),
    ("fallback", Kind::List),
    ("proxy-server-nameserver", Kind::List),
    ("direct-nameserver", Kind::List),
    ("direct-nameserver-follow-policy", Kind::Bool),
    ("nameserver-policy", Kind::Policy),
    ("proxy-server-nameserver-policy", Kind::Policy),
    ("fake-ip-filter-mode", Kind::Choice(&["blacklist", "whitelist", "rule"])),
    ("fake-ip-filter", Kind::List),
];

/// The kind of a form key.
pub fn kind_of(key: &str) -> Option<Kind> {
    DNS_KEYS.iter().find(|(k, _)| *k == key).map(|(_, kind)| *kind)
}

/// The DNS form's values as it edits them: a key's text (a list's lines, a
/// policy's `pattern = a, b` lines, `true` / `false`); a key not there (or
/// empty) is the profile's.
pub type DnsValues = std::collections::BTreeMap<String, String>;

pub const DNS_NAMES: [&str; 2] = ["dns", "dns!"];
pub const RULES_NAMES: [&str; 1] = ["+rules"];

/// A `dns:` block read leniently (any indent; block or flow lists; a
/// policy's values as a string, a flow list or a list): the form's keys it
/// has, and the keys it has that the form does not edit.
pub fn parse_dns_block(block: &str) -> (DnsValues, Vec<String>) {
    let lines: Vec<&str> = block.lines().skip(1).collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let content = |l: &&str| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let Some(key_indent) = lines.iter().find(|l| content(l)).map(|l| indent(l)) else { return Default::default() };
    let mut values = DnsValues::new();
    let mut unknown = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if !content(&line) || indent(line) != key_indent {
            continue;
        }
        let Some((key, inline)) = line.trim().split_once(':') else { continue };
        let (key, inline) = (key.trim().trim_matches(['\'', '"']), strip_comment(inline).trim());
        // The lines under it.
        let start = i;
        while i < lines.len() && (!content(&lines[i]) || indent(lines[i]) > key_indent || (indent(lines[i]) == key_indent && lines[i].trim_start().starts_with('-'))) {
            i += 1;
        }
        let children: Vec<&str> = lines[start..i].iter().copied().filter(content).collect();
        let Some(kind) = kind_of(key) else {
            unknown.push(key.to_owned());
            continue;
        };
        let text = match kind {
            Kind::Choice(_) | Kind::Text | Kind::Bool => unquote(inline),
            Kind::List => list_items(inline, &children).join("\n"),
            Kind::Policy => {
                let Some(inner) = children.first().map(|l| indent(l)) else { continue };
                let mut out = Vec::new();
                let mut j = 0;
                while j < children.len() {
                    let entry = children[j];
                    j += 1;
                    if indent(entry) != inner {
                        continue;
                    }
                    // `'pattern': value`: the pattern's own colons stay.
                    let (pattern, value) = split_key(entry.trim());
                    let start = j;
                    while j < children.len() && indent(children[j]) > inner {
                        j += 1;
                    }
                    let servers = list_items(strip_comment(value).trim(), &children[start..j]);
                    out.push(format!("{} = {}", unquote(pattern), servers.join(", ")));
                }
                out.join("\n")
            }
        };
        if !text.is_empty() {
            values.insert(key.to_owned(), text);
        }
    }
    (values, unknown)
}

/// A mapping line's key and value: the key may be quoted and hold colons
/// (`'rule-set:cn': …`).
fn split_key(line: &str) -> (&str, &str) {
    if let Some(q) = line.chars().next().filter(|c| *c == '\'' || *c == '"') {
        if let Some(end) = line[1..].find(q) {
            let rest = &line[end + 2..];
            return (&line[..end + 2], rest.strip_prefix(':').unwrap_or(rest));
        }
    }
    match line.find(": ").or_else(|| line.strip_suffix(':').map(|l| l.len())) {
        Some(at) => (&line[..at], line[at + 1..].trim_start_matches(':')),
        None => (line, ""),
    }
}

/// A list's items: a flow list (`[a, b]`), one value, or `- item` lines.
fn list_items(inline: &str, children: &[&str]) -> Vec<String> {
    if let Some(inner) = inline.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        return inner.split(',').map(unquote).filter(|v| !v.is_empty()).collect();
    }
    if !inline.is_empty() {
        return vec![unquote(inline)];
    }
    children.iter().filter_map(|l| l.trim().strip_prefix('-')).map(|item| unquote(strip_comment(item))).filter(|v| !v.is_empty()).collect()
}

/// What the DNS form finds in the override: `Ok(None)` no `dns:` (the
/// profile's DNS), `Ok(Some(values))` one of the form's keys, `Err(())` one
/// the form cannot show (`dns!:`, `enable: false`, other keys: edited in
/// YAML).
pub fn read_dns(text: &str) -> Result<Option<DnsValues>, ()> {
    let Some(range) = find_block(text, &DNS_NAMES) else { return Ok(None) };
    let block = &text[range];
    if key_of(block.lines().next().unwrap_or_default()) != Some("dns") {
        return Err(());
    }
    let (values, unknown) = parse_dns_block(block);
    if unknown.iter().any(|k| k != "enable") || find_enable(block).is_some_and(|on| !on) {
        return Err(());
    }
    Ok(Some(values))
}

/// A block's own `enable:` (none: not written).
fn find_enable(block: &str) -> Option<bool> {
    block.lines().skip(1).find_map(|l| {
        let (k, v) = l.trim().split_once(':')?;
        (k.trim() == "enable").then(|| strip_comment(v).trim() == "true")
    })
}

/// The `dns:` block for the form's values (none when it sets nothing: the
/// profile's DNS as it is).
pub fn dns_block(values: &DnsValues) -> Option<String> {
    let mut out = String::from("dns:\n  enable: true\n");
    let mut any = false;
    for (key, kind) in DNS_KEYS {
        let Some(text) = values.get(key).map(|t| t.trim()).filter(|t| !t.is_empty()) else { continue };
        match kind {
            Kind::Choice(_) | Kind::Text => out.push_str(&format!("  {key}: {}\n", scalar(text))),
            Kind::Bool => out.push_str(&format!("  {key}: {}\n", if text == "true" { "true" } else { "false" })),
            Kind::List => {
                let items: Vec<_> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                if items.is_empty() {
                    continue;
                }
                out.push_str(&format!("  {key}:\n"));
                for item in items {
                    out.push_str(&format!("    - {}\n", scalar(item)));
                }
            }
            Kind::Policy => {
                let entries: Vec<(&str, Vec<&str>)> = text
                    .lines()
                    .filter_map(|l| l.split_once('='))
                    .map(|(p, servers)| (p.trim(), servers.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()))
                    .filter(|(p, servers): &(&str, Vec<&str>)| !p.is_empty() && !servers.is_empty())
                    .collect();
                if entries.is_empty() {
                    continue;
                }
                out.push_str(&format!("  {key}:\n"));
                for (pattern, servers) in entries {
                    out.push_str(&format!("    '{}':\n", pattern.replace('\'', "''")));
                    for server in servers {
                        out.push_str(&format!("      - {}\n", scalar(server)));
                    }
                }
            }
        }
        any = true;
    }
    any.then_some(out)
}

/// The rules form's lines in `+rules:` (its rules, and its comments as
/// `# …`): `None` with no block, `Err(())` when the block is not a plain
/// list.
pub fn read_rules(text: &str) -> Result<Option<Vec<String>>, ()> {
    let Some(range) = find_block(text, &RULES_NAMES) else { return Ok(None) };
    let mut lines = text[range].lines();
    let head = lines.next().unwrap_or_default();
    if !head.split_once(':').is_some_and(|(_, rest)| rest.trim().is_empty()) {
        return Err(());
    }
    let mut rules = Vec::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('#') {
            rules.push(t.to_owned());
            continue;
        }
        rules.push(unquote(t.strip_prefix("- ").ok_or(())?));
    }
    Ok(Some(rules))
}

/// The `+rules:` block for the form's lines (none when they are empty): a
/// rule a line, and a line starting with `#` a comment.
pub fn rules_block(lines: &[String]) -> Option<String> {
    let lines: Vec<_> = lines.iter().map(|r| r.trim()).filter(|r| !r.is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    Some(lines.iter().fold(String::from("+rules:\n"), |out, line| {
        if line.starts_with('#') { format!("{out}  {line}\n") } else { format!("{out}  - {}\n", scalar(line)) }
    }))
}

/// A profile's own `dns:` block, as the profile writes it (none when it
/// has none at the top level).
pub fn profile_dns_block(profile: &str) -> Option<&str> {
    find_block(profile, &["dns"]).map(|range| profile[range].trim_end())
}

/// `value` without a trailing `# comment` (one after a space, outside
/// quotes).
fn strip_comment(value: &str) -> &str {
    let mut quote = None;
    let bytes = value.as_bytes();
    for (i, c) in value.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '#') if i == 0 || bytes[i - 1] == b' ' => return &value[..i],
            _ => {}
        }
    }
    value
}

/// Where a YAML error in the override is (`mihobar-runtime`'s
/// `override.yaml: … at line 2 column 1, …`): its line and column, from 0.
pub fn error_position(message: &str) -> Option<(u32, u32)> {
    let rest = message.strip_prefix("override.yaml:")?;
    let at = rest.find(" at line ")?;
    let mut words = rest[at + " at line ".len()..].split(|c: char| c == ' ' || c == ',');
    let line: u32 = words.next()?.parse().ok()?;
    let column: u32 = (words.next()? == "column").then(|| words.next()?.parse().ok()).flatten()?;
    Some((line.saturating_sub(1), column.saturating_sub(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# my override\nsniffer:\n  enable: true\n\n# DNS below\ndns:\n  enable: true\n  enhanced-mode: fake-ip\n  nameserver:\n    - 'https://a/dns-query'\n\n# rules\n+rules:\n  - DOMAIN,a.com,DIRECT\n";

    #[test]
    fn finds_and_replaces_blocks_keeping_the_rest() {
        let range = find_block(TEXT, &DNS_NAMES).unwrap();
        assert!(TEXT[range.clone()].starts_with("dns:\n"));
        assert!(TEXT[range].ends_with("dns-query'\n\n"));
        let without = set_block(TEXT, &DNS_NAMES, None);
        assert_eq!(without, "# my override\nsniffer:\n  enable: true\n\n# DNS below\n# rules\n+rules:\n  - DOMAIN,a.com,DIRECT\n");
        let added = set_block("sniffer:\n  enable: true\n", &RULES_NAMES, Some("+rules:\n  - X"));
        assert_eq!(added, "sniffer:\n  enable: true\n\n+rules:\n  - X\n");
        assert_eq!(set_block("", &RULES_NAMES, Some("+rules:\n  - X\n")), "+rules:\n  - X\n");
    }

    #[test]
    fn reads_back_what_the_forms_write() {
        let mut values = DnsValues::new();
        values.insert("enhanced-mode".into(), "redir-host".into());
        values.insert("ipv6".into(), "false".into());
        values.insert("nameserver".into(), "https://a/dns-query\n\ntls://b".into());
        values.insert("nameserver-policy".into(), "rule-set:cn = 223.5.5.5, https://doh.pub/dns-query\n+.lan = system".into());
        values.insert("fake-ip-filter-mode".into(), "rule".into());
        values.insert("fake-ip-filter".into(), "DOMAIN-SUFFIX,lan,real-ip\nMATCH,fake-ip".into());
        let block = dns_block(&values).unwrap();
        assert!(block.contains("  nameserver-policy:\n    'rule-set:cn':\n      - 223.5.5.5\n      - https://doh.pub/dns-query\n    '+.lan':\n      - system\n"));
        let text = set_block(TEXT, &DNS_NAMES, Some(&block));
        let mut back = read_dns(&text).unwrap().unwrap();
        values.insert("nameserver".into(), "https://a/dns-query\ntls://b".into());
        assert_eq!(back, values);
        // Nothing set: no block, the profile's DNS.
        back.clear();
        assert_eq!(dns_block(&back), None);
        assert_eq!(read_dns("sniffer: {}\n"), Ok(None));
        assert_eq!(read_dns("dns!:\n  enable: false\n"), Err(()));
        assert_eq!(read_dns("dns:\n  enable: false\n"), Err(()));
        assert_eq!(read_dns("dns:\n  fallback-filter:\n    geoip: true\n"), Err(()));
        let rules = vec!["# mine".to_owned(), "DOMAIN,a.com,DIRECT".to_owned(), "DOMAIN-KEYWORD,x #y,PROXY".to_owned()];
        let text = set_block(TEXT, &RULES_NAMES, rules_block(&rules).as_deref());
        assert!(text.contains("+rules:\n  # mine\n  - DOMAIN,a.com,DIRECT\n"));
        assert_eq!(read_rules(&text), Ok(Some(rules)));
        assert_eq!(read_rules("sniffer: {}\n"), Ok(None));
        assert_eq!(read_rules("+rules: [a]\n"), Err(()));
        assert_eq!(rules_block(&[" ".into()]), None);
        // Comments alone stay comments.
        assert_eq!(rules_block(&["# only".into()]).as_deref(), Some("+rules:\n  # only\n"));
    }

    #[test]
    fn finds_where_a_yaml_error_is() {
        let e = "override.yaml: did not find expected ',' or ']' at line 2 column 1, while parsing a flow sequence at line 1 column 6";
        assert_eq!(error_position(e), Some((1, 0)));
        assert_eq!(error_position("override.yaml: `+rules` needs a list (rules)"), None);
        assert_eq!(error_position("profile: x at line 3 column 2"), None);
    }

    #[test]
    fn reads_a_profiles_dns() {
        let profile = "mixed-port: 7890\ndns:\n    enable: true\n    enhanced-mode: fake-ip # mode\n    fake-ip-filter-mode: rule\n    fake-ip-filter:\n      - 'DOMAIN-SUFFIX,lan,real-ip'\n    default-nameserver: [223.5.5.5, '119.29.29.29']\n    nameserver:\n    - https://a/dns-query\n    - tls://b # second\n    respect-rules: true\n    nameserver-policy:\n      'rule-set:cn': [1.1.1.1, tls://c]\n      '+.lan':\n        - system\n      geosite:private: 10.0.0.1\n    fallback-filter:\n      geoip: true\nrules: []\n";
        let block = profile_dns_block(profile).unwrap();
        assert!(block.starts_with("dns:\n") && block.ends_with("geoip: true"));
        let (values, unknown) = parse_dns_block(block);
        let get = |k: &str| values.get(k).map(String::as_str);
        assert_eq!(get("enhanced-mode"), Some("fake-ip"));
        assert_eq!(get("default-nameserver"), Some("223.5.5.5\n119.29.29.29"));
        assert_eq!(get("nameserver"), Some("https://a/dns-query\ntls://b"));
        assert_eq!(get("fake-ip-filter-mode"), Some("rule"));
        assert_eq!(get("fake-ip-filter"), Some("DOMAIN-SUFFIX,lan,real-ip"));
        assert_eq!(get("respect-rules"), Some("true"));
        assert_eq!(get("nameserver-policy"), Some("rule-set:cn = 1.1.1.1, tls://c\n+.lan = system\ngeosite:private = 10.0.0.1"));
        assert_eq!(unknown, ["enable", "fallback-filter"]);
        assert_eq!(profile_dns_block("mixed-port: 1\n"), None);
    }

    #[test]
    fn quotes_only_what_needs_it() {
        assert_eq!(scalar("223.5.5.5"), "223.5.5.5");
        assert_eq!(scalar("*.lan"), "'*.lan'");
        assert_eq!(scalar("+.local"), "'+.local'");
        assert_eq!(scalar("it's"), "it's");
        assert_eq!(scalar("'q'"), "'''q'''");
        assert_eq!(scalar("off"), "'off'");
        assert_eq!(unquote("'''q'''"), "'q'");
    }
}
