FROM node:26-alpine
ENV NODE_ENV=production
# config, logs, sentence snapshots and request totals; mount it to keep them
# across container rebuilds
ENV HITOKOTO_DATA_DIR=/usr/src/app/data
WORKDIR /usr/src/app
# Node >= 25 ships no corepack; install the pnpm pinned in package.json
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/api/package.json apps/api/
COPY packages/sentence-store/package.json packages/sentence-store/
RUN npm install -g "$(node -p "require('./package.json').packageManager")" \
  && pnpm install --prod --frozen-lockfile --ignore-scripts --filter "@hitokoto/api..."
COPY . .
WORKDIR /usr/src/app/apps/api
EXPOSE 8000
CMD ["node", "entry.ts"]
