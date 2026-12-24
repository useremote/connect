//! One run of remote-engine.exe: how it is started and replaced, what it writes, and why it ended.
use super::engine_path;
use crate::policy::Permissions;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, sync::Arc, time::{Duration, Instant}};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::mpsc,
    time::timeout,
};

/// What an engine wrote, for the stream it belongs to: a packet, or at its end the last line it said.
pub(super) type Frame = (Arc<str>, Result<Vec<u8>, String>);

/// The last line of `text` worth showing: printable and short.
fn last_line(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    let line = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or_default();
    line.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// Why the engine ended, for the person here. It exits with 2 when a stream can't start and 3 when a running one
/// stops, and says why (its README). Anything else is a crash, whatever it wrote.
pub(super) fn engine_reason(code: Option<i32>, said: &str) -> String {
    let said = said.trim_start_matches("The stream stopped on the host.").trim();
    match code {
        Some(2) if !said.is_empty() => format!("Streaming couldn't start. {said}"),
        Some(3) if !said.is_empty() => format!("Streaming stopped. {said}"),
        _ => "The streaming engine stopped unexpectedly. Connect again. If it keeps happening, update the graphics driver.".into(),
    }
}

// Dropping the session kills capture, including on disconnect, Stop and app exit.
pub(super) struct Engine {
    pub(super) id: String,
    pub(super) generation: Arc<str>,
    child: Option<tokio::process::Child>,
    input: tokio::process::ChildStdin,
    /// When the engine was last asked for statistics.
    pub(super) asked_stats: Option<Instant>,
    /// When the engine was last asked for a keyframe for a joining viewer.
    pub(super) asked_keyframe: Option<Instant>,
    /// The viewer's last runtime quality line (`adapt <kbps> <fps> <scale>`), written again to an engine that replaces this one.
    pub(super) tune: Option<String>,
    /// When the engine was last given one, so a viewer cannot flood it.
    pub(super) asked_tune: Option<Instant>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Closing stdin lets the native session restore the host audio and release keys.
        // Keep kill_on_drop as a backstop for a blocked encoder.
        if let Some(mut child) = self.child.take() {
            tokio::spawn(async move {
                let _ = timeout(Duration::from_secs(2), child.wait()).await;
            });
        }
    }
}

impl Engine {
    pub(super) async fn replace(old: Option<Self>, id: &str, allowed: Permissions, granted: &str, options: &str,
        out: mpsc::Sender<Frame>) -> Result<Self, String> {
        const SETTINGS: &str = "The dashboard asked for a stream this version can't make. Update Remote Connect and the dashboard.";
        let mut tune = None;
        if let Some(mut old) = old {
            tune = old.tune.take();
            let child = old.child.take();
            drop(old); // EOF releases held keys before another engine can read input.
            if let Some(mut child) = child {
                if timeout(Duration::from_secs(1), child.wait()).await.is_err() { let _ = child.kill().await; }
            }
        }
        let mut options = allowed.engine_options(options).ok_or(SETTINGS)?;
        if !allowed.elevated {
            let mut fields: Vec<_> = options.split_whitespace().collect();
            fields[10] = "0";
            options = fields.join(" ");
        }
        let mut engine = Self::launch(&engine_path()?, id, allowed.engine_access_for(granted), &options, out).await?;
        // The quality the viewer had settled on survives the engine being replaced under the same stream.
        if let Some(line) = tune {
            if engine.write(&line).await { engine.tune = Some(line); }
        }
        Ok(engine)
    }

    /// Writes one line. False when the engine didn't take it within a second.
    pub(super) async fn write(&mut self, line: &str) -> bool {
        matches!(timeout(Duration::from_secs(1), self.input.write_all(format!("{line}\n").as_bytes())).await, Ok(Ok(())))
    }

    /// Writes the lines that release what is held, as `write` does.
    pub(super) async fn release(&mut self, lines: &[String]) -> bool {
        let text = lines.join("\n") + "\n";
        // Flushed, because on Windows a write only reports an earlier one's failure.
        let written = async { self.input.write_all(text.as_bytes()).await?; self.input.flush().await };
        matches!(timeout(Duration::from_secs(1), written).await, Ok(Ok(())))
    }

