use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::BoxBody};
use std::pin::Pin;
use std::task::{Context, Poll};

use hyper::{
    Method, Request, Response, StatusCode,
    body::{Body, Frame, Incoming, SizeHint},
    header::{ACCEPT, CACHE_CONTROL, CONTENT_TYPE},
    service::Service,
};

use crate::service::{DrainPermit, enter_http_request};

const KEEP_ALIVE_FRAME: &[u8] = b": keep-alive\n\n";

pub fn is_initial_sse_probe(request: &Request<Incoming>) -> bool {
    request.method() == Method::GET
        && accepts_event_stream(request)
        && !has_non_empty_session_id(request)
}

pub async fn handle_request<S, B>(
    service: S,
    request: Request<Incoming>,
) -> Result<Response<BoxBody<Bytes, B::Error>>, S::Error>
where
    S: Service<Request<Incoming>, Response = Response<B>> + Clone,
    B: Body<Data = Bytes> + Send + Sync + 'static,
    B::Error: Send + Sync + 'static,
{
    let is_get = request.method() == Method::GET;
    let Some(permit) = enter_http_request() else {
        return Ok(drain_rejected_response());
    };

    if is_initial_sse_probe(&request) {
        drop(permit);
        return Ok(initial_sse_probe_response());
    }

    let response = Service::call(&service, request).await?;
    let response = rewrite_unauthorized_status(response);
    let boxed = response.map(|body| body.boxed());
    if is_get {
        // Long-lived MCP notification SSE streams must not pin drain state.
        drop(permit);
        Ok(boxed)
    } else {
        Ok(boxed.map(|inner| {
            CountedBody {
                inner,
                _permit: permit,
            }
            .boxed()
        }))
    }
}

fn accepts_event_stream(request: &Request<Incoming>) -> bool {
    request
        .headers()
        .get(ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|accept| {
            accept
                .split(',')
                .map(str::trim)
                .any(|value| value.eq_ignore_ascii_case("text/event-stream"))
        })
}

fn has_non_empty_session_id(request: &Request<Incoming>) -> bool {
    request
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| !value.trim().is_empty())
}

fn initial_sse_probe_response<E>() -> Response<BoxBody<Bytes, E>>
where
    E: Send + Sync + 'static,
{
    let body = Full::new(Bytes::from_static(KEEP_ALIVE_FRAME))
        .map_err(|never| match never {})
        .boxed();

    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "text/event-stream")
        .header(CACHE_CONTROL, "no-cache")
        .body(body)
        .expect("compat SSE probe response should be valid")
}

fn rewrite_unauthorized_status<B>(response: Response<B>) -> Response<B> {
    if response.status() != StatusCode::UNAUTHORIZED {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    parts.status = StatusCode::BAD_REQUEST;
    Response::from_parts(parts, body)
}

struct CountedBody<B> {
    inner: B,
    _permit: DrainPermit,
}

impl<B> Body for CountedBody<B>
where
    B: Body<Data = Bytes> + Unpin,
{
    type Data = B::Data;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

fn drain_rejected_response<E>() -> Response<BoxBody<Bytes, E>>
where
    E: Send + Sync + 'static,
{
    let body = Full::new(Bytes::from_static(
        b"{\"error\":\"draining\",\"message\":\"server is draining for restart; new requests are temporarily rejected\"}\n",
    ))
    .map_err(|never| -> E { match never {} })
    .boxed();
    Response::builder()
        .status(StatusCode::SERVICE_UNAVAILABLE)
        .header(CONTENT_TYPE, "application/json")
        .header(CACHE_CONTROL, "no-store")
        .body(body)
        .expect("drain rejection response must be valid")
}
