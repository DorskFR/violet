use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;
use violet_core::Filing;
use violet_pdf::{Pixels, Raster};

use crate::common::{Harness, text_pdf};

const BOUNDARY: &str = "XBOUNDARYX";

struct Phone {
	harness: Harness,
	router: axum::Router,
}

fn photo(shade: u8, width: u32, height: u32) -> Vec<u8> {
	let pixels = [shade, 200, 90].repeat((width * height) as usize);
	let raster = Raster {
		width,
		height,
		pixels: Pixels::Rgb(pixels),
	};
	violet_pdf::thumbnail(&raster, width.max(height)).unwrap()
}

fn multipart(files: &[(&str, &[u8])]) -> Vec<u8> {
	let mut body = Vec::new();
	for (name, bytes) in files {
		body.extend_from_slice(
			format!(
				"--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n"
			)
			.as_bytes(),
		);
		body.extend_from_slice(bytes);
		body.extend_from_slice(b"\r\n");
	}
	body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
	body
}

impl Phone {
	fn new() -> Self {
		let harness = Harness::new(violet::Models::default());
		let router = violet::http::router(harness.server.clone());
		Self { harness, router }
	}

	async fn send(&self, method: &str, number: Uuid, body: Body) -> (StatusCode, Value) {
		self.send_to(method, &number.to_string(), body).await
	}

	async fn send_to(&self, method: &str, path: &str, body: Body) -> (StatusCode, Value) {
		let request = Request::builder()
			.method(method)
			.uri(format!("/api/filings/{path}"))
			.header(
				header::CONTENT_TYPE,
				format!("multipart/form-data; boundary={BOUNDARY}"),
			)
			.body(body)
			.unwrap();
		let answer = self.router.clone().oneshot(request).await.unwrap();
		let status = answer.status();
		let bytes = answer.into_body().collect().await.unwrap().to_bytes();
		(status, serde_json::from_slice(&bytes).unwrap())
	}

	async fn file(&self, number: Uuid, files: &[(&str, &[u8])]) -> (StatusCode, Value) {
		self.send("POST", number, Body::from(multipart(files)))
			.await
	}

	async fn state(&self, number: Uuid) -> Value {
		let (status, answer) = self.send("GET", number, Body::empty()).await;
		assert_eq!(status, StatusCode::OK);
		answer["state"].clone()
	}

	fn waiting(&self) -> Vec<Vec<u8>> {
		self.harness
			.inbox()
			.iter()
			.map(|name| std::fs::read(self.harness.app.library.inbox().join(name)).unwrap())
			.collect()
	}
}

#[tokio::test]
async fn photos_become_the_pages_of_one_pdf_and_other_files_stay_as_they_are() {
	let phone = Phone::new();
	let pdf = text_pdf(&["a bill from another app"]);
	let (first, second) = (photo(10, 300, 600), photo(200, 600, 300));
	let (status, answer) = phone
		.file(
			Uuid::new_v4(),
			&[("a.jpg", &first), ("bill.pdf", &pdf), ("b.jpg", &second)],
		)
		.await;
	assert_eq!(status, StatusCode::OK, "{answer}");
	assert_eq!(
		answer,
		json!({"state": "filed", "documents": 2, "pages": 3})
	);
	let waiting = phone.waiting();
	assert_eq!(waiting.len(), 2);
	assert!(waiting.contains(&pdf));
	let joined = waiting.iter().find(|bytes| **bytes != pdf).unwrap();
	assert_eq!(violet_pdf::page_count(joined).unwrap(), 2);
}

#[tokio::test]
async fn a_filing_sent_twice_is_filed_once() {
	let phone = Phone::new();
	let number = Uuid::new_v4();
	let page = photo(10, 300, 600);
	let body = multipart(&[("a.jpg", &page)]);
	let (one, two) = tokio::join!(
		phone.send("POST", number, Body::from(body.clone())),
		phone.send("POST", number, Body::from(body)),
	);
	assert_eq!((one.0, two.0), (StatusCode::OK, StatusCode::OK));
	assert_eq!(phone.file(number, &[("a.jpg", &page)]).await, one);
	assert_eq!(phone.waiting().len(), 1);
}

#[tokio::test]
async fn a_number_with_other_content_is_refused() {
	let phone = Phone::new();
	let number = Uuid::new_v4();
	let (page, other) = (photo(10, 300, 600), photo(99, 300, 600));
	phone.file(number, &[("a.jpg", &page)]).await;
	let (status, _) = phone
		.file(number, &[("a.jpg", &page), ("b.jpg", &other)])
		.await;
	assert_eq!(status, StatusCode::CONFLICT);
	assert_eq!(phone.waiting().len(), 1);
	assert_eq!(phone.state(number).await, "filed");
}

