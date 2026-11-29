use parking_lot::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OAuthOperation(u64);

pub struct OAuthSessionState<T: Clone> {
    inner: Mutex<OAuthSessionInner<T>>,
    refresh: tokio::sync::Mutex<()>,
}

struct OAuthSessionInner<T> {
    generation: u64,
    session: Option<T>,
    login_pending: bool,
    login_owner: Option<OAuthOperation>,
    pending_challenge: Option<OAuthPendingChallenge>,
}

struct OAuthPendingChallenge {
    operation: OAuthOperation,
    binding: String,
    // Keeping the sender here ties the poll's lifetime to the issued challenge.
    poll: Option<tokio::sync::oneshot::Sender<()>>,
}

pub struct OAuthLoginOperation<'a, T: Clone> {
    owner: &'a OAuthSessionState<T>,
    operation: OAuthOperation,
    cancelled: Option<tokio::sync::oneshot::Receiver<()>>,
}

impl<T: Clone> Default for OAuthSessionState<T> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(OAuthSessionInner {
                generation: 0,
                session: None,
                login_pending: false,
                login_owner: None,
                pending_challenge: None,
            }),
            refresh: tokio::sync::Mutex::new(()),
        }
    }
}

impl<T: Clone> OAuthSessionState<T> {
    pub fn read(&self) -> Option<T> {
        self.inner.lock().session.clone()
    }

    #[cfg(test)]
    pub fn restore(&self, session: Option<T>) {
        let mut inner = self.inner.lock();
        inner.generation = next_generation(inner.generation);
        inner.session = session;
        inner.login_pending = false;
        inner.login_owner = None;
        inner.pending_challenge = None;
    }

    pub fn begin_login(&self) -> OAuthLoginOperation<'_, T> {
        let mut inner = self.inner.lock();
        inner.generation = next_generation(inner.generation);
        let operation = OAuthOperation(inner.generation);
        inner.login_pending = true;
        inner.login_owner = Some(operation);
        inner.pending_challenge = None;
        OAuthLoginOperation {
            owner: self,
            operation,
            cancelled: None,
        }
    }

    pub async fn begin_login_after_refresh(&self) -> OAuthLoginOperation<'_, T> {
        let _guard = self.lock_refresh().await;
        self.begin_login()
    }

    pub fn snapshot_for_refresh(&self) -> Option<(OAuthOperation, T)> {
        let inner = self.inner.lock();
        if inner.login_pending || inner.pending_challenge.is_some() {
            return None;
        }
        inner
            .session
            .clone()
            .map(|session| (OAuthOperation(inner.generation), session))
    }

    pub fn publish_challenge(
        &self,
        operation: OAuthOperation,
        binding: impl Into<String>,
    ) -> Result<bool, String> {
        let binding = binding.into();
        if binding.is_empty() {
            return Ok(false);
        }
        let mut inner = self.inner.lock();
        if inner.generation != operation.0
            || !inner.login_pending
            || inner.login_owner != Some(operation)
        {
            return Ok(false);
        }
        inner.pending_challenge = Some(OAuthPendingChallenge {
            operation,
            binding,
            poll: None,
        });
        Ok(true)
    }

    pub fn claim_challenge(&self, binding: &str) -> Option<OAuthLoginOperation<'_, T>> {
        let mut inner = self.inner.lock();
        let generation = inner.generation;
        let pending = inner.pending_challenge.as_mut()?;
        if pending.binding != binding || generation != pending.operation.0 || pending.poll.is_some()
        {
            return None;
        }
        let operation = pending.operation;
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        pending.poll = Some(cancel);
        inner.login_pending = true;
        inner.login_owner = Some(operation);
        Some(OAuthLoginOperation {
            owner: self,
            operation,
            cancelled: Some(cancelled),
        })
    }

    pub async fn lock_refresh(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.refresh.lock().await
    }

    pub fn cancel_challenge(&self, binding: &str) -> bool {
        let mut inner = self.inner.lock();
        if inner
            .pending_challenge
            .as_ref()
            .is_none_or(|pending| pending.binding != binding)
        {
            return false;
        }
        inner.pending_challenge = None;
        inner.login_pending = false;
        inner.login_owner = None;
        inner.generation = next_generation(inner.generation);
        true
    }

    pub fn commit(
        &self,
        operation: OAuthOperation,
        session: T,
        persist: impl FnOnce(&T) -> Result<(), String>,
    ) -> Result<bool, String> {
        let mut inner = self.inner.lock();
        if inner.generation != operation.0 {
            return Ok(false);
        }
        persist(&session)?;
        inner.session = Some(session);
        inner.pending_challenge = None;
        inner.generation = next_generation(inner.generation);
        Ok(true)
    }

    pub fn invalidate(
        &self,
        operation: Option<OAuthOperation>,
        clear: impl FnOnce() -> Result<(), String>,
    ) -> Result<bool, String> {
        let mut inner = self.inner.lock();
        if operation.is_some_and(|operation| inner.generation != operation.0) {
            return Ok(false);
        }

        inner.generation = next_generation(inner.generation);
        inner.session = None;
        inner.login_pending = false;
        inner.login_owner = None;
        inner.pending_challenge = None;
        clear().map(|_| true)
    }

    fn finish_login(&self, operation: OAuthOperation) {
        let mut inner = self.inner.lock();
        if inner.login_owner != Some(operation) {
            return;
        }
        inner.login_pending = false;
        inner.login_owner = None;
        if inner
            .pending_challenge
            .as_ref()
            .is_some_and(|pending| pending.operation == operation && pending.poll.is_none())
        {
            return;
        }
        inner.pending_challenge = None;
        inner.generation = next_generation(inner.generation);
    }

    pub fn record_login_progress(
        &self,
        operation: OAuthOperation,
        persist: impl FnOnce() -> Result<(), String>,
    ) -> Result<bool, String> {
        let inner = self.inner.lock();
        if inner.generation != operation.0
            || !inner.login_pending
            || inner.login_owner != Some(operation)
        {
            return Ok(false);
        }
        persist()?;
        Ok(true)
    }

    pub fn invalidate_matching(
        &self,
        matches: impl FnOnce(&T) -> bool,
        update: impl FnOnce(bool) -> Result<(), String>,
    ) -> Result<Option<T>, String> {
        let mut inner = self.inner.lock();
        let matched = inner.session.as_ref().is_some_and(matches);
        let removed = if matched { inner.session.take() } else { None };
        inner.generation = next_generation(inner.generation);
        inner.login_pending = false;
        inner.login_owner = None;
        inner.pending_challenge = None;
        update(matched)?;
        Ok(removed)
    }
}

fn next_generation(generation: u64) -> u64 {
    generation
        .checked_add(1)
        .expect("OAuth session generation exhausted")
}

impl<T: Clone> OAuthLoginOperation<'_, T> {
    pub fn token(&self) -> OAuthOperation {
        self.operation
    }

    pub async fn until_cancelled<R>(
        &mut self,
        work: impl std::future::Future<Output = Result<R, String>>,
    ) -> Result<R, String> {
        match self.cancelled.as_mut() {
            Some(cancelled) => tokio::select! {
                biased;
                _ = cancelled => Err("DEVICE_AUTH_CANCELLED".into()),
                result = work => result,
            },
            None => work.await,
        }
    }
}

impl<T: Clone> Drop for OAuthLoginOperation<'_, T> {
    fn drop(&mut self) {
        self.owner.finish_login(self.operation);
    }
}

#[cfg(test)]
#[path = "oauth_session_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "oauth_session_challenge_tests.rs"]
mod challenge_tests;
