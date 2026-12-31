# syntax=docker/dockerfile:1

# Image of the rmod registry server. Built from the root of the repository:
#
#     docker build -f crates/rmod_registry/Dockerfile -t rmod-registry .
#
# See README.md for running it. Files left out of the build are in Dockerfile.dockerignore.

# The Rust version of rust-toolchain.toml: raise both together. With another, rustup would
# download the right one on every build.
FROM rust:1.100.0-slim-trixie AS chef
RUN cargo install cargo-chef --version 0.1.79 --locked
WORKDIR /src

# The manifests and the part of Cargo.lock that the server needs, and nothing else.
FROM chef AS plan
COPY . .
RUN cargo chef prepare --bin rmod_registry --recipe-path /recipe.json

# Dependencies alone, in a layer that is built again only when that file changes.
# Not --locked: cargo-chef leaves a few unused packages in its Cargo.lock, which cargo removes.
# The build after it is, and would build again anything that differed.
FROM chef AS dependencies
COPY --from=plan /recipe.json .
RUN cargo chef cook --release --package runeengine_rmod_registry --features embedded

FROM dependencies AS build
COPY . .
RUN cargo build --release --locked --package runeengine_rmod_registry --features embedded \
    && cp target/release/rmod_registry /usr/local/bin/rmod_registry \
    && mkdir /data

# C libraries and CA certificates (to reach identity providers), without a shell. Runs as the
# user `nonroot`, 65532. The same Debian release as above, for the same glibc.
FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /usr/local/bin/rmod_registry /usr/local/bin/rmod_registry
# Owned by the user, as a new volume mounted there then is too.
COPY --from=build --chown=65532:65532 /data /data
ENV RMOD_REGISTRY_DB=surrealkv:///data/db \
    RMOD_REGISTRY_STORAGE=/data/archives \
    RMOD_REGISTRY_LISTEN=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/rmod_registry"]
CMD ["serve"]
