//! The person's own tags.

use rusqlite::{Connection, params};

use super::Store;
use crate::model::Tag;
use crate::{Error, Result};

const COLORS: [&str; 8] = ["#206be3", "#0b8159", "#8456d5", "#d52954", "#ad5b09", "#0e7e7a", "#6761da", "#60728a"];

/// A tag name as it is stored. Quotes are refused because search uses them: `tag:"to do"`.
fn tidy(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 40 || name.chars().any(|c| c.is_control() || c == '"') {
        return Err(Error::new("A tag name is 1 to 40 characters, without quotation marks"));
    }
    Ok(name)
}

/// Makes the tag if it is new, and returns the name as it is written.
pub(super) fn ensure(c: &Connection, name: &str) -> Result<String> {
    let name = tidy(name)?;
    c.execute(
        "INSERT OR IGNORE INTO tags VALUES (?1, ?2)",
        params![name, COLORS[c.query_row("SELECT count(*) FROM tags", [], |r| r.get::<_, i64>(0))? as usize % COLORS.len()]],
    )?;
    Ok(c.query_row("SELECT name FROM tags WHERE name = ?1", [name], |r| r.get(0))?)
}

impl Store {
    pub fn tags(&self) -> Result<Vec<Tag>> {
        self.read(|c| {
            let mut s = c.prepare_cached("SELECT name, color FROM tags ORDER BY name")?;
            Ok(s.query_map([], |r| Ok(Tag { name: r.get(0)?, color: r.get(1)? }))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn create_tag(&self, name: &str) -> Result<String> {
        self.write(|c| ensure(c, name))
    }

    pub fn set_tag_color(&self, name: &str, color: &str) -> Result<()> {
        if !COLORS.contains(&color) {
            return Err(Error::new("Unknown colour"));
        }
        self.write(|c| {
            c.execute("UPDATE tags SET color = ?2 WHERE name = ?1", params![name, color])?;
            Ok(())
        })
    }

    /// Tagged mail and the rules that add the tag follow the new name.
    pub fn rename_tag(&self, old: &str, new: &str) -> Result<()> {
        let new = tidy(new)?;
        self.write(|c| {
            c.execute("UPDATE tags SET name = ?2 WHERE name = ?1", params![old, new])
                .map_err(|_| Error::new("You already have a tag with that name"))?;
            Ok(())
        })?;
        self.rules_follow_tag(old, Some(new)).map(drop)
    }

    /// Returns how many rules were turned off because adding this tag was all they did.
    pub fn delete_tag(&self, name: &str) -> Result<usize> {
        self.write(|c| {
            c.execute("DELETE FROM tags WHERE name = ?1", [name])?;
            Ok(())
        })?;
        self.rules_follow_tag(name, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database made by 0.1.2 and earlier must open, keep what it holds and gain tags.
    #[test]
    fn an_older_database_gains_tags_without_losing_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (path, key) = (dir.path().join("mail.db"), "c".repeat(64));
        let old = super::super::connect(&path, &key).expect("connect");
        old.execute_batch(include_str!("schema.sql")).expect("schema");
        old.execute_batch("INSERT INTO dismissed VALUES ('kept'); PRAGMA user_version = 1").expect("old data");
        drop(old);
        for _ in 0..2 {
            let store = Store::open(&path, &key).expect("open");
            assert_eq!(store.create_tag("work").expect("tag"), "work");
            let kept: i64 = store.read(|c| Ok(c.query_row("SELECT count(*) FROM dismissed", [], |r| r.get(0))?)).expect("count");
            assert_eq!((kept, store.tags().expect("tags").len()), (1, 1));
        }
    }
}
