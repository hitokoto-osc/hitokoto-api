# The image runs the tsdown build of apps/api (doc#79 §2.6): no TypeScript
# sources and no devDependencies in the final stage.

# --- build: install the workspace, bundle apps/api, deploy it to /out -----
FROM node:26.15.0-alpine AS build
WORKDIR /usr/src/app
# Node >= 25 ships no corepack; install the pnpm pinned in package.json
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/api/package.json apps/api/
COPY packages/sentence-store/package.json packages/sentence-store/
COPY packages/test-fixtures/package.json packages/test-fixtures/
RUN npm install -g "$(node -p "require('./package.json').packageManager")" \
  && pnpm install --frozen-lockfile --ignore-scripts --filter "@hitokoto/api..."
COPY . .
# dist/ plus the production dependencies, as a standalone directory
RUN pnpm --filter @hitokoto/api build \
  && pnpm --filter @hitokoto/api deploy --prod /out

# --- runtime ---------------------------------------------------------------
FROM node:26.15.0-alpine
ENV NODE_ENV=production
# config, logs, sentence snapshots and request totals; mount it to keep them
# across container rebuilds
ENV HITOKOTO_DATA_DIR=/usr/src/app/data
WORKDIR /usr/src/app
COPY --from=build /out ./
EXPOSE 8000
CMD ["node", "dist/entry.mjs"]
