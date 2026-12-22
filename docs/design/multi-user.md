# Multi-user support

Household scale: a few people share one server, each with a library of their own.

## Goals

- Every request runs as a known user, and every journal entry names that user.
- People sign in with a name plus a password or a passkey. Scripts and the phone use tokens.
- Every user has their own library: their files, inbox, scans, connectors and mails. Nobody,
  admins included, reads the library of another user through violet.
- The files stay the source of truth: users and credentials live in files, never only in a
  database.
- Turning accounts on never locks out today's single user.

## Non-goals

- Per-document ACLs, groups, or sharing documents between libraries.
- Signup, invitations, email password reset. An admin sets or resets passwords; the CLI is the
  last resort.
- Client-certificate identity. The tegata mTLS gateway stays in front of violet and decides
  which devices may connect at all. It no longer says who the person is.

## Layers

1. **Device**: the gateway requires a client certificate on `violet.dorsk.dev`. Unchanged.
2. **Person**: violet's own login (this document).

## Login modes

`VIOLET_LOGIN` turns the feature on in steps, so that access never gets weaker than today while
it is rolled out:

| mode | request without a session or token |
|---|---|
| `off` (default) | runs as today (implicit admin without a users file, else 401). Login endpoints answer 404. |
| `optional` | runs as the implicit admin, as today. Login, passkeys and setup work. Used to verify login live before relying on it. |
| `required` | 401, once some account has a password or a passkey. Before that, the implicit admin, and setup is offered. |

The implicit admin records `actor: "user"` and works in the library of `admin`
(`users/admin/`). Anyone who reaches the server is that admin in `optional`, so `optional` must
not stay on once the libraries hold documents.

`VIOLET_PUBLIC_URL` (e.g. `https://violet.dorsk.dev`) is required when the mode is not `off`.
It gives the WebAuthn relying party: its host is the RP id, and its origin is the only origin
accepted for passkey ceremonies.

## Bootstrap

- While no account has a credential, `GET /api/auth` reports `setup: true` and every page of
  the UI leads to "Create your account": a name, the setup token and a passkey.
- The setup token is `VIOLET_SETUP_TOKEN`, else a random one violet writes to `.setup-token` at
  the root (mode 0600) and names in a warning, never in the log line itself.
  `kubectl exec deploy/violet -- violet setup-token` prints it. Reaching the server is not
  enough to become its admin.
- `POST /api/auth/setup/start {name, token}` then `…/finish {…, token}` creates that admin with
  the passkey, as a journaled settings change, and signs them in. It is refused once any account
  has a credential, and the generated token file is deleted.
- The first admin gets an empty library of their own; what the implicit admin filed before stays
  in `users/admin/`.
- Recovery when nobody can sign in: `kubectl exec deploy/violet -- violet user password <name>`
  (reads the new password on stdin), or `VIOLET_LOGIN=optional` for a restart.

## Users file

`.users.json` at the root, written only through the journal (`settings` action), parsed
strictly and reloaded when it changes, as before. The `identities` field is gone; a file that
still has it is refused.

```json
{ "users": [
  { "name": "alex", "role": "admin",
    "password": "$argon2id$v=19$m=19456,t=2,p=1$…",
    "passkeys": [{ "name": "phone", "created": "2026-11-19T10:00:00Z", "credential": { … } }],
    "tokens": [{ "name": "scanner", "sha256": "…", "scope": "write", "expires": null }] },
  { "name": "sam", "role": "member", "password": "$argon2id$…" }
] }
```

- `password`: an argon2id PHC string (OWASP parameters: m=19 MiB, t=2, p=1). A hash with other
  parameters still verifies; a new password always uses the current ones.
- `passkeys[].credential`: the WebAuthn credential as webauthn-rs serialises it (id, COSE public
  key, counter, flags). A sign-in that moves the counter or the backup flags writes them back, as
  a settings entry of the agent for that user. Synced passkeys report 0 and never change the
  file; a hardware key whose counter does not go up is refused as a clone.
- Undo restores the previous file, credentials included. The old hashes stay in `.originals/`
  like every replaced settings file. They are argon2id hashes, never passwords.

## Passwords

- 12 to 1024 bytes, no composition rules, not equal to the user name.
- At most two hashes run at a time (a semaphore), on the blocking pool.
- Changing one's own password needs the current one when there is one. An admin can set any
  user's password without it (reset).

## Passkeys

