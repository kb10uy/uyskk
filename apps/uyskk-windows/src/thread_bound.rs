use std::{
    mem::ManuallyDrop,
    thread::{self, ThreadId},
};

pub struct ThreadBound<T> {
    owner: ThreadId,
    value: ManuallyDrop<T>,
}

unsafe impl<T> Send for ThreadBound<T> {}
unsafe impl<T> Sync for ThreadBound<T> {}

impl<T> ThreadBound<T> {
    pub fn new(value: T) -> Self {
        Self {
            owner: thread::current().id(),
            value: ManuallyDrop::new(value),
        }
    }

    pub fn get(&self) -> &T {
        assert!(
            thread::current().id() == self.owner,
            "thread-bound value used on another thread"
        );
        &self.value
    }
}

impl<T> Drop for ThreadBound<T> {
    fn drop(&mut self) {
        if thread::current().id() == self.owner {
            unsafe { ManuallyDrop::drop(&mut self.value) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        panic,
        rc::Rc,
        sync::{Arc, Mutex},
    };

    use super::*;

    struct Flag(Arc<Mutex<bool>>);

    impl Drop for Flag {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = true;
        }
    }

    #[test]
    fn gives_access_and_drops_on_the_owning_thread() {
        let dropped = Arc::new(Mutex::new(false));
        let bound = ThreadBound::new((Rc::new(1), Flag(dropped.clone())));
        assert_eq!(*bound.get().0, 1);
        drop(bound);
        assert!(*dropped.lock().unwrap());
    }

    #[test]
    fn refuses_access_and_leaks_on_another_thread() {
        let dropped = Arc::new(Mutex::new(false));
        let bound = ThreadBound::new(Flag(dropped.clone()));
        thread::spawn(move || {
            assert!(panic::catch_unwind(panic::AssertUnwindSafe(|| bound.get().0.clone())).is_err());
        })
        .join()
        .unwrap();
        assert!(!*dropped.lock().unwrap());
    }
}
