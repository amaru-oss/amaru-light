use super::*;
use crate::store::database::tests::Place;
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use tempfile::TempDir;

const VALUE: &str = "ghp_a-value-that-is-easy-to-find";

fn name(name: &str) -> SecretName {
    SecretName::new(name).unwrap()
}

fn value(value: &str) -> SecretValue {
    SecretValue::new(value.to_owned()).unwrap()
}

/// A database, and a folder for its key.
struct Fixture {
    database: Database,
    folder: TempDir,
    _place: Place,
}

impl Fixture {
    async fn new(place: Place) -> Self {
        let database = place.open(&[]).await.unwrap();
        let folder = tempfile::tempdir().unwrap();
        Self {
            database,
            folder,
            _place: place,
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join("secret.key")
    }

    async fn open(&self) -> Result<Secrets> {
        Secrets::open(&self.database, &self.file()).await
    }

    async fn with_two() -> Self {
        let fixture = Self::new(Place::sqlite()).await;
        let secrets = fixture.open().await.unwrap();
        secrets.set(&name("A"), &value("a")).await.unwrap();
        secrets.set(&name("B"), &value("b")).await.unwrap();
        fixture
    }

    /// Open again, as the next start does: both secrets are there, and one
    /// key is left.
    async fn is_whole(&self) -> Key {
        let secrets = self.open().await.unwrap();
        for (key, expected) in [("A", "a"), ("B", "b")] {
            let found = secrets.value(&name(key)).await.unwrap();
            assert_eq!(found, Some(value(expected)), "{key}");
        }
        let keys = secrets.file.read().unwrap().unwrap();
        assert_eq!(keys, std::slice::from_ref(&secrets.key));
        assert_eq!(keys_used(&self.database).await.unwrap(), [secrets.key.id()]);
        // Nothing is left of the files it was written to.
        assert_eq!(self.folder.path().read_dir().unwrap().count(), 1);
        secrets.key
    }
}

async fn keeps_secrets(place: Place) {
    let fixture = Fixture::new(place).await;
    let secrets = fixture.open().await.unwrap();
    assert!(secrets.list().await.unwrap().is_empty());
    secrets.set(&name("B"), &value("old")).await.unwrap();
    secrets.set(&name("B"), &value("new")).await.unwrap();
    secrets.set(&name("A"), &value("é\n")).await.unwrap();
    let secrets = secrets.change_key().await.unwrap();
    let names: Vec<_> = secrets.list().await.unwrap();
    let names: Vec<&str> = names.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["A", "B"]);
    let secrets = fixture.open().await.unwrap();
    let found = secrets.value(&name("A")).await.unwrap();
    assert_eq!(found, Some(value("é\n")));
    let found = secrets.value(&name("B")).await.unwrap();
    assert_eq!(found, Some(value("new")));
    assert!(secrets.delete(&name("B")).await.unwrap());
    assert!(!secrets.delete(&name("B")).await.unwrap());
    assert_eq!(secrets.value(&name("B")).await.unwrap(), None);
    fixture.database.close().await;
}

