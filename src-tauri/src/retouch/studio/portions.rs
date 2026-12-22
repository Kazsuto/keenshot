use std::{collections::VecDeque, sync::Arc};

/// One cache per revision. The decoder and the audio response borrow the
/// same completed MP4. Reserve room for one render before starting it.
pub(in crate::retouch) struct Portions<K>(VecDeque<(K, Arc<Vec<u8>>)>);

impl<K> Default for Portions<K> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<K: PartialEq> Portions<K> {
    pub(in crate::retouch) fn cached(&self, key: &K) -> Option<Arc<Vec<u8>>> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, b)| b.clone())
    }

    pub(in crate::retouch) fn bytes(&self) -> usize {
        self.0.iter().map(|(_, b)| b.len()).sum()
    }

    const PORTION: usize = 4 << 20;

    pub(in crate::retouch) fn reserve(&mut self) -> usize {
        while self.0.len() >= 128 || self.bytes() > (12 << 20) - Self::PORTION {
            self.0.pop_front();
        }
        Self::PORTION
    }

    pub(in crate::retouch) fn insert(
        &mut self,
        key: K,
        bytes: Vec<u8>,
        stale: impl Fn() -> bool,
    ) -> Result<Arc<Vec<u8>>, String> {
        if stale() || bytes.is_empty() || bytes.len() > Self::PORTION {
            return Err("expired or oversized render".into());
        }
        let bytes = Arc::new(bytes);
        self.0.push_back((key, bytes.clone()));
        Ok(bytes)
    }
}
