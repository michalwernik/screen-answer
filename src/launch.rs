//! Interactive first setup and prompt-free starts. No API request is made here.
use crate::{
    Cli, Settings, Startup, api, client, config, credentials, keybind, lock, menu, platform,
    preferences, prompt, secret, setup,
};
use anyhow::{Context, Result, bail};
use std::{
    fs::File,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    time::timeout,
};
use zeroize::Zeroizing;

fn launcher_lock(runtime: &Path) -> Result<File> {
    let file = platform::open_private_file(&runtime.join("launcher.lock"), false, true)?;
    file.try_lock()
        .context("Startup or reconfiguration is already in progress.")?;
    Ok(file)
}

pub(crate) fn overrides(cli: &Cli) -> bool {
    cli.provider.is_some()
        || cli.model.is_some()
        || cli.base_url.is_some()
        || cli.keybind.is_some()
        || cli.pause_keybind.is_some()
        || cli.mode.is_some()
        || cli.selection.is_some()
}

async fn is_running(runtime: &Path) -> Result<bool> {
    match lock(runtime) {
        Ok(file) => {
            drop(file);
            Ok(false)
        }
        Err(error) => {
            if client(runtime, "status").await.is_ok() {
                Ok(true)
            } else {
                Err(error)
            }
        }
    }
}

pub(crate) async fn start(mut cli: Cli, runtime: PathBuf) -> Result<()> {
    let _launch = launcher_lock(&runtime)?;
    let running = is_running(&runtime).await?;
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let legacy = cli.change || cli.session_only || overrides(&cli);
    if running && !cli.settings && !legacy && cli.timeout.is_none() {
        if !interactive {
            println!(
                "Screen Answer is already running. Use --settings to configure or stop to quit."
            );
            return Ok(());
        }
        let rows = [
            "Close menu (keep running)",
            "Settings",
            "Pause / resume",
            "Stop Screen Answer",
        ]
        .map(String::from);
        match menu::choose("Screen Answer is already running", &rows, 0)? {
            Some(1) => cli.settings = true,
            Some(2) => return client(&runtime, "toggle-pause").await,
            Some(3) => return stop(&runtime).await,
            _ => return Ok(()),
        }
    }
    if cli.settings && !interactive {
        bail!("Open --settings in an interactive terminal.");
    }
    let saved = match config::load(&runtime) {
        Ok(saved) => saved,
        Err(_) if cli.change => {
            eprintln!(
                "The previous configuration is invalid. It will be replaced only after a successful start."
            );
            None
        }
        Err(error) => return Err(error),
    };
    let previous = saved.as_ref().map(|s| &s.settings);
    let has_key = saved.as_ref().is_some_and(|s| s.credential_id.is_some());
    let quick = !legacy && !has_key && (!cli.settings || previous.is_none());
    let mut seconds = cli
        .timeout
        .or_else(|| saved.as_ref().map(|s| s.timeout))
        .unwrap_or(config::DEFAULT_TIMEOUT);
    let mut settings = if legacy {
        setup::configure(&cli, previous, &mut prompt, &mut io::stdout())?
    } else if quick {
        if !interactive {
            bail!("Open Screen Answer in a terminal to complete setup.");
        }
        let Some(settings) = setup::quick(previous)? else {
            return Ok(());
        };
        settings
    } else {
        previous.context("No configuration.")?.clone()
    };
    let mut replace_key = legacy;
    if cli.settings {
        match preferences::edit(&mut settings, &mut seconds, has_key)? {
            preferences::Action::Cancel => return Ok(()),
            preferences::Action::ForgetKey => return forget_key_locked(&runtime).await,
            preferences::Action::Apply {
                replace_key: replace,
            } => replace_key = replace,
        }
    }
    setup::validate_saved(&settings)
        .map_err(|_| anyhow::anyhow!("Invalid saved settings. Use --change."))?;
    let owned = if running {
        let mut current = saved
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_else(|| settings.clone());
        if let Some((trigger, pause)) = running_bindings(&runtime).await {
            current.keybind = trigger;
            current.pause_keybind = pause;
        }
        Some(current)
    } else {
        None
    };
    check_hotkeys(
        &cli,
        &mut settings,
        legacy || quick || cli.settings,
        owned.as_ref(),
    )?;
    let os_startup = platform::prepare_start(&cli, &runtime)?;
    api::endpoint_url(settings.provider, &settings.model, &settings.base_url)?;
    // A changed destination must never receive the old credential.
    let reuse = saved
        .as_ref()
        .filter(|s| {
            !replace_key
                && s.settings.provider == settings.provider
                && s.settings.base_url == settings.base_url
        })
        .and_then(|s| s.credential_id.clone());
    if running
        && cli.settings
        && reuse.is_some()
        && saved
            .as_ref()
            .is_some_and(|s| s.settings == settings && s.timeout == seconds)
    {
        return Ok(());
    }
    let key = if let Some(id) = &reuse {
        credentials::load(&runtime, &settings, id)
            .await?
            .context("The saved key is missing. Run --change to enter it again.")?
    } else {
        println!(
            "Provider: {:?}; model: {}; URL: {}",
            settings.provider, settings.model, settings.base_url
        );
        println!(
            "Pressing {} sends the entire active monitor to this API.",
            settings.keybind
        );
        if cli.session_only {
            println!(
                "Session-only key. The existing saved key and its configuration will not change."
            );
        } else {
            println!(
                "The key will be saved in the system credential store, not the settings file."
            );
        }
        if settings.provider == api::Provider::Anthropic {
            println!(
                "Claude output limit: {} tokens total for thinking and the answer. Thinking tokens are also billed.",
                api::ANTHROPIC_MAX_TOKENS
            );
        }
        println!(
            "Display mode: {}. Correct answers: {}.",
            settings.mode.description(),
            settings.selection.description()
        );
        if let Some(pause) = &settings.pause_keybind {
            println!("Pause/resume: {pause}. Pause clears the result to a dash (-).");
        }
        let step = if legacy {
            "7/7 — "
        } else if quick {
            "3/3 — "
        } else {
            ""
        };
        println!("\n{step}Paste your API key now. Input will be hidden.");
        loop {
            match secret::prompt_key("API key (hidden): ") {
                Ok(key) => break key,
                Err(error) if error.is::<secret::InvalidKey>() => {
                    eprintln!("{error}\nTry again. Input remains hidden.")
                }
                Err(error) => return Err(error),
            }
        }
    };
    // A cancelled wizard leaves the old worker and saved configuration alone.
    if running {
        stop(&runtime).await?;
    }
    let startup = Startup {
        settings,
        timeout: seconds,
        platform: os_startup,
        save_key: !cli.session_only && reuse.is_none(),
        preserve_saved: cli.session_only
            && saved
                .as_ref()
                .is_some_and(|s| s.credential_id.is_some() || !s.retired_credentials.is_empty()),
        credential_id: reuse,
    };
    if cli.foreground {
        crate::run(runtime, startup, key, false, Some(_launch)).await
    } else {
        detach(&runtime, startup, key).await
    }
}

