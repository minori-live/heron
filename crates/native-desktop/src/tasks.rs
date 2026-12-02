use nsh_core::prelude::{Owner, spawn};
use std::future::Future;

/// NSH cancels a button's tasks when a state change replaces that button.
/// Document operations belong to the window that owns the document session.
#[derive(Clone, Copy)]
pub struct WindowTasks(Owner);

impl WindowTasks {
    pub fn here() -> Self {
        Self(Owner::current())
    }

    pub fn spawn(self, future: impl Future<Output = ()> + 'static) {
        self.0.run(|| spawn(future));
    }
}
