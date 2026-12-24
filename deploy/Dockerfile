FROM node:26-trixie-slim AS ui
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1.100-slim-trixie AS server
RUN apt-get update && apt-get install -y --no-install-recommends musl-tools cmake xz-utils \
	&& rm -rf /var/lib/apt/lists/*
ADD --checksum=sha256:6de0005fc0d414551da45d679bca258565d521ff8ee51c9da10ceed6b957a033 \
	https://github.com/rust-secure-code/cargo-auditable/releases/download/v0.7.8/cargo-auditable-x86_64-unknown-linux-musl.tar.xz /tmp/cargo-auditable.tar.xz
RUN tar -xJf /tmp/cargo-auditable.tar.xz -C /usr/local/cargo/bin --strip-components=1 \
	cargo-auditable-x86_64-unknown-linux-musl/cargo-auditable
WORKDIR /app
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
RUN rustup target add x86_64-unknown-linux-musl
COPY crates/ crates/
COPY --from=ui /web/build web/build
RUN cargo auditable build --release --locked -p violet --target x86_64-unknown-linux-musl

FROM ghcr.io/dorskfr/base-static:debian13@sha256:1306fdf38923aadcb4d7c4d16d4ffc7e88056f864a623707643fc891735db52c
COPY --from=server /app/target/x86_64-unknown-linux-musl/release/violet /usr/local/bin/violet
ENV VIOLET_LISTEN=0.0.0.0:8080 VIOLET_LIBRARY=/library
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/violet", "serve"]
