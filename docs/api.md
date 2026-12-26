# HTTP API

JSON over `/api`. Documents are addressed by the `id` in their sidecar. Pages are 1-based.
Errors are `{"error": "<message>"}` with a 4xx/5xx status; a 429 carries `Retry-After` (seconds).

| Method | Path | Body / query | Answer |
|---|---|---|---|
| GET | `/api/status` | | `{version, inbox, jobs: {pending, running, done, failed}, failed: [Job], model: {vision: bool, text: bool}, journal: string\|null}`; `journal` says why changes are refused: a journal line that cannot be read, or a change that did not finish and could not be rolled back |
| GET | `/api/search` | `q, area, type, issuer, tag (repeatable), from, to, min, max, unit, currency, limit, offset` | `{total, hits: [Hit], partial, understood}` |
| GET | `/api/facets` | | `{areas, doc_types, issuers, tags, years, currencies}`, each `[{value, count}]` |
| GET | `/api/documents/:id` | | `{path, size, sidecar, duplicates: [id]}` |
| GET | `/api/documents/:id/file` | | the file, `inline` disposition (see below) |
| GET | `/api/documents/:id/pages/:n` | `w` (max side, 1..=4096, default 1200), `v` (optional, first 8+ chars of `sidecar.sha256`) | PNG |
| PATCH | `/api/documents/:id` | `{title?, area?, doc_type?, issuer?, date?, tags?, facts?}` | `{entry, path, size, sidecar, duplicates}` (renamed/moved to match) |
| POST | `/api/documents/:id/split` | `{groups: [[1,2],[3]]}` | `{entry, documents: [id]}` |
| POST | `/api/documents/:id/rotate` | `{pages: [1], degrees: 90}` | `{entry, path, size, sidecar, duplicates}` |
| POST | `/api/documents/:id/delete-pages` | `{pages: [2]}` | `{entry, path, size, sidecar, duplicates}` |
| POST | `/api/documents/:id/reanalyze` | | `{entry, path, size, sidecar, duplicates}` (renamed/moved to match) |
| POST | `/api/documents/:id/reread` | | `{entry, path, size, sidecar, duplicates}` (same id, renamed/moved to match) |
| POST | `/api/documents/:id/replace` | multipart, one field `file` | `{entry, path, size, sidecar, duplicates}` (same id) |
| DELETE | `/api/documents/:id` | | `{entry}` (file kept in `.originals/`) |
| POST | `/api/documents/:id/not-duplicate` | `{of: id}` | `{entry, path, size, sidecar, duplicates}` |
| GET | `/api/duplicates` | | `{pairs: [[Copy, Copy]]}`, newest first |
| POST | `/api/merge` | `{ids: [id, id]}` | `{entry, path, size, sidecar, duplicates}` |
| POST | `/api/upload` | multipart, field `file` (repeatable) | `{queued: n}` (written to `inbox/`) |
| POST | `/api/filings/:number` | multipart, field `file` (repeatable); `utc_offset` | `FilingAnswer`: files once, however often it is sent |
| GET | `/api/filings/:number` | | `FilingAnswer` |
| DELETE | `/api/filings/:number` | | `FilingAnswer`; the number is refused from then on, unless it was filed |
| GET | `/api/activity` | `limit` (default 50) | `[{entry, undone, undoable}]` |
| POST | `/api/activity/:id/undo` | | `{entry}` (the new `undo` entry) |
| GET | `/api/mail` | | `{processed: [ProcessedMail]}` |
| POST | `/api/mail/processed/:id/reprocess` | | the forgotten `ProcessedMail`; 404 when there is no such record |
| GET | `/api/connectors` | | `{connectors: [Connector], items: [ConnectorItem]}` |
| GET | `/api/connectors/kinds` | | `{kinds: [ConnectorKind]}` |
| POST | `/api/connectors` | `ConnectorInput` | 201 the `Connector`; 400 when it does not add up, 409 when the name is taken |
| PUT | `/api/connectors/:name` | `ConnectorInput` | the `Connector`; 400 when it does not add up |
| DELETE | `/api/connectors/:name` | | `{name, removed: true}` |
| POST | `/api/connectors/:name/run` | | 202 `{name, started: true}`; 404 when there is no such connector |
| POST | `/api/connectors/:name/login` | | `{name, auth, prompt}`; 409 when the site refuses the sign-in, 400 for a kind that signs in by itself |
| POST | `/api/connectors/:name/login/code` | `{code}` | `{name, auth, prompt}`; 400 when the code is refused, 409 when no sign-in waits for one |
| POST | `/api/connectors/items/:id/refetch` | | the forgotten `ConnectorItem`; 404 when there is no such record |
| GET | `/api/scanners` | | `{scanners: [Scanner], failed: [{host, error}]}` |
| GET | `/api/scanners/options` | `host, device` | `{resolutions: [dpi], resolution, modes: [mode], sources: [string]}` |
| GET | `/api/scanners/hosts` | | `{hosts: ["host:port"]}`; admins only |
| PUT | `/api/scanners/hosts` | `{hosts: ["host[:port]"]}` | `{hosts: ["host:port"]}`; admins only |
| POST | `/api/scans` | | 201 `ScanSession`; 409 when too many are open |
| GET | `/api/scans/:id` | | `ScanSession` |
| POST | `/api/scans/:id/pages` | `{host, device, resolution?, mode?, source?}` | `ScanSession` with the new page |
| GET | `/api/scans/:id/pages/:n` | | JPEG thumbnail of page `n` |
| POST | `/api/scans/:id/finish` | `utc_offset` | `{file, pages}` (one PDF written to `inbox/`) |
| DELETE | `/api/scans/:id` | | `{id, discarded: true}` |
| GET | `/api/auth` | | `{mode, setup, user: Me\|null}` (below); always public |
| POST | `/api/auth/setup/start` | `{name, token}` | `{ceremony, options: {publicKey}}` |
| POST | `/api/auth/setup/finish` | `{ceremony, credential, token}` | `Me` and the session cookie |
| POST | `/api/auth/login` | `{name, password}` | `Me` and the session cookie |
| POST | `/api/auth/passkey/start` | `{name?}` | `{ceremony, options: {publicKey}}` |
| POST | `/api/auth/passkey/autofill` | `{}` | `{ceremony, options: {publicKey, mediation}}` |
| POST | `/api/auth/passkey/finish` | `{ceremony, credential}` | `Me` and the session cookie |
| POST | `/api/auth/app/start` | `{challenge}` | `{code}`, in the browser |
| POST | `/api/auth/app/finish` | `{code, secret}` | `Me` and the session cookie, in the app |
| POST | `/api/auth/logout` | | 204, cookie cleared |
| PUT | `/api/account/password` | `{current?, password}` | `{entry}`, and a new session cookie |
| GET | `/api/account/passkeys` | | `[{name, created}]` |
| POST | `/api/account/passkeys/start` | `{name?}` | `{ceremony, options: {publicKey}}` |
| POST | `/api/account/passkeys/finish` | `{ceremony, credential}` | `{entry, passkey: {name, created}}` |
| PATCH | `/api/account/passkeys/:name` | `{name}` | `{entry}` |
| DELETE | `/api/account/passkeys/:name` | | `{entry}`; 409 for the last credential |
| GET | `/api/account/sessions` | | `[{id, label, created, last_seen, expires, credential, current}]` |
| DELETE | `/api/account/sessions/:id` | | 204 |
| GET | `/api/me` | | `Me` (below) |
| GET | `/api/users` | | `{configured, left_libraries: [name], users: [{name, role, password, passkeys, tokens: [{name, scope, expires}], invited_until}]}` |
| POST | `/api/users` | `{name, role, password?, keep_library?}` | `{entry}` |
| PATCH | `/api/users/:name` | `{role}` | `{entry}` |
| DELETE | `/api/users/:name` | | `{entry}` |
| PUT | `/api/users/:name/password` | `{password}` | `{entry}` |
| POST | `/api/users/:name/invite` | | `{token, expires, entry}`; `token` is shown this once |
| DELETE | `/api/users/:name/invite` | | `{entry}` |
| POST | `/api/users/:name/tokens` | `{name, scope, expires?}` | `{token, entry}`; `token` is shown this once |
| DELETE | `/api/users/:name/tokens/:token` | | `{entry}` |