[kagi](https://github.com/DorskFR/kagi) runs the ceremonies, on the server (the `kagi` crate)
and in the browser (`@dorsk/kagi`). violet keeps the users file, sessions, routes and limits.

- `POST /api/auth/passkey/start {name}` returns the WebAuthn request options for that user's
  passkeys, and without a name options for any passkey, whose user handle names the account;
  `…/autofill` the same for the name field's autofill. `POST /api/auth/passkey/finish` checks the
  assertion and signs in. An unknown name and a name without passkeys get decoy options shaped
  like a real answer, stable per name under the key in `.passkeys.key`.
- Registration needs a session that signed in within 10 minutes: `POST
  /api/account/passkeys/start {name?}` then `…/finish`, bound to that session. User verification
  is required, a discoverable credential preferred, attestation `none`.
- Ceremony state lives in memory for 5 minutes, keyed by a random id the client sends back, used
  once. One client address (IPv6 by /64) holds at most 20, 10,000 overall; full refuses, never
  evicts. One replica, so nothing has to be shared.
- A passkey can be renamed or removed. The last credential of an account (no password, one
  passkey) cannot be removed. Removing a passkey ends the sessions it opened.

## Sessions

- A random 256-bit token from the OS CSPRNG (`getrandom`) in a cookie
  `__Host-violet_session=…; Path=/; HttpOnly; Secure; SameSite=Lax`. Only its SHA-256 is
  stored, and the token never appears in logs.
- Store: `.sessions.sqlite` at the library root, its own connection, so a request never waits on
  the index lock. Losing the file signs everyone out and nothing else; it is not library data and
  is not journaled. Columns: token hash, user, credential, created, last seen, expires, label
  (browser and OS from the User-Agent), and when its user last signed in (a new session, or a
  password change that gave the current password).
- 30 days idle, 180 days at most. `last_seen` is written at most once an hour.
- A session names the credential it was opened with: `password:<hash of the PHC string>` or
  `passkey:<credential id>`. It is valid only while that credential is still in the users file
  unchanged. So a password change, a reset, a removed passkey, a removed user, or an undo that
  brings back an old password ends the sessions that relied on it, with no extra bookkeeping.
  The request that changes one's own password gets a new session in its response.
- Logout deletes the session and clears the cookie. `GET /api/account/sessions` lists one's
  sessions and `DELETE /api/account/sessions/{id}` ends one; `id` is a short prefix of the hash,
  never the token.
- A new token on every login (no fixation).

## CSRF

- Each session has its own CSRF token (256 random bits, stored with the session). `GET /api/auth`,
  `GET /api/me` and every login answer return it as `csrf`.
- A request authenticated by the cookie that changes something must send it in `X-CSRF-Token`,
  compared in constant time, and must also carry an `Origin` that matches the host (or
  `Sec-Fetch-Site: same-origin`). A missing `Origin` is refused for cookie requests; the existing
  check still lets curl and the CLI through when they use a token.
- Login, setup and passkey login have no session yet: they need the matching `Origin`.
- `SameSite=Lax` keeps the cookie out of cross-site subrequests and POSTs. Top-level links into
  violet from elsewhere still arrive signed in.
- Bearer tokens are not ambient, so they only get the existing check.

## Rate limiting

In memory, for password logins, passkey sign-ins and setup tokens, per account name (passkeys:
the name the sign-in was started for), per client address and overall:

- 5 failures for a name in 15 minutes: that name is refused for 15 minutes (429 with
  `Retry-After`), whether the next password is right or not.
- 20 failures from one client address in 15 minutes: that address is refused for 15 minutes. The
  address is the last `X-Forwarded-For` hop when the peer is in `VIOLET_TRUSTED_PROXIES` (the
  gateway's pod network), else the peer itself.
- 100 failures overall in 15 minutes: every password login waits 15 minutes.
- The answer is the same for an unknown name and a wrong password ("wrong name or password"),
  and an unknown name runs a dummy hash so both take as long.
- A restart clears the counters. The gateway's client certificate already limits who can try.

## Secrets

- Passwords, session tokens, CSRF tokens, API tokens and ceremony ids are never logged, and
  request bodies of auth endpoints are not traced.
- Comparisons of secrets are constant time; stored ones are compared by hash.

## Identity

Resolved per request, in this order:

1. **Session cookie** (when the mode is not `off`).
2. **Bearer token** `Authorization: Bearer vt_<random>`, as before (SHA-256 stored, name, expiry,
   scope `read` | `write` | `admin`).
3. **None**: see the login modes.

`VIOLET_IDENTITY_HEADER` and `VIOLET_DEFAULT_USER` are removed; `VIOLET_TRUSTED_PROXIES` now only
says whose `X-Forwarded-For` to believe for rate limiting. The CLI
runs as `VIOLET_USER` or the OS user, sees everything and is an admin: it already has the files.

## Roles

| | member | admin |
|---|---|---|
| search, view, download, upload, edit, split, merge, rotate the documents of their library | yes | yes |
| undo the entries of their library | yes | yes |
| connectors, mailboxes and scans of their library | yes | yes |
| anything in another user's library | no | no |
| own password, passkeys, sessions | yes | yes |
| users, passwords of others, tokens, scanner hosts | no | yes |

A change of the users file is refused when the sender would not be an admin afterwards (the
last admin cannot demote or remove themselves).

## Libraries

```text
<root>/.users.json .scanners.json .passkeys.key .setup-token .sessions.sqlite .lock
<root>/users/<name>/inbox/ library/ .originals/ .journal.jsonl .index.sqlite .connectors.sqlite
```

- The server holds one library per user, named by the user name in lower case, opened at
  startup for every user and when one is added. Each has its own inbox watcher, job queue,
  journal and connectors; the model and a limit of one job at a time are shared.
- Every request works in the library of the user it runs as. A document of another library is
  not in that index and answers 404.
- Removing a user stops the work of their library and deletes nothing; adding the name again
  gives it back once the admin confirms it is for the same person.
- A root laid out with one library (`library/`, `inbox/`, … at the root) is moved into
  `users/<name>/` at startup, `<name>` being `VIOLET_MIGRATE_TO` or else the only admin of the
  users file; violet refuses to start when that is ambiguous. Each item is renamed, never
  copied, never over something that is there, so a move cut short goes on at the next start.
  Paths in the index, the journal and `.pending.json` are relative to the library, so undo keeps
  working; the index is rebuilt after the move. Every connector of that library stays in it.

## Journal

`Entry.actor` is `user:<name>`, `user` (the implicit admin, and every entry from before
accounts), or `agent` with `on_behalf_of`. Logins, logouts and sessions are not journaled; they
do not change the library. Password and passkey changes are `settings` entries whose summary
names the user and never a secret.

## API

`docs/api.md` is the reference. New:

| endpoint | who | |
|---|---|---|
| `GET /api/auth` | anyone | `{mode, setup, user}`: what the login page needs |
| `POST /api/auth/setup/start`, `…/finish` | implicit admin, no credential yet, setup token | `{name, token}`, then the passkey → admin, signed in |
| `POST /api/auth/login` | anyone | `{name, password}` → cookie |
| `POST /api/auth/passkey/start` | anyone | `{name?}` → `{ceremony, options}` |
| `POST /api/auth/passkey/autofill` | anyone | `{}` → `{ceremony, options}` (conditional) |
| `POST /api/auth/passkey/finish` | anyone | `{ceremony, credential}` → cookie |
| `POST /api/auth/logout` | session | ends it |
| `PUT /api/account/password` | session | `{current?, password}` |
| `GET /api/account/passkeys` | session | name, created |
| `POST /api/account/passkeys/start` | session | `{name?}` → `{ceremony, options}` |
| `POST /api/account/passkeys/finish` | session | `{ceremony, credential}` |
| `PATCH/DELETE /api/account/passkeys/{name}` | session | rename, remove |
| `GET /api/account/sessions`, `DELETE …/{id}` | session | list, end |
| `PUT /api/users/{name}/password` | admin | `{password}` reset |

`POST /api/users` takes an optional `password`. `GET /api/me` and the user list report
`password: bool` and the passkey names instead of identities. `via` is `implicit`, `session`,
`token` or `local`.

## UI

- `/login`: a name (optional) and "Sign in with a passkey"; "Use a password instead" for accounts
  that have one; the name field offers the device's passkeys in its autofill. Shown on any 401
  from the API; returns to the page the user came from. In setup mode it is "Create your
  account": a name, the setup token and "Create with a passkey".
- Header: the user's name, linking to `/account`, and "Sign out". A signed-in account without a
  passkey sees an "Add a passkey" banner on every page, which adds one in place.
- `/account`: passkeys first (add, optionally named, rename, remove), then an optional password,
  then sessions (end one).
- Settings (admin): users with role, password set or not, passkey count; add a user with an
  initial password; reset a password; remove. The identities field is gone.

## Rollout

1. Release with `VIOLET_LOGIN` defaulting to `off`: no behaviour change.
2. Deploy with `VIOLET_LOGIN=optional` and `VIOLET_PUBLIC_URL`. Verify with a temporary test
   account (password login, passkey through a virtual authenticator on a local instance), then
   remove it.
3. The human creates the admin account, signs in with the password, registers a passkey and
   signs in with it, while unauthenticated access still works.
4. `VIOLET_LOGIN=required`. Then the default becomes `required` in a later release.

## Earlier design

The first rollout made one library shared by everyone, with areas private to some users
(`.areas.json`). That is replaced by a library per user; `.areas.json` is ignored.
