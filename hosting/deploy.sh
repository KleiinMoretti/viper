#!/usr/bin/env bash
# Deploys the VIper web services to the cPanel host over SSH.
#   hosting/deploy.sh            stage + upload + npm install + restart
# Needs: ssh key ~/.ssh/viper_flokinet for $VIPER_HOST (default below).
set -euo pipefail

HOST="${VIPER_HOST:-adrohqnt@is1.flokinet.is}"
KEY="${VIPER_SSH_KEY:-$HOME/.ssh/viper_flokinet}"
APP_DIR="viper-hosting"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
SSH=(ssh -i "$KEY" -o BatchMode=yes)

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp "$SCRIPT_DIR"/{app.cjs,server.mjs,runtime.mjs,env.mjs,cron.mjs,kv-cli.mjs,package.json} "$STAGE/"
for w in marketplace discord-bot mp-relay; do
  mkdir -p "$STAGE/workers/$w"
  cp "$REPO_ROOT/cloudflare/$w/src/"*.js "$STAGE/workers/$w/"
done
echo '{"type":"module"}' > "$STAGE/workers/package.json"

# The host has no rsync: ship a tarball (never touches .env, data or node_modules).
COPYFILE_DISABLE=1 tar -C "$STAGE" -czf - . | "${SSH[@]}" "$HOST" "mkdir -p $APP_DIR && rm -rf $APP_DIR/workers && tar -C $APP_DIR -xzf - 2>/dev/null"

"${SSH[@]}" "$HOST" "bash -lc '
  set -e
  source ~/nodevenv/$APP_DIR/24/bin/activate
  cd ~/$APP_DIR && npm install --omit=dev --no-audit --no-fund --silent
  mkdir -p tmp && touch tmp/restart.txt
'"
echo "deployed to $HOST:$APP_DIR"
