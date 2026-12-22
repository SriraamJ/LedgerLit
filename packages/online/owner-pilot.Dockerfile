FROM rust:1.99-bookworm AS engine
WORKDIR /build
COPY src-tauri ./src-tauri
RUN cargo build --manifest-path src-tauri/Cargo.toml --release --no-default-features --locked \
    --example demo_books --example rehearse_online_migration --example online_owner_engine

FROM node:22-bookworm-slim AS web
WORKDIR /build
COPY package.json package-lock.json ./
COPY packages/gst-tax/package.json ./packages/gst-tax/package.json
COPY packages/online/package.json ./packages/online/package.json
RUN npm ci --no-audit --no-fund
COPY packages ./packages
COPY index.html vite.config.mjs tsconfig.json ./
COPY frontend ./frontend
RUN VITE_LEDGERLIT_OWNER_WEB=1 npm run build -- --configLoader runner --outDir dist-owner

FROM node:22-bookworm-slim
WORKDIR /app
COPY --from=engine /build/src-tauri/target/release/examples/demo_books /usr/local/bin/ledgerlit-sample-books
COPY --from=engine /build/src-tauri/target/release/examples/rehearse_online_migration /usr/local/bin/ledgerlit-stage-books
COPY --from=engine /build/src-tauri/target/release/examples/online_owner_engine /usr/local/bin/ledgerlit-owner-engine
COPY --from=web /build/dist-owner ./dist-owner
COPY packages/online/owner-server.mjs packages/online/owner-pilot-start.mjs packages/online/owner-pilot-check.mjs ./packages/online/
RUN install -d -m 0700 -o node -g node /pilot && install -m 0600 -o node -g node /dev/null /pilot/.volume-initialized
USER node
CMD ["node", "packages/online/owner-pilot-start.mjs"]
