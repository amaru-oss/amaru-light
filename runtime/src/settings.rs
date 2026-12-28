//! The settings file: only what is needed to start. Everything else will be
//! a record in the store.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use sqlx::postgres::PgConnectOptions;
use std::{
    env, fmt,
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf, absolute},
};

/// Not 8765 or 8080, which Amaru Light and its Wanaku use: both programs can
/// run on one machine.
const PORT: u16 = 8775;

/// The settings file, `examples/amaru-runtime.yaml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SettingsFile {
    state_dir: Option<PathBuf>,
    listen: Option<SocketAddr>,
    names: Vec<String>,
    database: DatabaseKind,
    engine: Engine,
}

/// The environment variable with the address of the PostgreSQL database. It is
/// not in the file, as it can hold a password.
pub const DATABASE_URL_ENV: &str = "AMARU_RUNTIME_DATABASE_URL";

/// The environment variable that puts the key of the secrets in another file
/// than `secret.key` in the state folder.
pub const KEY_FILE_ENV: &str = "AMARU_RUNTIME_KEY_FILE";

/// Where the records are kept.
#[derive(Clone, Debug)]
pub enum Database {
    /// A file in the state folder.
    Sqlite,
    Postgres(DatabaseAddress),
}

/// Where a PostgreSQL database is, and how to sign in there.
#[derive(Clone)]
pub struct DatabaseAddress(Box<PgConnectOptions>);

impl DatabaseAddress {
    pub fn options(&self) -> &PgConnectOptions {
        &self.0
    }
}

impl fmt::Debug for DatabaseAddress {
    /// Without the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PostgreSQL at {}", self.0.get_host())
    }
}

/// The setting `database`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DatabaseKind {
    #[default]
    Sqlite,
    Postgres,
}

impl DatabaseKind {
    /// The database, at `url` when it is PostgreSQL.
    fn at(self, url: Option<String>) -> Result<Database> {
        match (self, url) {
            (Self::Sqlite, _) => Ok(Database::Sqlite),
            (Self::Postgres, None) => {
                bail!("database is `postgres`: set {DATABASE_URL_ENV} to its address")
            }
            (Self::Postgres, Some(url)) => match url.parse::<PgConnectOptions>() {
                Ok(options) => Ok(Database::Postgres(DatabaseAddress(Box::new(options)))),
                // Without the reason, which can repeat a part of the address.
                Err(_) => bail!("{DATABASE_URL_ENV} is not like postgres://user@host/name"),
            },
        }
    }
}

impl<'de> Deserialize<'de> for DatabaseKind {
    /// By hand, as the usual error repeats the value: the address of a
    /// database can hold its password.
    fn deserialize<D: Deserializer<'de>>(value: D) -> Result<Self, D::Error> {
        match serde_yaml::Value::deserialize(value)?.as_str() {
            Some("sqlite") => Ok(Self::Sqlite),
            Some("postgres") => Ok(Self::Postgres),
            _ => Err(D::Error::custom(format!(
                "database is `sqlite` or `postgres`; the address of PostgreSQL goes in \
                 {DATABASE_URL_ENV}"
            ))),
        }
    }
}

/// The container engine that runs the work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// Podman when it is there, or else Docker.
    #[default]
    Auto,
    Podman,
    Docker,
}

/// The settings, with the defaults filled in.
#[derive(Clone, Debug)]
pub struct Settings {
    /// Always absolute.
    pub state_dir: PathBuf,
    pub listen: SocketAddr,
    /// The names that a browser may reach the API by, besides `localhost`.
    pub names: Vec<String>,
    pub database: Database,
    pub engine: Engine,
    /// The file with the key of the secrets, always absolute. It is not in the
    /// database, so that a copy of the database gives no secret away.
    pub key_file: PathBuf,
}

impl Settings {
    /// Read `file`, or take the defaults without one. A relative `state_dir`
    /// is relative to the file's folder.
    pub fn load(file: Option<&Path>) -> Result<Self> {
        let Some(file) = file else {
            return Self::from_file(SettingsFile::default(), Path::new(""));
        };
        let read = || {
            let text = std::fs::read_to_string(file)?;
            Self::from_file(parse(&text)?, file.parent().unwrap_or(Path::new("")))
        };
        read().with_context(|| format!("settings file {}", file.display()))
    }

    fn from_file(file: SettingsFile, folder: &Path) -> Result<Self> {
        let state_dir = match file.state_dir {
            Some(dir) => folder.join(dir),
            None => default_state_dir(|name| env::var_os(name).map(PathBuf::from))?,
        };
        // A child process gets another working directory, where a relative
        // path would name another folder.
        let state_dir = absolute(state_dir)?;
        let key_file = env::var_os(KEY_FILE_ENV).filter(|path| !path.is_empty());
        Ok(Self {
            key_file: match key_file {
                Some(path) => absolute(path)?,
                None => state_dir.join("secret.key"),
            },
            state_dir,
            listen: file
                .listen
                .unwrap_or_else(|| (Ipv4Addr::LOCALHOST, PORT).into()),
            names: valid_names(file.names)?,
            database: file.database.at(env::var(DATABASE_URL_ENV)
                .ok()
                .filter(|url| !url.is_empty()))?,
            engine: file.engine,
        })
    }
}

