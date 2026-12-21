use crate::{
    Cli, Settings,
    api::{self, Provider},
    keybind,
    mode::{AnswerMode, SelectionMode},
};
use anyhow::{Result, bail};
use std::io::Write;

pub(crate) fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::Anthropic => "Anthropic / Claude",
        Provider::Openai => "OpenAI",
        Provider::Openrouter => "OpenRouter",
        Provider::Gemini => "Google Gemini",
    }
}

fn provider_number(provider: Provider) -> &'static str {
    match provider {
        Provider::Anthropic => "1",
        Provider::Openai => "2",
        Provider::Openrouter => "3",
        Provider::Gemini => "4",
    }
}

fn parse_provider(input: &str) -> Option<(Provider, bool)> {
    match input.to_lowercase().as_str() {
        "1" | "anthropic" | "claude" => Some((Provider::Anthropic, false)),
        "2" | "openai" => Some((Provider::Openai, false)),
        "3" | "openrouter" => Some((Provider::Openrouter, false)),
        "4" | "gemini" | "google" => Some((Provider::Gemini, false)),
        "5" | "custom" | "compatible" => Some((Provider::Openai, true)),
        _ => None,
    }
}

pub(crate) fn configured_keybind(input: &str) -> Result<String> {
    let key = keybind::normalize_keybind(input)?;
    crate::platform::validate_keybind(&key)?;
    Ok(key)
}

pub(crate) fn configured_pause_keybind(input: &str, analyze: &str) -> Result<Option<String>> {
    let input = input.trim();
    if looks_like_secret(input) {
        bail!("Enter the API key only at the end, in the hidden field.");
    }
    let pause = match input.to_ascii_lowercase().as_str() {
        "" | "brak" | "off" | "none" => None,
        _ => Some(configured_keybind(input)?),
    };
    crate::platform::validate_keybind_pair(analyze, pause.as_deref())?;
    Ok(pause)
}

fn looks_like_secret(input: &str) -> bool {
    input.starts_with("sk-") || input.starts_with("AIza") || input.starts_with("gsk_")
}

fn secret_warning(out: &mut impl Write) -> Result<()> {
    writeln!(
        out,
        "This looks like a key, not a setting. Enter the key only at the end, in the hidden field."
    )?;
    writeln!(
        out,
        "If you pasted a real key into a visible field, revoke it and generate a new one."
    )?;
    Ok(())
}

fn ask_value(
    ask: &mut impl FnMut(&str) -> Result<String>,
    label: &str,
    default: Option<&str>,
) -> Result<String> {
    let label = match default {
        Some(value) => format!("{label} [{value}]: "),
        None => format!("{label}: "),
    };
    let value = ask(&label)?;
    let value = value.trim();
    Ok(if value.is_empty() {
        default.unwrap_or("")
    } else {
        value
    }
    .to_owned())
}

// Image-capable examples verified against provider docs / OpenRouter on 2026-11-24.
// Sources are linked in README.md. This is not an account-specific availability check.
// Keep existing numbers stable; custom IDs remain allowed.
fn example_models(provider: Provider, base: &str) -> &'static [(&'static str, &'static str)] {
    if base.trim_end_matches('/') != provider.default_base() {
        return &[];
    }
    match provider {
        Provider::Anthropic => &[
            ("claude-haiku-5-5", "Claude Haiku 5.5"),
            ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
            ("claude-opus-5-5", "Claude Opus 5.5"),
            ("claude-fable-5-2", "Claude Fable 5.2 (30-day retention)"),
            ("claude-sonnet-4-6", "Claude Sonnet 4.6 (older model)"),
        ],
        Provider::Openai => &[
            ("gpt-5.4-mini", "GPT-5.4 mini"),
            ("gpt-5.4", "GPT-5.4"),
            ("gpt-5.2", "GPT-5.2"),
            ("gpt-6-luna", "GPT-6 Luna"),
            ("gpt-6.2-sol", "GPT-6.2 Sol"),
            ("gpt-6.2-astra", "GPT-6.2 Astra"),
        ],
        Provider::Openrouter => &[
            ("anthropic/claude-haiku-5.5", "Claude Haiku 5.5"),
            ("anthropic/claude-sonnet-5.5", "Claude Sonnet 5.5"),
            ("anthropic/claude-opus-5.5", "Claude Opus 5.5"),
            ("openai/gpt-5.4-mini", "GPT-5.4 mini"),
            ("openai/gpt-6-luna", "GPT-6 Luna"),
            ("openai/gpt-6.2-sol", "GPT-6.2 Sol"),
            ("google/gemini-3.8-flash", "Gemini 3.8 Flash"),
            ("google/gemini-4-hydrogen", "Gemini 4 Hydrogen"),
            ("google/gemini-4-carbon", "Gemini 4 Carbon"),
        ],
        Provider::Gemini => &[
            ("gemini-3.5-flash-lite", "Gemini 3.5 Flash-Lite"),
            ("gemini-3.8-flash", "Gemini 3.8 Flash"),
            ("gemini-3.6-flash", "Gemini 3.6 Flash"),
            ("gemini-3.1-flash-lite", "Gemini 3.1 Flash-Lite"),
            ("gemini-4-hydrogen", "Gemini 4 Hydrogen"),
            ("gemini-4-argon", "Gemini 4 Argon"),
            ("gemini-4-neon", "Gemini 4 Neon"),
            ("gemini-4-carbon", "Gemini 4 Carbon"),
        ],
    }
}

