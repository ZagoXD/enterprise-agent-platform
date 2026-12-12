FROM rust:1.99-bookworm AS rust
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY backend/ backend/
COPY mcp/ mcp/
COPY skills/ skills/
COPY docs/arquitetura.md docs/arquitetura.md
COPY portal/extensions/README.md portal/extensions/README.md
COPY portal/src/modules/GeneratedApps.tsx portal/src/modules/GeneratedApps.tsx
RUN --mount=type=cache,id=enterprise-crates,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=enterprise-target,target=/src/target,sharing=locked \
    cargo build --locked --workspace && mkdir /out && \
    cp target/debug/enterprise-portal target/debug/enterprise-mcp /out/ && strip /out/*

FROM node:24-alpine AS web
WORKDIR /src
COPY portal/package*.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
COPY portal/ ./
RUN npm run build

FROM debian:bookworm-slim AS core
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl tzdata \
    && rm -rf /var/lib/apt/lists/* && groupadd -r sandbox && useradd -rg sandbox -d /app sandbox \
    && install -d -o sandbox -g sandbox /data/uploads /app
WORKDIR /app
COPY --from=rust /out/ /usr/local/bin/
COPY skills/ /app/skills/
USER sandbox
ENV STORAGE_ROOT=/data/uploads
ENTRYPOINT ["enterprise-portal"]

FROM core AS portal
COPY --from=web /src/dist /app/portal/dist
COPY portal/extensions/ /app/extensions/
CMD ["serve"]
