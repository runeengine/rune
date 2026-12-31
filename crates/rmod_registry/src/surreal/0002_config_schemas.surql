-- The JSON Schema of a version's config, as in its archive, for the pages of the registry. Versions
-- without one, and those published before this, have none.
DEFINE FIELD config_schema ON rmod_version TYPE option<string>;
