//! The HTTP API of `docs/api.md` and the embedded UI.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Extension, FromRequest, Multipart, Request, State};
use axum::http::header::{
	CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN, RETRY_AFTER, WWW_AUTHENTICATE,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde_json::json;
use uuid::Uuid;

use crate::auth::User;
use crate::login::{self};
use crate::{App, Error, Result, Server};

pub(crate) const UPLOAD_LIMIT: usize = 200 * 1024 * 1024;

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../web/build"]
#[allow_missing = true]
pub(crate) struct Ui;

pub(crate) type ServerState = State<Arc<Server>>;

/// The library of the user a request runs as, the only one it reaches.
pub(crate) type Tenant = Extension<Arc<App>>;

impl IntoResponse for Error {
	fn into_response(self) -> Response {
		let status = match &self {
			Self::NotFound(_) => StatusCode::NOT_FOUND,
			Self::Invalid(_) => StatusCode::BAD_REQUEST,
			Self::Conflict(_) => StatusCode::CONFLICT,
			Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
			Self::Forbidden(_) => StatusCode::FORBIDDEN,
			Self::TooMany(_) => StatusCode::TOO_MANY_REQUESTS,
			Self::Unavailable(_) => StatusCode::BAD_GATEWAY,
			Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
		};
		if status.is_server_error() {
			tracing::error!(error = %self, "request failed");
		}
		let mut response = (status, Json(json!({ "error": self.to_string() }))).into_response();
		if let Self::TooMany(seconds) = self {
			response
				.headers_mut()
				.insert(RETRY_AFTER, HeaderValue::from(seconds.max(1)));
		}
		if status == StatusCode::UNAUTHORIZED {
			response.headers_mut().insert(
				WWW_AUTHENTICATE,
				HeaderValue::from_static("Bearer realm=\"violet\""),
			);
		}
		response
	}
}

pub fn router(server: Arc<Server>) -> Router {
	let api = Router::new()
		.merge(crate::documents::router::router())
		.merge(crate::activity::router::router())
		.merge(crate::status::router::router())
		.merge(crate::inbox::router::router())
		.merge(crate::mail::router::router())
		.merge(crate::connectors::router::router())
		.merge(crate::scan::router::router())
		.merge(crate::users::router::router())
		.route("/me", get(crate::account::router::who))
		.fallback(|| async { Error::NotFound("no such endpoint".into()) })
		.layer(middleware::from_fn_with_state(server.clone(), identify))
		.merge(crate::account::router::router(server.clone()))
		.layer(middleware::from_fn(same_origin));
	Router::new()
		.nest("/api", api)
		.route("/healthz", get(|| async { "ok" }))
		.route("/version", get(version))
		.route("/ui-config", get(ui_config))
		.route("/readyz", get(ready))
		.fallback(ui)
		.layer(tower_http::trace::TraceLayer::new_for_http())
		.with_state(server)
}

pub(crate) async fn version() -> Json<serde_json::Value> {
	Json(json!({ "version": env!("CARGO_PKG_VERSION") }))
}

pub(crate) async fn ui_config(State(server): ServerState) -> Json<serde_json::Value> {
	Json(json!({ "feedback_url": server.feedback_url() }))
}

pub(crate) fn id(raw: &str) -> Result<Uuid> {
	Uuid::parse_str(raw).map_err(|_| Error::Invalid("the id is not a UUID".into()))
}

pub(crate) fn has_type(headers: &HeaderMap, wanted: &str) -> bool {
	headers
		.get(CONTENT_TYPE)
		.and_then(|value| value.to_str().ok())
		.and_then(|value| value.split(';').next())
		.is_some_and(|essence| essence.trim().eq_ignore_ascii_case(wanted))
}

/// A JSON body, sent as `application/json`.
pub(crate) struct JsonBody<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for JsonBody<T> {
	type Rejection = Response;

	async fn from_request(request: Request, state: &S) -> std::result::Result<Self, Response> {
		if !has_type(request.headers(), "application/json") {
			return Err(refused(
				StatusCode::UNSUPPORTED_MEDIA_TYPE,
				"the body must be sent as Content-Type: application/json",
			));
		}
		let bytes = Bytes::from_request(request, state)
			.await
			.map_err(IntoResponse::into_response)?;
		serde_json::from_slice(&bytes)
			.map(Self)
			.map_err(|error| Error::Invalid(format!("body: {error}")).into_response())
	}
}

/// The time zone of the page, `utc_offset=+09:00` in the query; UTC without it.
#[derive(serde::Deserialize)]
pub(crate) struct Zone {
	utc_offset: Option<String>,
}

impl Zone {
	pub fn offset(&self) -> Result<time::UtcOffset> {
		self.utc_offset
			.as_deref()
			.map_or(Ok(time::UtcOffset::UTC), |raw| {
				crate::connectors::schedule::parse_offset(raw).map_err(Error::Invalid)
			})
	}
}

/// A `multipart/form-data` body.
pub(crate) struct Upload(pub Multipart);

impl<S: Send + Sync> FromRequest<S> for Upload {
	type Rejection = Response;

	async fn from_request(request: Request, state: &S) -> std::result::Result<Self, Response> {
		if !has_type(request.headers(), "multipart/form-data") {
			return Err(refused(
				StatusCode::UNSUPPORTED_MEDIA_TYPE,
				"files must be sent as Content-Type: multipart/form-data",
			));
		}
		Multipart::from_request(request, state)
			.await
			.map(Self)
			.map_err(|error| Error::Invalid(error.body_text()).into_response())
	}
}

pub(crate) fn refused(status: StatusCode, message: &str) -> Response {
	(status, Json(json!({ "error": message }))).into_response()
}

/// Refuses requests that change something when a browser says they come from another site.
/// Clients that send no `Origin`, like curl and the CLI, pass.
pub(crate) async fn same_origin(request: Request, next: Next) -> Response {
	let reads = matches!(
		*request.method(),
		Method::GET | Method::HEAD | Method::OPTIONS
	);
	let authority = request
		.uri()
		.authority()
		.map(|authority| authority.as_str());
	if !reads && let Some(reason) = cross_site(request.headers(), authority) {
		return refused(StatusCode::FORBIDDEN, reason);
	}
	next.run(request).await
}

/// What the request presented, to check that a change of the users file leaves its sender
/// signed in.
#[derive(Clone)]
pub(crate) struct Credentials {
	pub headers: HeaderMap,
}

/// Whether a request changes something.
pub(crate) fn writes(method: &Method) -> bool {
	!matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// A request signed in by its cookie that changes something must carry the session's CSRF
/// token and say it comes from violet's own pages.
pub(crate) fn csrf(headers: &HeaderMap, user: &User) -> Result<()> {
	let Some(session) = &user.session else {
		return Ok(());
	};
	let sent = headers
		.get("x-csrf-token")
		.map(HeaderValue::as_bytes)
		.unwrap_or_default();
	if !login::equal(sent, session.csrf.as_bytes()) {
		return Err(Error::Forbidden(
			"the CSRF token is missing or wrong".into(),
		));
	}
	from_a_page(headers)
}

/// Browsers send `Origin` (checked against the host by `same_origin`) or
/// `Sec-Fetch-Site: same-origin` with what violet's pages send.
pub(crate) fn from_a_page(headers: &HeaderMap) -> Result<()> {
	let same_site = headers
		.get("sec-fetch-site")
		.is_some_and(|site| site.as_bytes().eq_ignore_ascii_case(b"same-origin"));
	if headers.contains_key(ORIGIN) || same_site {
		Ok(())
	} else {
		Err(Error::Forbidden("the request has no Origin".into()))
	}
}

/// Finds the user of an API request and refuses what its scope does not allow.
pub(crate) async fn identify(
	State(server): ServerState,
	mut request: Request,
	next: Next,
) -> Response {
	let user = match server.auth.resolve(request.headers()) {
		Ok(user) => user,
		Err(error) => return error.into_response(),
	};
	if writes(request.method()) {
		if !user.can_write() {
			return Error::Forbidden("this token can only read".into()).into_response();
		}
		if let Err(error) = csrf(request.headers(), &user) {
			return error.into_response();
		}
	}
	let credentials = Credentials {
		headers: request.headers().clone(),
	};
	let tenant = match server.tenant_of(&user) {
		Ok(tenant) => tenant,
		Err(error) => return error.into_response(),
	};
	request.extensions_mut().insert(user);
	request.extensions_mut().insert(credentials);
	request.extensions_mut().insert(tenant);
	next.run(request).await
}

pub(crate) fn admin(user: &User) -> Result<()> {
	if user.is_admin() {
		Ok(())
	} else {
		Err(Error::Forbidden("only an admin can do this".into()))
	}
}

pub(crate) const MISMATCH: &str = "the Origin does not match the host";

/// `authority` is the host of the request URI, which HTTP/2 sends instead of `Host`.
pub(crate) fn cross_site(headers: &HeaderMap, authority: Option<&str>) -> Option<&'static str> {
	let fetch_site = headers.get("sec-fetch-site");
	if fetch_site.is_some_and(|site| site.as_bytes().eq_ignore_ascii_case(b"cross-site")) {
		return Some("cross-site requests cannot change the library");
	}
	let origin = headers.get(ORIGIN)?;
	let Some((scheme, origin_authority)) = origin.to_str().ok().and_then(|origin| {
		let (scheme, authority) = origin.trim().split_once("://")?;
		(!authority.is_empty() && !authority.contains('/')).then_some((scheme, authority))
	}) else {
		return Some(MISMATCH);
	};
	let normal = |authority: &str| {
		let lower = authority.trim().to_ascii_lowercase();
		let default = if scheme.eq_ignore_ascii_case("https") {
			":443"
		} else {
			":80"
		};
		lower
			.strip_suffix(default)
			.map(str::to_string)
			.unwrap_or(lower)
	};
	let wanted = normal(origin_authority);
	let headers = [headers.get(HOST), headers.get("x-forwarded-host")];
	let matches = headers
		.into_iter()
		.flatten()
		.filter_map(|host| host.to_str().ok()?.split(',').next())
		.chain(authority)
		.any(|host| normal(host) == wanted);
	(!matches).then_some(MISMATCH)
}

pub(crate) fn header_value(value: &str) -> HeaderValue {
	HeaderValue::from_str(value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

pub(crate) async fn ready(State(server): ServerState) -> Result<&'static str> {
	crate::server::blocking(&server, |server| {
		server.store().ping()?;
		for app in server.tenants() {
			app.index().ping()?;
		}
		Ok("ready")
	})
	.await
}

pub(crate) fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T> {
	value
		.trim()
		.parse()
		.map_err(|_| Error::Invalid(format!("{name} is not a number")))
}

pub(crate) async fn synced(server: &Arc<Server>) -> Result<()> {
	crate::server::blocking(server, |server| server.sync()).await
}

pub(crate) fn writer(user: &User) -> Result<()> {
	if user.can_write() {
		Ok(())
	} else {
		Err(Error::Forbidden("this token can only read".into()))
	}
}

pub(crate) async fn ui(method: Method, uri: Uri) -> Response {
	let path = uri.path().trim_start_matches('/');
	if path == "api" || path.starts_with("api/") {
		return Error::NotFound("no such endpoint".into()).into_response();
	}
	if method != Method::GET && method != Method::HEAD {
		return StatusCode::METHOD_NOT_ALLOWED.into_response();
	}
	let (name, asset) = match Ui::get(path) {
		Some(asset) if !path.is_empty() => (path, asset),
		_ => match Ui::get("index.html") {
			Some(index) => ("index.html", index),
			None => {
				return (StatusCode::NOT_FOUND, "the UI is not part of this build").into_response();
			}
		},
	};
	let caching = if name.contains("/immutable/") {
		"public, max-age=31536000, immutable"
	} else {
		"no-cache"
	};
	let content_type = mime_guess::from_path(name).first_or_octet_stream();
	(
		[
			(CONTENT_TYPE, header_value(content_type.as_ref())),
			(CACHE_CONTROL, HeaderValue::from_static(caching)),
		],
		Body::from(asset.data.into_owned()),
	)
		.into_response()
}
