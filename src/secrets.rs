//! API keys, kept in the desktop's keyring (GNOME Keyring, KWallet or KeePassXC).

use anyhow::{Context, Result};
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

async fn open() -> Result<Keyring> {
    let keyring = Keyring::new().await.context("could not open the keyring")?;
    keyring.unlock().await.context("the keyring is locked")?;
    Ok(keyring)
}

pub async fn load(service: Service) -> Result<Option<String>> {
    let items = open().await?.search_items(&service.attributes()).await?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item.secret().await.context("could not read the key from the keyring")?;
    let key = std::str::from_utf8(secret.as_bytes()).context("the saved key is damaged")?;
    Ok(Some(key.to_owned()))
}

pub async fn save(service: Service, key: &str) -> Result<()> {
    let label = format!("Linux Buddy: {} API key", service.name());
    open()
        .await?
        .create_item(&label, &service.attributes(), key, true)
        .await
        .context("could not save the key in the keyring")
}
