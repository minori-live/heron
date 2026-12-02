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

#[cfg(test)]
pub(crate) fn run_ui_test<F: Future<Output = ()>>(test: impl Fn() -> F + Send + Sync + 'static) {
    let mut core = nsh_core::Core::new(nsh_core::ApproxTextEngine, Default::default());
    core.set_environment(Default::default());
    let mut components = nsh_core::element::Registry::default();
    components.setup(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(test());
    });
    core.set_components(components);
}
