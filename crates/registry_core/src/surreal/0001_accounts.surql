-- This registry's identifier, which tells apart accounts made on different registries.
DEFINE TABLE registry_instance SCHEMAFULL;
DEFINE FIELD instance_id ON registry_instance TYPE string;
CREATE registry_instance:this SET instance_id = rand::string(32);

-- Accounts, tied to an identity provider's subject.
DEFINE TABLE account SCHEMAFULL;
DEFINE FIELD uid ON account TYPE string;
DEFINE FIELD provider ON account TYPE string;
DEFINE FIELD subject ON account TYPE string;
DEFINE FIELD login ON account TYPE string;
DEFINE FIELD created_at ON account TYPE datetime;
DEFINE INDEX account_uid ON account FIELDS uid UNIQUE;
DEFINE INDEX account_identity ON account FIELDS provider, subject UNIQUE;
DEFINE INDEX account_login ON account FIELDS login UNIQUE;

-- API tokens, stored as the SHA-256 of their secret.
DEFINE TABLE api_token SCHEMAFULL;
DEFINE FIELD uid ON api_token TYPE string;
DEFINE FIELD user ON api_token TYPE string;
DEFINE FIELD name ON api_token TYPE string;
DEFINE FIELD hash ON api_token TYPE string;
-- What it is for: `account`, `rmod` or `rpak`.
DEFINE FIELD kind ON api_token TYPE string;
DEFINE FIELD permissions ON api_token TYPE array<string>;
DEFINE FIELD packages ON api_token TYPE option<array<string>>;
DEFINE FIELD created_at ON api_token TYPE datetime;
DEFINE FIELD expires_at ON api_token TYPE option<datetime>;
DEFINE FIELD last_used_at ON api_token TYPE option<datetime>;
DEFINE INDEX api_token_uid ON api_token FIELDS uid UNIQUE;
DEFINE INDEX api_token_hash ON api_token FIELDS hash UNIQUE;
DEFINE INDEX api_token_user ON api_token FIELDS user;

-- Every login and scope, so that the unique index keeps an account and a scope made at the
-- same time from sharing a name. A scope named as its creator's login has no record of its own.
DEFINE TABLE claimed_name SCHEMAFULL;
DEFINE FIELD name ON claimed_name TYPE string;
DEFINE INDEX claimed_name_name ON claimed_name FIELDS name UNIQUE;

-- Scopes that packages are named in, without their `@`. `admins` are among `members`. Packages are
-- recorded with the `uid`, as a scope of the same name may be another one.
DEFINE TABLE package_scope SCHEMAFULL;
DEFINE FIELD uid ON package_scope TYPE string;
DEFINE FIELD name ON package_scope TYPE string;
DEFINE FIELD members ON package_scope TYPE array<string>;
DEFINE FIELD admins ON package_scope TYPE array<string>;
DEFINE FIELD created_at ON package_scope TYPE datetime;
DEFINE INDEX package_scope_uid ON package_scope FIELDS uid UNIQUE;
DEFINE INDEX package_scope_name ON package_scope FIELDS name UNIQUE;
DEFINE INDEX package_scope_members ON package_scope FIELDS members;

-- Browser sessions, stored as the SHA-256 of their cookie. `login` is the user's, to show it
-- without asking whoever keeps the accounts. `provider` and `provider_session`
-- are the identity provider's own session, if it has one that signing out ends too: the
-- provider's name in the registry's URLs, and its identifier of the session.
DEFINE TABLE web_session SCHEMAFULL;
DEFINE FIELD hash ON web_session TYPE string;
DEFINE FIELD user ON web_session TYPE string;
DEFINE FIELD login ON web_session TYPE string;
DEFINE FIELD created_at ON web_session TYPE datetime;
DEFINE FIELD expires_at ON web_session TYPE datetime;
DEFINE FIELD provider ON web_session TYPE option<string>;
DEFINE FIELD provider_session ON web_session TYPE option<string>;
DEFINE INDEX web_session_hash ON web_session FIELDS hash UNIQUE;

-- Short-lived records used once, such as sign-ins in progress.
DEFINE TABLE ticket SCHEMAFULL;
DEFINE FIELD hash ON ticket TYPE string;
DEFINE FIELD kind ON ticket TYPE string;
DEFINE FIELD payload ON ticket TYPE string;
DEFINE FIELD expires_at ON ticket TYPE datetime;
DEFINE INDEX ticket_hash ON ticket FIELDS hash UNIQUE;
