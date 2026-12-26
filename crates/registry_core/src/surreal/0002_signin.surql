-- This registry's identifier, which tells apart accounts made on different registries.
DEFINE TABLE registry_instance SCHEMAFULL;
DEFINE FIELD instance_id ON registry_instance TYPE string;
CREATE registry_instance:this SET instance_id = rand::string(32);

-- Accounts made with `token create` belonged to the `local` provider, which every registry
-- shared. They now belong to this registry's own.
UPDATE account SET provider = 'local:' + registry_instance:this.instance_id
    WHERE provider = 'local';

-- Browser sessions, stored as the SHA-256 of their cookie.
DEFINE TABLE web_session SCHEMAFULL;
DEFINE FIELD hash ON web_session TYPE string;
DEFINE FIELD user ON web_session TYPE string;
DEFINE FIELD created_at ON web_session TYPE datetime;
DEFINE FIELD expires_at ON web_session TYPE datetime;
DEFINE INDEX web_session_hash ON web_session FIELDS hash UNIQUE;

-- Short-lived records used once, such as sign-ins in progress.
DEFINE TABLE ticket SCHEMAFULL;
DEFINE FIELD hash ON ticket TYPE string;
DEFINE FIELD kind ON ticket TYPE string;
DEFINE FIELD payload ON ticket TYPE string;
DEFINE FIELD expires_at ON ticket TYPE datetime;
DEFINE INDEX ticket_hash ON ticket FIELDS hash UNIQUE;
