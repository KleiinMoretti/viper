#!/usr/bin/env bash
# Copies every GitLab release that Codeberg doesn't have yet (title, notes and assets) to the
# Codeberg mirror. Code and tags reach Codeberg through GitLab's push mirror; this does releases.
# Safe to run again: releases already on Codeberg are left alone.
#
#   CODEBERG_TOKEN=... scripts/sync-codeberg-releases.sh
#
# GITLAB_PROJECT (default viper-mods-group/viper) and CODEBERG_REPO (default
# viper-community/viper) name the two repositories.
set -euo pipefail

: "${CODEBERG_TOKEN:?set CODEBERG_TOKEN to a Codeberg token with write:repository}"
GL=https://gitlab.com/api/v4/projects/$(printf %s "${GITLAB_PROJECT:-viper-mods-group/viper}" | sed 's#/#%2F#g')
CB=https://codeberg.org/api/v1/repos/${CODEBERG_REPO:-viper-community/viper}
auth=(-H "Authorization: token $CODEBERG_TOKEN")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsS "$GL/releases?per_page=100" > "$work/gl.json"
curl -fsS "${auth[@]}" "$CB/releases?limit=50" > "$work/cb.json"

# Oldest first, so the newest release ends up newest on Codeberg too.
jq -r --slurpfile cb "$work/cb.json" \
  '[.[] | select(.tag_name as $t | ($cb[0] | map(.tag_name) | index($t)) == null)] | sort_by(.created_at) | .[].tag_name' \
  "$work/gl.json" |
while read -r tag; do
  rel=$(jq -c --arg t "$tag" '.[] | select(.tag_name == $t)' "$work/gl.json")
  # The push mirror may not have delivered the tag yet; try again on the next run.
  if ! curl -fsS -o /dev/null "${auth[@]}" "$CB/tags/$tag"; then
    echo "skip $tag: not on Codeberg yet"
    continue
  fi
  id=$(jq -n --argjson r "$rel" '{tag_name: $r.tag_name, name: $r.name, body: $r.description, prerelease: ($r.tag_name | test("-"))}' |
    curl -fsS "${auth[@]}" -H 'Content-Type: application/json' -d @- "$CB/releases" | jq -r .id)
  echo "created $tag (Codeberg release $id)"
  jq -r '.assets.links[] | [.name, .url] | @tsv' <<<"$rel" |
  while IFS=$'\t' read -r name url; do
    curl -fsSL -o "$work/$name" "$url"
    curl -fsS -o /dev/null "${auth[@]}" -F "attachment=@$work/$name" \
      "$CB/releases/$id/assets?name=$(jq -rn --arg n "$name" '$n|@uri')"
    rm -f "$work/$name"
    echo "  + $name"
  done
done
