# Multi-stage build for Nefertiti Hive Integrity Monitor Agent
FROM golang:1.26-bookworm AS builder

RUN apt-get update && apt-get install -y \
    gcc \
    libc6-dev \
    libsqlite3-dev \
    sqlcipher \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY agents/go.mod agents/go.sum ./
RUN go mod download

COPY agents/ ./

RUN CGO_ENABLED=1 GOOS=linux go build -o /app/nefertiti-hivemonitor-bin ./subagents/hivemonitor

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y \
    libsqlite3-0 \
    sqlcipher \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /opt/gwglaboratories

COPY --from=builder /app/nefertiti-hivemonitor-bin /usr/local/bin/nefertiti-hivemonitor
COPY agents/config.docker.yaml ./config.yaml
COPY deployments/bin/certs/ ./certs/

EXPOSE 8187

ENTRYPOINT ["nefertiti-hivemonitor"]
