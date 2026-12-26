# syntax=docker/dockerfile:1

# Image of the rmod registry server. Built from the root of the repository:
#
#     docker build -f crates/rmod_registry/Dockerfile -t rmod-registry .
#
# See README.md for running it. Files left out of the build are in Dockerfile.dockerignore.

# The Rust version of rust-toolchain.toml: raise both together. With another, rustup would
# download the right one on every build.
FROM rust:1.100.0-slim-trixie AS build
WORKDIR /src
COPY . .
# The caches keep dependencies built between builds. The binary is copied out of them, since
# they are not part of the image.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --package runeengine_rmod_registry \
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
