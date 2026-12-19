# The build context contains one native executable named hitokoto-api.
# Use a GNU binary by default or pair VARIANT=alpine with a static musl build.
ARG VARIANT=debian
FROM debian:trixie-slim AS runtime-debian
RUN apt-get update && apt-get install -y --no-install-recommends \
        ca-certificates curl iproute2 procps \
    && rm -rf /var/lib/apt/lists/*

FROM alpine:3.23 AS runtime-alpine
RUN apk add --no-cache ca-certificates curl iproute2-minimal iproute2-ss

FROM runtime-${VARIANT}
RUN mkdir /data && chown 10001:10001 /data
COPY --chmod=0555 hitokoto-api /usr/local/bin/hitokoto-api
ENV HITOKOTO_DATA_DIR=/data HITOKOTO_NO_UPDATE_CHECK=1
WORKDIR /data
USER 10001:10001
VOLUME ["/data"]
EXPOSE 8000
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/hitokoto-api"]
