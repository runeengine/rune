-- Content hash of each version's files (rmod.toml and its entry), which identifies the mod
-- in lockfiles whatever archive carries it. Optional only for versions published before it:
-- the registry computes theirs from the stored archives when it starts
-- (`backfill_content_hashes`).
DEFINE FIELD content_hash ON rmod_version TYPE option<string>;
