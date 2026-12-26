//! Takes files from IMAP folders into `inbox/`: each rule's matching attachments, or the
//! whole mail as `.eml`, with where they came from for the pipeline to record. A mailbox is a
//! connector of the kind `imap`, which [`kind`] describes and runs.

pub mod config;
pub mod imap;
pub mod kind;
pub mod mime;
pub mod reach;
pub mod router;

use std::collections::HashSet;
use std::sync::Arc;

use serde::Serialize;
use violet_core::{MailHint, MailKey, MailRecord, MailSource, MailStatus, ProcessedMail};

pub use config::{MailAction, Options, Rule, Scope, Security};
use imap::{Criteria, Session};
pub use reach::Reach;

use crate::app::{blocking, insist};
use crate::inbox::delivery::Delivery;
use crate::{App, Error, Result};

pub const RETIRED_CONFIG_ENV: &str = "VIOLET_MAIL_CONFIG";
pub(super) const MAX_MAIL_BYTES: u64 = 100 * 1024 * 1024;
const PROCESSED_SHOWN: usize = 50;
const CHANGED: &str = "the mailbox was changed meanwhile";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
	/// New mails looked at.
	pub mails: u32,
	pub ingested: u32,
	/// Files written to the inbox.
	pub files: u32,
	pub skipped: u32,
	pub failed: u32,
	pub errors: Vec<String>,
}

