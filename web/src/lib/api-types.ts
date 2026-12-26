// Generated from the Rust structs: UPDATE_BINDINGS=1 cargo test -p violet --lib bindings

export type TextSource = "layer" | "ocr" | "extracted" | "none";

/**
 * How much of `date` is printed on the document.
 */
export type DatePrecision = "day" | "month";

export type Fact = { 
/**
 * e.g. "total", "tax", "net_pay", "due_date", "account".
 */
key: string, 
/**
 * The value as printed.
 */
value: string, 
/**
 * Amount in minor units of `currency` (JPY has none: 1200 JPY = 1200).
 */
amount_minor: number | null, 
/**
 * ISO 4217, e.g. "JPY".
 */
currency: string | null, };

export type PageText = { 
/**
 * 1-based.
 */
number: number, text: string, source: TextSource, };

/**
 * The mail a file was taken from.
 */
export type MailSource = { account: string, folder: string, uidvalidity: number, uid: number, message_id: string | null, from: string | null, subject: string | null, 
/**
 * RFC 3339, from the `Date` header.
 */
date: string | null, };

/**
 * The remote document a connector fetched a file as.
 */
export type ConnectorSource = { name: string, kind: string, remote_id: string, title?: string, 
/**
 * As the site gives it, `YYYY-MM-DD` when it can.
 */
date?: string, };

export type Source = { sha256: string, original_name: string, 
/**
 * 1-based pages of the source used, in order. Empty means all.
 */
pages: Array<number>, 
/**
 * Set when the file came from a mail.
 */
mail?: MailSource, 
/**
 * Set when a connector fetched the file.
 */
connector?: ConnectorSource, };

/**
 * Metadata stored next to each document as `<stem>.json`. Unknown fields are kept so a newer
 * sidecar survives an older binary.
 */
export type Sidecar = { version: number, id: string, title: string, 
/**
 * Top-level folder, e.g. "Health", "Tax", "Housing".
 */
area: string, 
/**
 * Kind of document, e.g. "receipt", "payslip", "contract".
 */
doc_type: string, issuer: string | null, 
/**
 * `YYYY-MM-DD`, the date printed on the document. A period (a payslip's month) is its
 * first day, with `date_precision` saying so.
 */
date: string | null, date_precision?: DatePrecision, language: string | null, summary: string | null, tags: Array<string>, facts: Array<Fact>, pages: Array<PageText>, 
/**
 * Files this document came from (one for a plain ingest, several after a merge).
 */
sources: Array<Source>, 
/**
 * SHA-256 of the document file as written.
 */
sha256: string, 
/**
 * 0..1 from the analysis; 1.0 when set by hand.
 */
confidence: number, created_at: string, updated_at: string, 
/**
 * Documents a user said this one is not a copy of.
 */
not_duplicates?: Array<string>, };

export type Hit = { id: string, 
/**
 * Relative to `library/`.
 */
path: string, title: string, area: string, doc_type: string, issuer: string | null, date: string | null, tags: Array<string>, 
/**
 * The `total` fact if present, else the largest amount.
 */
amount_minor: number | null, currency: string | null, pages: number, 
/**
 * Matching text with the terms wrapped in `<mark>`; HTML-escaped otherwise. The UI
 * renders it through `parseSnippet`, never as raw HTML.
 */
snippet: string | null, };

export type TermKind = "date" | "amount" | "latest";

export type UnderstoodTerm = { text: string, kind: TermKind, };

/**
 * The filters read from `q`, as applied to the search.
 */
export type Understood = { from?: string, to?: string, 
/**
 * 1 to 12, in any year.
 */
month?: number, min?: number, max?: number, currency?: string, 
/**
 * Newest first.
 */
latest?: boolean, 
/**
 * The parts of `q` read as these filters, as typed, in order.
 */
terms: Array<UnderstoodTerm>, };

export type SearchResult = { understood: Understood, total: number, hits: Array<Hit>, 
/**
 * No document has every term; these have some.
 */
partial: boolean, };

export type Facet = { value: string, count: number, };

