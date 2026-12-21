//! Edit a draft. Only the launcher may access credentials or restart the worker.
use crate::{AnswerMode, SelectionMode, Settings, config, display, menu, platform, setup};
use anyhow::Result;

pub(crate) enum Action {
    Cancel,
    Apply { replace_key: bool },
    ForgetKey,
}

fn choose(title: &str, labels: &[&str], selected: usize) -> Result<Option<usize>> {
    let rows: Vec<_> = labels.iter().map(|s| s.to_string()).collect();
    menu::choose(title, &rows, selected)
}

fn confirm(title: &str, action: &str) -> Result<bool> {
    Ok(choose(title, &["Cancel", action], 0)? == Some(1))
}

pub(crate) fn edit(settings: &mut Settings, timeout: &mut u64, has_key: bool) -> Result<Action> {
    let mut selected = 0;
    let mut replace_key = false;
    loop {
        let title = format!(
            "Settings · {}\n{}\n{}",
            setup::provider_name(settings.provider),
            settings.model,
            settings.base_url
        );
        let Some(index) = choose(
            &title,
            &[
                "AI provider and model",
                "Appearance",
                "Shortcuts",
                "Behavior",
                "Security",
                "Reset preferences",
                if replace_key {
                    "Save and enter new key"
                } else {
                    "Save and start"
                },
                "Discard changes",
            ],
            selected,
        )?
        else {
            return Ok(Action::Cancel);
        };
        selected = index;
        match index {
            0 => match choose(
                "AI provider and model",
                &[
                    "Change model",
                    "Change provider or server",
                    "Edit API URL",
                    "Back",
                ],
                0,
            )? {
                Some(0) => {
                    if let Some(model) = setup::choose_model(settings)? {
                        settings.model = model;
                    }
                }
                Some(1) => {
                    if let Some(updated) = setup::quick(Some(settings))? {
                        *settings = updated;
                    }
                }
                Some(2) => {
                    let mut label = "New API URL (changing server requires a new key): ";
                    while let Some(url) = menu::input(label)? {
                        let url = url.trim();
                        if url.is_empty() {
                            break;
                        }
                        if crate::api::validate_base_url(url).is_ok() {
                            settings.base_url = url.into();
                            break;
                        }
                        label =
                            "Invalid API URL. Use HTTPS without credentials, query or fragment: ";
                    }
                }
                _ => {}
            },
            1 => appearance(settings)?,
            2 => shortcuts(settings)?,
            3 => behavior(settings, timeout)?,
            4 => {
                let mut options = vec![if replace_key {
                    "Cancel key replacement"
                } else {
                    "Replace API key on save"
                }];
                if has_key {
                    options.push("Forget saved keys and stop");
                }
                options.push("Back");
                match choose(
                    "Security · OS credential store\nKeys are never displayed.",
                    &options,
                    0,
                )? {
                    Some(0) => replace_key = !replace_key,
                    Some(1)
                        if has_key
                            && confirm(
                                "Delete saved keys and stop? This cannot be undone.",
                                "Delete keys and stop",
                            )? =>
                    {
                        return Ok(Action::ForgetKey);
                    }
                    _ => {}
                }
            }
            5 => {
                if confirm(
                    "Reset appearance, behavior and shortcuts?\nProvider, model and credentials stay unchanged.",
                    "Reset preferences",
                )? {
                    settings.keybind = "Print".into();
                    settings.pause_keybind = None;
                    settings.mode = AnswerMode::default();
                    settings.selection = SelectionMode::default();
                    settings.appearance = display::Appearance::default();
                    *timeout = config::DEFAULT_TIMEOUT;
                }
            }
            6 => return Ok(Action::Apply { replace_key }),
            _ => return Ok(Action::Cancel),
        }
    }
}

fn appearance(settings: &mut Settings) -> Result<()> {
    let mut selected = 0;
    loop {
        let a = settings.appearance;
        let title = format!(
            "Appearance · Left / Right to adjust\n{}\nTray spacing is controlled by your desktop.",
            display::preview(settings.mode, a)
        );
        let rows = [
            format!("Display     {}", settings.mode.description()),
            format!("Size        {:+}", a.size),
            format!("Margin      {:+}", a.margin),
            "Back".into(),
        ];
        let Some((index, direction)) = menu::adjust(&title, &rows, selected)? else {
            return Ok(());
        };
        selected = index;
        match index {
            0 => {
                settings.mode = match settings.mode {
                    AnswerMode::Digits => AnswerMode::Dots,
                    AnswerMode::Dots => AnswerMode::Digits,
                }
            }
            1 | 2 => {
                let level = if index == 1 {
                    &mut settings.appearance.size
                } else {
                    &mut settings.appearance.margin
                };
                *level = match direction {
                    0 if *level == 2 => -2,
                    -1 => level.saturating_sub(1).clamp(-2, 2),
                    _ => level.saturating_add(1).clamp(-2, 2),
                };
            }
            _ if direction == 0 => return Ok(()),
            _ => {}
        }
    }
}

fn shortcuts(settings: &mut Settings) -> Result<()> {
    let mut selected = 0;
    let mut title = "Shortcuts";
    loop {
        let rows = [
            format!("Analyze    {}", settings.keybind),
            format!(
                "Pause      {}",
                settings.pause_keybind.as_deref().unwrap_or("off")
            ),
            "Back".into(),
        ];
        let Some(index) = menu::choose(title, &rows, selected)? else {
            return Ok(());
        };
        selected = index;
        title = "Shortcuts";
        let label = match index {
            0 => "Analysis shortcut (e.g. Ctrl+Shift+F8): ",
            1 => "Pause shortcut (e.g. Ctrl+Shift+F9 or off): ",
            _ => return Ok(()),
        };
        let Some(input) = menu::input(label)? else {
            continue;
        };
        if input.trim().is_empty() {
            continue;
        }
        let result = if index == 0 {
            setup::configured_keybind(input.trim()).and_then(|key| {
                platform::validate_keybind_pair(&key, settings.pause_keybind.as_deref())?;
                settings.keybind = key;
                Ok(())
            })
        } else {
            setup::configured_pause_keybind(&input, &settings.keybind)
                .map(|key| settings.pause_keybind = key)
        };
        if result.is_err() {
            title = "Invalid or duplicate shortcut. Try again.";
        }
    }
}

fn behavior(settings: &mut Settings, timeout: &mut u64) -> Result<()> {
    let mut selected = 0;
    let mut title = "Behavior";
    loop {
        let rows = [
            format!("Answers    {}", settings.selection.description()),
            format!("Timeout    {timeout} seconds"),
            "Back".into(),
        ];
        let Some(index) = menu::choose(title, &rows, selected)? else {
            return Ok(());
        };
        selected = index;
        title = "Behavior";
        match index {
            0 => {
                settings.selection = match settings.selection {
                    SelectionMode::Single => SelectionMode::Multiple,
                    SelectionMode::Multiple => SelectionMode::Single,
                }
            }
            1 => {
                if let Some(value) = menu::input("Timeout in seconds (5–300): ")? {
                    match value.trim().parse::<u64>() {
                        Ok(n @ 5..=300) => *timeout = n,
                        _ => title = "Timeout must be between 5 and 300 seconds.",
                    }
                }
            }
            _ => return Ok(()),
        }
    }
}
