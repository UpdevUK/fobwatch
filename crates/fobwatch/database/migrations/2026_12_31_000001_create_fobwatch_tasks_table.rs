use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fobwatch_tasks", |table| {
            table.id();
            // The same task has the same one in every environment. Import and export find it by that.
            table.uuid("uuid").unique();
            table.string("description");
            table.string("command");
            // Encrypted, like the Slack webhook URL. An argument can be a password.
            table.long_text("arguments").nullable();
            table.json("timing");
            table.string("timezone").length(64);
            table.boolean("enabled").default(true);
            table.boolean("prevent_overlap").default(false);
            table.boolean("every_server").default(false);
            table.integer("time_limit_minutes").nullable();
            table.integer("keep_runs").nullable();
            table.integer("keep_days").nullable();
            table.string("notify_on").length(32);
            table.string("email").nullable();
            table.string("phone").length(32).nullable();
            table.text("slack_webhook").nullable();
            table.string("created_by_id").nullable();
            table.string("created_by_name").nullable();
            table.string("updated_by_id").nullable();
            table.string("updated_by_name").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");
        })
        .await
}
