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
