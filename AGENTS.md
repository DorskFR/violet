# violet

This project follows kihon (`~/Documents/kihon`, from `github.com/DorskFR/kihon`). The rules below are specific to this project and override kihon.

## Project

- Drop files in `inbox/`; violet reads them (text layer or OCR through a vision model), splits
  multi-document scans, names and files them under `library/`, keeps a JSON sidecar per document
  and a rebuildable SQLite index, and serves a search UI. Layout: `crates/violet-core/src/library.rs`.
- Mailboxes are connectors of the kind `imap` (`docs/mail.md`); there is no mail config file.
- Stack: Rust workspace (`crates/violet-core` library/index/journal/jobs, `violet-pdf` hayro +
  lopdf, `violet-model` OpenAI-compatible client, `violet` server + pipeline + CLI) and a
  Svelte 5 + Tsumikit SPA in `web/`, embedded into the binary. HTTP contract: `docs/api.md`.
- A domain of the server is a folder in `crates/violet/src/`: `types.rs` (data), `router.rs`
  (HTTP in and out), `service.rs` (rules, no HTTP types). Storage is `violet-core` and
  `change.rs`; `http.rs` holds what all routers share.
- Commands: `make lint`, `make test`, `make gate` (both), `make run` (server on :8080 over `./library`), `make dev`
  (Vite on :5173 proxying `/api`). Cargo runs under `flock ~/.cache/violet-build.lock`; use the
  Makefile targets or the same `flock` prefix.
- `web/src/lib/api-types.ts` is generated from the Rust structs; after changing one, run
  `UPDATE_BINDINGS=1 cargo test -p violet --lib bindings` (a stale file fails that test).
- Deploy: the `violet` overlay in the infra repo, image `ghcr.io/dorskfr/violet:<ver>`, library
  on an NFS-backed PVC, vision model served from the GPU node.
- Tracker: YouTrack `VIO`.

## Rules

- Files and sidecars are the source of truth. Everything in `.index.sqlite` must be
  rebuildable with `violet reindex`.
- What a reindex cannot rebuild is in the store (`violet-core/src/store.rs`), outside the journal: login sessions,
  connectors with their passwords and saved sign-ins (all secret), the job queue, which mails and remote documents
  were fetched, where the files waiting in the inbox came from and which numbered filings are done. Postgres when `DATABASE_URL` is set, else
  `.state.sqlite` at the root. One SQL text serves both. Rows of a library carry its name, every query of a
  `LibraryState` filters by it, and a test shows one library never sees another's rows.
- `VIOLET_TEST_DATABASE_URL=postgres://… make test` runs the tests on Postgres, a schema per test folder; CI does both.
- `.scanners.json` holds the SANE daemons an admin lets violet scan from, outside the journal;
  only admins read or change it, and the server opens connections to those hosts only, never
  to a host a request names. Scan sessions live in memory and are bounded (pages, bytes, idle
  time).
- `.passkeys.key` (decoy passkeys) and `.setup-token` (first admin) are secrets outside the
  journal; losing the key only changes the decoys, and the token is deleted once setup is done.
- Passkey ceremonies go through kagi (`kagi` crate, `@dorsk/kagi`); no WebAuthn code in violet.
- Connector passwords, cookies and saved state never appear in API answers, logs or errors.
- Every user has a library of their own, `users/<name>/`; no request reaches another user's
  library, an admin's included. Admins only manage users and server settings (scanner hosts).
- A connector, its items and the mails of a mailbox are seen only by the user whose library
  holds them.
- Every change to the library goes through the journal and can be undone; nothing is deleted,
  replaced inputs go to `.originals/`.
- The model's decisions are applied without a review step. Validate its JSON strictly instead.
