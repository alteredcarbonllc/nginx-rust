//! Asynchronous runtime for nginx-rust.

use std::io;
use tokio::runtime::{Builder, Runtime};

/// Create a single-threaded Tokio runtime.
///
/// The initial design follows NGINX's event-driven
/// worker model.
pub fn build_runtime() -> io::Result<Runtime> {
    Builder::new_current_thread().enable_all().build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn runtime_executes_async_tasks() {
        let runtime = build_runtime().expect("failed to build Tokio runtime");

        let result = runtime.block_on(async {
            let task = tokio::spawn(async {
                tokio::time::sleep(Duration::from_millis(10)).await;

                42
            });

            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .expect("task timed out")
                .expect("task failed")
        });

        assert_eq!(result, 42);
    }
}
