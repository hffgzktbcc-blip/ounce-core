# Slim runtime image wrapping a prebuilt Linux release binary.
# The release workflow places binaries/amd64/ounce-core and
# binaries/arm64/ounce-core in the build context; do not build Rust here.
# TARGETARCH is Docker's name (amd64 or arm64). This is not the dev container.
FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e

ARG TARGETARCH
COPY LICENSE /usr/share/licenses/ounce-core/LICENSE
COPY binaries/${TARGETARCH}/ounce-core /usr/local/bin/ounce-core
ENTRYPOINT ["/usr/local/bin/ounce-core"]
