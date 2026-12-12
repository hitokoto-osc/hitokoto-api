FROM node:26-alpine
ENV NODE_ENV production
WORKDIR /usr/src/app
# Node >= 25 no longer ships corepack; yarn comes from .yarn/releases via corepack
RUN npm install -g --force corepack@latest && corepack enable
COPY . .
RUN yarn workspaces focus --production
# VOLUME [ "./data" ]
EXPOSE 8000
CMD yarn start