Search `q`: every word or quoted phrase must appear in the document (metadata or pages), in any
case and with or without accents. Words of three letters or fewer match whole words only, longer
ones also as prefixes, `word*` forces a prefix; CJK text matches anywhere, and a Latin word or a
number printed against it (`NTT東日本`) is a word of its own. Short French and English
stop-words (`de`, `la`, `the`, …) are ignored next to other words. Matches in the title, issuer,
type, tags and summary rank above matches in the pages, a query that names the issuer or type ranks
it higher still, and equal scores list the newest first. Without `q`, newest first; undated
documents last. `Hit.snippet` comes from the page that matches the most terms.

A few household words also match their synonyms in French, English and Japanese (`fiche de paie`,
`bulletin de paie`, `payslip`, `給与明細`; `voiture`, `auto`, `car`; `relevé`, `statement`; `facture`,
`invoice`, `請求書`; `impôts`, `tax`, `税`; `assurance`, `insurance`, `保険`; `électricité`,
`electricity`, `電気`; `loyer`, `rent`, `家賃`). When no document has every word, the documents
with any of them are returned with `partial: true`.

`q` is read for filters before the words are searched: a year (`2023`, `2023年`) is that year, a
month (`mars`, `March`, `Mar`, `3月`) with a year that month, alone that month in any year, several
years the range they span; an amount (`133,90 €`, `42 EUR`, `¥3,000`, `1 234,56 €`, or `133,90`
without a currency, read in hundredths) sets `min`, `max` and `currency`, several amounts in one
currency a range; `dernier`, `latest`, `last`, `最新` sorts newest first. Quoted words are never
read. A parameter given explicitly wins and the words that would have set it are dropped.
`understood` says what was applied: `{from?, to?, month?, min?, max?, currency?, latest?, terms:
[{text, kind}]}`, `kind` one of `date`, `amount`, `latest`, `text` as typed in `q`; quoting a
term's text in `q` searches it as words instead.

