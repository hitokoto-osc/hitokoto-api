#!/usr/bin/env bash
# Run from the checkout root on the same CPU architecture as both binaries.
set -euo pipefail
gnu=${1:?pass the native GNU executable}
musl=${2:?pass the native static musl executable}
case ${3:-standard} in
  standard) suffix= ;;
  telemetry) suffix=-telemetry ;;
  *) echo 'Expected standard or telemetry' >&2; exit 1 ;;
esac
work=$(mktemp -d)
server=
mirror=
volume=
network=
cleanup() {
  if [[ $1 != 0 ]]; then
    for id in "$server" "$mirror"; do
      if [[ -n $id ]]; then docker logs "$id" || true; fi
    done
  fi
  if [[ -n $server ]]; then docker rm -fv "$server" || true; fi
  if [[ -n $mirror ]]; then docker rm -fv "$mirror" || true; fi
  if [[ -n $volume ]]; then docker volume rm "$volume" || true; fi
  if [[ -n $network ]]; then docker network rm "$network" || true; fi
  rm -rf -- "$work"
}
trap 'cleanup $?' EXIT

mkdir "$work/context"
printf '| CPU | Runtime | Executable bytes | Local image bytes | gzip -1 archive bytes |\n|---|---|---:|---:|---:|\n' > "$work/sizes"
build_image() {
  local variant=$1 binary=$2 image size archive
  install -m 0755 "$binary" "$work/context/hitokoto-api"
  docker build --file Dockerfile --build-arg "VARIANT=$variant" \
    --iidfile "$work/$variant" "$work/context"
  image=$(cat "$work/$variant")
  size=$(docker image inspect -f '{{.Size}}' "$image")
  archive=$(docker image save "$image" | gzip -1 | wc -c)
  printf '| %s | %s | %s | %s | %s |\n' "$(uname -m)" "$variant$suffix" \
    "$(stat -c %s "$binary")" "$size" "$archive" >> "$work/sizes"
}
build_image debian "$gnu"
build_image alpine "$musl"
cat "$work/sizes"
if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then cat "$work/sizes" >> "$GITHUB_STEP_SUMMARY"; fi

# A disposable CA and a DNS alias exercise the application's actual rustls
# client. Only the public root certificate leaves the mirror container.
network=$(docker network create "hitokoto-${work##*/}")
cat > "$work/Caddyfile" <<'EOF'
https://mirror.test {
  tls internal
  root * /bundle
  file_server
}
EOF
mirror=$(docker run -d --network "$network" --network-alias mirror.test \
  --tmpfs /data --tmpfs /config \
  -v "$work/Caddyfile:/etc/caddy/Caddyfile:ro" \
  -v "$PWD/tests/fixtures/bundle/v1.0.1:/bundle:ro" caddy:2-alpine)
for attempt in {1..30}; do
  if docker exec "$mirror" test -s /data/caddy/pki/authorities/local/root.crt; then break; fi
  sleep 1
done
docker exec "$mirror" cat /data/caddy/pki/authorities/local/root.crt > "$work/ca.pem"
chmod 0444 "$work/ca.pem"
common=(--read-only --tmpfs /tmp:rw,noexec,nosuid
  -e HITOKOTO_SENTRY__ENABLED=false
  -e HITOKOTO_SENTENCES__INDEX_URL=https://mirror.test/version.json
  -e HITOKOTO_SENTENCES__FILES_URL=https://mirror.test/
  -e HITOKOTO_SENTENCES__STARTUP_RETRIES=1
  -e HITOKOTO_REQUESTS__SAVE_INTERVAL_MS=600000
  -e 'HITOKOTO_REQUESTS__HOSTS=["counter.test"]')

expect_failure() {
  local reason=$1 status=0
  shift
  timeout 40 docker run --rm "${common[@]}" "$@" > "$work/error" 2>&1 || status=$?
  if [[ $status != 1 ]] || ! grep -Fq "$reason" "$work/error"; then
    cat "$work/error" >&2
    echo "Expected exit 1 with $reason, got $status" >&2
    exit 1
  fi
}

