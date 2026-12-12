#!/usr/bin/env sh
# Replaces the body of the oldest open issue whose body starts with the body
# file's first line, an HTML comment, or opens one with ISSUE_TITLE and
# ISSUE_LABELS. The oldest wins, so a stray duplicate cannot take over.
set -eu

[ $# -eq 1 ] || {
  echo "usage: $0 <body-file>" >&2
  exit 2
}
body=$1
[ -s "$body" ] || {
  echo "publish-report: $body is empty" >&2
  exit 2
}

: "${FORGE_API:?}" "${FORGE_REPO:?}" "${FORGE_TOKEN:?}"
ISSUE_TITLE=${ISSUE_TITLE:-Dependency report}
ISSUE_LABELS=${ISSUE_LABELS:-}

marker=$(head -n 1 "$body")
case "$marker" in
  '<!--'*'-->') ;;
  *)
    echo "publish-report: the body's first line is not the marker comment: $marker" >&2
    exit 2
    ;;
esac

api() {
  method=$1
  path=$2
  if [ $# -ge 3 ]; then
    curl -sS --fail-with-body -X "$method" \
      -H "Authorization: token $FORGE_TOKEN" \
      -H 'Content-Type: application/json' \
      --data-binary "@$3" \
      "$FORGE_API/$path"
  else
    curl -sS --fail-with-body -X "$method" \
      -H "Authorization: token $FORGE_TOKEN" \
      "$FORGE_API/$path"
  fi
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Concluding wrongly that there is no issue would open a second one, so the
# search pages to the end, and fails at the page cap.
number=''
page=1
while [ "$page" -le 20 ]; do
  api GET "repos/$FORGE_REPO/issues?state=open&type=issues&sort=oldest&limit=50&page=$page" >"$work/issues.json"
  [ "$(jq 'length' "$work/issues.json")" -gt 0 ] || break
  number=$(jq -r --arg m "$marker" \
    '[.[] | select((.body // "") | startswith($m)) | .number] | min // empty' \
    "$work/issues.json")
  [ -z "$number" ] || break
  page=$((page + 1))
done
if [ -z "$number" ] && [ "$page" -gt 20 ]; then
  echo "publish-report: gave up after 20 pages of open issues without finding the marker; refusing to open a second report" >&2
  exit 1
fi

if [ -n "$number" ]; then
  jq -n --rawfile body "$body" '{body: $body}' >"$work/patch.json"
  api PATCH "repos/$FORGE_REPO/issues/$number" "$work/patch.json" >"$work/result.json"
  echo "updated $(jq -r '.html_url' "$work/result.json")"
  exit 0
fi

# Forgejo takes label ids, not names.
labels='[]'
if [ -n "$ISSUE_LABELS" ]; then
  api GET "repos/$FORGE_REPO/labels?limit=100" >"$work/labels.json"
  labels=$(jq -c --arg want "$ISSUE_LABELS" \
    '($want | split(",")) as $names | [.[] | select(.name as $n | $names | index($n)) | .id]' \
    "$work/labels.json")
  found=$(printf '%s' "$labels" | jq 'length')
  wanted=$(printf '%s' "$ISSUE_LABELS" | tr ',' '\n' | grep -c .)
  [ "$found" -eq "$wanted" ] || echo "publish-report: only $found of $wanted labels exist in $FORGE_REPO" >&2
fi

jq -n --arg title "$ISSUE_TITLE" --rawfile body "$body" --argjson labels "$labels" \
  '{title: $title, body: $body, labels: $labels}' >"$work/create.json"
api POST "repos/$FORGE_REPO/issues" "$work/create.json" >"$work/result.json"
echo "created $(jq -r '.html_url' "$work/result.json")"
