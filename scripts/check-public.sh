#!/usr/bin/env bash
# Fails when something that must not be public is in the repository.
#
#   scripts/check-public.sh            check the tracked tree (default)
#   scripts/check-public.sh --staged   check what is staged (pre-commit hook)
#   scripts/check-public.sh --history  check every blob in every commit
#
# Checks: files over 1 MB outside docs/, database/dump/log/env files, common secret
# patterns, home-directory paths other than the /home/demo placeholders, e-mail addresses
# other than GitHub no-reply and example.com, and the private names listed one per line in
# scripts/check-public.local.txt (git-ignored, never committed). CI also runs gitleaks.
set -euo pipefail

mode="${1:---tree}"
root="$(git rev-parse --show-toplevel)"
cd "$root"

max_bytes=1000000
fail=0
report() {
  echo "check-public: $1" >&2
  fail=1
}

forbidden_name='\.(sqlite3?|sqlite-[a-z]+|db|db-[a-z]+|dump|sql\.gz|bak|log|pem|key)$|(^|/)\.env($|\.)|(^|/)build-log[^/]*\.md$|(^|/)\.credentials\.json$|(^|/)auth\.json$'
secret_re='(sk-ant-[A-Za-z0-9_-]{10,}|sk-[A-Za-z0-9]{32,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|-----BEGIN [A-Z ]*PRIVATE KEY-----|"(access|refresh)Token" *: *"[A-Za-z0-9._-]{20,}")'
home_re='(/home/|/Users/|[A-Za-z]:\\\\+Users\\\\+)[A-Za-z0-9._-]+'
home_ok='^(/home/|/Users/|[A-Za-z]:\\\\+Users\\\\+)(demo|runner|user)$'
email_re='[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}'
email_ok='(@users\.noreply\.github\.com|@noreply\.github\.com|@example\.(com|org)|\.(png|jpe?g|svg|webp|ico|gif)$)'
# Lockfiles and generated price snapshots carry third-party metadata, not ours.
skip_content='^(pnpm-lock\.yaml|Cargo\.lock|crates/core/assets/.*\.json(\.gz)?|scripts/check-public\.sh)$'

private_names=()
if [[ -f scripts/check-public.local.txt ]]; then
  while IFS= read -r line; do
    line="${line%%#*}"
    line="$(echo "$line" | xargs)"
    [[ -n "$line" ]] && private_names+=("$line")
  done <scripts/check-public.local.txt
fi

# check_blob <label> <path> <size> ; content on stdin
check_blob() {
  local label="$1" path="$2" size="$3" content
  if [[ "$size" -gt "$max_bytes" && "$path" != docs/* ]]; then
    report "$label: $path is $size bytes (over 1 MB outside docs/)"
  fi
  if [[ "$path" =~ $forbidden_name ]]; then
    report "$label: $path looks like a database, dump, log, key or env file"
  fi
  if [[ "$path" =~ $skip_content ]]; then
    cat >/dev/null
    return
  fi
  if [[ "$path" == *.png ]]; then
    # Only a PNG's text chunks can hold text; its compressed pixels are random bytes.
    content="$(node "$(dirname "$0")/png-text.mjs" | LC_ALL=C tr -d '\000' | head -c 4000000)"
  else
    content="$(LC_ALL=C tr -d '\000' | head -c 4000000)"
  fi
  [[ -z "$content" ]] && return
  local hit
  hit="$(grep -oE "$secret_re" <<<"$content" | head -1 || true)"
  [[ -n "$hit" ]] && report "$label: $path contains something that looks like a secret (${hit:0:12}…)"
  while IFS= read -r hit; do
    [[ -z "$hit" ]] && continue
    [[ "$hit" =~ $home_ok ]] || report "$label: $path contains a home path: $hit"
  done < <(grep -oE "$home_re" <<<"$content" | sort -u || true)
  while IFS= read -r hit; do
    [[ -z "$hit" ]] && continue
    [[ "$hit" =~ $email_ok ]] || report "$label: $path contains an e-mail address: $hit"
  done < <(grep -oE "$email_re" <<<"$content" | sort -u || true)
  local name
  for name in "${private_names[@]+"${private_names[@]}"}"; do
    if grep -qiF -- "$name" <<<"$content"; then
      report "$label: $path contains a private name from check-public.local.txt"
    fi
  done
}

case "$mode" in
  --tree)
    while IFS= read -r -d '' path; do
      [[ -f "$path" ]] || continue
      check_blob tree "$path" "$(wc -c <"$path" | tr -d ' ')" <"$path"
    done < <(git ls-files -z)
    ;;
  --staged)
    while IFS= read -r -d '' path; do
      size="$(git cat-file -s ":$path")"
      check_blob staged "$path" "$size" < <(git show ":$path")
    done < <(git diff --cached --name-only -z --diff-filter=ACMR)
    ;;
  --history)
    declare -A seen=()
    while read -r sha path; do
      [[ -z "${path:-}" || -n "${seen[$sha]:-}" ]] && continue
      seen[$sha]=1
      [[ "$(git cat-file -t "$sha")" == blob ]] || continue
      check_blob "history ${sha:0:8}" "$path" "$(git cat-file -s "$sha")" < <(git cat-file blob "$sha")
    done < <(git rev-list --objects --all)
    ;;
  *)
    echo "usage: $0 [--tree|--staged|--history]" >&2
    exit 2
    ;;
esac

if [[ "$fail" -ne 0 ]]; then
  echo "check-public: FAILED" >&2
  exit 1
fi
echo "check-public: ok ($mode)"
