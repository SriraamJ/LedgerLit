FROM node:22-bookworm-slim
WORKDIR /app
COPY package.json package-lock.json ./
COPY packages ./packages
RUN npm ci --no-audit --no-fund
COPY index.html vite.config.mjs tsconfig.json ./
COPY frontend ./frontend
RUN VITE_LEDGERLIT_ONLINE_DEMO_URL=same-origin npm run build -- --configLoader runner --outDir dist-online
USER node
CMD ["node", "packages/online/server.mjs"]
