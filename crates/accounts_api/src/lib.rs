//! Request and response types of the accounts server, which registries and other sites ask about
//! accounts and scopes.
//!
//! | Method | Path | Body / response |
//! |---|---|---|
//! | `POST` | [`LOGINS`] | [`LoginsQuery`] → [`Logins`] |
//! | `GET` | [`SCOPE_ROUTE`] | → [`ScopeAnswer`] |
//! | `GET` | [`SCOPE_ACCESS_ROUTE`] | [`AccessQuery`] → [`AccessAnswer`] |
//! | `POST` | [`SIGN_INS`] | [`CodeExchange`] → [`SignInAnswer`] |
//!
//! Requests have the site's key as `Authorization: Bearer <key>`. What does not exist is `null` in
//! a successful answer; failures answer with an [`ErrorBody`].
//!
//! Browsers are sent to [`AUTHORIZE`] with an [`Authorize`], come back to the site's [`CALLBACK`],
//! and are sent to [`SIGN_OUT`] with a [`SignOut`].

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

// Apart from `/api/v1/scopes`, which people manage scopes with (see `rmod_api`).

/// Asks for the logins of accounts.
pub const LOGINS: &str = "/api/v1/directory/logins";
/// Route of a scope, by name.
pub const SCOPE_ROUTE: &str = "/api/v1/directory/scopes/{name}";
/// Route of what an account may do in a scope.
pub const SCOPE_ACCESS_ROUTE: &str = "/api/v1/directory/scopes/{name}/access";
/// Exchanges a code for who signed in.
pub const SIGN_INS: &str = "/api/v1/sign-ins";

/// Where a site sends the browser to sign in.
pub const AUTHORIZE: &str = "/authorize";
/// Where a site sends the browser to sign out.
pub const SIGN_OUT: &str = "/sign-out";
/// Where the browser comes back to, on the site.
pub const CALLBACK: &str = "/auth/accounts/callback";

/// Path of the scope `name`, a valid one without its `@`.
pub fn scope(name: &str) -> String {
    SCOPE_ROUTE.replace("{name}", name)
}

/// Path of what an account may do in the scope `name`, a valid one without its `@`.
pub fn scope_access(name: &str) -> String {
    SCOPE_ACCESS_ROUTE.replace("{name}", name)
}

/// Asks for the logins of the accounts `ids`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginsQuery {
    pub ids: Vec<String>,
}

/// Logins by account id, without those of accounts that do not exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Logins {
    pub logins: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeAnswer {
    /// `None` if there is no such scope.
    pub scope: Option<Scope>,
}

/// A scope and who is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub id: String,
    /// Without its `@`.
    pub name: String,
    pub members: Vec<Member>,
}

/// An account in a [`Scope`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub user: String,
    /// `None` if the account no longer exists.
    pub login: Option<String>,
    pub role: Role,
}

/// What a member of a scope may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Publish and yank the packages of the scope.
    Member,
    /// That, and add and remove members.
    Admin,
}

/// Query of what an account may do in a scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessQuery {
    /// Id of the account.
    pub user: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessAnswer {
    /// `None` if there is no such scope.
    pub access: Option<Access>,
}

/// What an account may do in a scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// Id of the scope.
    pub scope: String,
    /// The account's login. `None` if it no longer exists.
    pub login: Option<String>,
    /// `None` if it is not in the scope.
    pub role: Option<Role>,
}

/// Exchanges a code that a browser came back with.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeExchange {
    pub code: String,
    /// The PKCE verifier of the [`Authorize::code_challenge`].
    pub code_verifier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInAnswer {
    /// `None` if the code is not valid: unknown, used, expired, or not of this site or sign-in.
    pub sign_in: Option<SignIn>,
}

/// Who signed in.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    /// Id of the account.
    pub user: String,
    pub login: String,
    /// The [`SignOut::session`] to sign the browser out with. A secret of the site.
    pub session: String,
}

/// Query of [`AUTHORIZE`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Authorize {
    /// Name of the site, as the accounts server knows it.
    pub site: String,
    /// Handed back with the code. The site ties it to the browser.
    pub state: String,
    /// The PKCE challenge, always made with `S256`.
    pub code_challenge: String,
}

/// Query of [`SIGN_OUT`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignOut {
    /// The [`SignIn::session`]. Nobody else knows it, so no other site can sign someone out.
    pub session: String,
}

// The secrets stay out of logs.
impl fmt::Debug for CodeExchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeExchange").finish_non_exhaustive()
    }
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignIn")
            .field("user", &self.user)
            .field("login", &self.login)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for SignOut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignOut").finish_non_exhaustive()
    }
}

/// Body of every failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// Explanation for people.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wire_format() {
        assert_eq!(scope("alice"), "/api/v1/directory/scopes/alice");
        assert_eq!(
            scope_access("alice"),
            "/api/v1/directory/scopes/alice/access"
        );
        let answer = ScopeAnswer {
            scope: Some(Scope {
                id: "s1".into(),
                name: "alice".into(),
                members: vec![Member {
                    user: "u1".into(),
                    login: Some("alice".into()),
                    role: Role::Admin,
                }],
            }),
        };
        let value = json!({ "scope": {
            "id": "s1",
            "name": "alice",
            "members": [{ "user": "u1", "login": "alice", "role": "admin" }],
        } });
        assert_eq!(serde_json::to_value(&answer).unwrap(), value);
        let missing = AccessAnswer { access: None };
        assert_eq!(
            serde_json::to_value(missing).unwrap(),
            json!({ "access": null })
        );
    }

    #[test]
    fn secrets_are_not_logged() {
        let sign_in = SignIn {
            user: "u1".into(),
            login: "alice".into(),
            session: "secret".into(),
        };
        assert!(!format!("{sign_in:?}").contains("secret"));
    }
}
