use laravel::db::Transaction;

// Beside the runs, so that a list of them doesn't load megabytes of output.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fobwatch_run_output", |table| {
            table.id();
            table
                .foreign_id("run_id")
                .unique()
                .references("fobwatch_runs")
                .cascade_on_delete();
            table.long_text("output");
            table.boolean("truncated").default(false);
        })
        .await
}
