//! `mihobar-runtime`: writes MihoBar's runtime config and checks it.
//!
//! ```text
//! mihobar-runtime --home DIR --profile FILE --core MIHOMO [--check-only]
//!                 [--override FILE] [--print]
//! ```
//!
//! Reads the app's settings from stdin (one JSON object, `Input`), merges
//! `FILE`, `DIR/override.yaml` and those settings, and checks the result
//! with `MIHOMO -d DIR -f … -t`. Passing, it becomes `DIR/runtime/config.yaml`
//! (`--check-only`: nothing is written; the app checks a downloaded
//! subscription so before it replaces the old one). Prints one JSON line:
//! `{"ok":true,"runtime":…,"ignored":[…],"fallbacks":[…]}` or
//! `{"ok":false,"error":…}`. A missing `override.yaml` is created with
//! comments only. `--override FILE` reads that override instead (the
//! dashboard checks a draft so before saving it); `--print` adds the
//! result as `"yaml"` (its preview).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mihobar_runtime::{Input, OVERRIDE_TEMPLATE, build};
use serde_json::json;

/// How long `mihomo -t` may take (as the app's own check).
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

struct Args {
    home: PathBuf,
    profile: PathBuf,
    core: PathBuf,
    check_only: bool,
    override_file: Option<PathBuf>,
    print: bool,
}

fn args() -> Result<Args, String> {
    let (mut home, mut profile, mut core, mut check_only, mut override_file, mut print) = (None, None, None, false, None, false);
    let mut it = std::env::args_os().skip(1);
    while let Some(arg) = it.next() {
        match arg.to_str() {
            Some("--home") => home = it.next().map(PathBuf::from),
            Some("--profile") => profile = it.next().map(PathBuf::from),
            Some("--core") => core = it.next().map(PathBuf::from),
            Some("--check-only") => check_only = true,
            Some("--override") => override_file = it.next().map(PathBuf::from),
            Some("--print") => print = true,
            _ => return Err(format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    Ok(Args {
        home: home.ok_or("--home is missing")?,
        profile: profile.ok_or("--profile is missing")?,
        core: core.ok_or("--core is missing")?,
        check_only,
        override_file,
        print,
    })
}

fn main() {
    let line = match run() {
        Ok(value) => value,
        Err(error) => json!({ "ok": false, "error": error }),
    };
    println!("{line}");
}

fn run() -> Result<serde_json::Value, String> {
    let args = args()?;
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin).map_err(|e| format!("stdin: {e}"))?;
    let input: Input = if stdin.trim().is_empty() { Input::default() } else { serde_json::from_str(&stdin).map_err(|e| format!("stdin: {e}"))? };

    let profile = std::fs::read_to_string(&args.profile).map_err(|e| format!("{}: {e}", args.profile.display()))?;
    let default_override = args.home.join("override.yaml");
    let override_path = args.override_file.clone().unwrap_or_else(|| default_override.clone());
    let override_text = match std::fs::read_to_string(&override_path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && override_path == default_override => {
            // A file to edit, with the syntax in its comments.
            let _ = std::fs::write(&override_path, OVERRIDE_TEMPLATE);
            None
        }
        Err(e) => return Err(format!("{}: {e}", override_path.display())),
    };
    let built = build(&profile, override_text.as_deref(), &input)?;

    let dir = args.home.join("runtime");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let target = dir.join("config.yaml");
    let tmp = dir.join(if args.check_only { "check.yaml" } else { "config.yaml.tmp" });
    std::fs::write(&tmp, &built.yaml).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let checked = check(&args.core, &args.home, &tmp);
    if args.check_only || checked.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    checked?;
    if !args.check_only {
        std::fs::rename(&tmp, &target).map_err(|e| format!("{}: {e}", target.display()))?;
        // The groups' order, for the panel (it parses no YAML).
        let groups = dir.join("groups.json");
        let _ = std::fs::write(&groups, json!(built.groups).to_string());
    }
    Ok(json!({
        "ok": true,
        "runtime": (!args.check_only).then(|| target.display().to_string()),
        "ignored": built.ignored,
        "fallbacks": built.fallbacks,
        "yaml": args.print.then_some(built.yaml),
    }))
}

/// `mihomo -t` on `config`, in the core's home: `Err` with its output.
fn check(core: &Path, home: &Path, config: &Path) -> Result<(), String> {
    let mut child = Command::new(core)
        .current_dir(home)
        .arg("-d")
        .arg(home)
        .arg("-f")
        .arg(config)
        .arg("-t")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to run mihomo -t: {e}"))?;
    let output = Arc::new(Mutex::new(String::new()));
    let streams: Vec<Box<dyn Read + Send>> = [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)]
        .into_iter()
        .flatten()
        .collect();
    let readers: Vec<_> = streams
        .into_iter()
        .map(|mut stream| {
            let output = output.clone();
            std::thread::spawn(move || {
                let mut buf = String::new();
                let _ = stream.read_to_string(&mut buf);
                output.lock().unwrap().push_str(&buf);
            })
        })
        .collect();
    let deadline = Instant::now() + CHECK_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    for reader in readers {
        let _ = reader.join();
    }
    let text = output.lock().unwrap().trim().to_owned();
    match status {
        None => Err(format!("mihomo -t timed out after {} seconds.\n{text}", CHECK_TIMEOUT.as_secs()).trim().to_owned()),
        Some(s) if !s.success() => Err(if text.is_empty() { format!("mihomo -t exited with code {}.", s.code().unwrap_or(-1)) } else { text }),
        Some(_) => Ok(()),
    }
}