export type Facets = { areas: Array<Facet>, doc_types: Array<Facet>, issuers: Array<Facet>, tags: Array<Facet>, years: Array<Facet>, 
/**
 * Currencies of the facts, counted by document.
 */
currencies: Array<Facet>, };

export type Document = { 
/**
 * Relative to `library/`.
 */
path: string, size: number, sidecar: Sidecar, 
/**
 * The near-duplicates of the document.
 */
duplicates: Array<string>, };

export type SplitResult = { documents: Array<string>, };

export type SplitBody = { groups: Array<Array<number>>, };

export type RotateBody = { pages: Array<number>, degrees: number, };

export type PagesBody = { pages: Array<number>, };

export type MergeBody = { ids: Array<string>, };

export type NotDuplicateBody = { of: string, };

export type MailSummary = { account: string, subject: string | null, date: string | null, };

export type ConnectorSummary = { name: string, kind: string, title: string | null, date: string | null, };

export type SourceSummary = { original_name: string, mail?: MailSummary, connector?: ConnectorSummary, };

/**
 * One side of a pair of possible duplicates.
 */
export type DuplicateCopy = { 
/**
 * Bytes of the file; none when it cannot be read.
 */
size: number | null, created_at: string, sha256: string, sources: Array<SourceSummary>, id: string, 
/**
 * Relative to `library/`.
 */
path: string, title: string, area: string, doc_type: string, issuer: string | null, date: string | null, tags: Array<string>, 
/**
 * The `total` fact if present, else the largest amount.
 */
amount_minor: number | null, currency: string | null, pages: number, 
/**
 * Matching text with the terms wrapped in `<mark>`; HTML-escaped otherwise. The UI
 * renders it through `parseSnippet`, never as raw HTML.
 */
snippet: string | null, };

export type Duplicates = { pairs: Array<[DuplicateCopy, DuplicateCopy]>, };

/**
 * Every change to the library, with what is needed to reverse it. Paths are relative to
 * `library/`; `original` is a name in `.originals/`.
 */
export type Action = { "kind": "ingest", original: string, original_name: string, documents: Array<[string, string]>, } | { "kind": "duplicate", original: string, original_name: string, of: string, } | { "kind": "split", original: string, from: [string, string], into: Array<[string, string]>, } | { "kind": "merge", originals: Array<[string, string, string]>, into: [string, string], } | { "kind": "edit_pages", original: string, document: [string, string], detail: string, } | { "kind": "update", document: string, from: string, to: string, before: Sidecar, } | { "kind": "delete", original: string, document: [string, string], sidecar: Sidecar, } | { "kind": "replace", original: string, document: string, from: string, to: string, before: Sidecar, } | { "kind": "settings", file: string, original: string | null, sha256: string | null, } | { "kind": "not_duplicate", documents: Array<[string, string]>, before: Array<Sidecar>, } | { "kind": "undo", entry: string, };

export type Entry = { id: string, at: string, 
/**
 * "agent", "user" (the default user) or "user:<name>".
 */
actor: string, 
/**
 * The user an agent entry worked for.
 */
on_behalf_of?: string, action: Action, 
/**
 * One line for the activity feed.
 */
summary: string, };

export type ActivityItem = { entry: Entry, undone: boolean, undoable: boolean, };

export type JobKind = "ingest";

export type JobState = "pending" | "running" | "done" | "failed";

export type Job = { id: number, kind: JobKind, key: string, payload: { path?: string, [key: string]: unknown }, state: JobState, attempts: number, error: string | null, updated_at: string, };

export type JobCounts = { pending: number, running: number, done: number, failed: number, };

export type ModelStatus = { vision: boolean, text: boolean, };

export type Status = { version: string, 
/**
 * Files waiting in `inbox/`.
 */
inbox: number, jobs: JobCounts, failed: Array<Job>, model: ModelStatus, 
/**
 * Why changes are refused: the journal cannot be read, or a change that did not finish
 * could not be rolled back.
 */
journal: string | null, };

export type ProcessedMailStatus = "ingested" | "skipped" | "failed";

export type ProcessedMail = { id: number, account: string, folder: string, uidvalidity: number, uid: number, message_id: string | null, sender: string | null, subject: string | null, received: string | null, status: ProcessedMailStatus, files: number, detail: string | null, error: string | null, processed_at: string, 
/**
 * From when on a failed mail is tried again.
 */
retry_at: string | null, };

