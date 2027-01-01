//! Downloads the offline speech models once, and checks that they are exactly the expected files.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

const RELEASES: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// Name of the archive and of the folder inside it.
    pub name: &'static str,
    release: &'static str,
    sha256: &'static str,
    pub bytes: u64,
}

pub const RECOGNITION: Model = Model {
    name: "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
    release: "asr-models",
    sha256: "45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d",
    bytes: 488_140_948,
};

pub const VOICE: Model = Model {
    name: "sherpa-onnx-supertonic-3-tts-int8-2026-05-11",
    release: "tts-models",
    sha256: "82fa96f91c4ef8abaae3a14a3f4153facf88bed821d1f7331cec2700f432c427",
    bytes: 128_774_318,
};

impl Model {
    pub fn folder(&self, data: &Path) -> PathBuf {
        data.join("models").join(self.name)
    }

    /// The folder only gets its final name after everything has been checked and unpacked.
    pub fn is_installed(&self, data: &Path) -> bool {
        self.folder(data).is_dir()
    }

    fn url(&self) -> String {
        format!("{RELEASES}/{}/{}.tar.bz2", self.release, self.name)
    }
}

/// Downloads what is missing. `progress` runs from 0 to 1 over all missing models.
pub async fn install_missing(data: &Path, progress: impl Fn(f64) + Send + Sync) -> Result<()> {
    let missing: Vec<Model> = [VOICE, RECOGNITION]
        .into_iter()
        .filter(|model| !model.is_installed(data))
        .collect();
    let total: u64 = missing.iter().map(|model| model.bytes).sum();
    let mut finished = 0;
    for model in missing {
        install(&model, &model.url(), data, |bytes| {
            progress((finished + bytes) as f64 / total as f64);
        })
        .await
        .with_context(|| format!("could not install {}", model.name))?;
        finished += model.bytes;
    }
    Ok(())
}

async fn install(model: &Model, url: &str, data: &Path, progress: impl Fn(u64)) -> Result<()> {
    let models = data.join("models");
    tokio::fs::create_dir_all(&models).await?;
    // Removed again when this function ends, whatever happens.
    let workspace = Workspace::create(models.join(format!(".{}.part", model.name)))?;
    let archive = workspace.0.join("archive");

    let response = reqwest::get(url).await?.error_for_status()?;
    let mut body = response.bytes_stream();
    let mut file = tokio::fs::File::create(&archive).await?;
    let mut hash = Sha256::new();
    let mut received = 0;
    while let Some(chunk) = body.next().await {
        let chunk = chunk.context("the download was interrupted")?;
        received += chunk.len() as u64;
        ensure!(
            received <= model.bytes,
            "the download is larger than expected"
        );
        hash.update(&chunk);
        file.write_all(&chunk).await?;
        progress(received);
    }
    file.flush().await?;
    drop(file);
    let hash: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    ensure!(
        hash == model.sha256,
        "the downloaded file is not the expected one"
    );

    let unpacked = workspace.0.join("unpacked");
    let target = unpacked.clone();
    tokio::task::spawn_blocking(move || {
        let file = std::io::BufReader::new(std::fs::File::open(archive)?);
        tar::Archive::new(bzip2::read::BzDecoder::new(file)).unpack(target)
    })
    .await?
    .context("could not unpack the download")?;
    std::fs::rename(unpacked.join(model.name), model.folder(data))
        .context("the archive does not contain the expected folder")
}

struct Workspace(PathBuf);

impl Workspace {
    fn create(path: PathBuf) -> std::io::Result<Self> {
        if path.exists() {
            std::fs::remove_dir_all(&path)?;
        }
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!(%error, "could not remove a temporary download folder");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::{io::AsyncReadExt, net::TcpListener};

    fn archive(folder: &str) -> Vec<u8> {
        let encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        let mut tar = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(5);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, format!("{folder}/tokens.txt"), &b"hello"[..])
            .unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// Serves one file, once.
    async fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 2048];
            let _ = socket.read(&mut request).await.unwrap();
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n", body.len());
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        });
        url
    }

    fn model(body: &[u8]) -> Model {
        let hash: String = Sha256::digest(body)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Model {
            name: "tiny",
            release: "",
            sha256: hash.leak(),
            bytes: body.len() as u64,
        }
    }

    #[tokio::test]
    async fn installs_a_model_and_cleans_up() {
        let data = tempfile::tempdir().unwrap();
        let body = archive("tiny");
        let model = model(&body);
        let seen = AtomicU64::new(0);
        let url = serve(body).await;
        install(&model, &url, data.path(), |n| {
            seen.store(n, Ordering::Relaxed)
        })
        .await
        .unwrap();

        assert!(model.is_installed(data.path()));
        assert_eq!(
            std::fs::read(model.folder(data.path()).join("tokens.txt")).unwrap(),
            b"hello"
        );
        assert_eq!(seen.load(Ordering::Relaxed), model.bytes);
        assert_eq!(
            std::fs::read_dir(data.path().join("models"))
                .unwrap()
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn refuses_a_file_that_was_changed() {
        let data = tempfile::tempdir().unwrap();
        let body = archive("tiny");
        let expected = Model {
            sha256: "00",
            ..model(&body)
        };
        let url = serve(body).await;
        assert!(install(&expected, &url, data.path(), |_| ()).await.is_err());
        assert!(!expected.is_installed(data.path()));
        assert_eq!(
            std::fs::read_dir(data.path().join("models"))
                .unwrap()
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn stops_a_download_that_is_too_large() {
        let data = tempfile::tempdir().unwrap();
        let body = archive("tiny");
        let expected = Model {
            bytes: 10,
            ..model(&body)
        };
        let url = serve(body).await;
        let error = install(&expected, &url, data.path(), |_| ())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("larger"), "{error}");
    }
}
