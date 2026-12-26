# The store

Documents, their sidecars and the journal are files, and `.index.sqlite` is rebuilt from them.
What cannot be rebuilt is in the store:

- sign-in sessions;
- connectors, mailboxes included, with their passwords and saved sign-ins (treat as a secret);
- the job queue;
- which mails and remote documents were fetched, and where files waiting in the inbox came from;
- what became of the filings a page numbered, so that none is filed twice.

With `DATABASE_URL` it is a Postgres database, else the file `.state.sqlite` in `VIOLET_LIBRARY`.
violet creates its tables. One violet serves a library, and one library root goes with one
database. The connection is plain TCP, without TLS. `/readyz` fails while the database does not answer.

## From an earlier violet

Up to 0.17 this was in SQLite files: `.sessions.sqlite` at the root, and per user `.connectors.sqlite`
and some tables of `.index.sqlite`. The first start takes them over in one transaction per library,
counts the rows again, and logs `took over the state of an earlier violet`. The files are only read, so
the earlier version still starts on them; what changed since then is not in them: a mail or a remote
document fetched meanwhile is fetched again and shows up as a duplicate.

A library is taken over once, and not when the store already holds rows of it. The marker
`.state-imported` beside the files keeps them from being taken over again into a new database, as they
only get older: old connectors and signed-out sessions would come back. To take them over again on
purpose, stop violet, use an empty database, delete the markers and start it. The log warns about each of
these cases, and when an earlier violet has written to the files since.

`DATABASE_URL` set later does not move `.state.sqlite` into Postgres: violet refuses to start with an
empty database next to that file.

## Back to 0.20

A violet refuses to start on a store newer than itself. To go from 0.21 back to 0.20, stop violet, take a
snapshot of the store, and run [deploy/store-to-0.20.sql](../deploy/store-to-0.20.sql) on it:

```sh
psql -v ON_ERROR_STOP=1 "$DATABASE_URL" -f deploy/store-to-0.20.sql
sqlite3 -bail .state.sqlite < deploy/store-to-0.20.sql   # without DATABASE_URL
```

It forgets which numbered filings are done. A page that still waits for an answer then files its document
again; the same bytes are set aside as a duplicate.

## Backup

The state of a removed user stays, like the folder, until somebody of that name confirms to get it. To
delete it, delete the rows whose `library` is that name (lower case) from every table that has the column,
together with `users/<name>/`.

Copy the library and `pg_dump` the database. Without the dump: people sign in again, connectors are
added again, and recent mails are fetched again.
