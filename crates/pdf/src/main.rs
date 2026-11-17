//! `ant-pdf`: the PDF service. Turns a page into a PDF with Typst, for the
//! app's "Export to PDF" (`backend::pdf`, which checks who may read the
//! page first). Its own binary and container, so Typst and its fonts stay
//! out of the app.
//!
//! - `POST /pdf`: a `models::pdf::PdfRequest` as JSON; answers the PDF.
//! - `GET /health`: for the container's healthcheck.
//!
//! Listens on `PDF_ADDR` (default `0.0.0.0:8090`), for the app only: put it
//! on the servers' private network, not behind the public proxy. It does
//! reach out, to fetch the pictures pages show (see `pictures`). Lays out
//! `PDF_JOBS` pages at a time (default 2); the rest wait their turn.

mod markup;
mod math;
mod pictures;
mod render;

use std::{env, sync::Arc};

use anyhow::Context;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use models::{
    page::Page,
    pdf::{MAX_EQUATIONS_PDF, MAX_UPLOADS_BYTES, PdfRequest},
};
use tokio::sync::Semaphore;

struct Service {
    pictures: pictures::Fetcher,
    /// One permit per page being laid out, held by the Typst job itself:
    /// if the app gives up and the handler is dropped, the render goes on
    /// and keeps its permit until it ends.
    jobs: Arc<Semaphore>,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "ant_pdf=debug,info".into()),
        )
        .init();

    let addr = env::var("PDF_ADDR").unwrap_or_else(|_| "0.0.0.0:8090".into());
    let jobs: usize = match env::var("PDF_JOBS") {
        Ok(jobs) => jobs.parse().ok().filter(|&jobs| jobs > 0).context("PDF_JOBS should be a positive number")?,
        Err(_) => 2,
    };
    let service = Arc::new(Service { pictures: pictures::Fetcher::new()?, jobs: Arc::new(Semaphore::new(jobs)) });

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(async move {
        tokio::task::spawn_blocking(render::warm_up).await?;
        let app = Router::new()
            .route("/pdf", post(pdf))
            .route("/health", get(|| async { "ok" }))
            // A page's body and title, as JSON, with room to spare; its
            // equations LaTeX set: their PDF in base64, and their LaTeX
            // again; and its uploaded pictures, in base64.
            .layer(DefaultBodyLimit::max(
                4 * (Page::MAX_BODY + Page::MAX_TITLE)
                    + 64 * 1024
                    + MAX_EQUATIONS_PDF / 3 * 4
                    + 2 * Page::MAX_BODY
                    + MAX_UPLOADS_BYTES / 3 * 4
                    + 64 * 1024,
            ))
            .with_state(service);
        let listener = tokio::net::TcpListener::bind(&addr).await?;
        tracing::info!(%addr, jobs, "PDF service listening");
        axum::serve(listener, app).await?;
        Ok(())
    })
}

async fn pdf(State(service): State<Arc<Service>>, Json(request): Json<PdfRequest>) -> Response {
    if request.body.len() > Page::MAX_BODY || request.title.len() > Page::MAX_TITLE {
        return (StatusCode::PAYLOAD_TOO_LARGE, "page too long").into_response();
    }
    let Ok(permit) = service.jobs.clone().acquire_owned().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let started = std::time::Instant::now();
    let mut pictures = service.pictures.fetch(markup::picture_urls(&request.body)).await;
    pictures.extend(pictures::uploaded(&request.uploads));
    let fetched = started.elapsed();
    let rendered = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        render::render(&request, pictures)
    })
    .await;
    match rendered {
        Ok(Ok(pdf)) => {
            tracing::info!(bytes = pdf.len(), ?fetched, took = ?started.elapsed(), "made a PDF");
            ([(header::CONTENT_TYPE, "application/pdf")], pdf).into_response()
        }
        Ok(Err(err)) => {
            tracing::error!(%err, "couldn't make a PDF");
            (StatusCode::INTERNAL_SERVER_ERROR, "couldn't make the PDF").into_response()
        }
        Err(err) => {
            tracing::error!(%err, "PDF job panicked");
            (StatusCode::INTERNAL_SERVER_ERROR, "couldn't make the PDF").into_response()
        }
    }
}
