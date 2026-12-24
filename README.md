<img src="docs/assets/icon.svg" width="64" height="64" alt="">

# violet

Reads, splits, names and files the documents dropped in a folder, and serves a search UI over them. Self-hosted.

[![release](https://img.shields.io/github/v/release/DorskFR/violet)](https://github.com/DorskFR/violet/releases)
[![CI](https://github.com/DorskFR/violet/actions/workflows/ci.yml/badge.svg)](https://github.com/DorskFR/violet/actions/workflows/ci.yml)
[![license](https://img.shields.io/github/license/DorskFR/violet)](LICENSE)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/screenshot-dark.png">
  <img alt="violet search page: filters for area, type, issuer, year, amount and tags on the left, and a list of Japanese and English receipts, bills, invoices and payslips with issuer, date, tags and amount" src="docs/assets/screenshot-light.png" width="900">
</picture>

PDFs, scans, photos, office files and emails go into the inbox of a user's library, `users/<name>/inbox/`. A vision model behind any OpenAI-compatible endpoint reads pages without a text layer, splits multi-document scans, and extracts title, issuer, date, tags and amounts; violet then files each document as `users/<name>/library/<Area>/<YYYY>/<YYYY-MM-DD> <Issuer> <Title>.pdf` next to a JSON sidecar. Every user has their own library, inbox, scans and connectors, and sees nothing of anyone else's.

## Features

- Text layer first, OCR for image-only pages and garbled text layers; Japanese era dates and yen amounts normalised.
- Split, merge, rotate and delete pages from the UI, the CLI or the model's own analysis.
- Every change is journaled; any of them can be undone from the Activity page.
- Plain files are the source of truth: `.index.sqlite` (full-text search, facets) is rebuilt from the sidecars with `violet reindex`.
- Works without a model: files are indexed by their text layer and filed under `Unsorted`.
- Scans straight into the inbox from any scanner `saned` shares on the network ([docs/scanning.md](docs/scanning.md)).

## Quick start

```yaml
# compose.yaml
services:
  violet:
    image: ghcr.io/dorskfr/violet:0.15.2
    ports: ["8080:8080"]
    volumes: ["./docs:/library"]
    environment:
      VIOLET_VISION_URL: http://llama:8080/v1
      VIOLET_VISION_MODEL: qwen3-vl
```

```sh
docker compose up -d
cp ~/Downloads/*.pdf docs/users/admin/inbox/
```

Open http://localhost:8080. Filed documents appear within seconds per text page; OCR takes longer per scanned page. Back up `./docs`.

## Configuration

| Variable | Default | Effect |
|---|---|---|
| `VIOLET_LIBRARY` | `/library` | Root: the users file and server settings, and `users/<name>/` with each user's library (`inbox/`, `library/`, journal, index); without a users file everything runs as the implicit admin in `users/admin/` |
| `DATABASE_URL` | unset | Postgres for sign-ins, connectors, the job queue and what was fetched, e.g. `postgres://violet:secret@db:5432/violet`; without it they are in `.state.sqlite` at the root. See [docs/store.md](docs/store.md) |
| `VIOLET_MIGRATE_TO` | the only admin | Whose library a root laid out with one library (`library/`, `inbox/`, … at the root) becomes when violet moves it into `users/<name>/` at startup; violet refuses to start when the users file has no admin or several |
| `VIOLET_LISTEN` | `0.0.0.0:8080` | HTTP address |
| `VIOLET_VISION_URL` | unset | OpenAI-compatible base URL for OCR and analysis |
| `VIOLET_VISION_MODEL` | unset | Model name sent to that endpoint |
| `VIOLET_VISION_KEY` | unset | Bearer token, if the endpoint needs one |
| `VIOLET_TEXT_URL`, `_MODEL`, `_KEY` | vision values | Separate endpoint for the analysis step |
| `VIOLET_MODEL_TIMEOUT` | `600` | Seconds per model call; timeouts, connection errors and 429/502/503/504 are tried twice more (after 2 s, then 10 s) |
| `VIOLET_JOB_TIMEOUT` | `14400` | Seconds reading and analysing one inbox file may take before its job fails |
| `VIOLET_LOGIN` | `off` | Accounts: `off`, `optional` (sign-in works, anonymous requests are still the admin) or `required`; see [docs/design/multi-user.md](docs/design/multi-user.md) |
| `VIOLET_PUBLIC_URL` | unset | Origin the browser uses, e.g. `https://violet.example` (https unless `localhost`); required unless `VIOLET_LOGIN` is `off` (passkeys are bound to it) |
| `VIOLET_SETUP_TOKEN` | generated | Token that creates the first admin; without it violet writes one to `.setup-token` at the root, printed by `violet setup-token` |
| `VIOLET_TRUSTED_PROXIES` | unset | Addresses or CIDR blocks whose `X-Forwarded-For` is believed for the login rate limit |
| `VIOLET_MAIL_NETWORKS` | unset | Addresses or CIDR blocks besides the internet where the mail servers of members may be; those of admins may be anywhere |
| `VIOLET_FEEDBACK_URL` | unset | Endpoint the UI's feedback panel sends reports to; unset hides the panel |

Library layout: [crates/violet-core/src/library.rs](crates/violet-core/src/library.rs). HTTP API: [docs/api.md](docs/api.md). Scanning from SANE scanners: [docs/scanning.md](docs/scanning.md).

## Usage

```sh
violet ingest scan.pdf            # file one document now
violet search 健康保険 --json      # full-text search
violet split <id> --groups 1-2,3  # split a document
violet undo <entry-id>            # revert a change
violet reanalyze --all            # redo metadata from stored text, no OCR
violet reindex                    # rebuild the index from sidecars; drift is listed, exit 1
```

## Limitations

- OCR text is stored in sidecars and the index, not written back into the PDF as a selectable layer.
- Splitting drops outlines and form fields from the parts.
- Pages of a PDF that needs a password to open cannot be split, rotated or dropped (one encrypted with an empty password can).
- Email bodies in charsets other than UTF-8 and ASCII are kept raw.
- Portrait pages are read in horizontal bands, which can break the reading order of vertical Japanese text.

## Development

```sh
git clone https://github.com/DorskFR/violet && cd violet
make test
make run   # server on :8080 over ./library
make dev   # UI on :5173, proxying the API
```

## License

[MIT](LICENSE)
