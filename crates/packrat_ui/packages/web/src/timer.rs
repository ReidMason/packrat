use std::future::{poll_fn, Future};
use std::pin::pin;
use std::task::Poll;

pub async fn pause(millis: u32) {
    #[cfg(target_arch = "wasm32")]
    gloo_timers::future::TimeoutFuture::new(millis).await;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = millis;
        std::future::pending::<()>().await;
    }
}

/// `None` if the work takes longer than `millis`.
pub async fn within<T>(millis: u32, work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    let mut timeout = pin!(pause(millis));
    poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(done) => Poll::Ready(Some(done)),
        Poll::Pending => timeout.as_mut().poll(cx).map(|()| None),
    })
    .await
}