/// A name with a scheme or a port would never match.
fn valid_names(names: Vec<String>) -> Result<Vec<String>> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
    for name in &names {
        if name.is_empty() || !name.chars().all(allowed) {
            bail!("names: {name:?} is not a host name; leave out the scheme and the port");
        }
    }
    Ok(names)
}

fn parse(text: &str) -> Result<SettingsFile> {
    // A file with comments only is empty, and means the defaults.
    let file: Option<SettingsFile> = serde_yaml::from_str(text)?;
    Ok(file.unwrap_or_default())
}

/// `amaru-runtime` in the user's state folder.
fn default_state_dir(var: impl Fn(&str) -> Option<PathBuf>) -> Result<PathBuf> {
    // The specification says to ignore a relative XDG_STATE_HOME.
    let base = var("XDG_STATE_HOME")
        .filter(|dir| dir.is_absolute())
        .or_else(|| var("HOME").map(|home| home.join(".local/state")))
        .context("set state_dir: neither XDG_STATE_HOME nor HOME says where the state goes")?;
    Ok(base.join("amaru-runtime"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_file_has_the_defaults() {
        let example = include_str!("../../examples/amaru-runtime.yaml");
        assert_eq!(parse(example).unwrap(), SettingsFile::default());
        // Without the comment signs, each setting is one that is read.
        let settings: Vec<&str> = example
            .lines()
            .filter_map(|line| line.strip_prefix("#"))
            .filter(|line| !line.starts_with(' '))
            .collect();
        assert_eq!(settings.len(), 5, "{settings:?}");
        let file = parse(&settings.join("\n")).unwrap();
        let read = Settings::from_file(file, Path::new("/")).unwrap();
        assert_eq!(read.listen, SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)));
        assert!(matches!(read.database, Database::Sqlite));
        assert_eq!(read.engine, Engine::default());
    }

    #[test]
    fn a_setting_it_does_not_know_is_an_error() {
        let error = parse("listen: 127.0.0.1:1\nmax_parallel: 2").unwrap_err();
        assert!(error.to_string().contains("max_parallel"), "{error}");
        assert!(parse("listen: localhost").is_err());
        assert!(parse("engine: lxc").is_err());
    }

    #[test]
    fn a_name_has_no_scheme_and_no_port() {
        let read = |name: &str| {
            let file = parse(&format!("state_dir: /s\nnames: [\"{name}\"]")).unwrap();
            Settings::from_file(file, Path::new("/"))
        };
        assert_eq!(
            read("Amaru.example.org").unwrap().names,
            ["Amaru.example.org"]
        );
        for name in [
            "",
            "amaru.example.org:443",
            "https://amaru.example.org",
            "a b",
        ] {
            assert!(
                read(name).unwrap_err().to_string().contains("host name"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_error_about_a_database_does_not_repeat_its_address() {
        let error = parse("database: postgres://me:hush@db/amaru").unwrap_err();
        assert!(!format!("{error:#} {error:?}").contains("hush"), "{error}");
        assert!(error.to_string().contains("sqlite"), "{error}");
    }

    #[test]
    fn postgres_needs_an_address_and_never_shows_its_password() {
        let kind = parse("database: postgres").unwrap().database;
        let missing = kind.at(None).unwrap_err().to_string();
        assert!(missing.contains(DATABASE_URL_ENV), "{missing}");
        let bad = kind.at(Some("postgres://me:hush@db:port/x".into()));
        assert!(!format!("{:?}", bad.unwrap_err()).contains("hush"));
        let good = kind.at(Some("postgres://me:hush@db/x".into())).unwrap();
        assert_eq!(format!("{good:?}"), "Postgres(PostgreSQL at db)");
    }

    #[test]
    fn a_relative_state_folder_becomes_absolute() {
        let file = parse("state_dir: state").unwrap();
        let read = Settings::from_file(file, Path::new("conf")).unwrap();
        let expected = env::current_dir().unwrap().join("conf/state");
        assert_eq!(read.state_dir, expected);
    }

    #[test]
    fn the_default_state_folder_is_the_users() {
        let with = |xdg: Option<&str>, home: Option<&str>| {
            let (xdg, home) = (xdg.map(PathBuf::from), home.map(PathBuf::from));
            default_state_dir(|name| match name {
                "HOME" => home.clone(),
                _ => xdg.clone(),
            })
        };
        let of_home = Path::new("/h/.local/state/amaru-runtime");
        assert_eq!(with(None, Some("/h")).unwrap(), of_home);
        assert_eq!(with(Some("relative"), Some("/h")).unwrap(), of_home);
        let given = with(Some("/x"), Some("/h")).unwrap();
        assert_eq!(given, Path::new("/x/amaru-runtime"));
        assert!(with(None, None).is_err());
    }
}
