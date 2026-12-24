-- Worked out from the rest and safe to lose, so they come without a new database version:
-- 0.1.3 opens a database that has them and ignores them.
-- level: 0 can wait, 1 normal, 2 important. asks: NULL until the message itself has been read.
CREATE TABLE IF NOT EXISTS importance(id INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
  level INTEGER NOT NULL, asks INTEGER, reasons TEXT NOT NULL);
-- Senders the person has judged themselves.
CREATE TABLE IF NOT EXISTS priority(addr TEXT PRIMARY KEY, important INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS messages_sender ON messages(lower(from_addr));
