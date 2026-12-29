//! The cached copy of the hosts' data, which lets a chat show before its host has answered.
//!
//! Losing it costs a slower first paint and nothing else, so a damaged file is replaced.

use super::paths;
use crate::{NativePaseoReplicaDatabaseEvents, NativePaseoReplicaDatabaseSpec};
use rn_gpui_module::{ModuleError, Value};
use rusqlite::{types, Connection, ErrorCode, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

pub struct PaseoReplicaDatabase {
    path: PathBuf,
    writer: Mutex<Option<Connection>>,
    reader: Mutex<Option<Connection>>,
}

impl NativePaseoReplicaDatabaseSpec for PaseoReplicaDatabase {
    fn new(_events: NativePaseoReplicaDatabaseEvents) -> Self {
        Self::at(paths::replica_database())
    }

    async fn execute(&self, statements: Value) -> Result<Value, ModuleError> {
        let statements = parse_statements(statements)?;
        let mut writer = lock(&self.writer);
        let database = match writer.take() {
            Some(database) => writer.insert(database),
            None => writer.insert(open_writer(&self.path)?),
        };
        run_statements(database, &statements).map_err(|error| {
            if !database.is_autocommit() {
                let _ = database.execute_batch("ROLLBACK");
            }
            error
        })
    }

    fn read(&self, sql: String, values: Value) -> Result<Value, ModuleError> {
        let mut reader = lock(&self.reader);
        let database = match reader.take() {
            Some(database) => reader.insert(database),
            None => reader.insert(open_reader(&self.path)?),
        };
        query(database, &sql, &parse_values(values)?)
    }

    async fn close(&self) -> Result<(), ModuleError> {
        lock(&self.reader).take();
        lock(&self.writer).take();
        Ok(())
    }
}

impl PaseoReplicaDatabase {
    fn at(path: PathBuf) -> Self {
        Self {
            path,
            writer: Mutex::new(None),
            reader: Mutex::new(None),
        }
    }
}

fn lock(connection: &Mutex<Option<Connection>>) -> MutexGuard<'_, Option<Connection>> {
    connection.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failure(error: impl std::fmt::Display) -> ModuleError {
    ModuleError::new(error.to_string())
}

fn open_writer(path: &Path) -> Result<Connection, ModuleError> {
    std::fs::create_dir_all(path.parent().expect("a file in a folder")).map_err(failure)?;
    match configured_writer(path) {
        Err(error)
            if matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
            ) =>
        {
            for suffix in ["", "-wal", "-shm"] {
                let mut file = path.as_os_str().to_owned();
                file.push(suffix);
                let _ = std::fs::remove_file(file);
            }
            configured_writer(path)
        }
        result => result,
    }
    .map_err(failure)
}

fn configured_writer(path: &Path) -> rusqlite::Result<Connection> {
    let database = Connection::open(path)?;
    database.busy_timeout(Duration::from_secs(5))?;
    // A crash of the computer may lose the last writes but not damage the file.
    database.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    Ok(database)
}

fn open_reader(path: &Path) -> Result<Connection, ModuleError> {
    let database = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(failure)?;
    // The calling thread draws the app. It does without the cache rather than wait.
    database
        .busy_timeout(Duration::from_millis(50))
        .map_err(failure)?;
    Ok(database)
}

/// Statements with null for values are a batch.
type Statement = (String, Option<Vec<types::Value>>);

fn parse_statements(statements: Value) -> Result<Vec<Statement>, ModuleError> {
    let malformed = || ModuleError::new("A statement is [sql, values]");
    let Value::Array(statements) = statements else {
        return Err(malformed());
    };
    statements
        .into_iter()
        .map(|statement| {
            let Value::Array(parts) = statement else {
                return Err(malformed());
            };
            let [sql, values]: [Value; 2] = parts.try_into().map_err(|_| malformed())?;
            let Value::String(sql) = sql else {
                return Err(malformed());
            };
            let values = match values {
                Value::Null => None,
                values => Some(parse_values(values)?),
            };
            Ok((sql, values))
        })
        .collect()
}

fn parse_values(values: Value) -> Result<Vec<types::Value>, ModuleError> {
    let Value::Array(values) = values else {
        return Err(ModuleError::new("The values of a statement are an array"));
    };
    values
        .into_iter()
        .map(|value| match value {
            Value::Null => Ok(types::Value::Null),
            Value::String(text) => Ok(types::Value::Text(text)),
            Value::Bool(value) => Ok(types::Value::Integer(value.into())),
            Value::Number(number) if number.fract() == 0.0 && number.abs() < 2f64.powi(53) => {
                Ok(types::Value::Integer(number as i64))
            }
            Value::Number(number) => Ok(types::Value::Real(number)),
            other => Err(ModuleError::new(format!(
                "The replica database cannot store {}",
                other.type_name()
            ))),
        })
        .collect()
}

fn run_statements(database: &Connection, statements: &[Statement]) -> Result<Value, ModuleError> {
    let mut rows = Value::Array(Vec::new());
    for (sql, values) in statements {
        rows = match values {
            Some(values) => query(database, sql, values)?,
            None => {
                database.execute_batch(sql).map_err(failure)?;
                Value::Array(Vec::new())
            }
        };
    }
    Ok(rows)
}