`Hit`, `Job`, `Entry` and `Sidecar` are the JSON forms of the `violet-core` types of the same
name. `Hit.snippet` is HTML with only `<mark>` tags; everything else is escaped.

`entry` is the id of the journal entry the change wrote, to pass to `/api/activity/:id/undo`.
It is `null` for a PATCH, a reanalyze or a reread that changes nothing. Errors use 400 (bad input, including an id that
is not a UUID), 401 (no user, below), 403 (cross-site, a read-only token, or not an admin), 404,
409 (undo refused), 415 (wrong `Content-Type`), 500 and 502 (a scanner failed or did not answer).

Requests that change something (POST, PATCH, DELETE) are refused with 403 when
`Sec-Fetch-Site` is `cross-site`, or when an `Origin` header is present and does not name the
request's `Host` (or `X-Forwarded-Host`). Clients without `Origin`, like curl and the CLI, pass.
Endpoints with a JSON body (PATCH, split, rotate, delete-pages, merge, not-duplicate) need
`Content-Type: application/json`, upload and replace need `multipart/form-data`; anything else
is 415.

PATCH leaves out what should stay: an absent field is kept, `"issuer": null` or `"date": null`
(or an empty string) clears it. `date` accepts any form `violet-model` can read and is stored
as `YYYY-MM-DD`. A month or a one-month period (`mars 2014`, `令和6年3月分`,
`du 01/03/2014 au 31/03/2014`) is stored as its first day with `"date_precision": "month"` in
the sidecar; the field is absent for a day. A fact without `amount_minor` gets one when its `value` reads as an amount.
`facets.currencies` counts documents by the currency of their facts. Search `min`/`max` are in
minor units, or with `unit=thousandth` in thousandths of the major unit (`100000` is 100 of any
currency); unknown query parameters are ignored everywhere.

Reanalyze asks the model again about the page texts the document already has (no OCR; a PDF
also sends small images of its first pages) and replaces `title`, `area`, `doc_type`, `issuer`,
`date`, `date_precision`, `language`, `summary`, `tags`, `facts` and `confidence`. The file and its pages stay as
they are and the document is never split. The answer comes when the model is done, which can
take minutes while it is busy. It answers 400 when no model is configured or the document has
no text, and 409 when the document changed while the model worked. The journal entry is an
`update`, undone like a PATCH.

Reread reads the file of the document again as an inbox file is read (text layer or OCR of
every page, then the analysis as one document, never split, no page dropped) and replaces its
pages and metadata under the same id. An image or a mail an earlier version kept as it was
becomes the PDF or the mail it is read as now. The entry is an `update` when the bytes stay the
same and a `replace` otherwise. 400 when no model is configured or the format cannot be read
(`unsupported format .doc`), 409 when the document changed meanwhile.
`violet reread <id>...` does the same from the command line.

Replace puts one uploaded file (up to 200 MB) in the place of the file of the document, for
example a legacy `.doc` converted to `.docx` or PDF: the old file and its sidecar go to
`.originals/`, the new file is read and analysed as reread does, keeps the id and is added to
`sources`. The entry is a `replace`; undoing it puts the old file and sidecar back. 400 for no
file, several files, an unsupported format or no model, 404 for an unknown id.

Split groups must hold every page of the document exactly once (400 otherwise); pages are
removed with delete-pages. Split names the parts `<title> (1/2)`, `(2/2)`, ... and keeps the rest of the metadata; merge
keeps the metadata of the first id and joins the `sources` of consecutive parts of one file. Both, and delete, make new ids or retire old ones, so the
old id answers 404 until the change is undone.

