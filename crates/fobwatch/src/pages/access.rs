//! Who may open the pages, and what to call them.

use std::marker::PhantomData;

use laravel::auth::{Ability, Authenticatable, Authenticate};
use laravel::http::{IntoMiddleware, Middleware, MiddlewareGroup, Next, Request, Response, middleware};
use serde::Serialize;

use crate::ChangedBy;

/// Lets in users that the policy allows, and remembers who they are. Guests go to the login.
pub(crate) fn by_policy<U, A, M, N>(ability: A, name: N) -> MiddlewareGroup
where
    U: Authenticatable,
    A: Ability<U, (), M> + 'static,
    M: 'static,
    N: Fn(&U) -> String + Send + Sync + 'static,
{
    let check = Policy {
        ability,
        name,
        types: PhantomData,
    };

    (Authenticate, check).into_group()
}

/// Lets in requests for which the function returns a name.
pub(crate) fn when<F>(name: F) -> MiddlewareGroup
where
    F: Fn(&Request) -> Option<String> + Send + Sync + 'static,
{
    When(name).into_group()
}

/// Without a decision of the developer, the pages open on their own machine only.
pub(crate) fn only_locally() -> MiddlewareGroup {
    local.into_group()
}

/// Who sends a request that got past one of these.
pub(super) fn sender(request: &Request) -> ChangedBy {
    request
        .extension::<ChangedBy>()
        .cloned()
        .unwrap_or_else(|| ChangedBy::new("somebody"))
}

struct Policy<U, A, M, N> {
    ability: A,
    name: N,
    types: PhantomData<fn() -> (U, M)>,
}

impl<U, A, M, N> Middleware for Policy<U, A, M, N>
where
    U: Authenticatable,
    A: Ability<U, (), M> + 'static,
    M: 'static,
    N: Fn(&U) -> String + Send + Sync + 'static,
{
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        request.authorize::<U, _, _>(self.ability, ()).await?;
        if let Some(user) = request.user::<U>().await? {
            let by = ChangedBy::new((self.name)(&user)).with_id(key(&user.auth_id()));
            request.extensions_mut().insert(by);
        }

        Ok(next.run(request).await)
    }
}

/// The key of a user as text, whether it is a number or a UUID.
fn key(id: &impl Serialize) -> String {
    match serde_json::to_value(id) {
        Ok(serde_json::Value::String(id)) => id,
        Ok(id) => id.to_string(),
        Err(_) => String::new(),
    }
}

struct When<F>(F);

impl<F> Middleware for When<F>
where
    F: Fn(&Request) -> Option<String> + Send + Sync + 'static,
{
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let Some(name) = (self.0)(&request) else {
            laravel::abort!(403);
        };
        request.extensions_mut().insert(ChangedBy::new(name));

        Ok(next.run(request).await)
    }
}

#[middleware]
async fn local(mut request: Request, next: Next) -> laravel::Result<Response> {
    if !laravel::config().app.env.is_local() {
        laravel::abort!(403);
    }
    request.extensions_mut().insert(ChangedBy::new("a developer"));

    Ok(next.run(request).await)
}
