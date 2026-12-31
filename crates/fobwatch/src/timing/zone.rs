use laravel::time::tz::{TimeZone, TimeZoneDatabase};

use super::TimingError;

/// Finds a time zone by its name, for example `Europe/London`.
///
/// It comes from the list inside the program, and not from the server's own. Two servers with different lists would
/// compute different times for the same run, and both would start it.
pub(crate) fn find(name: &str) -> Result<TimeZone, TimingError> {
    TimeZoneDatabase::bundled()
        .get(name)
        .ok()
        // `Factory` is what a computer has before somebody sets its zone.
        .filter(|zone| zone.iana_name().is_some_and(|name| name != "Factory") && !zone.is_unknown())
        .ok_or_else(|| TimingError::Zone(name.to_owned()))
}

/// The names of time zones for a list to choose from: `UTC`, then the others by name. Old names and fixed offsets, such
/// as `US/Eastern` and `Etc/GMT+5`, aren't in it, but a task can have them too.
#[must_use]
pub fn time_zones() -> Vec<String> {
    let mut names: Vec<String> = TimeZoneDatabase::bundled()
        .available()
        .map(|name| name.as_str().to_owned())
        // The rest are old names of the same places, such as `GB` and `US/Eastern`, and offsets such as `Etc/GMT+5`.
        .filter(|name| {
            name.split_once('/').is_some_and(|(area, _)| {
                [
                    "Africa",
                    "America",
                    "Antarctica",
                    "Arctic",
                    "Asia",
                    "Atlantic",
                    "Australia",
                    "Europe",
                    "Indian",
                    "Pacific",
                ]
                .contains(&area)
            })
        })
        .collect();
    names.sort_unstable();
    names.insert(0, "UTC".to_owned());

    names
}
