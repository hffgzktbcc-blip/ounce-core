# Slim runtime image wrapping a prebuilt Linux release binary.
# The release workflow places binaries/amd64/ounce-core and
# binaries/arm64/ounce-core in the build context; do not build Rust here.
# TARGETARCH is Docker's name (amd64 or arm64). This is not the dev container.
# Those binaries are built on Ubuntu 24.04 (glibc 2.39). Debian Bookworm
# only has 2.36, so the process exits with "GLIBC_2.39 not found" on both
# amd64 and arm64. Trixie has 2.41.
FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

ARG TARGETARCH
COPY LICENSE /usr/share/licenses/ounce-core/LICENSE
COPY binaries/${TARGETARCH}/ounce-core /usr/local/bin/ounce-core
ENTRYPOINT ["/usr/local/bin/ounce-core"]