fn select_model(input: &str, examples: &[(&str, &str)]) -> Result<String> {
    if !examples.is_empty() && !input.is_empty() && input.bytes().all(|b| b.is_ascii_digit()) {
        let index = input.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        return index
            .and_then(|i| examples.get(i))
            .map(|(id, _)| id.to_string())
            .ok_or_else(|| anyhow::anyhow!("Choose a list number or enter the full model ID."));
    }
    Ok(input.to_owned())
}

fn validate_model(model: &str, provider: Provider) -> Result<()> {
    if looks_like_secret(model) {
        bail!("The model cannot be an API key. Enter a model ID.");
    }
    if model.is_empty() {
        bail!("Enter the model ID from your provider dashboard (not an API key).");
    }
    if model.chars().any(|c| c.is_whitespace() || c.is_control()) || model.len() > 200 {
        bail!("Enter only the model ID, without spaces, e.g. from your provider dashboard.");
    }
    if model.starts_with("claud-") || model.starts_with("anthropic/claud-") {
        bail!(
            "Typo: Claude model names start with claude-, not claud-. Choose an example or correct the name."
        );
    }
    if provider == Provider::Gemini && (model.contains('/') || model.contains(':')) {
        bail!("For Gemini, enter only the model ID, without models/ or :generateContent.");
    }
    Ok(())
}

pub(crate) fn validate_saved(settings: &Settings) -> Result<()> {
    validate_model(&settings.model, settings.provider)?;
    api::validate_base_url(&settings.base_url)?;
    configured_keybind(&settings.keybind)?;
    if let Some(pause) = &settings.pause_keybind {
        configured_keybind(pause)?;
    }
    crate::platform::validate_keybind_pair(&settings.keybind, settings.pause_keybind.as_deref())?;
    Ok(())
}

