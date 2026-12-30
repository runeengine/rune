# Running the rmod registry with Docker Compose

An example for one machine: the [registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) with its embedded database, and
[Caddy](https://caddyserver.com/) in front of it for HTTPS. Copy this directory to the machine.

It needs an x86-64 Linux machine with Docker and its Compose plugin, a domain whose DNS records
point to it, and ports 80 and 443 reachable from the internet, which Caddy needs to get
certificates.

## Starting

```sh
cp .env.example .env
chmod 600 .env
# Set DOMAIN, REGISTRY_TAG, and the identity providers to sign in with, if any.
nano .env

# Create an account and an API token. The registry must not be running.
docker compose run --rm registry token create --login alice

docker compose up -d
docker compose logs -f
```

To manage tokens later, stop the registry meanwhile. For one that leaked:

```sh
docker compose stop registry
docker compose run --rm registry token list
docker compose run --rm registry token revoke --login alice <id>
docker compose start registry
```

With an identity provider set, anyone who can sign in to it can publish mods: there is no list
of who may, nor a limit on how much.

## Backing up

```sh
./backup.sh /var/backups/rmod-registry
```

It writes the database and the archives to one `.tar.gz`. The registry is stopped while it does,
so that both are consistent; requests fail until it is back.

- Run it every day from root's crontab (`sudo crontab -e`), at a quiet time:

  ```text
  15 4 * * * /opt/rmod-registry/backup.sh /var/backups/rmod-registry
  ```

- Copy the backups to another machine or to object storage: on this one, they are lost with it.
  They hold accounts, so keep them private.
- Old backups are not deleted.
- `.env` is not in the backup. Keep a copy of it somewhere safe.

## Restoring

This replaces what the registry holds now. Back it up first if it is worth anything.

```sh
docker compose down
docker volume rm rmod-registry
docker run --rm -i -v rmod-registry:/registry caddy:2 \
    tar -xz -C /registry < /var/backups/rmod-registry/rmod-registry-<date>.tar.gz
docker compose up -d
```

Compose warns that it did not create the volume, which is harmless. Try a restore on another
machine once, before you need it.

## Upgrading

1. Back up: the database is migrated when the new version starts, and older versions refuse it
   from then on.
2. Set `REGISTRY_TAG` in `.env` to the new version.
3. `docker compose pull && docker compose up -d`

Until the registry is 1.0.0, a new version may need a new database, without what was in the old
one.

To go back, set the old `REGISTRY_TAG` and [restore](#restoring) the backup.
