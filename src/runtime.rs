//! The core's runtime config (`runtime/config.yaml`): the selected profile,
//! the user's `override.yaml` and the panel's settings, merged and checked
//! by `mihobar-runtime`, a process of its own that ends right after. The
//! menu bar process parses no YAML itself, so a large subscription costs
//! it nothing; it passes its settings in and reads one line back.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;

const BINARY: &str = "mihobar-runtime";

/// Where `mihobar-runtime` is: `$MIHOBAR_RUNTIME`, else beside the app's
/// executable (`Contents/MacOS`, where `scripts/package.sh` puts it), else
/// the build in this checkout (development and tests).
pub fn binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MIHOBAR_RUNTIME").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(BINARY)));
    let built = ["release", "debug"].map(|profile| Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime/target").join(profile).join(BINARY));
    beside.into_iter().chain(built).find(|p| p.is_file())
}

/// What `mihobar-runtime` answered.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Built {
    pub ok: bool,
    pub error: Option<String>,
    /// The runtime config written (none when only checking).
    pub runtime: Option<PathBuf>,
    /// The override's keys the panel manages, dropped.
    pub ignored: Vec<String>,
    /// What was added because the result lacked it.
    pub fallbacks: Vec<String>,
    /// The result itself (`Options::print`).
    pub yaml: Option<String>,
}

/// How to run it.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Only check: write no runtime config.
    pub check_only: bool,
    /// An override other than `override.yaml` (a draft).
    pub override_file: Option<PathBuf>,
    /// Answer with the result's YAML.
    pub print: bool,
}

/// Runs `binary` on `profile` in the core's home `home` with the core
/// `core`; `input` is the panel's settings (JSON). `Err`: why the profile,
/// the override or their result is no good (mihomo's own words when its
/// check failed).
pub fn build(binary: &Path, home: &Path, profile: &Path, core: &Path, options: &Options, input: &serde_json::Value) -> Result<Built, String> {
    let mut command = Command::new(binary);
    command.arg("--home").arg(home).arg("--profile").arg(profile).arg("--core").arg(core);
    if options.check_only {
        command.arg("--check-only");
    }
    if let Some(file) = &options.override_file {
        command.arg("--override").arg(file);
    }
    if options.print {
        command.arg("--print");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to run {BINARY}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes());
    }
    let output = child.wait_with_output().map_err(|e| format!("{BINARY}: {e}"))?;
    let line = String::from_utf8_lossy(&output.stdout);
    let built: Built = serde_json::from_str(line.trim()).map_err(|_| format!("{BINARY} exited with {}: {}", output.status, line.trim()))?;
    if built.ok { Ok(built) } else { Err(built.error.unwrap_or_else(|| format!("{BINARY} failed"))) }
}
