use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::watch;
use uuid::Uuid;

/// Wakes those who wait for the download of a package.
#[derive(Clone, Debug, Default)]
pub struct News(Arc<Mutex<HashMap<Uuid, watch::Sender<()>>>>);

impl News {
    pub fn follow(&self, package: Uuid) -> watch::Receiver<()> {
        let mut waiting = self.lock();
        waiting.retain(|_, sender| !sender.is_closed());
        let sender = waiting.entry(package);
        sender.or_insert_with(|| watch::channel(()).0).subscribe()
    }

    /// Without a package, wakes everyone.
    pub fn tell(&self, package: Option<Uuid>) {
        let waiting = self.lock();
        match package {
            Some(package) => {
                if let Some(sender) = waiting.get(&package) {
                    sender.send_replace(());
                }
            }
            None => waiting.values().for_each(|sender| {
                sender.send_replace(());
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Uuid, watch::Sender<()>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
