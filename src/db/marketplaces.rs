//! The marketplaces, with what was last read of each: see
//! `crate::plugins::market`.

use super::{
    Store,
    agents::{found, json},
    now,
};
use crate::{
    agents::InUse,
    plugins::market::{DEFAULT, Index, Marketplace},
};
use anyhow::{Context, Result, bail};
use rusqlite::{OptionalExtension, params};

const COLUMNS: &str = "SELECT repo, plugins, read_at, error FROM marketplaces";

type Row = (String, Option<String>, Option<String>, Option<String>);

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
}

fn marketplace((repo, plugins, read_at, error): Row) -> Result<Marketplace> {
    let index = plugins.map(|text| serde_json::from_str(&text)).transpose();
    Ok(Marketplace {
        default: repo.eq_ignore_ascii_case(DEFAULT),
        index: index
            .with_context(|| format!("corrupt index of {repo}"))?
            .unwrap_or_default(),
        repo,
        read_at,
        error,
    })
}

impl Store {
    /// The marketplaces, in the order they were added.
    pub fn marketplaces(&self) -> Result<Vec<Marketplace>> {
        self.with(|c| {
            let mut stmt = c.prepare(&format!("{COLUMNS} ORDER BY rowid"))?;
            let rows = stmt.query_map([], row)?;
            rows.map(|r| marketplace(r?)).collect()
        })
    }

    pub fn marketplace(&self, repo: &str) -> Result<Option<Marketplace>> {
        let sql = format!("{COLUMNS} WHERE repo = ?1");
        self.with(|c| {
            let found = c.query_row(&sql, [repo], row).optional()?;
            found.map(marketplace).transpose()
        })
    }

    /// Add a marketplace with the index that was read of it.
    pub fn add_marketplace(&self, repo: &str, index: &Index) -> Result<()> {
        let sql = "INSERT INTO marketplaces (repo, plugins, read_at, tried_at, created_at)
                   VALUES (?1, ?2, ?3, ?3, ?3) ON CONFLICT (repo) DO NOTHING";
        self.write(|c| {
            if c.execute(sql, params![repo, json(index)?, now()])? == 0 {
                bail!(InUse(format!("{repo} is already one of the marketplaces")));
            }
            Ok(())
        })
    }

    /// The marketplaces that nobody tried to read since `before`, an RFC 3339
    /// time. The caller reads them now: they are not named again until then.
    /// One whose first try has had no result since `cut_off` is named too: the
    /// daemon stopped during it.
    pub fn marketplaces_to_read(&self, before: &str, cut_off: &str) -> Result<Vec<String>> {
        let sql = "UPDATE marketplaces SET tried_at = ?3
                   WHERE tried_at IS NULL OR tried_at < ?1
                      OR (read_at IS NULL AND error IS NULL AND tried_at < ?2)
                   RETURNING repo";
        self.write(|c| {
            let mut stmt = c.prepare(sql)?;
            let rows = stmt.query_map(params![before, cut_off, now()], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Keep what a marketplace offers now, or why it could not be read, which
    /// leaves the index as it was. Nothing when it was removed meanwhile.
    pub fn marketplace_read(&self, repo: &str, read: &Result<Index, String>) -> Result<()> {
        let sql = "UPDATE marketplaces SET tried_at = ?2, error = ?3,
                       plugins = COALESCE(?4, plugins),
                       read_at = CASE WHEN ?4 IS NULL THEN read_at ELSE ?2 END
                   WHERE repo = ?1";
        let index = read.as_ref().ok().map(json).transpose()?;
        let error = read.as_ref().err();
        self.write(|c| {
            c.execute(sql, params![repo, now(), error, index])?;
            Ok(())
        })
    }

    /// Forget a marketplace. What was installed from it stays.
    pub fn remove_marketplace(&self, repo: &str) -> Result<()> {
        self.write(|c| {
            let changed = c.execute("DELETE FROM marketplaces WHERE repo = ?1", [repo])?;
            found(changed, "marketplace", repo)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::plugin_offer;
    use serde_json::json;

    fn index() -> Index {
        serde_json::from_value(json!({"plugins": [plugin_offer("1.0.0")], "problems": []})).unwrap()
    }

    #[test]
    fn keeps_what_was_read_when_a_later_try_fails() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).unwrap();
        let all = store.marketplaces().unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].default && all[0].read_at.is_none());
        store.add_marketplace("Acme/plugins", &index()).unwrap();
        let again = store.add_marketplace("acme/plugins", &index());
        assert!(again.unwrap_err().is::<InUse>());
        let gone = Err("no such repository".to_owned());
        store.marketplace_read("acme/Plugins", &gone).unwrap();
        let acme = store.marketplace("acme/plugins").unwrap().unwrap();
        assert_eq!(
            (&acme.index, acme.repo.as_str()),
            (&index(), "Acme/plugins")
        );
        assert_eq!(acme.error, gone.err());
        assert!(acme.read_at.is_some() && !acme.default);
        store
            .marketplace_read("acme/plugins", &Ok(Index::default()))
            .unwrap();
        let acme = store.marketplace("acme/plugins").unwrap().unwrap();
        assert_eq!((acme.index, acme.error), (Index::default(), None));
        store.remove_marketplace("acme/plugins").unwrap();
        assert!(store.remove_marketplace("acme/plugins").is_err());
        assert_eq!(store.marketplaces().unwrap(), all);
    }

    #[test]
    fn names_a_marketplace_to_read_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).unwrap();
        let start = now();
        store.add_marketplace("acme/plugins", &index()).unwrap();
        // It was read when it was added; the default one never was.
        assert_eq!(
            store.marketplaces_to_read(&start, &start).unwrap(),
            [DEFAULT]
        );
        assert!(
            store
                .marketplaces_to_read(&start, &start)
                .unwrap()
                .is_empty()
        );
        let all = store.marketplaces_to_read(&now(), &start).unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn names_a_marketplace_again_whose_first_try_was_cut_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite")).unwrap();
        let start = now();
        store.add_marketplace("acme/plugins", &index()).unwrap();
        assert_eq!(
            store.marketplaces_to_read(&start, &start).unwrap(),
            [DEFAULT]
        );
        // The daemon stopped here, before the try had a result.
        assert_eq!(
            store.marketplaces_to_read(&start, &now()).unwrap(),
            [DEFAULT]
        );
        // A failure is a result: it waits as long as any other.
        let failed = Err("no such repository".to_owned());
        store.marketplace_read(DEFAULT, &failed).unwrap();
        assert!(
            store
                .marketplaces_to_read(&start, &now())
                .unwrap()
                .is_empty()
        );
    }
}