fn query(database: &Connection, sql: &str, values: &[types::Value]) -> Result<Value, ModuleError> {
    let mut statement = database.prepare_cached(sql).map_err(failure)?;
    let names: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut rows = statement
        .query(rusqlite::params_from_iter(values))
        .map_err(failure)?;
    let mut result = Vec::new();
    while let Some(row) = rows.next().map_err(failure)? {
        let mut object = Vec::with_capacity(names.len());
        for (index, name) in names.iter().enumerate() {
            let value = match row.get_ref(index).map_err(failure)? {
                types::ValueRef::Null => Value::Null,
                types::ValueRef::Integer(number) => Value::Number(number as f64),
                types::ValueRef::Real(number) => Value::Number(number),
                types::ValueRef::Text(text) => {
                    Value::String(String::from_utf8_lossy(text).into_owned())
                }
                types::ValueRef::Blob(_) => {
                    return Err(ModuleError::new(
                        "The replica database has no columns of bytes",
                    ))
                }
            };
            object.push((name.clone(), value));
        }
        result.push(Value::Object(object));
    }
    Ok(Value::Array(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    fn text(value: &str) -> Value {
        Value::String(value.into())
    }

    fn batch(sql: &str) -> Value {
        Value::Array(vec![text(sql), Value::Null])
    }

    fn statement(sql: &str, values: Vec<Value>) -> Value {
        Value::Array(vec![text(sql), Value::Array(values)])
    }

    fn insert(key: &str, value: Value) -> Value {
        statement("INSERT INTO rows VALUES (?, ?)", vec![text(key), value])
    }

    fn database(folder: &tempfile::TempDir) -> PaseoReplicaDatabase {
        let database = PaseoReplicaDatabase::at(folder.path().join("app/replica.db"));
        execute(
            &database,
            vec![batch(
                "CREATE TABLE IF NOT EXISTS rows (key TEXT PRIMARY KEY, value)",
            )],
        )
        .unwrap();
        database
    }

    fn execute(database: &PaseoReplicaDatabase, all: Vec<Value>) -> Result<Value, ModuleError> {
        block_on(database.execute(Value::Array(all)))
    }

    fn rows(database: &PaseoReplicaDatabase) -> String {
        format!(
            "{:?}",
            database
                .read(
                    "SELECT * FROM rows ORDER BY key".into(),
                    Value::Array(vec![])
                )
                .unwrap()
        )
    }

    #[test]
    fn values_come_back_as_they_were_written() {
        let folder = tempfile::tempdir().unwrap();
        let database = database(&folder);
        execute(
            &database,
            vec![
                insert("a", text("quoted ' 한국어")),
                insert("b", Value::Null),
                insert("c", Value::Number(7.0)),
                insert("d", Value::Number(1.5)),
            ],
        )
        .unwrap();
        let expected =
            "Array([Object([(\"key\", String(\"a\")), (\"value\", String(\"quoted ' 한국어\"))]), \
             Object([(\"key\", String(\"b\")), (\"value\", Null)]), \
             Object([(\"key\", String(\"c\")), (\"value\", Number(7.0))]), \
             Object([(\"key\", String(\"d\")), (\"value\", Number(1.5))])])";
        assert_eq!(rows(&database), expected);
        let last = execute(
            &database,
            vec![
                batch("DELETE FROM rows WHERE key = 'a'"),
                statement("SELECT count(*) AS n FROM rows", vec![]),
            ],
        )
        .unwrap();
        assert_eq!(
            format!("{last:?}"),
            "Array([Object([(\"n\", Number(3.0))])])"
        );
    }

    #[test]
    fn a_reader_sees_what_is_committed_while_a_transaction_is_open() {
        let folder = tempfile::tempdir().unwrap();
        let database = database(&folder);
        execute(&database, vec![insert("a", Value::Null)]).unwrap();
        let before = rows(&database);
        execute(
            &database,
            vec![batch("BEGIN IMMEDIATE"), insert("b", Value::Null)],
        )
        .unwrap();
        assert_eq!(rows(&database), before);
        execute(&database, vec![batch("COMMIT")]).unwrap();
        assert_ne!(rows(&database), before);
        assert!(database
            .read("DELETE FROM rows".into(), Value::Array(vec![]))
            .is_err());
    }

    #[test]
    fn a_transaction_that_fails_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let database = database(&folder);
        execute(&database, vec![insert("a", Value::Null)]).unwrap();
        let before = rows(&database);
        assert!(execute(
            &database,
            vec![
                batch("BEGIN IMMEDIATE"),
                insert("b", Value::Null),
                insert("a", Value::Null),
                batch("COMMIT"),
            ],
        )
        .is_err());
        assert_eq!(rows(&database), before);
        execute(&database, vec![insert("c", Value::Null)]).unwrap();
    }

    #[test]
    fn a_damaged_file_is_replaced_and_a_closed_database_opens_again() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("app")).unwrap();
        std::fs::write(
            folder.path().join("app/replica.db"),
            "not a database".repeat(100),
        )
        .unwrap();
        let database = database(&folder);
        execute(&database, vec![insert("a", Value::Null)]).unwrap();
        let before = rows(&database);
        block_on(database.close()).unwrap();
        assert_eq!(rows(&database), before);
    }
}
