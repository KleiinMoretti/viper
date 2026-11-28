#!/usr/bin/env bash
# Publishes a VIper release on GitHub, choosing whether installed copies are offered it.
#
#   scripts/publish.sh release TAG ZIP [--ota] [--notes TEXT] [--dry-run]
#       Creates release TAG (the tag must already be pushed) with ZIP (viper-<version>-windows.zip)
#       and the viper.exe inside it. It becomes the latest release, so it is what new players
#       download. With --ota, installed copies are offered it too: a new update-v1.toml for this
#       release is signed and published with it. Without --ota, the update documents the latest
#       release serves now are carried over unchanged, so installed copies see nothing new.
#
#   scripts/publish.sh ota TAG [--notes TEXT] [--dry-run]
#       Offers an already published release TAG to installed copies: signs an update-v1.toml for
#       its viper.exe and puts it on the latest release (and on TAG).
#
# Installed copies read update-v1.toml from the latest release and install the version it names
# when it is newer than theirs (asking first), so the document on the latest release alone decides
# what they update to. --ota and `ota` need the release key in VIPER_SIGNING_KEY (docs/releasing.md).
# GH names the gh command (default: gh), VIPER_REPO the repository (default: viper-community/viper).
set -euo pipefail
cd "$(dirname "$0")/.."

GH=${GH:-gh}
REPO=${VIPER_REPO:-viper-community/viper}
MANIFEST=(update-v1.toml update-v1.toml.sig)
STORE=(store-v1.toml store-v1.toml.sig)

die() { echo "publish.sh: $*" >&2; exit 1; }
usage() { sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }

[ $# -ge 2 ] || usage
cmd=$1 tag=$2; shift 2
zip='' ota=0 notes='' dry=0
if [ "$cmd" = release ]; then
  [ $# -ge 1 ] || usage
  zip=$1; shift
fi
while [ $# -gt 0 ]; do
  case $1 in
    --ota) ota=1 ;;
    --notes) [ $# -ge 2 ] || die "--notes needs a text"; notes=$2; shift ;;
    --dry-run) dry=1 ;;
    *) die "unknown option $1" ;;
  esac
  shift
done
case $tag in v[0-9]*) ;; *) die "TAG looks like v0.1.4, not $tag" ;; esac
version=${tag#v}

# Changes on GitHub go through here; --dry-run only shows them.
gh_do() {
  if [ $dry = 1 ]; then echo "would run: $GH $*"; else "$GH" "$@"; fi
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo build -q --release -p viper-release
vr=target/release/viper-release
base="https://github.com/$REPO/releases/download/$tag"

need_key() {
  [ -n "${VIPER_SIGNING_KEY:-}" ] || die "set VIPER_SIGNING_KEY to sign the update documents"
}

# Writes and signs a fresh update-v1.toml for $tag, whose viper.exe is $1, into $work/docs.
fresh_manifest() {
  need_key
  mkdir -p "$work/pkg" "$work/docs"
  cp "$1" "$work/pkg/viper.exe"
  # One asset per file: every installed updater, the oldest included, reads that.
  "$vr" update-manifest --version "$version" --base-url "$base" --notes "$notes" \
    --out "$work/docs/update-v1.toml" "$work/pkg"
  "$vr" sign "$work/docs/update-v1.toml"
}

# Writes and signs a fresh store-v1.toml from store/mods.toml and the store mods in dist/.
fresh_store() {
  need_key
  mkdir -p "$work/docs"
  "$vr" store-index --source store/mods.toml --tag "$tag" --out "$work/docs/store-v1.toml"
  "$vr" sign "$work/docs/store-v1.toml"
}

# Copies documents ($@) the latest release serves now into $work/docs and checks them.
carry() {
  mkdir -p "$work/docs"
  for f in "$@"; do
    curl -fsSL -o "$work/docs/$f" "https://github.com/$REPO/releases/latest/download/$f" ||
      die "the latest release has no $f to carry over; publish this one with --ota"
  done
  for f in "$@"; do
    case $f in *.sig) ;; *) "$vr" verify "$work/docs/$f" >&2 ;; esac
  done
  local expires now
  for f in "$@"; do
    case $f in *.sig) continue ;; esac
    expires=$(sed -n 's/^expires = //p' "$work/docs/$f")
    now=$(date +%s)
    [ "$expires" -gt $((now + 14 * 86400)) ] ||
      die "the $f being served expires within 14 days; renew it first (docs/releasing.md)"
  done
}

offered() { sed -n 's/^version = "\(.*\)"/\1/p' "$work/docs/update-v1.toml"; }

case $cmd in
  release)
    [ -f "$zip" ] || die "no file $zip"
    # Installed copies self-test the new viper.exe and expect it to report $version.
    [ "$(basename "$zip")" = "viper-$version-windows.zip" ] ||
      die "$zip is not viper-$version-windows.zip: release $tag must carry VIper $version"
    unzip -q -o "$zip" viper.exe -d "$work/zip" || die "$zip holds no viper.exe"
    exe="$work/zip/viper.exe"
    assets=("$zip" "$exe")
    if [ $ota = 1 ]; then
      fresh_manifest "$exe"
    else
      carry "${MANIFEST[@]}"
    fi
    if [ $ota = 1 ] && [ -f dist/viper_waypoint.dll ]; then
      # This build's store mods, listed in a fresh store index.
      fresh_store
      assets+=(dist/viper_waypoint.dll)
    else
      carry "${STORE[@]}"
    fi
    for f in "${MANIFEST[@]}" "${STORE[@]}"; do assets+=("$work/docs/$f"); done
    gh_do release create "$tag" -R "$REPO" --verify-tag --latest --title "VIper $tag" \
      --notes "## Download here 👇" "${assets[@]}"
    if [ $ota = 1 ]; then
      echo "published $tag; installed copies are offered $version"
    else
      echo "published $tag without an update: installed copies are still offered $(offered)"
    fi
    ;;
  ota)
    latest=$("$GH" release view -R "$REPO" --json tagName -q .tagName)
    carry "${MANIFEST[@]}"
    was=$(offered)
    "$GH" release download "$tag" -R "$REPO" -p viper.exe -D "$work/rel" ||
      die "release $tag has no viper.exe"
    fresh_manifest "$work/rel/viper.exe"
    if [ "$(printf '%s\n%s\n' "$was" "$version" | sort -V | tail -1)" != "$version" ]; then
      echo "publish.sh: note: $version is older than $was, which was offered until now; copies on $was keep it (nothing is downgraded)" >&2
    fi
    docs=("$work/docs/update-v1.toml" "$work/docs/update-v1.toml.sig")
    # On the latest release, where installed copies look; on $tag too, so it stays complete.
    gh_do release upload "$latest" -R "$REPO" --clobber "${docs[@]}"
    if [ "$latest" != "$tag" ]; then
      gh_do release upload "$tag" -R "$REPO" --clobber "${docs[@]}"
    fi
    echo "installed copies are now offered $version instead of $was (from $tag; the latest release is $latest)"
    ;;
  *) usage ;;
esac
