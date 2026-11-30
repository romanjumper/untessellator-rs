//! Untessellator's bridge to SolidCraft: builds a STEP solid with `solidcraft-cli` (on the PATH, or
//! $SOLIDCRAFT_CLI) and reads back SolidCraft's measure of it.

use std::path::Path;
use std::process::Command;

/// The SolidCraft command: $SOLIDCRAFT_CLI, else `solidcraft-cli`.
pub fn cli() -> String {
    std::env::var("SOLIDCRAFT_CLI").unwrap_or_else(|_| "solidcraft-cli".into())
}

/// Whether the SolidCraft command runs here.
pub fn available() -> bool {
    Command::new(cli()).arg("--help").output().is_ok()
}

/// "1 body", "2 bodies".
pub fn bodies(n: usize) -> String {
    format!("{n} {}", if n == 1 { "body" } else { "bodies" })
}

/// Builds the STEP solid in SolidCraft and saves it as a design at `sc`: SolidCraft's measure of it, in a line
/// (bodies, closed, faces by type, volume, and what SolidCraft warns of).
pub fn build(step: &Path, sc: &Path) -> Result<String, String> {
    let cli = cli();
    let out = Command::new(&cli)
        .arg("run")
        .arg(step)
        .arg("--save")
        .arg(sc)
        .arg("--quiet")
        .output()
        .map_err(|e| format!("{cli} not run ({e}); the STEP is written"))?;
    if !out.status.success() {
        return Err(format!(
            "{cli} could not build it: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let json = eval(sc)?;
    Ok(summary(&json))
}

/// SolidCraft's measure of a design or a STEP file (`solidcraft-cli eval`): its JSON.
pub fn eval(path: &Path) -> Result<String, String> {
    let cli = cli();
    let out = Command::new(&cli)
        .arg("eval")
        .arg(path)
        .output()
        .map_err(|e| format!("{cli} eval: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{cli} could not measure {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The line of `solidcraft-cli eval`'s JSON worth printing: bodies, closed, faces by type, volume and warnings.
pub fn summary(json: &str) -> String {
    // the few numbers worth a line, read without a JSON parser: every body's values of a key (before the totals)
    let json = json.split("\"total\":").next().unwrap_or_default();
    let values = |key: &str| -> Vec<&str> {
        json.match_indices(&format!("\"{key}\":"))
            .map(|(i, m)| {
                let rest = json[i + m.len()..].trim_start();
                let end = if rest.starts_with('{') {
                    rest.find('}').map_or(rest.len(), |e| e + 1)
                } else if rest.starts_with('"') {
                    // a string: to its closing quote, past escaped ones
                    let mut esc = false;
                    rest.char_indices()
                        .skip(1)
                        .find(|&(_, c)| {
                            let close = c == '"' && !esc;
                            esc = c == '\\' && !esc;
                            close
                        })
                        .map_or(rest.len(), |(e, _)| e + 1)
                } else {
                    rest.find([',', '}', '\n']).unwrap_or(rest.len())
                };
                rest[..end].trim()
            })
            .collect()
    };
    let closed = values("closed");
    // what SolidCraft says of the solid it read (seams it added, edges off their faces, a kernel check it fails)
    let warnings: Vec<String> = values("warning")
        .iter()
        .filter(|w| w.starts_with('"'))
        .map(|w| w.trim_matches('"').replace("\\\"", "\""))
        .collect();
    let volumes = values("volume_mm3");
    let volume = match volumes
        .iter()
        .map(|v| v.parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(v) if !v.is_empty() => format!("{:.3}", v.iter().sum::<f64>()),
        _ => "?".into(),
    };
    // faces by type, over every body
    let mut types: std::collections::BTreeMap<String, u64> = Default::default();
    for obj in values("face_types") {
        for pair in obj.trim_matches(['{', '}']).split(',') {
            if let Some((k, v)) = pair.split_once(':') {
                *types
                    .entry(k.trim().trim_matches('"').to_string())
                    .or_default() += v.trim().parse().unwrap_or(0);
            }
        }
    }
    let faces: u64 = types.values().sum();
    let types: Vec<String> = types.iter().map(|(k, v)| format!("{v} {k}")).collect();
    format!(
        "{}, {}, {faces} faces ({}), volume {volume} mm3{}",
        bodies(closed.len()),
        if !closed.is_empty() && closed.iter().all(|c| *c == "true") {
            "closed"
        } else {
            "NOT closed"
        },
        types.join(", "),
        if warnings.is_empty() {
            String::new()
        } else {
            format!("\n  SolidCraft: {}", warnings.join("; "))
        }
    )
}
