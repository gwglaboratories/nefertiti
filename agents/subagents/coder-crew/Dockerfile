# Multi-stage build for Nefertiti Coder Crew Agent
FROM golang:1.26-bookworm AS builder

# Install build dependencies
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

# Build the coder-crew subagent
RUN CGO_ENABLED=1 GOOS=linux go build -o /app/nefertiti-coder-bin ./subagents/coder-crew

# Final Stage
FROM debian:bookworm-slim

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    libsqlite3-0 \
    sqlcipher \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /opt/gwglaboratories

# Copy binary
COPY --from=builder /app/nefertiti-coder-bin /usr/local/bin/nefertiti-coder

# Copy config and certs
COPY agents/config.docker.yaml ./config.yaml
COPY deployments/bin/certs/ ./certs/

EXPOSE 8186

ENTRYPOINT ["nefertiti-coder"]
