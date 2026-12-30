-- Mods are published by the members of their scope, which `registry_core` keeps, instead of
-- having owners of their own.
REMOVE FIELD owners ON rmod;
UPDATE rmod UNSET owners;