exercise() {
  local variant=$1 other=$2 first second url
  first=$(cat "$work/$variant")
  second=$(cat "$work/$other")
  echo "Checking $variant HTTPS import and $other offline recovery"
  # Confirm that the service name resolves and TLS works with the test root.
  docker run --rm --network "$network" -v "$work/ca.pem:/ca.pem:ro" \
    --entrypoint curl "$first" --cacert /ca.pem -fsS --retry 5 --retry-all-errors \
    https://mirror.test/version.json | jq -e '.bundle_version == "1.0.1401"'
  expect_failure 'bundle:' --network "$network" --tmpfs /data:uid=10001,gid=10001 "$first"
  volume=$(docker volume create)
  local data=(--mount "type=volume,src=$volume,dst=/data")
  server=$(docker run -d "${common[@]}" "${data[@]}" --network "$network" \
    -p 127.0.0.1::8000 -v "$work/ca.pem:/ca.pem:ro" -e SSL_CERT_FILE=/ca.pem "$first")
  url="http://$(docker port "$server" 8000/tcp)"
  curl -fsS --max-time 5 --retry 12 --retry-all-errors --retry-delay 1 "$url/ping" |
    jq -e '.status == 200 and .message == "ok"'
  docker exec "$server" sh -ec '
    test "$(id -u):$(id -g)" = 10001:10001
    test "$(cat /proc/1/comm)" = hitokoto-api
    test -s /etc/ssl/certs/ca-certificates.crt
    command -v top
    ps
    ip addr show lo
    ss -lnt | grep :8000
  '
  curl -fsS "$url/status" | jq -e '.server_status.hitokoto.total == 43'
  curl -fsS -H 'Host: counter.test' "$url/" | jq -e '.uuid and .hitokoto'
  # A second writer must fail specifically on the snapshot lock.
  expect_failure 'cannot acquire exclusive snapshot writer lock' \
    --network none "${data[@]}" "$second"
  stop_server

  # No mounted source, network or JSON export. Only redb can supply the first count.
  # Probe the actual packaged binary on loopback, without an external receiver.
  server=$(docker run -d "${common[@]}" "${data[@]}" --network none \
    -e HITOKOTO_MANAGEMENT__ENABLED=true -e HITOKOTO_TELEMETRY__EXPORTER=otlp "$second")
  docker exec "$server" curl -fsS --max-time 5 --retry 12 --retry-all-errors \
    --retry-delay 1 http://127.0.0.1:8000/status |
    jq -e '.server_status.hitokoto.total == 43 and .requests.all.total >= 3'
  docker exec "$server" curl -fsS http://127.0.0.1:9108/metrics > "$work/metrics"
  grep -q '^hitokoto_http_requests_total{' "$work/metrics"
  docker exec "$server" curl -fsS http://127.0.0.1:9108/snapshot |
    jq -e '.schema_version == 1'
  docker logs "$server" > "$work/startup" 2>&1
  if [[ -z $suffix ]]; then
    grep -Fq 'OTLP tracing unavailable in this build' "$work/startup"
  elif grep -Eq 'OTLP tracing unavailable|cannot initialize loopback OTLP exporter' "$work/startup"; then
    echo 'Expected a working OTLP exporter in the container' >&2
    exit 1
  fi
  docker exec "$server" sh -ec 'test -s /data/requests.redb && test ! -e /data/requests.json'
  docker exec "$server" curl -fsS -H 'Host: counter.test' 'http://127.0.0.1:8000/?c=k' |
    jq -e '.id == 4850'
  stop_server

  docker run --rm --network none "${common[@]}" "${data[@]}" "$first" --export-requests
  docker run --rm --network none "${data[@]}" --entrypoint cat "$first" /data/requests.json |
    jq -e '.hosts["counter.test"] == 2 and .all >= 5'
  docker volume rm "$volume"
  volume=
  echo "$variant -> $other: DNS, HTTPS trust/rejection, locks, recovery and both SIGTERM flushes passed"
}

stop_server() {
  docker stop --signal SIGTERM --timeout 20 "$server"
  test "$(docker inspect -f '{{.State.ExitCode}}' "$server")" = 0
  docker rm "$server"
  server=
}

exercise debian alpine
exercise alpine debian

# Only export after both directions passed. Never rebuild in the publisher.
if [[ -n ${RUST_IMAGE_DIR:-} ]]; then
  mkdir -p "$RUST_IMAGE_DIR"
  for variant in debian alpine; do
    docker image save -o "$RUST_IMAGE_DIR/$variant$suffix.tar" "$(cat "$work/$variant")"
  done
fi
