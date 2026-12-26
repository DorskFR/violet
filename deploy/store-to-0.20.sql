-- Takes the store of violet 0.21 back to what 0.20 starts on. See docs/store.md.
BEGIN;
DROP TABLE filings;
UPDATE state_schema SET version = 2 WHERE version = 3;
COMMIT;
