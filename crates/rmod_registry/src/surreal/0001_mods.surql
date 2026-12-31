-- Mods, created with their first version. `canonical` is the name with `-` read as `_`,
-- so that names differing only there cannot both exist. They are published by the members of
-- their scope, which `registry_core` keeps. `scope` is the identifier of the one that the first
-- version was published in: another one of the same name must not publish more.
DEFINE TABLE rmod SCHEMAFULL;
DEFINE FIELD name ON rmod TYPE string;
DEFINE FIELD canonical ON rmod TYPE string;
DEFINE FIELD scope ON rmod TYPE string;
DEFINE FIELD created_at ON rmod TYPE datetime;
DEFINE INDEX rmod_name ON rmod FIELDS name UNIQUE;
DEFINE INDEX rmod_canonical ON rmod FIELDS canonical UNIQUE;

-- Published versions. `version_key` is the version without build metadata, so that
-- versions differing only there cannot both be published. `manifest` is the version's
-- rmod.toml as published, from which dependencies and compatible runtimes are read.
-- `checksum` is that of the archive; `content_hash` is that of the mod's files (rmod.toml and
-- its entry), which identifies the mod in lockfiles whatever archive carries it.
-- `config_schema` is the JSON Schema of its config, as in the archive, if it takes one, and
-- `component_schemas` are those of its components by their names.
DEFINE TABLE rmod_version SCHEMAFULL;
DEFINE FIELD name ON rmod_version TYPE string;
DEFINE FIELD version ON rmod_version TYPE string;
DEFINE FIELD version_key ON rmod_version TYPE string;
DEFINE FIELD manifest ON rmod_version TYPE string;
DEFINE FIELD checksum ON rmod_version TYPE string;
DEFINE FIELD content_hash ON rmod_version TYPE string;
DEFINE FIELD size ON rmod_version TYPE int;
DEFINE FIELD yanked ON rmod_version TYPE bool;
DEFINE FIELD published_at ON rmod_version TYPE datetime;
DEFINE FIELD published_by ON rmod_version TYPE string;
DEFINE FIELD config_schema ON rmod_version TYPE option<string>;
DEFINE FIELD component_schemas ON rmod_version TYPE object;
DEFINE FIELD component_schemas.* ON rmod_version TYPE string;
DEFINE INDEX rmod_version_key ON rmod_version FIELDS name, version_key UNIQUE;
DEFINE INDEX rmod_version_name ON rmod_version FIELDS name;
