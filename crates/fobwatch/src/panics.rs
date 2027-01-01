use std::any::Any;
use std::future::{Future, poll_fn};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::pin;
use std::task::Poll;

/// Does some work, and turns a panic in it into an error.
///
/// Listeners and messages belong to the application. If one of them panicked in the scheduler, it would end the process
/// and every command that runs in it.
pub(crate) async fn catch<T>(work: impl Future<Output = laravel::Result<T>>) -> laravel::Result<T> {
    let mut work = pin!(work);

    poll_fn(
        |context| match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(context))) {
            Ok(progress) => progress,
            Err(panic) => Poll::Ready(Err(laravel::Error::msg(format!("a panic: {}", message(&*panic))))),
        },
    )
    .await
}

fn message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("without a message")
}

#[cfg(test)]
mod tests {
    use super::catch;

    #[tokio::test]
    async fn a_panic_is_an_error() {
        let result = catch(async { Ok(7) }).await;
        assert_eq!(result.expect("it worked"), 7);

        let nothing = async || -> laravel::Result<()> { panic!("no {}", "luck") };
        let error = catch(nothing()).await.expect_err("it panicked");
        assert_eq!(error.to_string(), "a panic: no luck");
    }
}
