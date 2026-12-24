# gcr.io/oss-fuzz-base/base-builder-rust:latest
FROM gcr.io/oss-fuzz-base/base-builder-rust@sha256:51f55e3806c7f4d44e012d9bf054662428f58e68cfbf83c8d819cdef57fe08bd
# The image's nightly is older than the Cranelift that `native-jit` pulls in needs (rustc 1.97).
RUN rustup toolchain install nightly-2026-10-01 --profile minimal
ENV RUSTUP_TOOLCHAIN=nightly-2026-10-01
COPY . $SRC/ounce-core
WORKDIR $SRC/ounce-core
COPY .clusterfuzzlite/build.sh $SRC/
