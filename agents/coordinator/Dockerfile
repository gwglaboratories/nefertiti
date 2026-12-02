# Multi-stage build for Nefertiti Coordinator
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

# Build the coordinator binary
RUN CGO_ENABLED=1 GOOS=linux go build -o /app/nefertiti-coordinator-bin ./coordinator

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
COPY --from=builder /app/nefertiti-coordinator-bin /usr/local/bin/nefertiti-coordinator

# Copy config and certs
COPY deployments/bin/config.yaml ./
COPY deployments/bin/certs/ ./certs/

# Create data directory for the encrypted SQLite database
RUN mkdir -p ./data
VOLUME /opt/gwglaboratories/data

EXPOSE 8181

ENTRYPOINT ["nefertiti-coordinator"]
