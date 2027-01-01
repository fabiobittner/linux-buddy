//! Keeps a speech model in memory only while somebody uses it.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use anyhow::Result;
use async_trait::async_trait;
use tokio::{
    sync::Mutex,
    task::spawn_blocking,
    time::{Instant, sleep_until},
};

use super::{SpeechToText, TextToSpeech};
use crate::audio::Sound;

/// Without use for this long, a model makes room for other apps.
const MAX_IDLE: Duration = Duration::from_mins(10);

/// A model that is loaded when it is needed, and again after it was unloaded.
pub struct OnDemand<T>(Arc<Shared<T>>);

struct Shared<T> {
    load: Box<dyn Fn() -> Result<T> + Send + Sync>,
    /// Locked while the model loads, so that nobody loads it a second time.
    loaded: Mutex<Option<Loaded<T>>>,
}

struct Loaded<T> {
    model: T,
    last_use: Instant,
}

impl<T: Clone + Send + 'static> OnDemand<T> {
    pub fn new(load: impl Fn() -> Result<T> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            load: Box::new(load),
            loaded: Mutex::default(),
        }))
    }

    /// The model, which takes a second or more if it has to be loaded first.
    pub async fn get(&self) -> Result<T> {
        // In a task of its own, so that a cancelled question does not stop the loading.
        tokio::spawn(get(Arc::clone(&self.0))).await?
    }

    fn load_early(&self) {
        let shared = Arc::clone(&self.0);
        tokio::spawn(async move {
            // Whoever needs the model tries again, and reports what is wrong.
            if let Err(error) = get(shared).await {
                tracing::warn!("could not load a speech model early: {error:#}");
            }
        });
    }
}

async fn get<T: Clone + Send + 'static>(shared: Arc<Shared<T>>) -> Result<T> {
    let mut loaded = shared.loaded.lock().await;
    if let Some(loaded) = loaded.as_mut() {
        loaded.last_use = Instant::now();
        return Ok(loaded.model.clone());
    }
    let loading = Arc::clone(&shared);
    let model = spawn_blocking(move || (loading.load)()).await??;
    *loaded = Some(Loaded {
        model: model.clone(),
        last_use: Instant::now(),
    });
    tokio::spawn(unload_when_idle(Arc::downgrade(&shared)));
    Ok(model)
}

/// Ends early if the settings changed and nobody needs this model any more.
async fn unload_when_idle<T: Send + 'static>(shared: Weak<Shared<T>>) {
    let mut end = Instant::now() + MAX_IDLE;
    loop {
        sleep_until(end).await;
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let mut loaded = shared.loaded.lock().await;
        let Some(last_use) = loaded.as_ref().map(|loaded| loaded.last_use) else {
            return;
        };
        end = last_use + MAX_IDLE;
        if end <= Instant::now() {
            let unused = loaded.take();
            // Releasing this much memory takes a moment.
            spawn_blocking(move || {
                drop(unused);
                give_back_memory();
            });
            tracing::debug!("unloaded a speech model that was not in use");
            return;
        }
    }
}

/// Without this, the C library keeps most of what a model used, and every reload may add to it.
#[expect(unsafe_code, reason = "there is no safe way to call it")]
fn give_back_memory() {
    // SAFETY: It takes no pointers, may be called from any thread, and only releases free memory.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[async_trait]
impl<T: SpeechToText + Clone + 'static> SpeechToText for OnDemand<T> {
    fn prepare(&self) {
        self.load_early();
    }

    async fn transcribe(&self, recording: Sound) -> Result<String> {
        self.get().await?.transcribe(recording).await
    }
}

#[async_trait]
impl<T: TextToSpeech + Clone + 'static> TextToSpeech for OnDemand<T> {
    fn prepare(&self) {
        self.load_early();
    }

    async fn speak(&self, text: &str, language: &str) -> Result<Sound> {
        self.get().await?.speak(text, language).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use tokio::time::sleep;

    use super::*;

    /// Counts how often it was loaded. The model itself is only shared, so that its owners count.
    struct Rig {
        model: OnDemand<Arc<()>>,
        loads: Arc<AtomicU32>,
        original: Arc<()>,
    }

    impl Rig {
        fn new() -> Self {
            let (loads, original) = (Arc::new(AtomicU32::new(0)), Arc::new(()));
            let (count, copy) = (Arc::clone(&loads), Arc::clone(&original));
            let model = OnDemand::new(move || {
                // Long enough for a second caller to come in between.
                std::thread::sleep(Duration::from_millis(20));
                count.fetch_add(1, Ordering::SeqCst);
                Ok(Arc::clone(&copy))
            });
            Self {
                model,
                loads,
                original,
            }
        }

        fn loads(&self) -> u32 {
            self.loads.load(Ordering::SeqCst)
        }

        /// Two owners are the test and the function that loads.
        fn is_loaded(&self) -> bool {
            Arc::strong_count(&self.original) > 2
        }
    }

    #[tokio::test(start_paused = true)]
    async fn unloads_after_a_while_and_loads_again() {
        let rig = Rig::new();
        rig.model.get().await.unwrap();
        sleep(MAX_IDLE - Duration::from_secs(1)).await;
        assert!(rig.is_loaded());
        sleep(Duration::from_secs(2)).await;
        assert!(!rig.is_loaded());
        rig.model.get().await.unwrap();
        assert!(rig.is_loaded());
        assert_eq!(rig.loads(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn stays_loaded_while_it_is_used() {
        let rig = Rig::new();
        for _ in 0..5 {
            rig.model.get().await.unwrap();
            sleep(MAX_IDLE * 2 / 3).await;
            assert!(rig.is_loaded());
        }
        assert_eq!(rig.loads(), 1);
        sleep(MAX_IDLE).await;
        assert!(!rig.is_loaded());
    }

    #[tokio::test]
    async fn loads_only_once_for_several_callers() {
        let rig = Rig::new();
        rig.model.load_early();
        let (first, second) = tokio::join!(rig.model.get(), rig.model.get());
        assert!(first.is_ok() && second.is_ok());
        assert_eq!(rig.loads(), 1);
    }

    #[tokio::test]
    async fn goes_on_loading_when_the_question_is_cancelled() {
        let rig = Rig::new();
        tokio::time::timeout(Duration::from_millis(1), rig.model.get())
            .await
            .unwrap_err();
        rig.model.get().await.unwrap();
        assert_eq!(rig.loads(), 1);
    }

    #[tokio::test]
    async fn tries_again_after_a_failure() {
        let attempts = AtomicU32::new(0);
        let model = OnDemand::new(move || {
            anyhow::ensure!(attempts.fetch_add(1, Ordering::SeqCst) > 0, "broken");
            Ok(())
        });
        assert_eq!(model.get().await.unwrap_err().to_string(), "broken");
        model.get().await.unwrap();
    }
}
