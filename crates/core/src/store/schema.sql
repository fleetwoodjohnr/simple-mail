CREATE TABLE accounts(id INTEGER PRIMARY KEY, data TEXT NOT NULL);
CREATE TABLE folders(
  id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  name TEXT NOT NULL, label TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
  uidvalidity INTEGER NOT NULL DEFAULT 0, modseq INTEGER NOT NULL DEFAULT 0, synced INTEGER NOT NULL DEFAULT 0,
  UNIQUE(account_id, name));
-- id is date * 4096 + n, so "newest first" is just "ORDER BY id DESC" in every index.
CREATE TABLE messages(
  id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL, folder_id INTEGER NOT NULL REFERENCES folders ON DELETE CASCADE,
  uid INTEGER, message_id TEXT NOT NULL, thread TEXT NOT NULL, subject TEXT NOT NULL, from_name TEXT NOT NULL,
  from_addr TEXT NOT NULL, recipients TEXT NOT NULL, cc TEXT NOT NULL, date INTEGER NOT NULL, size INTEGER NOT NULL,
  seen INTEGER NOT NULL, flagged INTEGER NOT NULL, answered INTEGER NOT NULL, attach INTEGER NOT NULL,
  snippet TEXT NOT NULL, list_id TEXT NOT NULL, unsubscribe TEXT NOT NULL, auth TEXT NOT NULL,
  snoozed INTEGER NOT NULL DEFAULT 0, silenced INTEGER NOT NULL DEFAULT 0, nudge INTEGER NOT NULL DEFAULT 0,
  has_raw INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX messages_uid ON messages(folder_id, uid) WHERE uid IS NOT NULL;
CREATE INDEX messages_folder ON messages(folder_id);
-- Messages moved here and waiting for their number. Looked up for every message that arrives.
CREATE INDEX messages_waiting ON messages(folder_id, message_id) WHERE uid IS NULL;
CREATE INDEX messages_thread ON messages(account_id, thread);
CREATE INDEX messages_msgid ON messages(account_id, message_id);
CREATE INDEX messages_unread ON messages(folder_id) WHERE seen = 0;
CREATE INDEX messages_flagged ON messages(id) WHERE flagged = 1;
CREATE INDEX messages_snoozed ON messages(snoozed) WHERE snoozed > 0;
CREATE INDEX messages_nudge ON messages(nudge) WHERE nudge = 1;
CREATE TABLE raw(id INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE, data BLOB NOT NULL);
CREATE VIRTUAL TABLE search USING fts5(subject, sender, recipients, body,
  content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2', prefix='2 3');
CREATE TRIGGER messages_gone AFTER DELETE ON messages BEGIN DELETE FROM search WHERE rowid = old.id; END;
CREATE TABLE ops(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  data TEXT NOT NULL, after INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '');
CREATE TABLE outbox(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  data TEXT NOT NULL, send_at INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '');
CREATE TABLE drafts(id INTEGER PRIMARY KEY, data TEXT NOT NULL, updated INTEGER NOT NULL);
CREATE TABLE rules(id INTEGER PRIMARY KEY, data TEXT NOT NULL);
-- What the person did with mail, for rule recommendations. Never leaves this computer.
CREATE TABLE history(message_id TEXT NOT NULL, from_addr TEXT NOT NULL, action TEXT NOT NULL,
  folder TEXT NOT NULL DEFAULT '', unread INTEGER NOT NULL, ts INTEGER NOT NULL, PRIMARY KEY(message_id, action));
CREATE TABLE dismissed(key TEXT PRIMARY KEY);
CREATE TABLE contacts(addr TEXT PRIMARY KEY, name TEXT NOT NULL, weight INTEGER NOT NULL, seen INTEGER NOT NULL);
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE reminders(id INTEGER PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
  message_id TEXT NOT NULL, due INTEGER NOT NULL);
CREATE TABLE calendars(id INTEGER PRIMARY KEY, account_id INTEGER REFERENCES accounts ON DELETE CASCADE,
  kind TEXT NOT NULL, url TEXT NOT NULL, name TEXT NOT NULL, color TEXT NOT NULL,
  readonly INTEGER NOT NULL DEFAULT 0, enabled INTEGER NOT NULL DEFAULT 1, synced INTEGER NOT NULL DEFAULT 0,
  error TEXT NOT NULL DEFAULT '');
CREATE TABLE events(id INTEGER PRIMARY KEY, calendar_id INTEGER NOT NULL REFERENCES calendars ON DELETE CASCADE,
  href TEXT NOT NULL, etag TEXT NOT NULL DEFAULT '', ics TEXT NOT NULL, UNIQUE(calendar_id, href));
CREATE TABLE reminded(key TEXT PRIMARY KEY, ts INTEGER NOT NULL);
