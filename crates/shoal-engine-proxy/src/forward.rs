use std::{convert::Infallible, path::PathBuf, sync::Arc};

use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited, combinators::BoxBody};
use hyper::{
    Request, Response, StatusCode, body::Incoming, header::CONTENT_TYPE, service::service_fn,
    upgrade::OnUpgrade,
};
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;

use crate::{Recorder, creates::Create};

type Body = BoxBody<Bytes, hyper::Error>;

/// Far above any create's JSON, which names a container's settings.
const CREATE_LIMIT: usize = 16 * 1024 * 1024;

pub(crate) struct Proxy<R> {
    pub(crate) upstream: PathBuf,
    pub(crate) recorder: R,
}

pub(crate) async fn serve_connection<R: Recorder>(proxy: Arc<Proxy<R>>, stream: UnixStream) {
    let service = service_fn(move |request| {
        let proxy = proxy.clone();
        async move { Ok::<_, Infallible>(proxy.answer(request).await) }
    });
    // The client may hang up at any time, which ends only its connection.
    let _ = hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await;
}

impl<R: Recorder> Proxy<R> {
    async fn answer(&self, request: Request<Incoming>) -> Response<Body> {
        (self.forward(request).await).unwrap_or_else(|error| refusal(&error))
    }

    async fn forward(&self, mut request: Request<Incoming>) -> Result<Response<Body>> {
        let Some(create) = Create::of(request.method(), request.uri().path()) else {
            let client = hyper::upgrade::on(&mut request);
            let response = self.send(request.map(BodyExt::boxed)).await?;
            return Ok(spliced(response, client));
        };
        self.forward_create(create, request).await
    }

    /// Forward `request`, which makes `create`, once the recorder has
    /// recorded what it names. What the runtime alone names is recorded
    /// from its answer, before the client reads it.
    async fn forward_create(
        &self,
        create: Create,
        request: Request<Incoming>,
    ) -> Result<Response<Body>> {
        let (parts, body) = request.into_parts();
        let body = (Limited::new(body, CREATE_LIMIT).collect().await)
            .map_err(|error| anyhow!("read the create's body: {error}"))?
            .to_bytes();
        let named = create.named(parts.uri.query(), &body)?;
        if !named.is_empty() {
            (self.recorder.record(named.clone()).await).context("record the create")?;
        }
        let response = self.send(Request::from_parts(parts, full(body))).await?;
        if !(create.names_itself(&named) && response.status().is_success()) {
            return Ok(response.map(BodyExt::boxed));
        }
        let (parts, body) = response.into_parts();
        let body = body.collect().await?.to_bytes();
        let answered = create.answered(&body)?;
        (self.recorder.record(answered).await).context("record what the runtime created")?;
        Ok(Response::from_parts(parts, full(body)))
    }

    async fn send(&self, request: Request<Body>) -> Result<Response<Incoming>> {
        let stream = (UnixStream::connect(&self.upstream).await)
            .with_context(|| format!("connect to the runtime at {}", self.upstream.display()))?;
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
        tokio::spawn(connection.with_upgrades());
        Ok(sender.send_request(request).await?)
    }
}

/// `response`, whose upgrade, as a hijacked attach or exec stream makes,
/// joins the client's upgrade once both complete.
fn spliced(mut response: Response<Incoming>, client: OnUpgrade) -> Response<Body> {
    if response.status() == StatusCode::SWITCHING_PROTOCOLS {
        let runtime = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            let (Ok(client), Ok(runtime)) = tokio::join!(client, runtime) else {
                return;
            };
            let (mut client, mut runtime) = (TokioIo::new(client), TokioIo::new(runtime));
            // Either side may hang up, which ends the stream.
            let _ = tokio::io::copy_bidirectional(&mut client, &mut runtime).await;
        });
    }
    response.map(BodyExt::boxed)
}

fn full(bytes: Bytes) -> Body {
    Full::new(bytes).map_err(|never| match never {}).boxed()
}

/// The API's error answer, whose `message` clients show.
fn refusal(error: &anyhow::Error) -> Response<Body> {
    let message = serde_json::json!({ "message": format!("Shoal's proxy: {error:#}") });
    let mut response = Response::new(full(Bytes::from(message.to_string())));
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    let json = hyper::header::HeaderValue::from_static("application/json");
    response.headers_mut().insert(CONTENT_TYPE, json);
    response
}
