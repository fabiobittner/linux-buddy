//! API keys, kept in the desktop's keyring (GNOME Keyring, KWallet or KeePassXC).

use anyhow::{Context, Result, ensure};
use oo7::Keyring;

use crate::APP_ID;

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

    fn attributes(self) -> [(&'static str, &'static str); 2] {
        [("application", APP_ID), ("service", self.name())]
    }
}

/// The automatic test runs in a desktop of its own, which has no keyring. This names the message
/// bus of the desktop that has one.
const OTHER_BUS: &str = "LINUX_BUDDY_KEYRING_BUS";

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
    let items = open().await?.search_items(&service.attributes()).await?;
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

pub async fn save(service: Service, key: &str) -> Result<()> {
    ensure!(
        std::env::var_os(OTHER_BUS).is_none(),
        "a test must not change your keys"
    );
    let label = format!("Linux Buddy: {} API key", service.name());
    open()
        .await?
        .create_item(&label, &service.attributes(), key, true)
        .await
        .context("could not save the key in the keyring")
}