export type MailStatus = { 
/**
 * The newest handled mails of the mailboxes the user sees; `account` is the name of the
 * mailbox, an `imap` connector.
 */
processed: Array<ProcessedMail>, };

export type ConnectorReport = { 
/**
 * Documents the site listed.
 */
listed: number, 
/**
 * Files written to the inbox.
 */
ingested: number, skipped: number, failed: number, errors: Array<string>, };

/**
 * `needs_code`: a login started from the settings waits for the code the site sent.
 * `needs_login`: nothing is saved to sign in with, or a run met a code prompt; runs wait for a
 * login.
 */
export type ConnectorAuth = "ready" | "needs_code" | "needs_login";

export type ConnectorChoice = { value: string, label: string, };

/**
 * An option of a kind: how the form asks for it and how it is sent. `text`: a string, left out
 * when empty unless `required`. `number`: a whole number, or left out. `boolean`: true or false.
 * `choice`: the value of one of `choices`. `choices`: an array of the values of any of them,
 * `default` when left out. `date`: `YYYY-MM-DD`, or left out. `text_list`: an array of strings.
 * `group`: an array of at least `min` objects with a key per field; `item` is what one of them
 * is called.
 */
export type ConnectorOption = { name: string, label: string, help: string | null, } & ({ "type": "text", default: string | null, required: boolean, placeholder: string | null, } | { "type": "number", default: number | null, min: number | null, max: number | null, } | { "type": "boolean", default: boolean, } | { "type": "choice", choices: Array<ConnectorChoice>, default: string, } | { "type": "choices", choices: Array<ConnectorChoice>, default: Array<string>, } | { "type": "date" } | { "type": "text_list" } | { "type": "group", item: string, fields: Array<ConnectorOption>, min: number, });

/**
 * A kind as the settings show it.
 */
export type ConnectorKind = { kind: string, label: string, 
/**
 * Whether a connector of this kind is connected from the settings before it runs, with a
 * code when the site asks for one; false when it signs in by itself at each run.
 */
signs_in: boolean, 
/**
 * The schedule the form starts from.
 */
schedule: string, options: Array<ConnectorOption>, };

/**
 * What the settings send to add a connector or to replace what one is. `name` and `kind` are
 * set once, when it is added.
 */
export type ConnectorInput = { name?: string, kind?: string, username: string, 
/**
 * Kept as it is when an edit sends none or an empty one.
 */
password: string | null, schedule: string, utc_offset: string | null, area: string | null, tags: Array<string>, options: Record<string, unknown>, };

export type ConnectorCounts = { ingested: number, skipped: number, failed: number, };

export type Connector = { name: string, kind: string, username: string, password_set: boolean, schedule: string, 
/**
 * The offset the clock times of the schedule are in, as `+09:00`.
 */
utc_offset: string, area: string | null, tags: Array<string>, options: Record<string, unknown>, 
/**
 * None while runs wait for a login.
 */
next_run: string | null, running: boolean, last_run: string | null, last_success: string | null, last_error: string | null, last_report: ConnectorReport | null, auth: ConnectorAuth, 
/**
 * What the site said about the code it waits for.
 */
prompt: string | null, counts: ConnectorCounts, };

export type ConnectorItemStatus = "ingested" | "skipped" | "failed";

export type ConnectorItem = { id: number, connector: string, remote_id: string, sha256: string | null, title: string | null, date: string | null, status: ConnectorItemStatus, detail: string | null, error: string | null, fetched_at: string, };

export type ConnectorsStatus = { connectors: Array<Connector>, 
/**
 * The newest handled remote documents.
 */
items: Array<ConnectorItem>, };

export type ConnectorLogin = { name: string, auth: ConnectorAuth, prompt: string | null, };

export type CodeBody = { code: string, };

export type Role = "member" | "admin";

/**
 * What a request may do: read, change documents, or administer users and settings.
 */
export type Scope = "read" | "write" | "admin";

/**
 * How a request's user was found.
 */
export type Via = "implicit" | "session" | "token" | "local";