/// One mailbox to sync: an `imap` connector with its options read.
#[derive(Clone)]
pub struct Mailbox {
	/// The name of the connector, which its handled mails are recorded under.
	pub name: String,
	pub host: String,
	pub port: u16,
	pub security: Security,
	pub username: String,
	pub password: String,
	/// The user its documents are filed for.
	pub owner: Option<String>,
	pub area: Option<String>,
	pub tags: Vec<String>,
	pub rules: Vec<Rule>,
	/// The mailboxes of the same owner, this one included: a mail one of them took is not
	/// taken again from another.
	pub siblings: Vec<String>,
	/// Where its host may be.
	pub reach: Reach,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MailStatus"))]
pub struct MailView {
	/// The newest handled mails of the mailboxes the user sees; `account` is the name of the
	/// mailbox, an `imap` connector.
	pub processed: Vec<ProcessedMail>,
}

/// Whether the mailbox is still what it was when the sync began; a sync stops taking mails
/// once it is not.
pub type Still<'a> = &'a (dyn Fn() -> bool + Send + Sync);

/// The mails one run skipped and those that failed in it.
#[derive(Default, Clone)]
struct Seen {
	skipped: Vec<MailKey>,
	failed: Vec<MailKey>,
	/// Failed before, and not due again yet.
	resting: HashSet<MailKey>,
	/// The day before the last run that succeeded, as days are those of the mail server.
	succeeded: Option<time::Date>,
}

/// Syncs one mailbox now: takes what its rules match and is not handled yet into the inbox.
pub async fn sync(app: &Arc<App>, mailbox: &Mailbox, still: Still<'_>) -> anyhow::Result<Report> {
	let mut report = Report::default();
	let open = {
		let name = mailbox.name.clone();
		blocking(app, move |app| Ok(app.state.mail_open(&name)?)).await?
	};
	let mut session = Session::connect(mailbox).await?;
	let mut seen = {
		let (name, now) = (mailbox.name.clone(), app.now());
		let (resting, last_success) = blocking(app, move |app| {
			let last_success = app.state.connectors().run(&name)?.last_success;
			Ok((app.state.mail_resting(&name, now)?, last_success))
		})
		.await?;
		Seen {
			resting,
			succeeded: last_success
				.and_then(|at| time::OffsetDateTime::from_unix_timestamp(at).ok())
				.and_then(|at| at.date().previous_day()),
			..Seen::default()
		}
	};
	let mut complete = true;
	for rule in &mailbox.rules {
		let synced = sync_rule(
			app,
			&mut session,
			mailbox,
			rule,
			still,
			&mut report,
			&mut seen,
		);
		if let Err(error) = synced.await {
			complete = false;
			report.errors.push(format!("{}: {error:#}", rule.folder));
		}
	}
	if complete && still() {
		seen.skipped.retain(|mail| !seen.failed.contains(mail));
		let name = mailbox.name.clone();
		insist(app, move |app| {
			app.state.mail_settle(&name, &open, &seen.skipped)
		})
		.await?;
	}
	session.logout().await;
	Ok(report)
}

/// What the rule searches for: mails of its last `max_age_days`, or since the last run that
/// succeeded when that is longer ago, so that an outage leaves no gap.
fn criteria(rule: &Rule, today: time::Date, succeeded: Option<time::Date>) -> Criteria {
	let oldest = today.checked_sub(time::Duration::days(i64::from(rule.max_age_days)));
	Criteria {
		since: oldest.map(|oldest| succeeded.map_or(oldest, |day| oldest.min(day))),
		from: rule.from.clone(),
		to: rule.to.clone(),
		subject: rule.subject.clone(),
		without_keyword: match &rule.action {
			MailAction::Keyword(keyword) => Some(keyword.clone()),
			_ => None,
		},
		unseen: rule.action == MailAction::Seen,
		unflagged: rule.action == MailAction::Flag,
		uids: Vec::new(),
	}
}

async fn record(app: &Arc<App>, record: MailRecord) -> anyhow::Result<i64> {
	Ok(insist(app, move |app| app.state.mail_record(&record, &[])).await?)
}

async fn sync_rule(
	app: &Arc<App>,
	session: &mut Session,
	mailbox: &Mailbox,
	rule: &Rule,
	still: Still<'_>,
	report: &mut Report,
	seen: &mut Seen,
) -> anyhow::Result<()> {
	let uidvalidity = session.select(&rule.folder).await?;
	let criteria = criteria(rule, app.now().date(), seen.succeeded);
	let mut uids = session.search(&criteria).await?;
	if let Some(since) = seen.succeeded
		&& (criteria.unseen || criteria.unflagged)
	{
		// The owner reading or starring a new mail sets the same mark as taking it does.
		let marked_or_not = Criteria {
			since: Some(since),
			unseen: false,
			unflagged: false,
			..criteria.clone()
		};
		for uid in session.search(&marked_or_not).await? {
			if !uids.contains(&uid) {
				uids.push(uid);
			}
		}
	}
	let failed = {
		let (name, folder) = (mailbox.name.clone(), rule.folder.clone());
		blocking(app, move |app| {
			Ok(app.state.mail_failed(&name, &folder, uidvalidity)?)
		})
		.await?
	};
	let older: Vec<u32> = failed
		.into_iter()
		.filter(|uid| {
			let mail = (rule.folder.clone(), uidvalidity, *uid);
			!uids.contains(uid) && !seen.resting.contains(&mail)
		})
		.collect();
	for uids_asked in older.chunks(imap::UIDS_PER_COMMAND) {
		let whatever_the_age = Criteria {
			since: None,
			uids: uids_asked.to_vec(),
			unseen: false,
			unflagged: false,
			..criteria.clone()
		};
		uids.extend(session.search(&whatever_the_age).await?);
	}
	uids.retain(|uid| {
		let mail = (rule.folder.clone(), uidvalidity, *uid);
		!seen.resting.contains(&mail)
	});
	if uids.is_empty() {
		return Ok(());
	}
	let takes = rule.takes();
	let handled = {
		let (name, folder, found) = (mailbox.name.clone(), rule.folder.clone(), uids.clone());
		let takes = takes.clone();
		blocking(app, move |app| {
			Ok(app
				.state
				.mail_handled(&name, &folder, uidvalidity, &takes, &found)?)
		})
		.await?
	};
	let fresh: Vec<u32> = uids
		.into_iter()
		.filter(|uid| !handled.contains(uid))
		.collect();
	if fresh.is_empty() {
		return Ok(());
	}
	for meta in session.fetch_meta(&fresh).await? {
		anyhow::ensure!(still(), CHANGED);
		report.mails += 1;
		let this = (rule.folder.clone(), uidvalidity, meta.uid);
		let mut row = MailRecord {
			account: mailbox.name.clone(),
			folder: rule.folder.clone(),
			uidvalidity,
			uid: meta.uid,
			message_id: None,
			sender: None,
			subject: None,
			received: meta.received.clone(),
			status: MailStatus::Skipped,
			files: 0,
			detail: None,
			error: None,
			takes: takes.clone(),
			at: app.now(),
		};
		if meta.size > MAX_MAIL_BYTES {
			row.detail = Some(format!("larger than {} MB", MAX_MAIL_BYTES / 1024 / 1024));
			report.skipped += 1;
			seen.skipped.push(this);
			record(app, row).await?;
			continue;
		}
		let raw = session.fetch(meta.uid).await?;
		let parsed = tokio::task::spawn_blocking({
			let rule = rule.clone();
			move || mime::pick(&raw, &rule)
		})
		.await?;
		row.message_id = parsed.message_id.clone();
		row.sender = parsed.from.clone();
		row.subject = parsed.subject.clone();
		if let Some(message_id) = parsed.message_id.clone() {
			let siblings = mailbox.siblings.clone();
			let taken = blocking(app, move |app| {
				Ok(app.state.mail_message_taken(&message_id, &siblings)?)
			})
			.await?;
			if taken {
				row.detail = Some("already taken from another folder".into());
				report.skipped += 1;
				seen.skipped.push(this);
				record(app, row).await?;
				continue;
			}
		}
		if parsed.files.is_empty() {
			row.detail = Some(if parsed.left_out.is_empty() {
				"no attachment".into()
			} else {
				parsed.left_out.join("; ")
			});
			report.skipped += 1;
			seen.skipped.push(this);
			record(app, row).await?;
			continue;
		}
		let hint = MailHint {
			mail: MailSource {
				account: mailbox.name.clone(),
				folder: rule.folder.clone(),
				uidvalidity,
				uid: meta.uid,
				message_id: parsed.message_id.clone(),
				from: parsed.from.clone(),
				subject: parsed.subject.clone(),
				date: parsed.date.clone(),
			},
			area: mailbox.area.clone(),
			tags: mailbox.tags.clone(),
		};
		let files = parsed.files;
		let count = files.len() as u32;
		let mut delivered = row.clone();
		delivered.status = MailStatus::Ingested;
		delivered.files = count;
		delivered.detail = (!parsed.left_out.is_empty()).then(|| parsed.left_out.join("; "));
		let owner = mailbox.owner.clone();
		let written = blocking(app, move |app| {
			deliver(app, &delivered, files, &hint, owner.as_deref())
		})
		.await;
		let id = match written {
			Ok(id) => id,
			Err(error) => {
				row.status = MailStatus::Failed;
				row.error = Some(error.to_string());
				report.failed += 1;
				seen.failed.push(this);
				report
					.errors
					.push(format!("{} UID {}: {error}", rule.folder, meta.uid));
				record(app, row).await?;
				continue;
			}
		};
		report.ingested += 1;
		report.files += count;
		app.wake_watcher.notify_one();
		if let Err(error) = mark(session, meta.uid, &rule.action).await {
			let error = format!("the mail could not be marked on the server: {error:#}");
			blocking(app, move |app| Ok(app.state.mail_set_error(id, &error)?)).await?;
			report
				.errors
				.push(format!("{} UID {}: not marked", rule.folder, meta.uid));
		}
	}
	Ok(())
}

async fn mark(session: &mut Session, uid: u32, action: &MailAction) -> anyhow::Result<()> {
	match action {
		MailAction::Keyword(keyword) => session.store(uid, keyword).await,
		MailAction::Seen => session.store(uid, "\\Seen").await,
		MailAction::Flag => session.store(uid, "\\Flagged").await,
		MailAction::Move(folder) => session.move_to(uid, folder).await,
	}
}

/// Puts the files into the inbox and records the mail with their provenance: all of them, or
/// none when one cannot be written. The watcher may take a file as soon as it has its name, so
/// where it came from and whose it is are recorded before that.
pub(crate) fn deliver(
	app: &App,
	row: &MailRecord,
	files: Vec<mime::Picked>,
	hint: &MailHint,
	owner: Option<&str>,
) -> Result<i64> {
	let mut delivery = Delivery::new(app);
	let mut hints = Vec::with_capacity(files.len());
	for file in &files {
		hints.push((delivery.write(&file.name, &file.bytes)?, hint.clone()));
	}
	let id = app.state.mail_deliver(row, &hints, owner)?;
	if let Err(error) = delivery.place() {
		for (sha256, _) in &hints {
			app.state.forget_file(sha256)?;
		}
		return Err(error.into());
	}
	Ok(id)
}

/// The newest handled mails of the library.
pub fn view(app: &App) -> Result<MailView> {
	let processed = app.state.mail_processed(None, PROCESSED_SHOWN)?;
	Ok(MailView { processed })
}

/// Runs the mailbox of a handled mail again, which takes the mail if a rule still matches it,
/// however old it is by now. A mail that was taken is forgotten, and found again only while the
/// rule still finds it: unmarked and young enough, or with the action `seen` or `flag` one that
/// came since the last run.
pub fn reprocess(app: &App, id: i64) -> Result<ProcessedMail> {
	let gone = || Error::NotFound(format!("processed mail {id}"));
	let mail = app.state.mail_retry(id)?.ok_or_else(gone)?;
	if let Some(connectors) = app.connectors() {
		connectors.wake(&mail.account);
	}
	Ok(mail)
}
