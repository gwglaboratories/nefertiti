# Multi-stage build for Nefertiti Security Agent (Jacque)
FROM golang:1.26-bookworm AS builder

# Install build dependencies
RUN apt-get update && apt-get install -y \
    gcc \
    libc6-dev \
    libsqlite3-dev \
    sqlcipher \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Copy go mod and sum files from agents root
COPY agents/go.mod agents/go.sum ./
RUN go mod download

# Copy the entire agents source
COPY agents/ ./

# Build the security subagent
RUN CGO_ENABLED=1 GOOS=linux go build -o /app/nefertiti-security-bin ./subagents/security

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
COPY --from=builder /app/nefertiti-security-bin /usr/local/bin/nefertiti-security

# Copy config and certs
COPY agents/config.docker.yaml ./config.yaml
COPY deployments/bin/certs/ ./certs/

EXPOSE 8185

ENTRYPOINT ["nefertiti-security"]
