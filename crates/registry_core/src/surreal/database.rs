//! [`Database`]: the queries of the stores, over a connection of the SDK or over plain HTTP.

#[cfg(feature = "surrealdb-http")]
use super::http::HttpDatabase;
use crate::future::{BoxFuture, boxed};
use std::fmt;
use std::future::IntoFuture;
use surrealdb::engine::any::Any;
use surrealdb::types::{SurrealValue, Value, Variables};
use surrealdb::{Error, Surreal};

/// A database to query. Clones share the connection.
#[derive(Clone)]
pub struct Database(Inner);

#[derive(Clone)]
enum Inner {
    /// Shared rather than cloned: a clone of the SDK's connection is a session of its own, which
    /// signs in again.
    Connection(std::sync::Arc<Surreal<Any>>),
    #[cfg(feature = "surrealdb-http")]
    Http(HttpDatabase),
}

impl From<Surreal<Any>> for Database {
    fn from(connection: Surreal<Any>) -> Self {
        Database(Inner::Connection(connection.into()))
    }
}

#[cfg(feature = "surrealdb-http")]
impl From<HttpDatabase> for Database {
    fn from(database: HttpDatabase) -> Self {
        Database(Inner::Http(database))
    }
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Inner::Connection(_) => "Database(connection)",
            #[cfg(feature = "surrealdb-http")]
            Inner::Http(_) => "Database(http)",
        })
    }
}

impl Database {
    /// Runs the statements of `sql` when awaited.
    pub fn query(&self, sql: impl Into<String>) -> Query<'_> {
        Query {
            database: self,
            sql: sql.into(),
            variables: Variables::new(),
        }
    }
}

/// A query to run, by awaiting it.
#[must_use = "a query runs when awaited"]
pub struct Query<'a> {
    database: &'a Database,
    sql: String,
    variables: Variables,
}

impl Query<'_> {
    /// Sets the variable `$name` of the query.
    pub fn bind(mut self, (name, value): (&str, impl SurrealValue)) -> Self {
        self.variables.insert(name.to_owned(), value.into_value());
        self
    }
}

impl<'a> IntoFuture for Query<'a> {
    type Output = Result<Response, Error>;
    type IntoFuture = BoxFuture<'a, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        let Query {
            database,
            sql,
            variables,
        } = self;
        boxed(async move {
            match &database.0 {
                Inner::Connection(connection) => {
                    let mut results = connection.query(sql).bind(variables).await?;
                    let statements = 0..results.num_statements();
                    Ok(Response(statements.map(|i| results.take(i)).collect()))
                }
                #[cfg(feature = "surrealdb-http")]
                Inner::Http(database) => database.query(&sql, &variables).await.map(Response),
            }
        })
    }
}

/// What each statement of a query returned, or why it failed.
#[derive(Debug)]
pub struct Response(pub(super) Vec<Result<Value, Error>>);

impl Response {
    /// Fails with the first error of a statement, if any.
    pub fn check(self) -> Result<Self, Error> {
        let values: Result<Vec<Value>, Error> = self.0.into_iter().collect();
        Ok(Response(values?.into_iter().map(Ok).collect()))
    }

    /// The errors of the statements that failed.
    pub fn into_errors(self) -> impl Iterator<Item = Error> {
        self.0.into_iter().filter_map(Result::err)
    }

    /// Takes what the statement at `index` returned: `Vec<T>` for any number of rows, `Option<T>`
    /// for one at most.
    pub fn take<T: FromRows>(&mut self, index: usize) -> Result<T, Error> {
        let value = match self.0.get_mut(index) {
            Some(result) => std::mem::replace(result, Ok(Value::None))?,
            None => Value::None,
        };
        T::from_rows(match value {
            Value::Array(rows) => rows.into_vec(),
            Value::None | Value::Null => Vec::new(),
            single => vec![single],
        })
    }
}

/// What [`Response::take`] gives.
pub trait FromRows: Sized {
    fn from_rows(rows: Vec<Value>) -> Result<Self, Error>;
}

impl<T: SurrealValue> FromRows for Vec<T> {
    fn from_rows(rows: Vec<Value>) -> Result<Self, Error> {
        rows.into_iter().map(T::from_value).collect()
    }
}

impl<T: SurrealValue> FromRows for Option<T> {
    fn from_rows(mut rows: Vec<Value>) -> Result<Self, Error> {
        if rows.len() > 1 {
            return Err(Error::internal(format!(
                "expected one row at most, not {}",
                rows.len()
            )));
        }
        rows.pop().map(T::from_value).transpose()
    }
}
