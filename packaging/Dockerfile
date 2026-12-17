# syntax=docker/dockerfile:1

# Build stage: official Rust image pinned to the workspace rust-version.
FROM rust:1.98.0-bookworm AS builder

WORKDIR /src

# Only the workspace sources are needed; .dockerignore drops build outputs,
# local data, third_party, private test data, and .git.
COPY . .

RUN cargo build --release --locked -p jsonata-cli -p jsonatad
RUN python3 packaging/third_party_licenses.py \
    "$(rustc -vV | sed -n 's/^host: //p')" /src/THIRD_PARTY_LICENSES.txt

# Runtime stage: small Debian base with the two release binaries.
FROM debian:bookworm-slim

# Create the unprivileged numeric account's state directory before dropping
# privileges. No package manager or shell tools are added for the app itself;
# bash is part of the Debian base and is used only by HEALTHCHECK.
RUN install -d -o 65532 -g 65532 -m 0750 /data

COPY --from=builder /src/target/release/jsonata /usr/local/bin/jsonata
COPY --from=builder /src/target/release/jsonatad /usr/local/bin/jsonatad
COPY NOTICE /usr/share/doc/rust-jsonata/NOTICE
COPY --from=builder /src/THIRD_PARTY_LICENSES.txt /usr/share/doc/rust-jsonata/THIRD_PARTY_LICENSES.txt

# Run as a numeric non-root user (nobody-like uid/gid 65532).
USER 65532:65532

# Persistent rule store. The service writes version files atomically here.
VOLUME ["/data"]

# HTTP API port.
EXPOSE 8090

# Probe /healthz with bash's /dev/tcp support; no curl or wget is installed.
# The request is a single HTTP/1.0 GET and must return "200 OK".
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8090 && printf 'GET /healthz HTTP/1.0\\r\\n\\r\\n' >&3 && grep -q '200 OK' <&3"]

# The bearer token is intentionally absent from this file (no ARG/ENV): pass
# it in the container environment at run time, preferably from a mode-0600 env
# file, e.g. docker run --env-file jsonatad.env ... (see README.md).
ENTRYPOINT ["/usr/local/bin/jsonatad"]
CMD ["--addr", "0.0.0.0:8090", "--data-dir", "/data"]
