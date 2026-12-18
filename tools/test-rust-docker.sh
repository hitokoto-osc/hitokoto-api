#!/usr/bin/env bash
# Run from the repository root with a native Linux executable.
set -euo pipefail
binary=${1:?pass the Linux release executable}
work=$(mktemp -d)
id=
volume=
image=
cleanup() {
  if [[ -n "$id" ]]; then
    if [[ "$1" != 0 ]]; then docker logs "$id" || true; fi
    docker rm -f "$id" >/dev/null || true
  fi
  if [[ -n "$volume" ]]; then docker volume rm "$volume" >/dev/null || true; fi
  rm -rf -- "$work"
}
trap 'cleanup $?' EXIT
install -m 0755 "$binary" "$work/hitokoto-api"
docker build --file Dockerfile.rust --iidfile "$work/image" "$work"
image=$(cat "$work/image")
volume=$(docker volume create)
options=(--read-only --tmpfs /tmp:rw,noexec,nosuid --mount "type=volume,src=$volume,dst=/data")
fixture="$PWD/packages/test-fixtures/bundle/v1.0.1"
for phase in import recover; do
  source_mount=()
  if [[ "$phase" = import ]]; then
    source_mount=(--mount "type=bind,src=$fixture,dst=/bundle,readonly")
  fi
  # The second container has only the volume. No source is available for a fresh import.
  id=$(docker run -d "${options[@]}" "${source_mount[@]}" -p 127.0.0.1::8000 \
    -e HITOKOTO_SENTENCES__LOCAL_DIR=/bundle -e HITOKOTO_REQUESTS__SAVE_INTERVAL_MS=600000 "$image")
  url="http://$(docker port "$id" 8000/tcp)"
  curl -fsS --max-time 5 --retry 12 --retry-all-errors --retry-delay 1 "$url/ping" -o "$work/ping"
  jq -e '.status == 200 and .message == "ok"' "$work/ping"
  curl -fsS --max-time 5 "$url/" | jq -e '.hitokoto | type == "string" and length > 0'
  curl -fsS --max-time 5 "$url/status" | jq -e '.server_status.hitokoto.total == 43'
  docker stop --signal SIGTERM --timeout 20 "$id"
  test "$(docker inspect -f '{{.State.ExitCode}}' "$id")" = 0
  docker run --rm --network none "${options[@]}" "$image" --export-requests
  docker cp "$id:/data/requests.json" "$work/$phase.json"
  jq -e '.all >= 3' "$work/$phase.json"
  echo "$phase: port=$url, SIGTERM exit=0, total=$(jq .all "$work/$phase.json")"
  docker rm "$id"
  id=
done
jq -es '.[1].all >= .[0].all + 3' "$work/import.json" "$work/recover.json"
