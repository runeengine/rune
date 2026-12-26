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
DEFINE FIELD scopes ON api_token TYPE array<string>;
DEFINE FIELD packages ON api_token TYPE option<array<string>>;
DEFINE FIELD created_at ON api_token TYPE datetime;
DEFINE FIELD expires_at ON api_token TYPE option<datetime>;
DEFINE FIELD last_used_at ON api_token TYPE option<datetime>;
DEFINE INDEX api_token_uid ON api_token FIELDS uid UNIQUE;
DEFINE INDEX api_token_hash ON api_token FIELDS hash UNIQUE;
DEFINE INDEX api_token_user ON api_token FIELDS user;
