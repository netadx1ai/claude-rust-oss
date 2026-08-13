use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static NEEDS_RENDER: AtomicBool = AtomicBool::new(true);

pub fn mark_dirty() {
    NEEDS_RENDER.store(true, Ordering::Release);
}

pub fn take_dirty() -> bool {
    NEEDS_RENDER.swap(false, Ordering::AcqRel)
}

pub struct Signal<T: Clone + Send + Sync + 'static> {
    inner: Arc<Mutex<T>>,
}

impl<T: Clone + Send + Sync + 'static> Clone for Signal<T> {
    fn clone(&self) -> Self { Self { inner: Arc::clone(&self.inner) } }
}

impl<T: Clone + Send + Sync + 'static> Signal<T> {
    pub fn new(value: T) -> Self {
        Self { inner: Arc::new(Mutex::new(value)) }
    }
    
    pub fn get(&self) -> T {
        self.inner.lock().unwrap().clone()
    }
    
    pub fn set(&self, value: T) {
        *self.inner.lock().unwrap() = value;
        mark_dirty();
    }
    
    pub fn update<F: FnOnce(&mut T)>(&self, f: F) {
        f(&mut self.inner.lock().unwrap());
        mark_dirty();
    }
    
    pub fn with<R, F: FnOnce(&T) -> R>(&self, f: F) -> R {
        f(&self.inner.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_get_set() {
        let sig = Signal::new(42);
        assert_eq!(sig.get(), 42);
        sig.set(99);
        assert_eq!(sig.get(), 99);
    }

    #[test]
    fn signal_update() {
        let sig = Signal::new(vec![1, 2]);
        sig.update(|v| v.push(3));
        assert_eq!(sig.get(), vec![1, 2, 3]);
    }

    #[test]
    fn signal_with() {
        let sig = Signal::new(String::from("hello"));
        let len = sig.with(|s| s.len());
        assert_eq!(len, 5);
    }

    #[test]
    fn signal_clone_shares_state() {
        let sig1 = Signal::new(10);
        let sig2 = sig1.clone();
        sig1.set(20);
        assert_eq!(sig2.get(), 20);
    }

    #[test]
    fn set_marks_dirty() {
        // Drain any prior dirty flag
        let _ = take_dirty();
        let sig = Signal::new(0);
        sig.set(1);
        assert!(take_dirty());
        // After take, dirty should be false
        assert!(!take_dirty());
    }
}
