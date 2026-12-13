#!/usr/bin/env bash
set -euo pipefail

# Query the current judge with both fixed Git revisions and their registered inputs.
export PATH="$PWD/.chrono-harness/bin:$PATH"
if [[ "$1" == "$(jq -er '.policy.adoption_base' .chrono-harness/ci/check.json)" ]]; then
  # The registered empty root has no FILEMAP. All declared projects are new.
  git show "$2:.chrono-harness/projects.json" |
    jq -ce '[.projects[] | select(.kind=="production") | {key:.id,value:true}] | from_entries'
  exit
fi
jq -n --arg base "$1" --arg candidate "$2" \
  '{config: ".chrono-harness/config.json", base: $base, candidate: $candidate, scheduling: true}' |
  chrono-judge-filemap endpoint-tests |
  jq -ce '
    [.findings[] | select(.level == "error")] as $errors |
    if ($errors | length) > 0 then error($errors | tojson) else .reached end |
    if type != "array" then error("missing reached FILEMAP nodes") else . end |
    {web: (index("project:web") != null),
     api: (index("project:api") != null),
     infra: (index("project:infra") != null)}
  '
