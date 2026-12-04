//! Full-size copies of attached images, kept in memory only so the UI can show a large
//! preview, crop, and reorder. The engine owns the real attachments (and only emits
//! thumbnails), so the shell pairs the bytes it forwarded with the thumbnails that come back:
//! images are processed in order, so each *new* id in an `Images` event takes the oldest
//! pending upload. Entries that never get an id (a rejected image) expire.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use proctal_core::AttachmentThumb;

const PENDING_TTL: Duration = Duration::from_secs(30);
const MAX_PENDING: usize = 16;

#[derive(Default)]
struct Inner {
    pending: VecDeque<(Instant, Arc<Vec<u8>>)>,
    by_id: HashMap<String, Arc<Vec<u8>>>,
}

#[derive(Default)]
pub struct ImageStore {
    inner: Mutex<Inner>,
}

impl ImageStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Call right before forwarding `AddImage`.
    pub fn push_pending(&self, bytes: Vec<u8>) {
        let mut g = self.lock();
        g.pending.push_back((Instant::now(), Arc::new(bytes)));
        while g.pending.len() > MAX_PENDING {
            g.pending.pop_front();
        }
    }

    /// An engine error may mean the last upload was rejected: forget what is waiting.
    pub fn clear_pending(&self) {
        self.lock().pending.clear();
    }

    pub fn observe(&self, thumbs: &[AttachmentThumb]) {
        let mut g = self.lock();
        let ids: Vec<String> = thumbs.iter().map(|t| t.id.to_string()).collect();
        g.by_id.retain(|k, _| ids.contains(k));
        g.pending.retain(|(at, _)| at.elapsed() < PENDING_TTL);
        for id in ids {
            if !g.by_id.contains_key(&id) {
                if let Some((_, bytes)) = g.pending.pop_front() {
                    g.by_id.insert(id, bytes);
                }
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<Arc<Vec<u8>>> {
        self.lock().by_id.get(id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thumb(id: u128) -> AttachmentThumb {
        AttachmentThumb {
            id: uuid::Uuid::from_u128(id),
            data_url: String::new(),
            width: 1,
            height: 1,
        }
    }

    #[test]
    fn new_ids_take_pending_bytes_in_order_and_removed_ids_are_forgotten() {
        let s = ImageStore::default();
        s.push_pending(vec![1]);
        s.push_pending(vec![2]);
        s.observe(&[thumb(1)]);
        s.observe(&[thumb(1), thumb(2)]);
        assert_eq!(s.get(&thumb(1).id.to_string()).unwrap().as_slice(), &[1]);
        assert_eq!(s.get(&thumb(2).id.to_string()).unwrap().as_slice(), &[2]);
        s.observe(&[thumb(2)]);
        assert!(s.get(&thumb(1).id.to_string()).is_none());
    }
}
