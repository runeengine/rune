# shellcheck shell=bash disable=SC2034 # read by the scripts that source it
# Who signs release tags: GitHub account and the full fingerprint of the primary key. The public
# key is read from the account; the fingerprint is what is trusted. The private one is the secret
# RUNE_TAG_KEY of the `release` environment. Design: docs/design/releasing.md#signing-the-tag.
signer=ninjacat0818
fingerprint=83683281D4965CD870A16CEE7E730423E383D373
