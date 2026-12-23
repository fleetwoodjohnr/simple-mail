-- Tags are the person's own and stay on this computer: most providers can't store custom ones.
-- They hang on the Message-ID, so they survive moves, renames and re-downloads.
CREATE TABLE tags(name TEXT PRIMARY KEY COLLATE NOCASE, color TEXT NOT NULL);
CREATE TABLE tagged(message_id TEXT NOT NULL, tag TEXT NOT NULL COLLATE NOCASE REFERENCES tags(name) ON DELETE CASCADE ON UPDATE CASCADE,
  PRIMARY KEY(message_id, tag));
CREATE INDEX tagged_tag ON tagged(tag);
