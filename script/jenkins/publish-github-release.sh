#!/usr/bin/env bash
# Publish the versioned artifacts as a GitHub release.
#
# Usage:
#   GITHUB_TOKEN=... script/jenkins/publish-github-release.sh <version> [dist-dir]
#
# Environment:
#   GITHUB_TOKEN        required unless DRY_RUN=1 (repo scope); supplied by the
#                       Jenkins credential "github-release-token"
#   GITHUB_REPOSITORY   owner/repo, default Ethan-Fung/nginiz-ed
#   GITHUB_RELEASE_TAG  release tag, default v<version>
#   DRY_RUN=1           print the plan without calling the GitHub API
#
# Re-running a build re-uses the release for the tag and replaces assets with
# the same file name, so the job is idempotent.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

version="${1:?usage: publish-github-release.sh <version> [dist-dir]}"
dist_dir="${2:-$repo_root/dist}"
repository="${GITHUB_REPOSITORY:-Ethan-Fung/nginiz-ed}"
tag="${GITHUB_RELEASE_TAG:-v$version}"

die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

[[ -d "$dist_dir" ]] || die "artifact directory does not exist: $dist_dir"

shopt -s nullglob
assets=("$dist_dir"/nginiz-ed-"$version"-*)
shopt -u nullglob
((${#assets[@]} > 0)) || die "no artifacts named nginiz-ed-$version-* in $dist_dir"

if [[ "${DRY_RUN:-0}" == "1" ]]; then
    printf '[dry-run] release %s in %s would contain:\n' "$tag" "$repository"
    printf '  %s\n' "${assets[@]#"$dist_dir"/}"
    exit 0
fi

: "${GITHUB_TOKEN:?GITHUB_TOKEN is required to publish a release}"

api="https://api.github.com/repos/${repository}"
curl_opts=(
    --fail --silent --show-error --location
    --max-time 300
    -H "Authorization: Bearer $GITHUB_TOKEN"
    -H "Accept: application/vnd.github+json"
    -H "X-GitHub-Api-Version: 2022-11-28"
)

release_json="$(curl "${curl_opts[@]}" "$api/releases/tags/$tag" 2>/dev/null || true)"
if [[ -z "$release_json" ]]; then
    notes="Automated build of \`$(git rev-parse --abbrev-ref HEAD)\` at \`$(git rev-parse HEAD)\`."
    if [[ -n "${BUILD_URL:-}" ]]; then
        notes+=$'\n\n'"Jenkins: $BUILD_URL"
    fi
    payload="$(jq -n \
        --arg tag "$tag" \
        --arg name "nginiz-ed $version" \
        --arg body "$notes" \
        --arg commitish "$(git rev-parse --abbrev-ref HEAD)" \
        '{tag_name: $tag, name: $name, body: $body, prerelease: true, target_commitish: $commitish}')"
    release_json="$(curl "${curl_opts[@]}" -X POST \
        -H 'Content-Type: application/json' \
        -d "$payload" \
        "$api/releases")"
    echo "Created release $tag"
else
    echo "Release $tag already exists; uploading missing assets"
fi

release_id="$(jq -r '.id' <<<"$release_json")"
upload_url="$(jq -r '.upload_url' <<<"$release_json" | sed 's/{?name,label}/?name=/')"
[[ "$release_id" != "null" ]] || die "GitHub API did not return a release id"

existing_assets="$(curl "${curl_opts[@]}" "$api/releases/$release_id/assets?per_page=100")"

for path in "${assets[@]}"; do
    name="$(basename "$path")"
    asset_id="$(jq -r --arg name "$name" '.[] | select(.name == $name) | .id' <<<"$existing_assets" | head -n1)"
    if [[ -n "$asset_id" ]]; then
        echo "Replacing existing asset $name (id $asset_id)"
        curl "${curl_opts[@]}" -X DELETE "$api/releases/assets/$asset_id" >/dev/null
    fi
    echo "Uploading $name"
    curl "${curl_opts[@]}" -X POST \
        -H 'Content-Type: application/octet-stream' \
        --data-binary "@$path" \
        "$upload_url$name" >/dev/null
done

echo "Release: $(jq -r '.html_url' <<<"$release_json")"