Near-duplicates are flagged for review, never merged or deleted by the server. Documents that
share a `sources[].sha256` are parts of one scan and never copies. Otherwise two documents with
the same `sha256` (the same file, for example the same part split from two scans of one bundle)
are near-duplicates whatever their metadata, and two different files are when they have the
same issuer (ignoring case), date and `doc_type` (documents
without an issuer or a date are never flagged), their page counts differ by at most one, and
their text (every page, whitespace collapsed) is the same, or at least 95 % the same by edit
distance with exactly the same numbers in it (amounts, dates, references), so a monthly
template with another period or amount is not flagged. Texts over 30 000 characters are
compared only for equality. The pairs live in the index, are recomputed for a document on
every change to it and for all by `violet reindex`. `duplicates` lists the near-duplicates of
the document that the caller sees; `/api/duplicates` lists a pair only when the caller sees
both documents. Not-duplicate adds each id to the other's `sidecar.not_duplicates` (absent
when empty), so the pair is never flagged again, even after a reindex; the entry is a
`not_duplicate` that undo reverses, and `entry` is `null` when both already said so. 400 when
`of` is the document itself, 404 when either is unknown to the caller. Keeping one of a pair is
the delete of the other.

A `Copy` in `/api/duplicates` is a `Hit` with what tells it apart from the other side:
`created_at` (when it was filed, from the sidecar), `size` (bytes of the file, `null` when it
cannot be read), `sha256` (equal on both sides when they are the same file) and `sources`, one
`{original_name, mail?: {account, subject, date}, connector?: {name, kind, title, date}}` per
`sidecar.sources` entry, `mail` only when the file came from a mail and `connector` only when a
connector fetched it (`subject`, `title` and `date` may be `null`).

Page images: `sidecar.sha256` changes with every page edit. A request with `v` matching it is
answered `Cache-Control: immutable`; without `v` it must be revalidated (`ETag`). Only PDFs
have pages; other files answer 404. The file itself is served `inline` only as PDF, image or
plain text; anything else (HTML, office files, ...) is an `attachment` so it cannot run in the
UI's origin.

Undo answers 409 when the entry was already undone, is itself an undo, a later entry that is
not undone changed one of the same documents (undo that one first; `undoable` in the activity
feed says so), or a file is no longer the one its sidecar describes. Undoing an ingest takes
its documents out of the library into `.originals/`, next to the dropped file, which is not
put back in the inbox; drop it again to file it again. Undoing a duplicate changes nothing.

Upload keeps the last path component of each file name, sanitised, and never replaces a file
already waiting (`name (2).pdf`), even when several arrive at once; `violet ingest` and mail
sync name their files the same way. The body may be up to 200 MB. A job files the bytes it
read: a file written over in the inbox while it is being read stays there and is filed by a
job of its own, and a second copy of a waiting file is recorded as a duplicate once the first
is filed.

A page is left out of a filed document as blank only when it has no text at all and shows
nothing either; a page with any text, even one word or a stamp, or with a picture is kept.

Readable inputs: PDF, PNG, JPEG, GIF and TIFF (images become a PDF, one page per TIFF page; palette TIFFs included), docx, xlsx, pptx, odt,
ods, odp, eml (also a file without extension that starts with mail headers), txt, md, csv,
tsv, vcf, ics, rtf, json and html. Anything else fails its job with `unsupported format .<ext>`
and stays in `inbox/`, as does an image that does not decode and a file whose analysis puts no
page with text in a document even after a retry; failed jobs are listed in `status.failed` and
tried again when the file changes or the process restarts. A job whose model or database is away
stays `pending` instead and is tried again after a minute, then twice as long each time, up to half an hour, and fails after about a day. A file during which the process died
three times in a row fails and is not tried again by itself; `violet ingest <file>` still does. A page without text is shown to the
model as a photo (`doc_type` `photo`, a description as summary). A PDF page whose text layer is
garbled (symbols inside words, words without vowels, Latin text where a CJK document should
have CJK) is read by OCR instead; reread judges it by the document's language. A text file without any text
is filed under its name, tagged `no-text`.

Mailboxes ([docs/mail.md](mail.md)) are connectors of the kind `imap`: they are added, edited,
removed and run through `/api/connectors`, and `/api/mail` is a view of the mails they
handled. It needs the `write` scope and is scoped like connectors: everyone, admins included,
gets the mails of the mailboxes of their own library, those recorded under a name that is no
connector any more included, and reprocess answers 404 for a mail of another library.
`processed` lists the 50 newest: `{id, account, folder, uidvalidity, uid, message_id, sender,
subject, received, status, files, detail, error, processed_at}`, `account` the name of the
connector, `status` one of `ingested`, `skipped` (`detail` says why) and `failed` (`error`); an
ingested mail the server refused to mark also has an `error`. Reprocess forgets the record and
runs the mailbox, which takes the mail again if its folder search still matches it. There is
no `POST /api/mail/:account/sync` any more: `POST /api/connectors/:name/run` runs a mailbox,
and its state (`running`, `last_run`, `last_error`, `last_report`, `counts`) is on its
`Connector`. The mail records are not rebuilt from the sidecars by `violet reindex`: like the
job queue they live only in the [store](store.md).