#[tokio::test]
async fn a_connection_that_breaks_while_sending_files_nothing() {
	let phone = Phone::new();
	let number = Uuid::new_v4();
	let page = photo(10, 300, 600);
	let whole = multipart(&[("a.jpg", &page), ("b.jpg", &page)]);
	let half = Body::from(whole[..whole.len() * 2 / 3].to_vec());
	let (status, _) = phone.send("POST", number, half).await;
	assert!(status.is_client_error());
	assert_eq!(phone.state(number).await, "unknown");
	assert!(phone.waiting().is_empty());

	let (status, _) = phone.send("POST", number, Body::from(whole)).await;
	assert_eq!(status, StatusCode::OK);
	assert_eq!(phone.waiting().len(), 1);
}

#[tokio::test]
async fn a_filing_thrown_away_is_not_filed_when_it_arrives_late() {
	let phone = Phone::new();
	let number = Uuid::new_v4();
	let (_, answer) = phone.send("DELETE", number, Body::empty()).await;
	assert_eq!(answer["state"], "cancelled");
	let (status, _) = phone.file(number, &[("a.jpg", &photo(10, 300, 600))]).await;
	assert_eq!(status, StatusCode::CONFLICT);
	assert!(phone.waiting().is_empty());

	let filed = Uuid::new_v4();
	phone.file(filed, &[("a.jpg", &photo(10, 300, 600))]).await;
	let (_, answer) = phone.send("DELETE", filed, Body::empty()).await;
	assert_eq!(answer["state"], "filed");
	assert_eq!(phone.waiting().len(), 1);
}

#[tokio::test]
async fn a_filing_violet_stopped_in_is_unsure_until_it_is_sent_again() {
	let phone = Phone::new();
	let number = Uuid::new_v4();
	let page = photo(10, 300, 600);
	phone.file(number, &[("a.jpg", &page)]).await;
	let Some(Filing::Filed { digest, .. }) =
		phone.harness.app.state.filing(&number.to_string()).unwrap()
	else {
		panic!("not filed");
	};
	let first = phone.waiting();

	let stopped = Uuid::new_v4();
	phone
		.harness
		.app
		.state
		.filing_begin(&stopped.to_string(), &digest, 1)
		.unwrap();
	assert_eq!(phone.state(stopped).await, "unsure");
	let (_, answer) = phone.send("DELETE", stopped, Body::empty()).await;
	assert_eq!(answer["state"], "unsure");
	let (status, answer) = phone.file(stopped, &[("a.jpg", &page)]).await;
	assert_eq!(
		(status, &answer["state"]),
		(StatusCode::OK, &json!("filed"))
	);
	let both = phone.waiting();
	assert_eq!(
		both,
		[first[0].clone(), first[0].clone()],
		"the same bytes, one document"
	);
}

#[tokio::test]
async fn what_cannot_be_read_is_refused_and_the_number_stays_free() {
	let phone = Phone::new();
	let number = Uuid::new_v4();
	let page = photo(10, 300, 600);
	let (status, _) = phone
		.file(number, &[("a.jpg", &page), ("b.jpg", b"")])
		.await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	let (status, _) = phone
		.file(number, &[("a.jpg", b"\xFF\xD8\xFFnot a photo")])
		.await;
	assert_eq!(status, StatusCode::BAD_REQUEST);
	assert_eq!(phone.state(number).await, "unknown");
	assert!(phone.waiting().is_empty());
	assert_eq!(
		phone.file(number, &[("a.jpg", &page)]).await.0,
		StatusCode::OK
	);
}

#[tokio::test]
async fn a_photo_is_named_and_dated_by_the_day_of_who_files_it() {
	let phone = Phone::new();
	let clock = &phone.harness.clock;
	clock.set(time::macros::datetime!(2026-12-26 16:55:02 UTC));
	let page = photo(10, 300, 600);
	for (zone, name) in [
		("?utc_offset=%2B09:00", "Photo 2026-12-27 015502.pdf"),
		("?utc_offset=-10:00", "Photo 2026-12-26 065502.pdf"),
		("", "Photo 2026-12-26 165502.pdf"),
	] {
		let number = Uuid::new_v4();
		let path = format!("{number}{zone}");
		let (status, answer) = phone
			.send_to("POST", &path, Body::from(multipart(&[("a.jpg", &page)])))
			.await;
		assert_eq!(status, StatusCode::OK, "{answer}");
		assert_eq!(phone.harness.inbox(), [name]);
		std::fs::remove_file(phone.harness.app.library.inbox().join(name)).unwrap();
	}
	let bad = format!("{}?utc_offset=Tokyo", Uuid::new_v4());
	let (status, _) = phone
		.send_to("POST", &bad, Body::from(multipart(&[("a.jpg", &page)])))
		.await;
	assert_eq!(status, StatusCode::BAD_REQUEST);

	let path = format!("{}?utc_offset=%2B09:00", Uuid::new_v4());
	phone
		.send_to("POST", &path, Body::from(multipart(&[("a.jpg", &page)])))
		.await;
	let name = std::path::PathBuf::from("Photo 2026-12-27 015502.pdf");
	violet::pipeline::ingest(&phone.harness.app, &name)
		.await
		.unwrap();
	assert_eq!(
		phone.harness.documents()[0].1.date.as_deref(),
		Some("2026-12-27")
	);
}