    /// Ends an engine that takes no more input. The reader then reports the end, with the reason if it gave one.
    pub(super) fn give_up(&mut self) {
        if let Some(child) = &mut self.child { let _ = child.start_kill(); }
    }

    /// Its exit code, and why it ended by itself from that and the last thing it said.
    pub(super) async fn why_ended(mut self, said: &str) -> (Option<i32>, String) {
        let status = match self.child.take() {
            Some(mut child) => timeout(Duration::from_secs(1), child.wait()).await.ok().and_then(Result::ok),
            None => None,
        };
        let code = status.and_then(|s| s.code());
        (code, engine_reason(code, said))
    }

    pub(super) async fn launch(
        path: &Path,
        id: &str,
        access: &str,
        options: &str,
        out: mpsc::Sender<Frame>,
    ) -> Result<Self, String> {
        const BLOCKED: &str = "Windows couldn't start the streaming engine. Check that antivirus software didn't block remote-engine.exe, or run the installer again.";
        if !matches!(access, "full" | "elevated" | "user" | "view")
            || id.len() != 32
            || !id.is_ascii()
            || options.len() > 1024
            || options.contains(['\r', '\n'])
        {
            return Err("The dashboard sent a stream request this app can't read.".into());
        }
        let mut prefix = Vec::new();
        for offset in (0..32).step_by(2) {
            prefix.push(u8::from_str_radix(&id[offset..offset + 2], 16).map_err(|_| "The dashboard sent a stream request this app can't read.")?);
        }
        let mut cmd = Command::new(path);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg(access);
        // Older engines reject the extra argument. A restricted stream needs both the cover and input filter.
        #[cfg(windows)]
        if access != "full" { cmd.arg(std::process::id().to_string()); }
        cmd.env_remove("REMOTE_UPDATE_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = crate::tray::spawn_engine(&mut cmd).map_err(|_| BLOCKED)?;
        let (Some(mut input), Some(mut stdout), Some(mut stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            return Err(BLOCKED.into());
        };
        input.write_all(format!("{options}\n").as_bytes()).await.map_err(|_| engine_reason(None, ""))?;
        // Read to its end so the engine never waits on it. Only the tail matters.
        let said = tokio::spawn(async move {
            let (mut tail, mut chunk) = (Vec::new(), [0; 1024]);
            while let Ok(n @ 1..) = stderr.read(&mut chunk).await {
                tail.extend_from_slice(&chunk[..n]);
                tail.drain(..tail.len().saturating_sub(2048));
            }
            last_line(&tail)
        });
        let stream: Arc<str> = Arc::from(id);
        let generation = stream.clone();
        tokio::spawn(async move {
            while let Ok(n) = stdout.read_u32().await {
                if !(2..=16_777_217).contains(&n) {
                    break;
                }
                let mut packet = vec![0; 16 + n as usize];
                packet[..16].copy_from_slice(&prefix);
                if stdout.read_exact(&mut packet[16..]).await.is_err() {
                    break;
                }
                // Statistics travel on only as the known fields (engine_stats). A malformed report is skipped.
                if packet[16] == 5 {
                    let Some(report) = engine_stats(&packet[17..]) else { continue };
                    packet.truncate(17);
                    packet.extend_from_slice(report.as_bytes());
                }
                if out.send((stream.clone(), Ok(packet))).await.is_err() {
                    break;
                }
            }
            let said = timeout(Duration::from_secs(1), said).await.ok().and_then(Result::ok).unwrap_or_default();
            let _ = out.send((stream, Err(said))).await;
        });
        Ok(Self {
            id: id.to_owned(),
            generation,
            input,
            child: Some(child),
            asked_stats: None,
            asked_keyframe: None,
            tune: None,
            asked_tune: None,
        })
    }
}

/// The engine's answer to `stats` (a type 5 record, engine README "Stream statistics", version 1), cut to the fields
/// the dashboard reads: whole numbers or decimals, never negative, null only where the engine may report none.
/// Anything else, or a report from another version, is dropped, so nothing else the engine writes reaches the dashboard.
fn engine_stats(raw: &[u8]) -> Option<String> {
    const NUMBERS: [&str; 14] = ["windowMs", "captured", "encoded", "capturedFps", "encodedFps", "captureDuplicates",
        "captureTimeouts", "encodedRepeats", "preEncodeDrops", "cadenceSkips", "encoderDrops", "encoderQueueOverflows",
        "encoderQueueDepth", "encodeSamples"];
    const NULLABLE: [&str; 4] = ["captureMissed", "encodeMsAvg", "encodeMsP95", "hostInputToEncodeMs"];
    if raw.len() > ENGINE_STATS_MAX { return None; }
    let report: Value = serde_json::from_slice(raw).ok()?;
    let count = |v: &Value| v.as_f64().filter(|n| n.is_finite() && (0.0..=1e12).contains(n)).map(|_| v.clone());
    if report.get("version")?.as_u64()? != 1 { return None; }
    let display = report.get("displayId")?.as_i64().filter(|d| (-1..=1_000_000).contains(d))?;
    let mut out = serde_json::Map::new();
    out.insert("version".into(), json!(1));
    out.insert("displayId".into(), json!(display));
    for key in NUMBERS {
        out.insert(key.into(), count(report.get(key)?)?);
    }
    for key in NULLABLE {
        let value = match report.get(key) { None | Some(Value::Null) => Value::Null, Some(v) => count(v)? };
        out.insert(key.into(), value);
    }
    Some(Value::Object(out).to_string())
}
/// The longest statistics record forwarded. The dashboard drops a longer one (protocol/protocol.json).
const ENGINE_STATS_MAX: usize = 2048;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_limit_matches_the_protocol_folder() {
        assert_eq!(crate::shared_protocol()["engine"]["statsMaxBytes"], ENGINE_STATS_MAX);
    }

    #[test]
    fn engine_endings_read_plainly() {
        assert_eq!(engine_reason(Some(2), "No encoder"), "Streaming couldn't start. No encoder");
        assert!(engine_reason(Some(-1073741819), "0xdeadbeef").starts_with("The streaming engine stopped unexpectedly."), "a crash shows no internals");
        assert_eq!(last_line(b"one\r\ntwo\x07\r\n\r\n"), "two");
        assert_eq!(last_line(b""), "");
    }

    #[test]
    fn engine_stats_keeps_only_known_fields() {
        let full = r#"{"version":1,"displayId":0,"windowMs":1002,"captured":3600,"encoded":3610,"capturedFps":59.9,
            "encodedFps":60.1,"captureMissed":4,"captureDuplicates":0,"captureTimeouts":12,"encodedRepeats":10,
            "preEncodeDrops":2,"cadenceSkips":1,"encoderDrops":0,"encoderQueueOverflows":3,"encoderQueueDepth":1,
            "encodeSamples":60,"encodeMsAvg":2.5,"encodeMsP95":4.75,"hostInputToEncodeMs":null,"path":"C:\\x"}"#;
        let report: Value = serde_json::from_str(&engine_stats(full.as_bytes()).unwrap()).unwrap();
        assert_eq!(report["encodedFps"], json!(60.1));
        assert_eq!(report["encodeMsP95"], json!(4.75));
        assert_eq!(report["hostInputToEncodeMs"], Value::Null);
        assert_eq!(report["captureMissed"], json!(4));
        assert!(report.get("path").is_none(), "unknown fields stay on this computer");
        assert_eq!(report.as_object().unwrap().len(), 20);
        // Nullable fields may be missing; the rest may not.
        let sparse = full.replace(r#""captureMissed":4,"#, "");
        assert_eq!(serde_json::from_str::<Value>(&engine_stats(sparse.as_bytes()).unwrap()).unwrap()["captureMissed"], Value::Null);
        for bad in [String::new(), "null".into(), "[]".into(), full.replace(r#""version":1"#, r#""version":2"#),
            full.replace(r#""encoded":3610,"#, ""), full.replace(r#""encoderDrops":0"#, r#""encoderDrops":-1"#),
            full.replace(r#""encodeMsAvg":2.5"#, r#""encodeMsAvg":"2.5""#), full.replace(r#""displayId":0"#, r#""displayId":-2"#),
            format!("{{\"version\":1,\"pad\":\"{}\"}}", "x".repeat(ENGINE_STATS_MAX))] {
            assert!(engine_stats(bad.as_bytes()).is_none(), "{bad}");
        }
    }
}
