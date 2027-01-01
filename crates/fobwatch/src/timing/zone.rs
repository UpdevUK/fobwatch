use laravel::time::tz::{TimeZone, TimeZoneDatabase};

use super::TimingError;

/// Finds a time zone by its name, for example `Europe/London`.
///
/// The server's own list comes first, because it can be newer than the one in the program. A server without a list, or
/// with a shorter one, gets the zone from the program.
pub(crate) fn find(name: &str) -> Result<TimeZone, TimingError> {
    let missing = || TimingError::Zone(name.to_owned());
    // Files beside the zones that aren't places.
    if ["posixrules", "factory", "localtime"].contains(&name.to_ascii_lowercase().as_str()) {
        return Err(missing());
    }

    TimeZone::get(name)
        .or_else(|_| TimeZoneDatabase::bundled().get(name))
        .ok()
        .filter(|zone| zone.iana_name().is_some() && !zone.is_unknown())
        .ok_or_else(missing)
}

/// The names of all time zones, for a list to choose from: `UTC`, then the others by name.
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
