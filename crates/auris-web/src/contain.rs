//! A panic while answering a client is an error of this answer only: the
//! server and the music go on (#1129). See `auris_core::contain`.

use std::pin::Pin;
use std::task::{Context, Poll};

use auris_core::{contain, contain_async};
use axum::{
    body::{Body, BodyDataStream, Bytes, HttpBody},
    extract::Request,
    middleware::Next,
    response::{IntoResponse, Response},
};
use futures_util::{Stream, StreamExt};

use crate::{ApiError, ApiResult};

/// Layer around every route: a panic answers 500, without its details.
pub(crate) async fn request(req: Request, next: Next) -> Response {
    match contain_async(next.run(req)).await {
        // sent after this function returns, by code that can panic too; a body
        // whose size is known is already in memory
        Ok(answer) if answer.body().size_hint().exact().is_none() => {
            answer.map(|body| Body::from_stream(Streamed(body.into_data_stream())))
        }
        Ok(answer) => answer,
        Err(e) => ApiError(e).into_response(),
    }
}

/// A body sent piece by piece: a panic cuts the transfer, as a read error does.
struct Streamed(BodyDataStream);

impl Stream for Streamed {
    type Item = Result<Bytes, axum::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        contain(|| self.0.poll_next_unpin(cx))
            .unwrap_or_else(|e| Poll::Ready(Some(Err(axum::Error::new(e)))))
    }
}

/// `util::offload_io` for work that can panic: the blocking threads do not
/// know that the request is contained.
pub(crate) async fn offload_io<T, F>(f: F) -> ApiResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> auris_core::Result<T> + Send + 'static,
{
    crate::util::offload_io(move || contain(f)?).await
}

/// Runs its function when dropped, so after an error or a panic too: for a
/// state that must not stay as it is during the work.
pub(crate) struct OnDrop<F: Fn()>(pub(crate) F);

impl<F: Fn()> Drop for OnDrop<F> {
    fn drop(&mut self) {
        (self.0)()
    }
}

#[cfg(test)]
mod tests {
    use auris_core::AurisError;
    use axum::{Router, http::Uri, middleware::from_fn};
    use futures_util::stream;

    use super::*;

    async fn serve(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        base
    }

    #[tokio::test]
    async fn a_panic_in_a_streamed_body_cuts_only_this_transfer() {
        async fn answer(uri: Uri) -> Body {
            let cut = uri.path() == "/cut";
            Body::from_stream(stream::iter(["a", "b"]).map(move |piece| {
                assert!(!cut || piece == "a", "simulated bug in a stream");
                Ok::<_, std::io::Error>(piece)
            }))
        }
        let app = Router::new().fallback(answer).layer(from_fn(request));
        let base = serve(app).await;
        // the same connection is not needed: only the server has to be there
        assert!(match reqwest::get(format!("{base}/cut")).await {
            Ok(answer) => answer.bytes().await.is_err(),
            Err(_) => true,
        });
        let answer = reqwest::get(format!("{base}/whole")).await.unwrap();
        assert_eq!(answer.text().await.unwrap(), "ab");
    }

    #[tokio::test]
    async fn an_answer_in_memory_keeps_its_length() {
        let app = Router::new()
            .fallback(|| async { "hello" })
            .layer(from_fn(request));
        let answer = reqwest::get(serve(app).await).await.unwrap();
        assert_eq!(answer.content_length(), Some(5));
    }

    #[tokio::test]
    async fn blocking_work_that_panics_is_an_internal_error() {
        let r: ApiResult<()> = offload_io(|| panic!("simulated bug")).await;
        assert!(matches!(r, Err(ApiError(AurisError::Internal))));
        assert_eq!(offload_io(|| Ok(1)).await.ok(), Some(1));
    }

    #[test]
    fn a_state_is_given_back_after_a_panic() {
        let busy = std::cell::Cell::new(true);
        let r = contain(|| {
            let _free = OnDrop(|| busy.set(false));
            panic!("simulated bug");
        });
        assert!(r.is_err() && !busy.get());
    }
}
