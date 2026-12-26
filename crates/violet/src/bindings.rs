//! The UI's API types, rendered from the structs behind the answers and the request bodies.

use ts_rs::{Config, TS};

use crate::{
	account, activity, app, auth, connectors, documents, inbox, mail, scan, status, users,
};

const FILE: &str = concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/../../web/src/lib/api-types.ts"
);

fn declaration<T: TS>(config: &Config) -> String {
	format!(
		"\n{}export {}\n",
		T::docs().unwrap_or_default(),
		T::decl(config)
	)
}

macro_rules! declarations {
	($config:expr, $($ty:ty),* $(,)?) => {
		[$(declaration::<$ty>($config)),*]
	};
}

fn render() -> String {
	// JSON numbers, which `JSON.parse` never reads as a bigint.
	let config = Config::new().with_large_int("number");
	let types = declarations!(
		&config,
		violet_core::TextSource,
		violet_core::DatePrecision,
		violet_core::Fact,
		violet_core::PageText,
		violet_core::MailSource,
		violet_core::ConnectorSource,
		violet_core::Source,
		violet_core::Sidecar,
		violet_core::Hit,
		violet_model::TermKind,
		violet_model::UnderstoodTerm,
		violet_model::Understood,
		documents::router::SearchAnswer,
		violet_core::Facet,
		violet_core::Facets,
		documents::DocumentView,
		documents::SplitResult,
		documents::router::SplitBody,
		documents::router::RotateBody,
		documents::router::PagesBody,
		documents::router::MergeBody,
		documents::router::NotDuplicateBody,
		violet_core::MailSummary,
		violet_core::ConnectorSummary,
		violet_core::SourceSummary,
		documents::DuplicateView,
		documents::router::DuplicatesAnswer,
		violet_core::Action,
		violet_core::Entry,
		activity::ActivityItem,
		violet_core::JobKind,
		violet_core::JobState,
		violet_core::Job,
		status::JobCounts,
		app::ModelStatus,
		status::Status,
		violet_core::MailStatus,
		violet_core::ProcessedMail,
		mail::MailView,
		connectors::Report,
		connectors::Auth,
		connectors::Choice,
		connectors::OptionSpec,
		connectors::KindView,
		connectors::ConnectorInput,
		connectors::Counts,
		connectors::ConnectorView,
		violet_core::ConnectorItemStatus,
		violet_core::ConnectorItem,
		connectors::ConnectorsView,
		connectors::LoginView,
		connectors::router::CodeBody,
		auth::Role,
		auth::Scope,
		auth::Via,
		auth::LoginMode,
		account::Me,
		account::AuthState,
		account::Credentials,
		account::Named,
		account::MaybeNamed,
		account::Finish,
		account::SetUp,
		account::SetUpFinish,
		account::AddFinish,
		account::PasswordChange,
		account::InviteToken,
		account::Invited,
		account::AppStart,
		account::AppCode,
		account::AppFinish,
		account::SessionView,
		users::PasskeyView,
		users::TokenView,
		users::UserView,
		users::router::UsersAnswer,
		users::router::NewUser,
		users::router::UserPatch,
		users::router::NewPassword,
		users::router::NewToken,
		scan::Scanner,
		scan::HostFailure,
		scan::Discovery,
		scan::router::ScannerHosts,
		scan::Mode,
		scan::Capabilities,
		scan::PageView,
		scan::SessionView,
		scan::ScanRequest,
		scan::Finished,
		inbox::filing::Ending,
		inbox::filing::Became,
	);
	let digits: Vec<String> = violet_model::currency_digits()
		.map(|(code, digits)| format!("{code}: {digits}"))
		.collect();
	format!(
		"// Generated from the Rust structs: UPDATE_BINDINGS=1 cargo test -p violet --lib bindings\n\
		 {}\n/**\n * Digits of the minor unit of a currency; 2 for any other.\n */\n\
		 export const CURRENCY_DIGITS: Record<string, number> = {{ {} }};\n",
		types.concat(),
		digits.join(", ")
	)
}

#[test]
fn bindings_match_the_structs() {
	let rendered = render();
	if std::env::var("UPDATE_BINDINGS").as_deref() == Ok("1") {
		std::fs::write(FILE, &rendered).unwrap();
	}
	let committed = std::fs::read_to_string(FILE).unwrap_or_default();
	assert!(
		committed == rendered,
		"web/src/lib/api-types.ts is stale: run UPDATE_BINDINGS=1 cargo test -p violet --lib bindings"
	);
}
