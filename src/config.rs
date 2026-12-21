//! Non-secret configuration, with atomic replacement and startup rollback.
use crate::{Settings, credentials, platform};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_CONFIG: u64 = 64 * 1024;
pub(crate) const DEFAULT_TIMEOUT: u64 = 60;

fn default_timeout() -> u64 {
    DEFAULT_TIMEOUT
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Retired {
    pub provider: crate::api::Provider,
    pub base_url: String,
    pub id: String,
}

impl Retired {
    pub(crate) fn settings(&self, current: &Settings) -> Settings {
        let mut settings = current.clone();
        settings.provider = self.provider;
        settings.base_url = self.base_url.clone();
        settings
    }
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Saved {
    #[serde(flatten)]
    pub settings: Settings,
    #[serde(default = "default_timeout")]
    pub timeout: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_credentials: Vec<Retired>,
}

impl Saved {
    pub(crate) fn retire_active(&mut self) {
        if let Some(id) = self.credential_id.take() {
            let entry = Retired {
                provider: self.settings.provider,
                base_url: self.settings.base_url.clone(),
                id,
            };
            if !self.retired_credentials.contains(&entry) {
                self.retired_credentials.push(entry);
            }
        }
    }
}

pub(crate) async fn cleanup_retired(runtime: &Path, saved: Saved) {
    if saved.retired_credentials.is_empty() {
        return;
    }
    let mut cleaned = saved.clone();
    cleaned.retired_credentials.clear();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    for old in &saved.retired_credentials {
        let settings = old.settings(&saved.settings);
        let deleted =
            tokio::time::timeout_at(deadline, credentials::delete(runtime, &settings, &old.id))
                .await;
        if !matches!(deleted, Ok(Ok(()))) {
            cleaned.retired_credentials.push(old.clone());
        }
    }
    // Do not overwrite changes made outside the worker while cleanup was pending.
    if cleaned != saved && load(runtime).ok().flatten().as_ref() == Some(&saved) {
        match Transaction::install(runtime, &cleaned) {
            Ok(mut transaction) => transaction.commit(),
            Err(_) => {
                eprintln!("Failed to save cleanup results for old key references.")
            }
        }
    }
    if !cleaned.retired_credentials.is_empty() {
        eprintln!(
            "Old keys await deletion from the credential store. Unlock the store and use forget-key to delete all saved keys for this configuration."
        );
    }
}

pub(crate) fn load(runtime: &Path) -> Result<Option<Saved>> {
    let Some(bytes) = read_raw(runtime)? else {
        return Ok(None);
    };
    let saved: Saved = serde_json::from_slice(&bytes).map_err(|_| {
        anyhow::anyhow!("Corrupt configuration. Use --change to set up the app again.")
    })?;
    ensure!(
        (5..=300).contains(&saved.timeout),
        "Invalid saved timeout. Use --change."
    );
    ensure!(
        saved.retired_credentials.len() + usize::from(saved.credential_id.is_some()) <= 32,
        "Too many old key references. Use forget-key."
    );
    for id in saved
        .credential_id
        .iter()
        .chain(saved.retired_credentials.iter().map(|old| &old.id))
    {
        ensure!(
            (32..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid key reference. Use --change."
        );
    }
    Ok(Some(saved))
}

fn read_raw(runtime: &Path) -> Result<Option<Vec<u8>>> {
    let path = runtime.join("settings.json");
    match fs::symlink_metadata(&path) {
        Ok(meta) => ensure!(
            meta.is_file() && !meta.file_type().is_symlink(),
            "Configuration must be a regular file."
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => bail!("Cannot inspect the configuration file."),
    }
    let file = platform::open_private_file(&path, false, true)
        .map_err(|_| anyhow::anyhow!("Cannot securely open the configuration."))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.nlink() == 1 && meta.uid() == unsafe { libc::geteuid() },
            "Invalid configuration file owner or type."
        );
    }
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| anyhow::anyhow!("Cannot read the configuration."))?;
    ensure!(
        bytes.len() as u64 <= MAX_CONFIG,
        "Configuration file is too large."
    );
    Ok(Some(bytes))
}

fn replace(runtime: &Path, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 <= MAX_CONFIG,
        "Configuration is too large."
    );
    let temporary = runtime.join(format!(".settings-{}.tmp", credentials::new_id()?));
    let result: Result<()> = (|| {
        let mut file = platform::open_private_file(&temporary, true, false)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, runtime.join("settings.json"))?;
        #[cfg(unix)]
        if let Ok(directory) = fs::File::open(runtime) {
            let _ = directory.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.context(
        "Cannot save configuration atomically; the previous file was not deliberately removed.",
    )
}

/// Keep the old bytes until startup has actually reported readiness. Secrets are
/// never present in either file; a failed startup drops this guard and restores it.
pub(crate) struct Transaction {
    runtime: PathBuf,
    previous: Option<Vec<u8>>,
    active: bool,
}

impl Transaction {
    pub(crate) fn install(runtime: &Path, saved: &Saved) -> Result<Self> {
        let previous = read_raw(runtime)?;
        let bytes = serde_json::to_vec_pretty(saved)?;
        replace(runtime, &bytes)?;
        Ok(Self {
            runtime: runtime.to_owned(),
            previous,
            active: true,
        })
    }
    pub(crate) fn commit(&mut self) {
        self.active = false;
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        if self.active {
            let restored = match &self.previous {
                Some(bytes) => replace(&self.runtime, bytes),
                None => match fs::remove_file(self.runtime.join("settings.json")) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(_) => Err(anyhow::anyhow!("Cannot remove uncommitted configuration.")),
                },
            };
            if restored.is_err() {
                eprintln!("Failed to restore the previous configuration; use --change.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::Provider,
        mode::{AnswerMode, SelectionMode},
    };

    struct Runtime(PathBuf);
    impl Runtime {
        fn new() -> Self {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(".cache/config-tests")
                .join(credentials::new_id().unwrap());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            Self(platform::prepare_runtime(&path).unwrap())
        }
    }
    impl Drop for Runtime {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn saved(model: &str) -> Saved {
        Saved {
            settings: Settings {
                provider: Provider::Anthropic,
                model: model.into(),
                base_url: Provider::Anthropic.default_base().into(),
                keybind: "Print".into(),
                pause_keybind: None,
                mode: AnswerMode::Digits,
                selection: SelectionMode::Single,
                appearance: Default::default(),
            },
            timeout: 75,
            credential_id: Some("a".repeat(64)),
            retired_credentials: Vec::new(),
        }
    }
    #[test]
    fn legacy_config_and_transaction_commit_and_rollback() {
        let runtime = Runtime::new();
        assert!(load(&runtime.0).unwrap().is_none());
        {
            let _pending = Transaction::install(&runtime.0, &saved("first")).unwrap();
        }
        assert!(load(&runtime.0).unwrap().is_none());
        let mut first = Transaction::install(&runtime.0, &saved("first")).unwrap();
        first.commit();
        drop(first);
        assert_eq!(load(&runtime.0).unwrap().unwrap().settings.model, "first");
        {
            let _pending = Transaction::install(&runtime.0, &saved("second")).unwrap();
        }
        let current = load(&runtime.0).unwrap().unwrap();
        assert_eq!(current.settings.model, "first");
        assert_eq!(current.timeout, 75);
        assert_eq!(
            current.credential_id.as_deref(),
            Some("a".repeat(64).as_str())
        );
        let legacy = serde_json::to_vec(&current.settings).unwrap();
        replace(&runtime.0, &legacy).unwrap();
        let legacy = load(&runtime.0).unwrap().unwrap();
        assert_eq!(legacy.timeout, DEFAULT_TIMEOUT);
        assert!(legacy.credential_id.is_none());
        assert!(
            fs::read_dir(&runtime.0).unwrap().all(|p| !p
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
        );
    }
    #[test]
    fn invalid_data_is_private_and_never_destroyed_by_a_failed_load() {
        let runtime = Runtime::new();
        let raw = br#"{"private":"test-private-value", broken}"#;
        replace(&runtime.0, raw).unwrap();
        assert!(
            !load(&runtime.0)
                .err()
                .unwrap()
                .to_string()
                .contains("test-private-value")
        );
        assert_eq!(fs::read(runtime.0.join("settings.json")).unwrap(), raw);
        let mut bad = saved("valid");
        bad.timeout = 0;
        let mut tx = Transaction::install(&runtime.0, &bad).unwrap();
        tx.commit();
        assert!(load(&runtime.0).is_err());
    }

    #[cfg(target_os = "linux")]
    struct TestWatcher;
    #[cfg(target_os = "linux")]
    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl TestWatcher {
        fn register_status_notifier_item(&self, _service: &str) {}
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }

    /// A private-bus test host only, never installed on the desktop session bus.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "helper for tests/persistence.py on a disposable D-Bus session"]
    async fn isolated_test_watcher() {
        let private = std::env::var("SCREEN_ANSWER_PRIVATE_TEST_DIR")
            .expect("private test directory required");
        let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap();
        assert!(
            address.contains(&private),
            "Never run the fixture on the desktop bus"
        );
        let _connection = zbus::connection::Builder::session()
            .unwrap()
            .name("org.kde.StatusNotifierWatcher")
            .unwrap()
            .serve_at("/StatusNotifierWatcher", TestWatcher)
            .unwrap()
            .build()
            .await
            .unwrap();
        println!("TEST_WATCHER_READY");
        std::io::stdout().flush().unwrap();
        let mut line = String::new();
        use tokio::io::AsyncBufReadExt;
        let _ = tokio::io::BufReader::new(tokio::io::stdin())
            .read_line(&mut line)
            .await;
    }
}
