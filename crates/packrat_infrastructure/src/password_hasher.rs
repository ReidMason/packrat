use std::sync::Arc;

use async_trait::async_trait;
use packrat_application::PasswordHasherPort;
use packrat_domain::user::PasswordHash;
use tokio::sync::Semaphore;

pub struct BlockingPasswordHasher {
    permits: Arc<Semaphore>,
}

impl BlockingPasswordHasher {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(max_concurrent)),
        }
    }

    async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, String> {
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| e.to_string())?;
        // The task holds the permit, so abandoned requests still count towards the limit.
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work()
        })
        .await
        .map_err(|e| e.to_string())
    }
}

#[async_trait]
impl PasswordHasherPort for BlockingPasswordHasher {
    async fn hash(&self, password: &str) -> Result<PasswordHash, String> {
        let password = password.to_string();
        self.run(move || PasswordHash::generate(&password)).await?
    }

    async fn verify(&self, password: &str, hash: &PasswordHash) -> Result<bool, String> {
        let (password, hash) = (password.to_string(), hash.clone());
        self.run(move || hash.verify(&password)).await
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn verifies_only_the_password_that_was_hashed() {
        let hasher = BlockingPasswordHasher::new(1);
        let hash = hasher.hash("correct horse").await.unwrap();

        assert!(hasher.verify("correct horse", &hash).await.unwrap());
        assert!(!hasher.verify("wrong horse", &hash).await.unwrap());
    }

    #[tokio::test]
    async fn hashing_leaves_the_async_worker_free() {
        let hasher = BlockingPasswordHasher::new(1);

        tokio::select! {
            biased;
            _ = hasher.hash("correct horse") => panic!("hashing blocked the worker"),
            () = std::future::ready(()) => {}
        }
    }

    #[tokio::test]
    async fn hashing_waits_for_a_free_slot() {
        let hasher = BlockingPasswordHasher::new(1);
        let slot = hasher.permits.clone().acquire_owned().await.unwrap();

        let waiting = timeout(Duration::from_secs(2), hasher.hash("correct horse"));
        assert!(waiting.await.is_err());

        drop(slot);
        assert!(hasher.hash("correct horse").await.is_ok());
    }
}
