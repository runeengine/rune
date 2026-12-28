# shellcheck shell=bash disable=SC2034 # read by the scripts that source it
# Who signs release tags: GitHub account and the full fingerprint of the primary key. The public
# key is read from the account; the fingerprint is what is trusted. The private one is the secret
# RUNE_TAG_KEY of the `release` environment. Design: docs/design/releasing.md#signing-the-tag.
signer=ninjacat0818
fingerprint=09FABDA937BF624C26345CB86974FAA983B8AA27