/// The short, cancellable setup flow never asks for credentials or saves settings.
pub(crate) fn quick(previous: Option<&Settings>) -> Result<Option<Settings>> {
    let providers = [
        Provider::Anthropic,
        Provider::Openai,
        Provider::Openrouter,
        Provider::Gemini,
    ];
    let mut rows: Vec<_> = providers
        .iter()
        .map(|&provider| provider_name(provider).to_owned())
        .collect();
    rows.push("Other OpenAI-compatible server".into());
    let custom = previous
        .is_some_and(|s| s.provider == Provider::Openai && s.base_url != s.provider.default_base());
    let selected = if custom {
        providers.len()
    } else {
        previous
            .and_then(|s| {
                providers
                    .iter()
                    .position(|&provider| provider == s.provider)
            })
            .unwrap_or(0)
    };
    let title = if previous.is_none() {
        "Screen Answer · Quick setup 1/3\nChoose AI service"
    } else {
        "Choose AI service"
    };
    let Some(choice) = crate::menu::choose(title, &rows, selected)? else {
        return Ok(None);
    };
    let custom = choice == providers.len();
    let provider = if custom {
        Provider::Openai
    } else {
        providers[choice]
    };
    let same_provider = previous.filter(|s| s.provider == provider);
    let base_url = if custom {
        let default = same_provider
            .filter(|s| s.base_url != provider.default_base())
            .map(|s| s.base_url.as_str());
        let label = match default {
            Some(base) => format!("API URL [{base}]: "),
            None => "API URL (e.g. https://host/v1): ".into(),
        };
        loop {
            let Some(input) = crate::menu::input(&label)? else {
                return Ok(None);
            };
            let input = input.trim();
            let base = if input.is_empty() {
                default.unwrap_or("")
            } else {
                input
            };
            if looks_like_secret(base) {
                eprintln!("Enter a server URL here, not an API key.");
                continue;
            }
            match api::validate_base_url(base) {
                Ok(_) => break base.to_owned(),
                Err(err) => eprintln!("{err}"),
            }
        }
    } else {
        // Explicitly choosing standard OpenAI leaves a custom OpenAI server.
        same_provider
            .filter(|s| provider != Provider::Openai || s.base_url == provider.default_base())
            .map(|s| s.base_url.clone())
            .unwrap_or_else(|| provider.default_base().to_owned())
    };
    let matching_server = same_provider.filter(|s| s.base_url == base_url);
    let mut settings = Settings {
        provider,
        model: matching_server.map(|s| s.model.clone()).unwrap_or_default(),
        base_url,
        keybind: previous
            .map(|s| s.keybind.clone())
            .unwrap_or_else(|| "Print".into()),
        pause_keybind: previous.and_then(|s| s.pause_keybind.clone()),
        mode: previous.map(|s| s.mode).unwrap_or_default(),
        selection: previous.map(|s| s.selection).unwrap_or_default(),
        appearance: previous.map(|s| s.appearance).unwrap_or_default(),
    };
    let title = if previous.is_none() {
        "Screen Answer · Quick setup 2/3\nChoose model"
    } else {
        "Choose model"
    };
    let Some(model) = model_menu(&settings, title)? else {
        return Ok(None);
    };
    settings.model = model;
    validate_saved(&settings)?;
    Ok(Some(settings))
}

/// Offer image-capable examples while keeping custom and saved model IDs available.
pub(crate) fn choose_model(settings: &Settings) -> Result<Option<String>> {
    model_menu(settings, "Choose model")
}

fn model_menu(settings: &Settings, title: &str) -> Result<Option<String>> {
    let examples = example_models(settings.provider, &settings.base_url);
    let mut rows: Vec<_> = examples
        .iter()
        .map(|(id, label)| format!("{label} — {id}"))
        .collect();
    let mut models: Vec<_> = examples.iter().map(|(id, _)| *id).collect();
    let previous = validate_model(&settings.model, settings.provider)
        .is_ok()
        .then_some(settings.model.as_str());
    let selected = match previous {
        Some(model) => match models.iter().position(|&id| id == model) {
            Some(index) => index,
            None => {
                rows.push(format!("{model} (current)"));
                models.push(model);
                models.len() - 1
            }
        },
        None => 0,
    };
    rows.push("Custom model ID…".into());
    let Some(choice) = crate::menu::choose(title, &rows, selected)? else {
        return Ok(None);
    };
    if let Some(model) = models.get(choice) {
        return Ok(Some((*model).to_owned()));
    }
    let label = match previous {
        Some(model) => format!("Model ID [{model}]: "),
        None => "Model ID: ".into(),
    };
    loop {
        let Some(input) = crate::menu::input(&label)? else {
            return Ok(None);
        };
        let input = input.trim();
        let model = if input.is_empty() {
            previous.unwrap_or("")
        } else {
            input
        };
        match validate_model(model, settings.provider) {
            Ok(()) => return Ok(Some(model.to_owned())),
            Err(err) => eprintln!("{err}"),
        }
    }
}