async fn running_bindings(runtime: &Path) -> Option<(String, Option<String>)> {
    // Metadata only, never a key or answer. Older workers return ERROR; fall back
    // to saved bindings. New workers can have temporary --session-only settings.
    timeout(Duration::from_secs(2), async {
        let mut stream = platform::ipc::connect(runtime).await.ok()?;
        stream.write_all(b"bindings\n").await.ok()?;
        let mut line = Vec::new();
        BufReader::new(stream)
            .take(1024)
            .read_until(b'\n', &mut line)
            .await
            .ok()?;
        serde_json::from_slice(&line).ok()
    })
    .await
    .ok()
    .flatten()
}

fn owned_key(key: &str, owned: Option<&Settings>) -> bool {
    owned.is_some_and(|s| {
        std::iter::once(s.keybind.as_str())
            .chain(s.pause_keybind.as_deref())
            .any(|old| platform::same_keybind(key, old).unwrap_or(false))
    })
}

fn check_available(key: &str, owned: Option<&Settings>) -> Result<()> {
    if owned_key(key, owned) {
        Ok(())
    } else {
        platform::check_keybind_available(key)
    }
}

fn check_hotkeys(
    cli: &Cli,
    settings: &mut Settings,
    interactive: bool,
    owned: Option<&Settings>,
) -> Result<()> {
    loop {
        match check_available(&settings.keybind, owned).and_then(|()| {
            platform::validate_keybind_pair(&settings.keybind, settings.pause_keybind.as_deref())
        }) {
            Ok(()) => break,
            Err(error) => {
                if !interactive || cli.keybind.is_some() {
                    return Err(error)
                        .context("Shortcut unavailable. Use --change to choose another.");
                }
                eprintln!("Cannot use the selected shortcut: {error}");
                loop {
                    let input = prompt("Another shortcut [Ctrl+Shift+F8]: ")?;
                    let input = if input.is_empty() {
                        "Ctrl+Shift+F8"
                    } else {
                        &input
                    };
                    match keybind::normalize_keybind(input).and_then(|key| {
                        platform::validate_keybind_pair(&key, settings.pause_keybind.as_deref())?;
                        Ok(key)
                    }) {
                        Ok(key) => {
                            settings.keybind = key;
                            break;
                        }
                        Err(_) => eprintln!("Invalid shortcut. Enter e.g. Ctrl+Shift+F8."),
                    }
                }
            }
        }
    }
    while let Some(pause) = &settings.pause_keybind {
        match check_available(pause, owned) {
            Ok(()) => break,
            Err(error) => {
                if !interactive || cli.pause_keybind.is_some() {
                    return Err(error).context("Pause shortcut unavailable. Use --change.");
                }
                eprintln!("Cannot use the pause shortcut: {error}");
                loop {
                    let input = prompt("Another pause shortcut [none]: ")?;
                    match setup::configured_pause_keybind(&input, &settings.keybind) {
                        Ok(key) => {
                            settings.pause_keybind = key;
                            break;
                        }
                        Err(_) => eprintln!(
                            "Invalid or duplicate shortcut. Enter e.g. Ctrl+Shift+F9 or none."
                        ),
                    }
                }
            }
        }
    }
    Ok(())
}

