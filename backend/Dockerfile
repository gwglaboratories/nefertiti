FROM rust:bookworm AS builder

# Install build dependencies for OpenSSL and SQLCipher compilation
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    pkg-config \
    libssl-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
# Create dummy src file to cache dependencies
RUN mkdir src && echo "fn main() {}" > src/main.rs
RUN cargo build --release
RUN rm -rf src

# Copy real source code and build it
COPY src ./src
RUN touch src/main.rs
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    libssl3 \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /opt/gwglaboratories

# Copy the binary
COPY --from=builder /app/target/release/server /usr/local/bin/hive-backend

# Ensure data directory exists
RUN mkdir -p ./data

EXPOSE 42617
ENTRYPOINT ["hive-backend"]
