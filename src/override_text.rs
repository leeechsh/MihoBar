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

/// The DNS form: the override's `dns:` (absent: the profile's own DNS).
#[derive(Clone, Debug, PartialEq)]
pub struct DnsForm {
    pub enhanced_mode: String,
    pub default_nameserver: Vec<String>,
    pub nameserver: Vec<String>,
    pub fake_ip_filter: Vec<String>,
}

impl Default for DnsForm {
    /// What the form offers first (MihoBar's TUN fallback).
    fn default() -> Self {
        Self {
            enhanced_mode: "fake-ip".into(),
            default_nameserver: vec!["223.5.5.5".into(), "119.29.29.29".into()],
            nameserver: vec!["https://dns.alidns.com/dns-query".into(), "https://doh.pub/dns-query".into()],
            fake_ip_filter: vec!["*.lan".into(), "*.local".into(), "+.msftconnecttest.com".into(), "+.msftncsi.com".into()],
        }
    }
}

pub const DNS_NAMES: [&str; 2] = ["dns", "dns!"];
pub const RULES_NAMES: [&str; 1] = ["+rules"];

/// What the DNS form finds in `text`: `Ok(None)` no `dns:` block (the
/// profile's DNS), `Ok(Some(form))` one the form wrote, `Err(())` one of
/// another shape (edited in YAML).
pub fn read_dns(text: &str) -> Result<Option<DnsForm>, ()> {
    let Some(range) = find_block(text, &DNS_NAMES) else { return Ok(None) };
    let mut lines = text[range].lines();
    if key_of(lines.next().unwrap_or_default()) != Some("dns") {
        return Err(());
    }
    let mut form = DnsForm { enhanced_mode: String::new(), default_nameserver: vec![], nameserver: vec![], fake_ip_filter: vec![] };
    let mut list: Option<&mut Vec<String>> = None;
    for line in lines {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if let Some(item) = line.strip_prefix("    - ") {
            list.as_mut().ok_or(())?.push(unquote(item));
            continue;
        }
        let Some(entry) = line.strip_prefix("  ").filter(|l| !l.starts_with(' ')) else { return Err(()) };
        let (key, value) = entry.split_once(':').ok_or(())?;
        let value = value.trim();
        list = None;
        match (key.trim(), value) {
            ("enable", "true") => {}
            ("enhanced-mode", v) if !v.is_empty() => form.enhanced_mode = unquote(v),
            ("fake-ip-filter-mode", "blacklist") => {}
            ("default-nameserver", "") => list = Some(&mut form.default_nameserver),
            ("nameserver", "") => list = Some(&mut form.nameserver),
            ("fake-ip-filter", "") => list = Some(&mut form.fake_ip_filter),
            _ => return Err(()),
        }
    }
    Ok(Some(form))
}

/// The `dns:` block the form writes.
pub fn dns_block(form: &DnsForm) -> String {
    let mut out = String::from("dns:\n  enable: true\n");
    out.push_str(&format!("  enhanced-mode: {}\n", scalar(&form.enhanced_mode)));
    for (key, items) in [("default-nameserver", &form.default_nameserver), ("nameserver", &form.nameserver), ("fake-ip-filter", &form.fake_ip_filter)] {
        let items: Vec<_> = items.iter().map(|i| i.trim()).filter(|i| !i.is_empty()).collect();
        if items.is_empty() {
            continue;
        }
        if key == "fake-ip-filter" {
            // The form's entries are domains: a profile's `rule` mode
            // (entries such as `DOMAIN-SUFFIX,lan,real-ip`) would refuse them.
            out.push_str("  fake-ip-filter-mode: blacklist\n");
        }
        out.push_str(&format!("  {key}:\n"));
        for item in items {
            out.push_str(&format!("    - {}\n", scalar(item)));
        }
    }
    out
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
        let form = DnsForm::default();
        let text = set_block(TEXT, &DNS_NAMES, Some(&dns_block(&form)));
        assert!(text.contains("  fake-ip-filter-mode: blacklist\n  fake-ip-filter:\n"));
        assert_eq!(read_dns(&text), Ok(Some(form)));
        assert_eq!(read_dns("dns:\n  fake-ip-filter-mode: rule\n"), Err(()));
        assert_eq!(read_dns("sniffer: {}\n"), Ok(None));
        assert_eq!(read_dns("dns!:\n  enable: false\n"), Err(()));
        assert_eq!(read_dns("dns:\n  nameserver-policy:\n    a: b\n"), Err(()));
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
