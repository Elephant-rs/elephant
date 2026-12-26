use std::future::Future;

use crate::client::Connection;
use crate::decode::Row;
use crate::error::Error;
use crate::pool::{Database, PooledConnection};
use crate::postgres::CompiledQuery;
use crate::transaction::{Savepoint, Transaction};

use super::stream::Session;

pub(crate) mod sealed {
    use super::*;

    pub trait Executor {
        fn fetch(
            self,
            query: &CompiledQuery,
        ) -> impl Future<Output = Result<Vec<Row>, Error>> + Send;

        fn execute(self, query: &CompiledQuery) -> impl Future<Output = Result<u64, Error>> + Send;

        /// The session a stream reads from, held for the stream's life.
        fn session<'a>(self) -> impl Future<Output = Result<Session<'a>, Error>> + Send
        where
            Self: 'a;
    }
}

/// Somewhere a compiled query can run: `&Database`, `&mut Connection`,
/// `&mut PooledConnection`, `&mut Transaction` or `&mut Savepoint`.
///
/// `&Database` borrows a pooled connection for each statement. The others
/// run on their own session, so consecutive statements share it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot execute queries",
    note = "pass `&database`, `&mut connection`, `&mut transaction` or `&mut savepoint`"
)]
pub trait Executor: sealed::Executor {}

impl sealed::Executor for &Database {
    async fn fetch(self, query: &CompiledQuery) -> Result<Vec<Row>, Error> {
        self.acquire().await?.query(query).await
    }

    async fn execute(self, query: &CompiledQuery) -> Result<u64, Error> {
        self.acquire().await?.execute(query).await
    }

    async fn session<'a>(self) -> Result<Session<'a>, Error>
    where
        Self: 'a,
    {
        Ok(Session::Pooled(Box::new(self.acquire().await?)))
    }
}

impl Executor for &Database {}

macro_rules! session_executor {
    ($($type:ty => |$session:ident| $connection:expr),+ $(,)?) => {
        $(
            impl sealed::Executor for $type {
                fn fetch(
                    self,
                    query: &CompiledQuery,
                ) -> impl Future<Output = Result<Vec<Row>, Error>> + Send {
                    let $session = self;
                    $connection.query(query)
                }

                fn execute(
                    self,
                    query: &CompiledQuery,
                ) -> impl Future<Output = Result<u64, Error>> + Send {
                    let $session = self;
                    $connection.execute(query)
                }

                fn session<'a>(self) -> impl Future<Output = Result<Session<'a>, Error>> + Send
                where
                    Self: 'a,
                {
                    let $session = self;
                    std::future::ready(Ok(Session::Borrowed($connection)))
                }
            }

            impl Executor for $type {}
        )+
    };
}

session_executor!(
    &mut Connection => |session| session,
    &mut PooledConnection => |session| &mut **session,
    &mut Transaction<'_> => |session| session.connection(),
    &mut Savepoint<'_> => |session| session.connection(),
);
