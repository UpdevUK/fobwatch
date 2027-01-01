use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fobwatch_servers", |table| {
            table.id();
            table.string("name").length(100).unique();
            table.timestamp("last_seen_at");
        })
        .await
}
