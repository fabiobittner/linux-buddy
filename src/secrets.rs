//! API keys, kept in the desktop's keyring (GNOME Keyring, KWallet or KeePassXC).

use anyhow::{Context, Result, ensure};
use oo7::Keyring;

use crate::{APP_ID, former};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Claude,
    AssemblyAi,
    ElevenLabs,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::AssemblyAi => "AssemblyAI",
            Self::ElevenLabs => "ElevenLabs",
        }
    }

    fn attributes(self, app_id: &'static str) -> [(&'static str, &'static str); 2] {
        [("application", app_id), ("service", self.name())]
    }
}

/// The automatic test runs in a desktop of its own, which has no keyring. This names the message
/// bus of the desktop that has one.
const OTHER_BUS: &str = "CRESCO_KEYRING_BUS";

async fn open() -> Result<Keyring> {
    let keyring = match std::env::var(OTHER_BUS) {
        Ok(address) => {
            let bus = zbus::connection::Builder::address(address.as_str())
                .build()
                .await?;
            Keyring::host_with_connection(bus).await
        }
        Err(_) => Keyring::new().await,
    };
    let keyring = keyring.context("could not open the keyring")?;
    keyring.unlock().await.context("the keyring is locked")?;
    Ok(keyring)
}

pub async fn load(service: Service) -> Result<Option<String>> {
    let keyring = open().await?;
    if let Some(key) = find(&keyring, service, APP_ID).await? {
        return Ok(Some(key));
    }
    let Some(key) = find(&keyring, service, former::APP_ID).await? else {
        return Ok(None);
    };
    if !is_test() {
        // Without the new entry, the old one stays, and the next start tries again.
        match store(&keyring, service, &key).await {
            Ok(()) => keyring.delete(&service.attributes(former::APP_ID)).await?,
            Err(error) => tracing::warn!("{error:#}"),
        }
    }
    Ok(Some(key))
}

pub async fn save(service: Service, key: &str) -> Result<()> {
    ensure!(!is_test(), "a test must not change your keys");
    store(&open().await?, service, key).await
}

fn is_test() -> bool {
    std::env::var_os(OTHER_BUS).is_some()
}

async fn find(keyring: &Keyring, service: Service, app_id: &'static str) -> Result<Option<String>> {
    let items = keyring.search_items(&service.attributes(app_id)).await?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item
        .secret()
        .await
        .context("could not read the key from the keyring")?;
    let key = std::str::from_utf8(secret.as_bytes()).context("the saved key is damaged")?;
    Ok(Some(key.to_owned()))
}

async fn store(keyring: &Keyring, service: Service, key: &str) -> Result<()> {
    let label = format!("Cresco: {} API key", service.name());
    keyring
        .create_item(&label, &service.attributes(APP_ID), key, true)
        .await
        .context("could not save the key in the keyring")
}