#[tokio::test]
async fn sqlite_keeps_secrets() {
    keeps_secrets(Place::sqlite()).await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: make test-postgres"]
async fn postgres_keeps_secrets() {
    keeps_secrets(Place::postgres("secrets").await).await;
}

fn has(folder: &Path, value: &str) -> bool {
    let mut files = folder.read_dir().unwrap().map(|e| e.unwrap().path());
    files.any(|file| {
        let bytes = fs::read(file).unwrap();
        bytes.windows(value.len()).any(|w| w == value.as_bytes())
    })
}

#[tokio::test]
async fn no_file_has_the_value() {
    let place = Place::sqlite();
    let Place::Sqlite(dir) = &place else {
        unreachable!()
    };
    let folder = dir.path().to_owned();
    let fixture = Fixture::new(place).await;
    let secrets = fixture.open().await.unwrap();
    secrets
        .set(&name("MARKER_NAME"), &value(VALUE))
        .await
        .unwrap();
    // The log of SQLite has the record now, and the file after the close.
    assert!(folder.join("runtime.db-wal").metadata().unwrap().len() > 0);
    assert!(has(&folder, "MARKER_NAME"));
    assert!(!has(&folder, VALUE) && !has(fixture.folder.path(), VALUE));
    fixture.database.close().await;
    assert!(has(&folder, "MARKER_NAME"));
    assert!(!has(&folder, VALUE));
}

#[tokio::test]
async fn a_value_belongs_to_its_name() {
    let fixture = Fixture::with_two().await;
    let Database::Sqlite { write, .. } = &fixture.database else {
        unreachable!()
    };
    let swap = "UPDATE secrets SET sealed = (SELECT sealed FROM secrets s \
        WHERE s.name <> secrets.name)";
    sqlx::query(swap).execute(write).await.unwrap();
    let secrets = fixture.open().await.unwrap();
    let error = secrets.value(&name("A")).await.unwrap_err().to_string();
    assert!(error.contains("the secret A was changed"), "{error}");
}

#[tokio::test]
async fn a_missing_or_wrong_key_is_named_and_loses_nothing() {
    let fixture = Fixture::with_two().await;
    let kept = fixture.folder.path().join("backup");
    fs::rename(fixture.file(), &kept).unwrap();
    let error = fixture.open().await.unwrap_err().to_string();
    assert!(error.contains("is missing"), "{error}");
    assert!(!fixture.file().exists());

    KeyFile::new(&fixture.file()).create().unwrap();
    let error = fixture.open().await.unwrap_err().to_string();
    assert!(error.contains("has another key"), "{error}");

    fs::write(fixture.file(), "not a key\n").unwrap();
    let error = fixture.open().await.unwrap_err().to_string();
    assert!(error.contains("damaged"), "{error}");

    fs::rename(&kept, fixture.file()).unwrap();
    fixture.is_whole().await;
}

#[tokio::test]
async fn a_lost_key_can_be_given_up() {
    let fixture = Fixture::with_two().await;
    fs::remove_file(fixture.file()).unwrap();
    assert_eq!(Secrets::forget_all(&fixture.database).await.unwrap(), 2);
    let secrets = fixture.open().await.unwrap();
    assert!(secrets.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_the_owner_can_read_the_key() {
    let fixture = Fixture::with_two().await;
    let mode = |mode| {
        fs::set_permissions(fixture.file(), fs::Permissions::from_mode(mode)).unwrap();
    };
    let made = fixture.file().metadata().unwrap().permissions().mode();
    assert_eq!(made & 0o777, 0o600);
    mode(0o640);
    let error = fixture.open().await.unwrap_err().to_string();
    assert!(error.contains("chmod 600"), "{error}");
    mode(0o400);
    fixture.open().await.unwrap();
}

/// The steps of `change_key`, with the end of the process after each one.
#[tokio::test]
async fn a_change_of_the_key_can_stop_after_each_step() {
    let fixture = Fixture::with_two().await;
    let mut old = fixture.is_whole().await;

    // Both keys are on the disk, and every record has the old one.
    let keys = fixture.open().await.unwrap().begin_change().unwrap();
    assert_eq!(keys_used(&fixture.database).await.unwrap(), [old.id()]);
    // A look opens them all, and leaves the rest of the change to the start.
    let look = Secrets::look(&fixture.database, &fixture.file()).await;
    let found = look.unwrap().value(&name("A")).await.unwrap();
    assert_eq!(found, Some(value("a")));
    assert_eq!(keys_used(&fixture.database).await.unwrap(), [old.id()]);
    let new = fixture.is_whole().await;
    assert_eq!(new, keys[0]);
    old = new;

    // Every record has the new key, and the old one is still in the file.
    let keys = fixture.open().await.unwrap().begin_change().unwrap();
    seal_again(&fixture.database, &keys).await.unwrap();
    assert_eq!(keys_used(&fixture.database).await.unwrap(), [keys[0].id()]);
    let new = fixture.is_whole().await;
    assert_ne!(new, old);

    let changed = fixture.open().await.unwrap().change_key().await.unwrap();
    assert_eq!(fixture.is_whole().await, changed.key);
    assert_ne!(changed.key, new);
}

/// Two keys in the file would make every start fail on the same record.
#[tokio::test]
async fn a_damaged_record_stops_the_change_before_it_starts() {
    let fixture = Fixture::with_two().await;
    let Database::Sqlite { write, .. } = &fixture.database else {
        unreachable!()
    };
    sqlx::query("UPDATE secrets SET sealed = x'00' WHERE name = 'B'")
        .execute(write)
        .await
        .unwrap();
    let secrets = fixture.open().await.unwrap();
    let error = secrets.change_key().await.unwrap_err().to_string();
    assert!(error.contains("the secret B was changed"), "{error}");

    // The next start works, and the one secret can be set again.
    let secrets = fixture.open().await.unwrap();
    let found = secrets.value(&name("A")).await.unwrap();
    assert_eq!(found, Some(value("a")));
    secrets.set(&name("B"), &value("b")).await.unwrap();
    secrets.change_key().await.unwrap();
    fixture.is_whole().await;
}

#[tokio::test]
async fn a_damaged_key_file_can_be_given_up() {
    let fixture = Fixture::with_two().await;
    fs::write(fixture.file(), "").unwrap();
    let error = fixture.open().await.unwrap_err().to_string();
    assert!(error.contains("delete the file and run"), "{error}");
    fs::remove_file(fixture.file()).unwrap();
    Secrets::forget_all(&fixture.database).await.unwrap();
    fixture.open().await.unwrap();
}

#[tokio::test]
async fn a_change_leaves_no_other_file_with_a_key() {
    let fixture = Fixture::with_two().await;
    let secrets = fixture.open().await.unwrap();
    let place = |name: &str| fixture.folder.path().join(name);
    // One that a killed process left, and one that a person made.
    fs::copy(fixture.file(), place("secret.key.17.next")).unwrap();
    fs::copy(fixture.file(), place("secret.key.2026")).unwrap();
    secrets.change_key().await.unwrap();
    assert!(!place("secret.key.17.next").exists());
    fs::remove_file(place("secret.key.2026")).unwrap();
    fixture.is_whole().await;
}

#[test]
fn a_file_that_cannot_be_replaced_leaves_no_key_behind() {
    let dir = tempfile::tempdir().unwrap();
    // Like a file that is mounted into a container, a folder stays in place.
    let file = dir.path().join("secret.key");
    fs::create_dir(&file).unwrap();
    let error = KeyFile::new(&file).replace(&[Key::random().unwrap()]);
    let error = error.unwrap_err().to_string();
    assert!(error.contains("cannot replace"), "{error}");
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
}

#[tokio::test]
async fn a_change_follows_a_link_to_the_key() {
    let fixture = Fixture::with_two().await;
    let elsewhere = tempfile::tempdir().unwrap();
    let real = elsewhere.path().join("runtime.key");
    fs::copy(fixture.file(), &real).unwrap();
    fs::remove_file(fixture.file()).unwrap();
    std::os::unix::fs::symlink(&real, fixture.file()).unwrap();
    let old = fs::read_to_string(&real).unwrap();
    let secrets = fixture.open().await.unwrap();
    secrets.change_key().await.unwrap();
    assert!(fixture.file().is_symlink());
    assert_ne!(fs::read_to_string(&real).unwrap(), old);
    assert_eq!(elsewhere.path().read_dir().unwrap().count(), 1);
    fixture.is_whole().await;
}
