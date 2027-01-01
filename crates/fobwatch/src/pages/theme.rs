use laravel::cookie::Cookie;
use laravel::prelude::*;

use super::layout::Theme;

#[laravel::input]
pub struct Choice {
    theme: Option<String>,
}

/// Remembers the colours in the browser. The server reads the cookie, so that a page never appears in the wrong ones.
pub async fn store(request: Request) -> laravel::Result<Redirect> {
    let choice: Choice = request.parse()?;
    let name = choice.theme.filter(|name| Theme::read(name).is_some());

    Ok(match name {
        Some(name) => Redirect::back().with_cookie(Cookie::new(Theme::COOKIE, name).forever()),
        None => Redirect::back(),
    })
}