/**
 * How far sign-in is turned on; see docs/design/multi-user.md.
 */
export type LoginMode = "off" | "optional" | "required";

export type Me = { 
/**
 * The CSRF token of the session the request was signed in with; none without a session.
 */
csrf: string | null, name: string | null, role: Role, scope: Scope, via: Via, 
/**
 * The areas of the documents of this user's library.
 */
areas: Array<string>, 
/**
 * Whether the library has a users file; without one every request runs as the implicit
 * admin, whose `name` is none.
 */
users: boolean, password: boolean, passkeys: Array<string>, };

export type AuthState = { mode: LoginMode, 
/**
 * Whether no account has a credential yet, so the first admin can be created.
 */
setup: boolean, user: Me | null, };

export type Credentials = { name: string, password: string, };

export type Named = { name: string, };

export type MaybeNamed = { name?: string, };

export type Finish = { ceremony: string, credential: unknown, };

export type SetUp = { name: string, token: string, };

export type SetUpFinish = { ceremony: string, credential: unknown, token: string, };

export type AddFinish = { ceremony: string, credential: unknown, };

export type PasswordChange = { current?: string, password: string, };

export type InviteToken = { token: string, };

/**
 * Who an invite link is for.
 */
export type Invited = { name: string, role: Role, };

/**
 * The app's half of its sign-in through the browser: the SHA-256 of a secret, in base64url.
 */
export type AppStart = { challenge: string, };

export type AppCode = { code: string, };

export type AppFinish = { code: string, secret: string, };

export type Session = { id: string, label: string, created: string, last_seen: string, 
/**
 * When it ends if it stays idle.
 */
expires: string, credential: "password" | "passkey", current: boolean, };

export type Passkey = { name: string, created: string, };

export type TokenInfo = { name: string, scope: Scope, expires: string | null, };

export type User = { name: string, role: Role, 
/**
 * Whether the user has a password.
 */
password: boolean, passkeys: Array<string>, tokens: Array<TokenInfo>, 
/**
 * When the open invite link of the user stops working.
 */
invited_until: string | null, };

export type Users = { 
/**
 * Whether the library has a users file; without one everyone is the implicit admin.
 */
configured: boolean, users: Array<User>, 
/**
 * Names, in lower case, without an account whose library is still there.
 */
left_libraries: Array<string>, };

export type NewUser = { name: string, role: Role, password?: string, 
/**
 * Gives the account the library a removed user of that name left.
 */
keep_library?: boolean, };

export type UserPatch = { role: Role, };

export type NewPassword = { password: string, };

export type NewToken = { name: string, scope: Scope, expires?: string, };

export type Scanner = { host: string, device: string, vendor: string, model: string, type: string, };

export type ScannerFailure = { host: string, error: string, };

export type Discovery = { scanners: Array<Scanner>, failed: Array<ScannerFailure>, };

export type ScannerHosts = { hosts: Array<string>, };

export type ScanMode = "color" | "gray" | "lineart";

export type ScanCapabilities = { resolutions: Array<number>, 
/**
 * None when the device lists no resolution.
 */
resolution: number | null, modes: Array<ScanMode>, 
/**
 * Empty when the device has a single one.
 */
sources: Array<string>, };

export type ScanPage = { number: number, width: number, height: number, dpi: number, };

export type ScanSession = { id: string, pages: Array<ScanPage>, bytes: number, scanning: boolean, max_pages: number, max_bytes: number, };

/**
 * Settings left out stay as the device has them.
 */
export type ScanRequest = { host: string, device: string, resolution?: number, mode?: ScanMode, source?: string, };

export type ScanFinished = { file: string, pages: number, };

export type FilingState = "filed" | "unknown" | "unsure" | "cancelled";

export type FilingAnswer = { state: FilingState, documents: number, pages: number, };

/**
 * Digits of the minor unit of a currency; 2 for any other.
 */
export const CURRENCY_DIGITS: Record<string, number> = { JPY: 0, KRW: 0, VND: 0, CLP: 0, ISK: 0, HUF: 0, TWD: 0, XAF: 0, XOF: 0, XPF: 0, BHD: 3, KWD: 3, OMR: 3, JOD: 3, TND: 3 };