Connectors ([docs/connectors.md](connectors.md)) are added, edited and removed here. Every
connector endpoint needs the `write` scope (403 for a read-only token). A connector is in the
library of the user who added it and brings documents into that library's inbox only: everyone,
admins included, sees and changes the connectors of their own library, and one of another
library answers 404 as if it were not there.

`Connector` is `{name, kind, username, password_set, schedule, utc_offset, area, tags,
options, next_run, running, last_run, last_success, last_error, last_report, auth, prompt,
counts: {ingested, skipped, failed}}`. `password_set` is always `true`, the password
itself is never part of an answer; `schedule` is as written, its clock times in `utc_offset`
(`+09:00`); `last_report` is `{listed, ingested, skipped, failed, errors}` of the last run that
got as far as listing, times are RFC 3339 or `null`. `auth` is `ready`, `needs_code` (a
sign-in started with `login` waits for the code the site sent; `prompt` is what the site said
about it) or `needs_login` (nothing is saved to sign in with yet, or a run met a code prompt).
`next_run` is `null` while a connector waits for a sign-in or a code: it does not run by itself
then. A connector of a kind with `signs_in: false`, such as `imap`, is always `ready`: it signs
in at each run, `login` answers 400 for it, its `last_report` counts mails (`listed`) and files
(`ingested`), its `counts` are its mails, and what it handled is in `/api/mail`, not in
`items`. `items` lists the 50 newest handled remote documents, `{id, connector, remote_id, sha256,
title, date, status, detail, error, fetched_at}`, `status` one of `ingested`, `skipped`
(`detail` says why) and `failed` (`error`): those of every connector of the library, removed
ones included.

`ConnectorInput` is `{name, kind, username, password, schedule, utc_offset?, area?, tags?,
options?}`; any other field, `owner` included, is a 400. `name` is letters, digits, `-`, `_`
and `.`, at most 64, unique in the library, and not `kinds` or
`items`; `kind` is one of `GET /api/connectors/kinds`; `schedule` is one of the forms in
[docs/connectors.md](connectors.md); `utc_offset` is `+09:00`, `-03:30` or `Z`, default UTC;
`area` is one area folder; `options` is an object the kind checks. `POST` needs `name`, `kind`
and a `password`, and the new connector starts as `needs_login` (as `ready` for a kind that
signs in by itself, which runs at once). `PUT` replaces everything: `name` and `kind` may be
left out and cannot change, and a `password` left out,
`null` or empty keeps the one that is set. A `PUT` that changes the username or the password
drops what the connector saved to sign in and sets it back to `needs_login`, unless its kind
signs in by itself. `DELETE` drops
the connector with its credentials and saved sign-in; its handled remote documents stay
recorded in the library, so adding it again under the same name does not fetch them again. A
name that holds mail records from before mailboxes were connectors is for an admin to take in
their library (409 for a member). All
three take
effect at once, without a restart. Anything that does not add up is a 400 whose `error` says
what, never repeating the password.

`ConnectorKind` is `{kind, label, signs_in, schedule, options: [Option]}` for the form.
`signs_in` is false for a kind that needs no `login` (`imap`); `schedule` is what the form
starts from. An `Option` is `{name, label, help, type, ...}` and says how its value is sent in
`options`:

| `type` | Comes with | Sent as |
|---|---|---|
| `text` | `default` (string or null), `required`, `placeholder` | a string; left out when empty |
| `number` | `default` (number or null), `min`, `max` (number or null) | a whole number, or left out |
| `boolean` | `default` | `true` or `false` |
| `choice` | `choices: [{value, label}]`, `default: value` | one value |
| `choices` | `choices: [{value, label}]`, `default: [value]` | an array of values |
| `date` | | `YYYY-MM-DD`, or left out |
| `text_list` | | an array of strings |
| `group` | `item` (what one entry is called), `fields: [Option]`, `min` | an array of objects with a key per field, at least `min` of them |

The server checks every value whatever the form did; the kinds are `moneyforward` and `imap`,
whose options are in [docs/connectors.md](connectors.md) and [docs/mail.md](mail.md).

Run answers before the run ends; poll `GET /api/connectors` for `running` and the result.
`login` signs in with the connector's username and password and answers `ready` or
`needs_code`; the half-done sign-in is kept in memory for 15 minutes, `login/code` finishes
it, and a refused code can be sent again. A successful sign-in starts a run. Refetch forgets
the record and starts a run, which fetches the document again if the site still lists it. No
password, cookie or saved sign-in state is ever part of an answer. The connector records are
not rebuilt by `violet reindex`.

