use laravel::foundation::ServiceProvider;

/// Adds Fobwatch to an application.
///
/// ```
/// use fobwatch::Fobwatch;
/// use laravel::Application;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(Fobwatch::new());
/// });
/// ```
#[derive(Debug, Default)]
pub struct Fobwatch {}

impl Fobwatch {
    /// Creates the provider.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl ServiceProvider for Fobwatch {}
