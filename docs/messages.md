# Messages

A task can send its results by email, text message and Slack. Enter the addresses in the last part of the form, and choose when to send a message:

- **After every run**
- **When a run fails**
- **When a run fails, and when it works again**, which also sends one message for the first run that succeeds after a failure

A run also counts as failed if it took too long, couldn't start or was lost, but not if somebody stopped it. Skipped runs and one-off runs send nothing. After a lost run, the next success counts as a recovery, even if that run was stopped in the end.

If a task runs on every server, its messages name the server, as in "Clear old files on web-2 failed". Each server's failures and recoveries are counted separately.

## Set up the application

Messages use the mail, text message and queue settings of your application:

- They are sent through the queue, so a worker has to be running. On your own computer, `laravel dev` starts one. On a server, run `queue:work`.
- A new application only writes emails and text messages to its log. Set `MAIL_MAILER` and `SMS_SENDER` to send them. While they are set to `log`, the form of a task shows a note about it.
- Set `APP_URL` to the address of your application, because the links in the messages start with it.

Each address gets a message of its own on the queue, so a wrong phone number doesn't hold up the email. If a message can't be sent, the error is in the log and the result of the run doesn't change.

## Email

![An email that says "Fetch exchange rates failed", with the command, the time, the server, a button to open the run, and the output](images/email.png)

The email includes the last 50 KB of the command's output. If a command prints things that shouldn't leave the server, don't give its task an email address.

## Text messages

Enter the number with its country code, such as `+44 7700 900123`. The text has the name of the application, the task and the result, in up to 300 characters.

Laravel for Rust sends text messages through [Telnyx](https://telnyx.com).

## Slack

Create an incoming webhook in Slack and paste its URL, which starts with `https://hooks.slack.com/`. Anyone who has this URL can post to the channel, so it's stored encrypted, and the pages don't show it again.

The message has the command, how long it took, the server and a button to open the run. The output isn't included.

## Other services

For anything else, such as Teams or an on-call service, write a listener for the event `RunFinished`. [Tasks and events in code](code.md#send-results-to-another-service) has an example.