A filing is an upload under a UUID the page chose, so that a page whose answer was lost can ask
what became of it. All pictures in it become the pages of one PDF in their order, `Photo <date>
<time>.pdf`; other files enter the inbox as they are. `FilingAnswer` is `{state, documents,
pages}`, `state` one of `filed`, `unknown` (nothing arrived whole so far; it may still be on its
way), `unsure` (violet stopped while the files entered the inbox; sent again it ends as `filed`)
and `cancelled`. Sent again with the same files it answers as before and files nothing; with other
files, or after a `DELETE`, it is a 409. `utc_offset` in the query, `+09:00`, is the page's time zone: photos and scans are named by the date and time
there, in UTC without it, and a document without a date of its own gets the one in its name. A refused filing (400) leaves the number free. Numbers
belong to one library and are kept.

Scanning ([docs/scanning.md](scanning.md)) reads pages from SANE daemons (`saned`) and puts
them in the inbox of the scanning user's library as one PDF, which is then filed there like an
upload, with that user as its uploader. Every scanning endpoint needs the `write` scope. The
daemons are a server setting, shared by every user:
`/api/scanners/hosts` is for admins only (403 otherwise), and the server connects to no host
that is not on that list, so `host` in a request must be one of them (404 otherwise). A host is
`host[:port]`, the port 6566 when left out, an IPv6 address in brackets; `PUT` replaces the
whole list (at most 32), drops duplicates and empty entries, and answers 400 for anything that
is not a host. The list is kept in `.scanners.json` at the root, outside the journal.

`/api/scanners` asks every host at once and waits a few seconds at most, so a machine that
sleeps is listed in `failed` with the reason instead of holding the answer. A `Scanner` is
`{host, device, vendor, model, type}`; `device` is the SANE name (`pixma:04A91912_…`).
A request naming a device its host did not list is a 404. `options` opens the device and says
what it offers: `modes` among `color`, `gray` and `lineart` (lineart also on a device that only
offers a 1-bit gray), `resolutions` up to 600 dpi, `resolution` the one closest to 300, and
`sources` as the device names them (`Flatbed`, `Automatic Document Feeder`, …; empty when it
has one). A page request leaves out what should stay as the device has it; `resolution` is
rounded to the closest one offered, `source` must be one of `sources`, and 400 answers a mode or
a source the device does not have.

A scan session collects pages in memory, for its creator only (404 for anyone else): at most
100 pages and 256 MB, and one page at a time (409 while one is being scanned). A page takes up
to a few minutes; the answer comes when it is read. `ScanSession` is `{id, pages: [{number,
width, height, dpi}], bytes, scanning, max_pages, max_bytes}`. A page whose image would take more
than 160 MB is refused (400; lower the resolution). The device being busy, jammed, out of paper
or open is a 409, a host that does not answer, a daemon that asks for a password (not
supported) or one that breaks the protocol a 502. `finish` makes one PDF of the pages, each of
the size it was scanned at, gray and colour pages as JPEG and lineart as 1-bit, writes it to
`users/<name>/inbox/Scan <date> <time>.pdf` of its creator and ends the session; it answers 400 for a session without
pages. `DELETE` drops the session and its pages. A session left alone for an hour is dropped;
nothing of it is kept after a restart.

## Users

Every user has a library of their own, `users/<name>/` under the root (the name in lower case):
its inbox, documents, journal, index and connectors. Every endpoint about documents, search,
facets, duplicates, activity, undo, uploads, connectors, mail and scans works in the library of
the user the request runs as and in no other: a document, an entry, a connector item or a mail
of another library answers 404, for admins too. Admins differ only in managing users, tokens
and server settings such as the scanner hosts.

A root that still holds one library of its own (`inbox/`, `library/`, `.originals/`,
`.journal.jsonl`, `.pending.json`, `.index.sqlite`, `.connectors.sqlite` at the root) is moved
at startup into `users/<name>/`: `<name>` is `VIOLET_MIGRATE_TO`, else the only admin of the
users file, and violet refuses to start when there is no admin or several. Each item is
renamed, never copied, and never over something that is there (an empty folder aside), so a
start cut short goes on at the next one; the index of the moved library is rebuilt from its
sidecars, and its journal, undo and connectors (whoever added them) carry on in it. A command
that only reads refuses such a root until a changing one has moved it.

Without `.users.json` at the root, every request runs as one implicit admin (`/api/me` is
`{name: null, role: "admin", via: "implicit", users: false, ...}`), whose library is
`users/admin/`. Once the file exists, a request runs as, in this order: the user of its session
cookie (unless `VIOLET_LOGIN` is `off`), else the owner of an `Authorization: Bearer vt_…`
token, else what `VIOLET_LOGIN` says about nobody signed in:

