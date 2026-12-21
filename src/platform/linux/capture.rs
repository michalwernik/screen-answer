use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

const MAX_IMAGE: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct Output {
    name: String,
    logical: Option<Logical>,
}

#[derive(Deserialize)]
struct Logical {
    scale: f64,
}

/// Native scale preserves small text; JPEG bounds upload costs. No file or clipboard access.
pub async fn capture() -> Result<Vec<u8>> {
    timeout(Duration::from_secs(15), capture_inner())
        .await
        .context("Screenshot capture timed out.")?
}

async fn capture_inner() -> Result<Vec<u8>> {
    let result = Command::new("niri")
        .args(["msg", "-j", "focused-output"])
        .kill_on_drop(true)
        .output()
        .await
        .context("Cannot start niri.")?;
    if !result.status.success() {
        bail!("Cannot determine the active Niri monitor.");
    }
    let output: Output = serde_json::from_slice(&result.stdout).context("No active monitor.")?;
    let scale = output.logical.map(|l| l.scale).unwrap_or(1.0);
    if !scale.is_finite() || scale <= 0.0 {
        bail!("Invalid monitor scale.");
    }
    let scale = scale.to_string();
    let mut child = Command::new("grim")
        .args([
            "-o",
            &output.name,
            "-s",
            &scale,
            "-t",
            "jpeg",
            "-q",
            "85",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .context("Cannot start grim. Install grim with JPEG support.")?;
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .context("No grim output.")?
        .take(MAX_IMAGE as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > MAX_IMAGE {
        bail!("Screenshot exceeds the 4 MiB limit; reduce the monitor resolution.");
    }
    if !child.wait().await?.success() {
        bail!("grim capture failed (check compositor screencopy support).");
    }
    if !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        bail!("grim did not return a JPEG image.");
    }
    Ok(bytes)
}
