//! An application can add the provider and still reach its database.

mod support;

use laravel::db::{self, AssertSqlSafe};

support::on_each_database! {
    an_application_with_the_provider_reaches_its_database
}

async fn an_application_with_the_provider_reaches_its_database() -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe("select 1".to_owned()))
        .statement()
        .await?;

    Ok(())
}
