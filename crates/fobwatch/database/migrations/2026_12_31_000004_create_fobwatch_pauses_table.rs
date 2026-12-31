use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fobwatch_pauses", |table| {
            table.id();
            table.timestamp("paused_at");
            // None if it lasts until somebody resumes.
            table.timestamp("until").nullable();
            table.timestamp("resumed_at").nullable();
            table.string("paused_by_id").nullable();
            table.string("paused_by_name").nullable();
            table.string("resumed_by_id").nullable();
            table.string("resumed_by_name").nullable();
        })
        .await
}