/// Pure, injectable prompt flow: no network, credentials, or writes to settings.
/// Explicit CLI flags remain available for automation and skip only their own question.
pub fn configure(
    cli: &Cli,
    saved: Option<&Settings>,
    ask: &mut impl FnMut(&str) -> Result<String>,
    out: &mut impl Write,
) -> Result<Settings> {
    writeln!(
        out,
        "\nStep-by-step setup — up to 9 choices (A–I), with single or multiple correct answers."
    )?;
    writeln!(
        out,
        "Enter accepts the bracketed value. Enter your API key AT THE END, in the hidden field.\n"
    )?;

    let default_provider = saved.map(|s| s.provider).unwrap_or(Provider::Anthropic);
    let default_custom = saved
        .is_some_and(|s| s.provider == Provider::Openai && s.base_url != s.provider.default_base());
    let (provider, custom_url, reuse_base) = match cli.provider {
        Some(provider) => (provider, false, true),
        None => {
            writeln!(
                out,
                "1/7 — Which AI service do you use? (choose a name or number, NOT a key)"
            )?;
            writeln!(
                out,
                "  1. Anthropic / Claude\n  2. OpenAI\n  3. OpenRouter\n  4. Google Gemini\n  5. Other OpenAI-compatible server"
            )?;
            let default_number = if default_custom {
                "5"
            } else {
                provider_number(default_provider)
            };
            let default_name = if default_custom {
                "custom OpenAI-compatible server"
            } else {
                provider_name(default_provider)
            };
            loop {
                out.flush()?;
                let input = ask(&format!("Provider [{default_number} — {default_name}]: "))?;
                let input = input.trim();
                if input.is_empty() {
                    break (default_provider, default_custom, true);
                }
                if looks_like_secret(input) {
                    secret_warning(out)?;
                    continue;
                }
                if let Some((provider, custom)) = parse_provider(input) {
                    break (provider, custom, false);
                }
                writeln!(
                    out,
                    "Choose 1–5 or a name: anthropic, openai, openrouter, gemini."
                )?;
            }
        }
    };
    let same_provider = saved.filter(|s| s.provider == provider);
    let base_url = match &cli.base_url {
        Some(base) => {
            api::validate_base_url(base)?;
            base.clone()
        }
        None if custom_url => {
            let default = same_provider
                .filter(|s| s.base_url != provider.default_base())
                .map(|s| s.base_url.as_str());
            writeln!(
                out,
                "Custom API base URL, e.g. https://host/v1 (without /chat/completions)."
            )?;
            loop {
                out.flush()?;
                let input = ask_value(ask, "API URL", default)?;
                if looks_like_secret(&input) {
                    secret_warning(out)?;
                    continue;
                }
                match api::validate_base_url(&input) {
                    Ok(_) => break input,
                    Err(err) => writeln!(out, "{err}"),
                }?;
            }
        }
        None => {
            let base = if reuse_base {
                same_provider.map(|s| s.base_url.as_str())
            } else {
                None
            }
            .unwrap_or_else(|| provider.default_base());
            api::validate_base_url(base)?;
            base.to_owned()
        }
    };
    // A remembered model belongs to a provider AND endpoint, not to another server.
    let matching_server = same_provider.filter(|s| s.base_url == base_url);
    let model = match &cli.model {
        Some(model) => {
            validate_model(model, provider)?;
            model.clone()
        }
        None => {
            writeln!(out, "\n2/7 — Which model do you want to use?")?;
            let examples = example_models(provider, &base_url);
            if examples.is_empty() {
                writeln!(
                    out,
                    "For a custom server, enter an image-capable model ID from its catalog."
                )?;
            } else {
                writeln!(
                    out,
                    "Example models — choose a number or enter a full model ID:"
                )?;
                for (index, (id, label)) in examples.iter().enumerate() {
                    writeln!(out, "  {}. {label} — {id}", index + 1)?;
                }
                writeln!(
                    out,
                    "These are examples, not an access check for your key. Do not paste an API key here."
                )?;
            }
            let default = matching_server.map(|s| s.model.as_str()).filter(|model| {
                !looks_like_secret(model) && validate_model(model, provider).is_ok()
            });
            if matching_server.is_some() && default.is_none() {
                writeln!(
                    out,
                    "The previous model name is invalid — choose again (Claude uses the claude- prefix)."
                )?;
            }
            loop {
                out.flush()?;
                let input = ask_value(ask, "Model", default)?;
                if looks_like_secret(&input) {
                    secret_warning(out)?;
                    continue;
                }
                let selected = select_model(&input, examples).and_then(|model| {
                    validate_model(&model, provider)?;
                    Ok(model)
                });
                match selected {
                    Ok(model) => break model,
                    Err(err) => writeln!(out, "{err}"),
                }?;
            }
        }
    };
    let keybind = match &cli.keybind {
        Some(keybind) => configured_keybind(keybind)?,
        None => {
            writeln!(out, "\n3/7 — Which shortcut should trigger analysis?")?;
            writeln!(
                out,
                "Print = Print Screen. You can enter e.g. Ctrl+Shift+F8."
            )?;
            let default = saved.map(|s| s.keybind.as_str()).unwrap_or("Print");
            loop {
                out.flush()?;
                let input = ask_value(ask, "Shortcut", Some(default))?;
                if looks_like_secret(&input) {
                    secret_warning(out)?;
                    continue;
                }
                match configured_keybind(&input) {
                    Ok(keybind) => break keybind,
                    // Don't echo invalid input: it might accidentally contain a credential.
                    Err(_) => writeln!(out, "Invalid shortcut. Enter Print or e.g. Ctrl+Shift+F8."),
                }?;
            }
        }
    };
    let pause_keybind = match &cli.pause_keybind {
        Some(pause) => configured_pause_keybind(pause, &keybind)?,
        None => {
            writeln!(out, "\n4/7 — Optional pause/resume shortcut")?;
            writeln!(
                out,
                "E.g. Ctrl+Shift+F9; none = no extra shortcut. Enter keeps the current choice."
            )?;
            writeln!(
                out,
                "Pause cancels analysis and clears the result to a dash (-), with no other indicator. The same shortcut resumes; then press the analysis shortcut."
            )?;
            let saved_pause = saved.and_then(|s| s.pause_keybind.as_deref());
            let default = saved_pause.filter(|key| configured_pause_keybind(key, &keybind).is_ok());
            if saved_pause.is_some() && default.is_none() {
                writeln!(
                    out,
                    "The previous pause shortcut is invalid or conflicts with analysis — choose again."
                )?;
            }
            loop {
                out.flush()?;
                let input = ask_value(ask, "Pause shortcut", Some(default.unwrap_or("none")))?;
                if looks_like_secret(&input) {
                    secret_warning(out)?;
                    continue;
                }
                match configured_pause_keybind(&input, &keybind) {
                    Ok(pause) => break pause,
                    Err(_) => writeln!(
                        out,
                        "Invalid or duplicate pause shortcut. Use a different shortcut from analysis, e.g. Ctrl+Shift+F9, or none."
                    ),
                }?;
            }
        }
    };
    let selection = match cli.selection {
        Some(selection) => selection,
        None => {
            writeln!(out, "\n5/7 — Single or multiple correct answers?")?;
            writeln!(
                out,
                "  1. Single answer (single)\n  2. Multiple answers (multiple)"
            )?;
            writeln!(
                out,
                "A and B are displayed as 12, or as separate dice patterns without apostrophes."
            )?;
            let default = saved.map(|s| s.selection).unwrap_or_default();
            loop {
                out.flush()?;
                let number = if default == SelectionMode::Single {
                    1
                } else {
                    2
                };
                let input = ask(&format!("Answers [{number} — {}]: ", default.description()))?;
                let input = input.trim();
                if input.is_empty() {
                    break default;
                }
                if looks_like_secret(input) {
                    secret_warning(out)?;
                    continue;
                }
                match input.to_lowercase().as_str() {
                    "1" | "single" | "jedna" => break SelectionMode::Single,
                    "2" | "multiple" | "multi" | "wiele" => break SelectionMode::Multiple,
                    _ => writeln!(out, "Choose 1 (single) or 2 (multiple).")?,
                }
            }
        }
    };
    let mode = match cli.mode {
        Some(mode) => mode,
        None => {
            writeln!(out, "\n6/7 — How should answers be displayed?")?;
            writeln!(out, "  1. Digits 1–9 (A–I)\n  2. Dice patterns 1–6 (A–F)")?;
            writeln!(
                out,
                "No background, border, or tooltip. Dice patterns: 5 = one above a square of four, 6 = three rows of two."
            )?;
            let default = saved.map(|s| s.mode).unwrap_or_default();
            loop {
                out.flush()?;
                let number = if default == AnswerMode::Digits { 1 } else { 2 };
                let input = ask(&format!("Mode [{number} — {}]: ", default.description()))?;
                let input = input.trim();
                if input.is_empty() {
                    break default;
                }
                if looks_like_secret(input) {
                    secret_warning(out)?;
                    continue;
                }
                match input.to_lowercase().as_str() {
                    "1" | "digits" | "cyfry" | "1-9" => break AnswerMode::Digits,
                    "2" | "dots" | "kropki" | "1-6" => break AnswerMode::Dots,
                    _ => writeln!(out, "Choose 1 (digits 1–9) or 2 (dice patterns 1–6).")?,
                }
            }
        }
    };
    Ok(Settings {
        provider,
        model,
        base_url,
        keybind,
        pause_keybind,
        mode,
        selection,
        appearance: saved.map(|s| s.appearance).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::collections::VecDeque;

    fn saved() -> Settings {
        Settings {
            provider: Provider::Anthropic,
            model: "saved-vision-model".into(),
            base_url: Provider::Anthropic.default_base().into(),
            keybind: "Ctrl+Shift+F8".into(),
            pause_keybind: None,
            mode: AnswerMode::Digits,
            selection: SelectionMode::Single,
            appearance: crate::display::Appearance::default(),
        }
    }

    fn run(
        cli: &[&str],
        saved: Option<&Settings>,
        answers: &[&str],
    ) -> (Settings, Vec<String>, String) {
        let cli = Cli::try_parse_from(cli).unwrap();
        let mut answers: VecDeque<_> = answers.iter().copied().collect();
        let mut prompts = Vec::new();
        let mut out = Vec::new();
        let result = configure(
            &cli,
            saved,
            &mut |prompt| {
                prompts.push(prompt.to_owned());
                Ok(answers.pop_front().expect("unexpected prompt").to_owned())
            },
            &mut out,
        )
        .unwrap();
        assert!(answers.is_empty());
        (result, prompts, String::from_utf8(out).unwrap())
    }

    #[test]
    fn selection_and_display_are_ordered_remembered_and_editable() {
        let (settings, prompts, text) = run(
            &["screen-answer"],
            None,
            &["", "vision-model", "", "", "2", "2"],
        );
        assert_eq!(settings.selection, SelectionMode::Multiple);
        assert_eq!(settings.mode, AnswerMode::Dots);
        assert!(prompts[3].starts_with("Pause shortcut ["));
        assert!(prompts[4].starts_with("Answers ["));
        assert!(prompts[5].starts_with("Mode ["));
        assert!(text.contains("displayed as 12, or as separate dice patterns without apostrophes"));
        assert!(text.contains("5 = one above a square of four"));
        let (again, prompts, _) = run(
            &["screen-answer"],
            Some(&settings),
            &["", "", "", "", "", ""],
        );
        assert_eq!(again.selection, SelectionMode::Multiple);
        assert_eq!(again.mode, AnswerMode::Dots);
        assert!(prompts.last().unwrap().contains("2 — dots 1–6"));
        let (changed, _, _) = run(
            &["screen-answer"],
            Some(&settings),
            &["", "", "", "", "wrong", "single", "bad", "digits"],
        );
        assert_eq!(changed.selection, SelectionMode::Single);
        assert_eq!(changed.mode, AnswerMode::Digits);
    }

    #[test]
    fn older_settings_default_to_single_digits() {
        let settings: Settings = serde_json::from_str(r#"{"provider":"anthropic","model":"vision-model","base_url":"https://api.anthropic.com/v1","keybind":"Print"}"#).unwrap();
        assert_eq!(settings.mode, AnswerMode::Digits);
        assert_eq!(settings.selection, SelectionMode::Single);
        assert_eq!(settings.pause_keybind, None);
        assert!(
            !serde_json::to_value(&settings)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("pause_keybind")
        );
    }

    #[test]
    fn optional_pause_keybind_is_saved_editable_and_can_be_removed() {
        let (settings, _, text) = run(
            &["screen-answer"],
            None,
            &["", "vision-model", "", "Ctrl+Shift+F9", "", ""],
        );
        assert_eq!(settings.pause_keybind.as_deref(), Some("Ctrl+Shift+F9"));
        assert!(text.contains("dash (-)"));
        let (again, prompts, _) = run(
            &["screen-answer"],
            Some(&settings),
            &["", "", "", "", "", ""],
        );
        assert_eq!(again.pause_keybind, settings.pause_keybind);
        assert_eq!(prompts[3], "Pause shortcut [Ctrl+Shift+F9]: ");
        let (cleared, _, _) = run(
            &["screen-answer"],
            Some(&settings),
            &["", "", "", "off", "", ""],
        );
        assert_eq!(cleared.pause_keybind, None);
        let (changed, prompts, text) = run(
            &["screen-answer"],
            Some(&settings),
            &["", "", "Ctrl+Shift+F9", "", "", ""],
        );
        assert_eq!(changed.pause_keybind, None);
        assert_eq!(prompts[3], "Pause shortcut [none]: ");
        assert!(text.contains("conflicts with analysis"));
    }

    #[test]
    fn invalid_or_duplicate_pause_keys_reprompt_without_echoing_secrets() {
        let (settings, _, text) = run(
            &["screen-answer"],
            None,
            &[
                "",
                "vision-model",
                "Shift+Control+F8",
                "Control+Shift+F8",
                "sk-dummy-not-real",
                "Ctrl++F9",
                "Ctrl+Shift+F9",
                "",
                "",
            ],
        );
        assert_eq!(settings.keybind, "Ctrl+Shift+F8");
        assert_eq!(settings.pause_keybind.as_deref(), Some("Ctrl+Shift+F9"));
        assert!(text.contains("duplicate pause shortcut"));
        assert!(!text.contains("sk-dummy-not-real"));
        assert!(!text.contains("Ctrl++F9"));
        assert!(configured_pause_keybind("Ctrl+F8", "Control+F8").is_err());
        assert!(configured_pause_keybind("sk-dummy-not-real", "Print").is_err());
    }

    #[test]
    fn wizard_selects_models_by_number_for_every_provider() {
        for (number, provider, choice, expected) in [
            ("1", Provider::Anthropic, "1", "claude-haiku-5-5"),
            ("1", Provider::Anthropic, "2", "claude-sonnet-5-5"),
            ("1", Provider::Anthropic, "3", "claude-opus-5-5"),
            ("1", Provider::Anthropic, "4", "claude-fable-5-2"),
            ("1", Provider::Anthropic, "5", "claude-sonnet-4-6"),
            ("2", Provider::Openai, "1", "gpt-5.4-mini"),
            ("2", Provider::Openai, "6", "gpt-6.2-astra"),
            ("3", Provider::Openrouter, "1", "anthropic/claude-haiku-5.5"),
            (
                "3",
                Provider::Openrouter,
                "2",
                "anthropic/claude-sonnet-5.5",
            ),
            ("3", Provider::Openrouter, "3", "anthropic/claude-opus-5.5"),
            ("3", Provider::Openrouter, "9", "google/gemini-4-carbon"),
            ("4", Provider::Gemini, "1", "gemini-3.5-flash-lite"),
            ("4", Provider::Gemini, "8", "gemini-4-carbon"),
        ] {
            let (settings, _, text) =
                run(&["screen-answer"], None, &[number, choice, "", "", "", ""]);
            assert_eq!(settings.provider, provider);
            assert_eq!(settings.base_url, provider.default_base());
            assert_eq!(settings.model, expected);
            for (index, (id, label)) in example_models(provider, &settings.base_url)
                .iter()
                .enumerate()
            {
                assert!(text.contains(&format!("{}. {label} — {id}", index + 1)));
            }
        }
    }

    #[test]
    fn typo_is_rejected_and_bad_saved_default_is_not_offered() {
        let saved = Settings {
            model: "claud-opus-5-5".into(),
            ..saved()
        };
        let (settings, prompts, text) = run(
            &["screen-answer"],
            Some(&saved),
            &["", "claud-opus-5-5", "3", "", "", "", ""],
        );
        assert_eq!(settings.model, "claude-opus-5-5");
        assert_eq!(prompts[1], "Model: ");
        assert!(text.contains("Typo"));
        assert!(text.contains("The previous model name is invalid"));
    }

    #[test]
    fn model_numbers_are_checked_and_ids_can_be_entered_directly() {
        for provider in [
            Provider::Anthropic,
            Provider::Openai,
            Provider::Openrouter,
            Provider::Gemini,
        ] {
            let examples = example_models(provider, provider.default_base());
            assert!(examples.len() >= 4, "{provider:?} needs multiple examples");
            let mut ids = std::collections::HashSet::new();
            for (index, (id, label)) in examples.iter().enumerate() {
                assert!(ids.insert(id), "Duplicate model: {id}");
                assert!(!label.is_empty());
                assert_eq!(
                    select_model(&(index + 1).to_string(), examples).unwrap(),
                    *id
                );
                validate_model(id, provider).unwrap();
                api::endpoint_url(provider, id, provider.default_base()).unwrap();
            }
            let past_end = (examples.len() + 1).to_string();
            for input in ["0", past_end.as_str(), "99999999999999999999999999999999"] {
                assert!(select_model(input, examples).is_err());
            }
            assert_eq!(
                select_model("my-future-model", examples).unwrap(),
                "my-future-model"
            );
            assert!(example_models(provider, "http://localhost:8000/v1").is_empty());
        }
        assert_eq!(select_model("2", &[]).unwrap(), "2");
    }

    #[test]
    fn wizard_defaults_saved_choices_and_edits() {
        let saved = saved();
        for (previous, answers, model, keybind, model_prompt) in [
            (
                None,
                ["", "vision-model", "", "", "", ""],
                "vision-model",
                "Print",
                "Model: ",
            ),
            (
                Some(&saved),
                ["", "", "", "", "", ""],
                "saved-vision-model",
                "Ctrl+Shift+F8",
                "Model [saved-vision-model]: ",
            ),
            (
                Some(&saved),
                ["claude", "new-model", "PrintScreen", "", "", ""],
                "new-model",
                "Print",
                "Model [saved-vision-model]: ",
            ),
        ] {
            let (settings, prompts, text) = run(&["screen-answer"], previous, &answers);
            assert_eq!(settings.provider, Provider::Anthropic);
            assert_eq!(settings.model, model);
            assert_eq!(settings.keybind, keybind);
            assert_eq!(settings.mode, AnswerMode::Digits);
            assert_eq!(settings.selection, SelectionMode::Single);
            assert_eq!(prompts.len(), 6);
            assert_eq!(prompts[1], model_prompt);
            assert!(text.contains("9 choices (A–I)"));
        }
    }

    #[test]
    fn changing_provider_resets_endpoint_and_model_default() {
        let (settings, prompts, _) = run(
            &["screen-answer"],
            Some(&saved()),
            &["4", "gemini-model", "", "", "", ""],
        );
        assert_eq!(settings.provider, Provider::Gemini);
        assert_eq!(settings.base_url, Provider::Gemini.default_base());
        assert_eq!(prompts[1], "Model: ");
    }

    #[test]
    fn custom_endpoint_is_configurable_without_flags() {
        let (settings, _, _) = run(
            &["screen-answer"],
            None,
            &[
                "5",
                "http://remote.example/v1",
                "http://localhost:8000/v1",
                "local-model",
                "",
                "",
                "",
                "",
            ],
        );
        assert_eq!(settings.provider, Provider::Openai);
        assert_eq!(settings.base_url, "http://localhost:8000/v1");
        assert_eq!(settings.model, "local-model");
    }

    #[test]
    fn invalid_inputs_reprompt_without_echoing_secrets() {
        let (settings, prompts, text) = run(
            &["screen-answer"],
            None,
            &[
                "sk-dummy-not-real",
                "bad-provider",
                "1",
                "",
                "sk-dummy-not-real",
                "vision-model",
                "Bad+F8",
                "Print",
                "",
                "",
                "",
            ],
        );
        assert_eq!(settings.model, "vision-model");
        assert_eq!(prompts.len(), 11);
        assert!(!text.contains("sk-dummy-not-real"));
        assert!(text.contains("revoke"));
    }

    #[test]
    fn explicit_flags_skip_their_questions() {
        let (settings, prompts, _) = run(
            &[
                "screen-answer",
                "--provider",
                "openai",
                "--model",
                "flag-model",
                "--base-url",
                "http://localhost:8000/v1",
                "--keybind",
                "Ctrl+F8",
                "--pause-keybind",
                "Ctrl+F9",
                "--mode",
                "digits",
                "--selection",
                "single",
            ],
            Some(&saved()),
            &[],
        );
        assert!(prompts.is_empty());
        assert_eq!(settings.keybind, "Ctrl+F8");
        assert_eq!(settings.pause_keybind.as_deref(), Some("Ctrl+F9"));
        assert_eq!(settings.model, "flag-model");
    }

    #[test]
    fn changing_custom_server_does_not_reuse_model() {
        let saved = Settings {
            provider: Provider::Openai,
            model: "server-one-model".into(),
            base_url: "http://localhost:8000/v1".into(),
            keybind: "Print".into(),
            pause_keybind: None,
            mode: AnswerMode::Digits,
            selection: SelectionMode::Single,
            appearance: crate::display::Appearance::default(),
        };
        let (settings, prompts, _) = run(
            &["screen-answer"],
            Some(&saved),
            &[
                "",
                "http://localhost:9000/v1",
                "server-two-model",
                "",
                "",
                "",
                "",
            ],
        );
        assert_eq!(prompts[2], "Model: ");
        assert_eq!(settings.model, "server-two-model");
    }
}
