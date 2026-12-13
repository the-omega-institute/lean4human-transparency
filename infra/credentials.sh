#!/usr/bin/env bash
# Run in a trusted terminal with the two owners' existing deployment permissions.
set -euo pipefail
set +x
umask 077
: "${CD_ORG:?}" "${GITHUB_REF_NAME:?}" "${CD_PROJECT:?}" "${CD_APP:?}"
case "$GITHUB_REF_NAME" in
  dev) environment=staging ;;
  main) environment=production ;;
  *) exit 2 ;;
esac
repo=the-omega-institute/lean4human-transparency
temp=$(mktemp -d)
trap 'rm -f -- "$temp/inputs" "$temp/operations" "$temp/actual"; rmdir "$temp"' EXIT
created=$(nyxid api-key create --terminal --name "$CD_APP-$environment-actions" \
  --scopes proxy --allowed-services chrono-cd --expires-in-days 90 --org "$CD_ORG" --output json)
id=$(jq -er .id <<< "$created")
printf 'Key ID %s\n' "$id"
nyxid api-key operations "$id" --output json > "$temp/operations"
cargo +1.97.0 run --quiet --locked --manifest-path infra/Cargo.toml -- scope < "$temp/operations" > "$temp/inputs"
args=()
while IFS= read -r endpoint; do args+=(--allow-endpoint "$endpoint"); done < <(jq -r 'keys[]' "$temp/inputs")
nyxid api-key operations "$id" --service chrono-cd "${args[@]}" --inputs "$temp/inputs" --output json >/dev/null
nyxid api-key operations "$id" --output json > "$temp/actual"
jq -e --slurpfile expected "$temp/inputs" '
  length == 1 and (.[0] | .service_slug == "chrono-cd" and .all_operations == false
    and (.endpoint_ids | sort) == ($expected[0] | keys) and .inputs == $expected[0]
    and ((.rules // []) | length) == 0)' "$temp/actual" >/dev/null
jq -ej '.full_key | select(type=="string" and length>0)' <<< "$created" |
  gh secret set CHRONO_CD_API_KEY --env "$environment" --repo "$repo"
