-- What tokens allow is called permissions, since packages are now named in scopes. Changing
-- the owners of packages became managing scopes.
DEFINE FIELD permissions ON api_token TYPE array<string>
    MIGRATE EXISTING ROWS AS api_token_permissions USING [];
UPDATE api_token SET permissions = array::union(
    array::complement(scopes, ['change_owners']),
    IF 'change_owners' IN scopes { ['manage_scopes'] } ELSE { [] }
);
REMOVE FIELD scopes ON api_token;
UPDATE api_token UNSET scopes;

-- Every login and scope, so that the unique index keeps an account and a scope made at the
-- same time from sharing a name. A scope named as its creator's login has no record of its own.
DEFINE TABLE claimed_name SCHEMAFULL;
DEFINE FIELD name ON claimed_name TYPE string;
DEFINE INDEX claimed_name_name ON claimed_name FIELDS name UNIQUE;
INSERT INTO claimed_name (SELECT login AS name FROM account);

-- Scopes that packages are named in, without their `@`. `admins` are among `members`.
DEFINE TABLE package_scope SCHEMAFULL;
DEFINE FIELD name ON package_scope TYPE string;
DEFINE FIELD members ON package_scope TYPE array<string>;
DEFINE FIELD admins ON package_scope TYPE array<string>;
DEFINE FIELD created_at ON package_scope TYPE datetime;
DEFINE INDEX package_scope_name ON package_scope FIELDS name UNIQUE;
