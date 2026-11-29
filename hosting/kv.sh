#!/usr/bin/env bash
# Local wrapper for the server's KV store.
#   hosting/kv.sh put <key> <file> | get <key> [out] | delete <key> | list [prefix]
set -euo pipefail
HOST="${VIPER_HOST:-adrohqnt@is1.flokinet.is}"
KEY="${VIPER_SSH_KEY:-$HOME/.ssh/viper_flokinet}"
RUN="cd ~/viper-hosting && ~/nodevenv/viper-hosting/24/bin/node --no-warnings kv-cli.mjs"
q() { printf '%q' "$1"; }
case "${1:-}" in
  put) ssh -i "$KEY" -o BatchMode=yes "$HOST" "$RUN put $(q "$2")" < "$3" ;;
  get) if [ -n "${3:-}" ]; then ssh -i "$KEY" -o BatchMode=yes "$HOST" "$RUN get $(q "$2")" > "$3"; else ssh -i "$KEY" -o BatchMode=yes "$HOST" "$RUN get $(q "$2")"; fi ;;
  delete) ssh -i "$KEY" -o BatchMode=yes "$HOST" "$RUN delete $(q "$2")" ;;
  list) ssh -i "$KEY" -o BatchMode=yes "$HOST" "$RUN list $(q "${2:-}")" ;;
  *) echo "usage: $0 put <key> <file> | get <key> [out] | delete <key> | list [prefix]" >&2; exit 1 ;;
esac
