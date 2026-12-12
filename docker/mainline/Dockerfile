FROM node:26-alpine
ENV NODE_ENV=production
WORKDIR /usr/src/app
# Node >= 25 ships no corepack; install the pnpm pinned in package.json
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN npm install -g "$(node -p "require('./package.json').packageManager")" \
  && pnpm install --prod --frozen-lockfile --ignore-scripts
COPY . .
# Mount /usr/src/app/data to keep the config, logs and sentence snapshots
# across container rebuilds.
EXPOSE 8000
CMD ["node", "core.js"]
