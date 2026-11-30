# The problem-report endpoint (#50) as a container, for whatever host runs it.
#
# Built from the repository root, because the endpoint is a member of the
# workspace and Cargo needs the workspace manifest and lockfile:
#
#   docker build -f apps/report-endpoint/Dockerfile -t wtfault-report-endpoint .
#
# Reports are written to /data. Mount a volume there, or every report is lost
# when the container is replaced. See docs/REPORTS.md.

# Keep in step with rust-toolchain.toml. That file is not copied in: it also
# asks for clippy and rustfmt, which a build here has no use for.
ARG RUST_VERSION=1.98.1

FROM rust:${RUST_VERSION}-slim-bookworm AS build
WORKDIR /src
# Every workspace member's manifest has to be present for Cargo to read the
# workspace; only the endpoint is compiled.
COPY Cargo.toml Cargo.lock ./
COPY core core
COPY simulator simulator
COPY apps/api apps/api
COPY apps/report-endpoint apps/report-endpoint
RUN cargo build --release --locked -p aim-report-endpoint \
 && mkdir /data

# Distroless: no shell, no package manager, nothing to run beside the endpoint.
# The binary needs libc and nothing else (it speaks plain HTTP; TLS is the
# proxy's job).
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/aim-report-endpoint /usr/local/bin/aim-report-endpoint
# Owned by the unprivileged user, so a fresh named volume mounted here is too.
COPY --from=build --chown=65532:65532 /data /data
USER 65532:65532
EXPOSE 8790
VOLUME ["/data"]
ENTRYPOINT ["/usr/local/bin/aim-report-endpoint"]
# Listen on every interface inside the container; the host decides what
# reaches it. Add --trust-forwarded-for only when a proxy sets that header.
CMD ["--dir", "/data", "--bind", "0.0.0.0", "--port", "8790"]