async fn detach(runtime: &Path, startup: Startup, key: Zeroizing<String>) -> Result<()> {
    let log = platform::open_private_file(&runtime.join("daemon.log"), true, false)?;
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--runtime-dir")
        .arg(runtime)
        .arg("serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(log));
    platform::detach(&mut command);
    let mut child = command
        .spawn()
        .context("Cannot start the background process.")?;
    let mut input = child.stdin.take().context("Process stdin is missing.")?;
    input.write_all(key.as_bytes()).await?;
    input.write_all(b"\n").await?;
    input
        .write_all(serde_json::to_string(&startup)?.as_bytes())
        .await?;
    input.write_all(b"\n").await?;
    drop(input);
    drop(key);
    let mut output = BufReader::new(child.stdout.take().context("Process stdout is missing.")?);
    let mut response = String::new();
    // First setup may need an OS keyring unlock; keys never travel in argv/env.
    let ready = timeout(Duration::from_secs(60), output.read_line(&mut response)).await;
    if !matches!(ready, Ok(Ok(_))) || response.trim() != "READY" {
        platform::terminate(&mut child).await;
        let _ = timeout(Duration::from_secs(5), child.wait()).await;
        bail!(
            "Startup failed. Check {} (no keys or answer content). The previous configuration should remain available.",
            runtime.join("daemon.log").display()
        );
    }
    println!("Running in the background. Open Screen Answer again for settings, pause or stop.");
    Ok(())
}

/// STOP acknowledges UI cleanup; an older worker can still be dropping IPC/locks.
pub(crate) async fn stop(runtime: &Path) -> Result<()> {
    client(runtime, "stop").await?;
    timeout(Duration::from_secs(5), async {
        loop {
            match lock(runtime) {
                Ok(file) => {
                    drop(file);
                    return;
                }
                Err(_) => tokio::time::sleep(Duration::from_millis(25)).await,
            }
        }
    })
    .await
    .context("The process has not released its lock yet; retry the command.")?;
    Ok(())
}

pub(crate) async fn forget_key(runtime: &Path) -> Result<()> {
    let _launch = launcher_lock(runtime)?;
    forget_key_locked(runtime).await
}

async fn forget_key_locked(runtime: &Path) -> Result<()> {
    if is_running(runtime).await? {
        stop(runtime).await?;
    }
    let _worker = lock(runtime)?;
    let Some(mut saved) = config::load(runtime)? else {
        println!("No saved configuration or associated key.");
        return Ok(());
    };
    saved.retire_active();
    let pending = std::mem::take(&mut saved.retired_credentials);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    for old in pending {
        let context = old.settings(&saved.settings);
        if !matches!(
            tokio::time::timeout_at(deadline, credentials::delete(runtime, &context, &old.id))
                .await,
            Ok(Ok(()))
        ) {
            saved.retired_credentials.push(old);
        }
    }
    let mut transaction = config::Transaction::install(runtime, &saved)?;
    transaction.commit();
    if !saved.retired_credentials.is_empty() {
        bail!(
            "App stopped and automatic key use disabled, but some credential store entries remain. Unlock the store and retry forget-key."
        );
    }
    println!(
        "Saved keys for this configuration deleted; app stopped. Non-secret settings retained."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    #[test]
    fn running_worker_shortcuts_are_exempt_from_its_own_availability_probe() {
        let owned = Settings {
            provider: api::Provider::Anthropic,
            model: "synthetic-model".into(),
            base_url: api::Provider::Anthropic.default_base().into(),
            keybind: "Ctrl+Shift+F8".into(),
            pause_keybind: Some("Ctrl+Shift+F9".into()),
            mode: crate::mode::AnswerMode::Digits,
            selection: crate::mode::SelectionMode::Single,
            appearance: Default::default(),
        };
        assert!(owned_key("Control+Shift+F8", Some(&owned)));
        assert!(owned_key("Shift+Ctrl+F9", Some(&owned)));
        assert!(!owned_key("Ctrl+F8", Some(&owned)));
        assert!(!owned_key("Ctrl+Shift+F8", None));
        check_available("Ctrl+Shift+F8", Some(&owned)).unwrap();
        check_available("Ctrl+Shift+F9", Some(&owned)).unwrap();
    }

    #[test]
    fn only_explicit_setting_flags_request_a_wizard() {
        assert!(!overrides(&Cli::try_parse_from(["screen-answer"]).unwrap()));
        assert!(!overrides(
            &Cli::try_parse_from(["screen-answer", "--timeout", "90"]).unwrap()
        ));
        assert!(overrides(
            &Cli::try_parse_from(["screen-answer", "--model", "vision-model"]).unwrap()
        ));
        assert!(
            Cli::try_parse_from(["screen-answer", "--change"])
                .unwrap()
                .change
        );
        assert!(
            Cli::try_parse_from(["screen-answer", "--session-only"])
                .unwrap()
                .session_only
        );
    }
}
