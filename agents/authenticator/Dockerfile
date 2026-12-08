# Multi-stage build for Nefertiti Authenticator Agent
FROM golang:1.26-bookworm AS builder

# Install build dependencies for SQLCipher/CGO
RUN apt-get update && apt-get install -y \
    gcc \
    libc6-dev \
    libsqlite3-dev \
    sqlcipher \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy go mod and sum files
COPY agents/go.mod agents/go.sum ./
RUN go mod download

# Copy the entire agents source
COPY agents/ ./

# Build the authenticator binary
# CGO_ENABLED=1 is required for SQLCipher
RUN CGO_ENABLED=1 GOOS=linux go build -o /app/nefertiti-authenticator-bin ./authenticator

# Final Stage
FROM debian:bookworm-slim

# Install runtime dependencies for SQLCipher
RUN apt-get update && apt-get install -y \
    libsqlite3-0 \
    sqlcipher \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /opt/gwglaboratories

# Copy the binary from the builder stage
COPY --from=builder /app/nefertiti-authenticator-bin /usr/local/bin/nefertiti-authenticator

# Copy config and certs (expected in working directory)
COPY deployments/bin/config.yaml ./
COPY deployments/bin/certs/ ./certs/

EXPOSE 8183

ENTRYPOINT ["nefertiti-authenticator"]
