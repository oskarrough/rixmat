#!/usr/bin/env bash
# A throwaway Matrix server (Tuwunel) on http://127.0.0.1:6167 for local testing.
#
#   scripts/dev-server.sh start    start it (data kept between runs)
#   scripts/dev-server.sh user NAME PASSWORD   create an account
#   scripts/dev-server.sh stop     stop it
#   scripts/dev-server.sh reset    stop it and delete all its data
#   scripts/dev-server.sh logs     follow its output
# RIXMAT_TUWUNEL_NAME and RIXMAT_TUWUNEL_PORT run a second one beside it; the live tests read the port.
set -euo pipefail

NAME=${RIXMAT_TUWUNEL_NAME:-rixmat-tuwunel}
IMAGE=ghcr.io/matrix-construct/tuwunel:latest
PORT=${RIXMAT_TUWUNEL_PORT:-6167}
URL="http://127.0.0.1:$PORT"
DATA="${RIXMAT_TUWUNEL_DATA:-$(cd "$(dirname "$0")/.." && pwd)/.dev-tuwunel}"
TOKEN=rixmat-dev

if command -v podman >/dev/null; then OCI=podman
elif command -v docker >/dev/null; then OCI=docker
else echo "Needs podman or docker." >&2; exit 1; fi

wait_up() {
  for _ in $(seq 60); do
    curl -fsS "$URL/_matrix/client/versions" >/dev/null 2>&1 && return 0
    sleep 0.5
  done
  echo "Server didn't answer at $URL; see: $0 logs" >&2
  return 1
}

case "${1:-start}" in
  start)
    if "$OCI" container exists "$NAME" 2>/dev/null || "$OCI" inspect "$NAME" >/dev/null 2>&1; then
      "$OCI" start "$NAME" >/dev/null
    else
      mkdir -p "$DATA"
      "$OCI" run -d --name "$NAME" \
        -p "127.0.0.1:$PORT:$PORT" \
        -v "$DATA:/var/lib/tuwunel:Z" \
        -e TUWUNEL_SERVER_NAME=localhost \
        -e TUWUNEL_DATABASE_PATH=/var/lib/tuwunel \
        -e TUWUNEL_ADDRESS=0.0.0.0 \
        -e TUWUNEL_PORT="$PORT" \
        -e TUWUNEL_ALLOW_REGISTRATION=true \
        -e TUWUNEL_REGISTRATION_TOKEN="$TOKEN" \
        -e TUWUNEL_ALLOW_FEDERATION=false \
        -e TUWUNEL_RATE_LIMITING__LOGIN__ACCOUNT__PER_SECOND=0 \
        -e TUWUNEL_RATE_LIMITING__LOGIN__FAILED__PER_SECOND=0 \
        -e TUWUNEL_URL_PREVIEW_DOMAIN_CONTAINS_ALLOWLIST='["*"]' \
        "$IMAGE" >/dev/null
    fi
    wait_up
    echo "Matrix server running at $URL"
    echo "Make an account: $0 user alice secret123"
    echo "Then in RIXMAT: homeserver $URL, \"Use password (local dev)\"."
    ;;
  user)
    user="${2:?usage: $0 user NAME PASSWORD}"
    pass="${3:?usage: $0 user NAME PASSWORD}"
    # Registration takes two requests: the first returns a session, the second answers
    # the token challenge with it.
    session=$(curl -sS -X POST "$URL/_matrix/client/v3/register" \
      -H 'Content-Type: application/json' \
      -d "{\"username\":\"$user\",\"password\":\"$pass\"}" \
      | sed -n 's/.*"session":"\([^"]*\)".*/\1/p')
    curl -fsS -X POST "$URL/_matrix/client/v3/register" \
      -H 'Content-Type: application/json' \
      -d "{\"username\":\"$user\",\"password\":\"$pass\",\"inhibit_login\":true,\"auth\":{\"type\":\"m.login.registration_token\",\"token\":\"$TOKEN\",\"session\":\"$session\"}}" \
      >/dev/null
    echo "Created @$user:localhost"
    ;;
  stop)
    "$OCI" stop "$NAME" >/dev/null 2>&1 || true
    echo "Stopped."
    ;;
  reset)
    "$OCI" rm -f "$NAME" >/dev/null 2>&1 || true
    # Files inside are owned by the container's user, so delete them from inside too.
    if [ -d "$DATA" ]; then
      "$OCI" unshare rm -rf "$DATA" 2>/dev/null || rm -rf "$DATA"
    fi
    echo "Deleted the server and its data."
    ;;
  logs)
    "$OCI" logs -f "$NAME"
    ;;
  *)
    sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
    exit 1
    ;;
esac
