-- The identity provider's own session, ended when signing out: the provider's name in the
-- registry's URLs, and its identifier of the session. Sessions from before have none.
DEFINE FIELD provider ON web_session TYPE option<string>;
DEFINE FIELD provider_session ON web_session TYPE option<string>;
