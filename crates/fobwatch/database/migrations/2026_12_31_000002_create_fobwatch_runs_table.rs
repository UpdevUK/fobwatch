use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("fobwatch_runs", |table| {
            table.id();
            // None for a command that was run once without a task.
            table
                .foreign_id("task_id")
                .nullable()
                .references("fobwatch_tasks")
                .cascade_on_delete();
            table.string("kind").length(16);
            table.string("command");
            table.long_text("arguments").nullable();
            // For people: the whole line, without the secrets.
            table.long_text("command_line");
            table.integer("time_limit_minutes").nullable();

            table.timestamp("due_at").nullable();
            // The server's name if the task runs on each server, and empty otherwise.
            table.string("server_key").length(100).default("");
            table.string("status").length(16);
            table.text("reason").nullable();

            // Set while it runs, if the task doesn't allow a second run beside it.
            table.string("active_key").length(150).nullable().unique();
            table.string("server").length(100).nullable();
            // The process that runs it, the attempt to start it, and the signs of life since.
            table.string("owner").length(36).nullable();
            table.string("claim").length(36).nullable();
            table.big_integer("beats").default(0);

            table.string("requested_by_id").nullable();
            table.string("requested_by_name").nullable();
            table.timestamp("stop_requested_at").nullable();
            table.string("stopped_by_id").nullable();
            table.string("stopped_by_name").nullable();

            table.timestamp("started_at").nullable();
            table.timestamp("finished_at").nullable();
            // Stays when the run gets its real result.
            table.timestamp("lost_at").nullable();
            table.big_integer("duration_ms").nullable();
            table.integer("exit_code").nullable();
            table.timestamp("created_at");
            table.timestamp("updated_at");

            // Only one server can add the run of a minute.
            table
                .unique(["task_id", "due_at", "server_key"])
                .name("fobwatch_runs_due_unique");
            table
                .index(["task_id", "status", "id"])
                .name("fobwatch_runs_task_index");
            table.index(["status", "id"]).name("fobwatch_runs_status_index");
        })
        .await
}