| `VIOLET_LOGIN` | nobody signed in |
|---|---|
| `off` (default) | 401. `/api/auth/*` (but `GET /api/auth`) and `/api/account/*` answer 404 |
| `optional` | the implicit admin, in `users/admin/` |
| `required` | 401 once some account has a password or a passkey, before that the implicit admin |

A token that is unknown or past its `expires` answers 401. `via` says which one it was:
`implicit`, `session`, `token` or `local` (the CLI). A users file that does not parse
answers 500 to every API request until it is fixed. `VIOLET_PUBLIC_URL` (e.g.
`https://violet.example`, an origin without a path, https unless the host is `localhost`) must
be set unless the mode is `off`: its host is the WebAuthn relying party id and its origin the
only one passkeys are accepted from. Passkey ceremonies run through
[kagi](https://github.com/DorskFR/kagi).

`Me` is `{csrf, name, role, scope, via, areas, users, password, passkeys}`: `csrf` is the CSRF
token of the session (null unless `via` is `session`), `users` whether there is a users file,
`password` whether the user has one, `passkeys` the names of theirs.

`GET /api/auth` answers `{mode: "off"|"optional"|"required", setup, user}` to anyone: `setup` is
true while the mode is not `off` and no account has a credential, `user` is `Me`, or null when
the request would get 401.

**Signing in.** `POST /api/auth/login {name, password}` answers `Me` with a
`Set-Cookie: __Host-violet_session=…; Path=/; HttpOnly; Secure; SameSite=Lax`, a new session
each time; a wrong password and an unknown name both answer 401 `wrong name or password`. Five
failures for a name in 15 minutes refuse that name for 15 minutes, twenty from one client
refuse that client, a hundred overall refuse every password login, with 429 and `Retry-After`,
whether the next password is right or not. The client is the last `X-Forwarded-For` hop when
the peer is in `VIOLET_TRUSTED_PROXIES` (addresses or CIDR blocks), else the peer. `POST
/api/auth/passkey/start {name}` answers `{ceremony, options}`, where `options` is the WebAuthn
`{publicKey: PublicKeyCredentialRequestOptionsJSON}` for that user's passkeys. An unknown name
and a name without passkeys get the same answer, with decoy credential ids that stay the same
for that name (derived from `.passkeys.key` at the root). Without a name (`{}`), the options
allow any passkey and the user handle of the assertion names the account; `POST
/api/auth/passkey/autofill` answers the same with `mediation: "conditional"`, for the name
field's autofill. `POST /api/auth/passkey/finish {ceremony, credential}` takes the
`PublicKeyCredential.toJSON()` of the assertion; one that does not verify, a decoy and a used
ceremony answer 401 `wrong name or passkey`, and count like a wrong password against the name it
was started for and the client. A sign-in that moves the passkey's counter or backup flags
writes them back to the users file (a `settings` entry of the agent for that user); an assertion
whose non-zero counter did not go up is refused, as a cloned key would send it. A ceremony is
good once, for 5 minutes, and one client holds at most 20 at a time (429). Setup creates the
first admin with a passkey, never a password: `POST /api/auth/setup/start {name, token}` answers
registration options, `…/finish {ceremony, credential, token}` stores the passkey, makes the
account admin (claiming an existing account of that name without a credential) and signs them
in. `token` is the setup token: `VIOLET_SETUP_TOKEN`, else the one violet writes to
`.setup-token` at the root while setup is open (`violet setup-token` prints it; never
logged), deleted once setup is done. A wrong token is 403 and counts against the client. Only
the implicit admin may (403 otherwise), and only while no account has a credential (409,
checked again when the passkey is stored).

**An app beside the site** can't use the site's passkeys. It opens `/app#<challenge>` in the
browser, the challenge being the SHA-256 of a secret in base64url. The page signs in with a passkey,
`app/start` gives it a code, good once and for a minute, and the app trades code and secret at `app/finish` for a
session of its own. That session is as old as the browser's sign-in and ends with the same passkey.
`app/start` answers 403 to a session by password or one that signed in more than 10 minutes ago; a wrong or old
code is a 401 and counts like a wrong login.

`POST /api/auth/logout` ends the session and clears the cookie (204).

**Sessions** last 30 days idle and 180 days at most. A session is bound to the credential it
was opened with: changing or resetting the password, removing the passkey, removing the user,
or undoing a change that brought back an older password ends it. The request that changes
one's own password gets a new session cookie, with the same CSRF token.

**CSRF.** A request signed in by the cookie that changes something (any method but GET, HEAD,
OPTIONS) must send the session's token in `X-CSRF-Token` and an `Origin` that matches the host
(or `Sec-Fetch-Site: same-origin`); 403 otherwise. Login, setup and passkey sign-in need that
`Origin` too. Any request whose `Origin` names another host, or with
`Sec-Fetch-Site: cross-site`, cannot change anything; requests with a bearer token and no
`Origin`, like curl and the CLI, pass.

**One's account.** `/api/account/*` needs a session: 401 when nobody is signed in and the mode
requires it, 403 `sign in first` for tokens and the implicit admin. `PUT /api/account/password
{current?, password}` needs `current` when the user has a password (400 without it, 403 when
wrong, counted like a wrong login). Passwords are 12 to 1024 bytes and not the user name (400
otherwise). `POST /api/account/passkeys/start {name?}` answers `{ceremony, options}` with the
`{publicKey: PublicKeyCredentialCreationOptionsJSON}` (user verification required, a
discoverable credential preferred, attestation `none`, the user's passkeys excluded); without a
name the passkey is named after the browser ("Chrome on Android", then "Chrome on Android 2");
`…/finish {ceremony, credential}` takes the `toJSON()` of the new credential and stores it under
the name settled at the start, 400 when it does not verify or the ceremony is gone or another session's. Both need
the session to have signed in, with a password or a passkey, in the last 10 minutes (403
`sign in again…` otherwise); changing one's password with the current one counts. A passkey name is 1 to 64 characters without spaces at either end, unique
per user regardless of case. Removing the last credential of an account (no password, one
passkey) is 409; removing a passkey ends the sessions it opened. `GET /api/account/sessions` lists one's live sessions: `id` (16 hex characters,
a prefix of the token's hash), `label` (browser and system from the User-Agent), `created`,
`last_seen`, `expires` (when it ends if it stays idle), `credential` (`password` or `passkey`)
and `current`; `DELETE /api/account/sessions/:id` ends one (204, and clears the cookie when it
is the current one), 404 for an id that is not one's own.

An invite link is `/invite#<token>` at the address of violet; what follows `#` is not sent to the
server when the page opens. An admin makes it for a user without a password and passkey (else
409). It works once, for 7 days, and a new one, a password or `DELETE` ends it.
`POST /api/auth/invite` `{token}` answers `{name, role}`, `POST /api/auth/invite/start` `{token}`
the options of a passkey, and `POST /api/auth/invite/finish` `{ceremony, credential, token}` stores
it as the first of that user and signs them in, as a sign-in does. A link that does not work is a
403 and counts as a failed sign-in of its address.

`role` is `member` or `admin`; `scope` is what the request may do, the token's scope capped by
the role (a session has the role's): `read` (GET only, others 403), `write` (documents, uploads,
undo, connectors and mails, all of one's own library), `admin` (also `/api/users` and
`/api/scanners/hosts`). Everyone undoes the entries of their own library. Every change of the
users file is a `settings` journal entry (`{file, original, sha256}`, the previous version in
`.originals/<sha256>.users.json`) in the library of the user who made it, shown and undone
there by admins only; it is refused with 409 when the users file changed since. Passwords are stored as argon2id PHC strings (m=19 MiB, t=2, p=1; other
parameters still verify), passkeys as webauthn-rs credentials, and neither appears in any
answer. A change of the users file through the API is refused with 409 when its sender would no
longer be an admin afterwards (an admin resets their own password under their account, not with
`PUT /api/users/:name/password`). Tokens are stored as the SHA-256 of the whole secret;
`violet user token add <user> <name> [--scope] [--expires]` prints one, `violet user token
revoke <user> <name>` revokes it, `violet user add <name> [--role] [--password-stdin] [--keep-library]`,
`violet user password <name>` (the password on standard input), `violet user invite <name>` (prints the path of an
invite link), `violet user list|remove`
manage users. The CLI runs as `VIOLET_USER`, else the OS user, with full access to that user's
library, which must be a user once there is a users file; without one it works in the library
of the implicit admin. Removing a user deletes nothing: their folder stays, their connectors
stop running, and adding a user of that name again gives the library back, but only with `keep_library: true`
(`violet user add --keep-library`): without it a name in `left_libraries`, those without an
account whose library is still there, is a 409, so that nobody else gets those documents by accident. A user name is 1 to
64 letters, digits, `.`, `_` or `-`, not starting with `.`.

`areas` in `/api/me` are the areas of the documents of the user's library. `/api/areas` answers
404 and a `.areas.json` at the root is ignored.
`Entry.actor` is `user` (the implicit admin), `user:<name>` or `agent`, with `on_behalf_of:
<name>` when the agent worked for a user.

`GET /healthz` answers 200 while the process runs; `GET /readyz` once the index of every open
library answers.
`GET /version` answers `{"version": "x.y.z"}`. `GET /ui-config` answers `{"feedback_url": …}`, the
endpoint of the UI's feedback panel from `VIOLET_FEEDBACK_URL`, `null` (panel off) when unset.
Every other non-`/api` path serves the UI (SPA fallback to `index.html`).
