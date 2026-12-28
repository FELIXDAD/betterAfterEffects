#!/bin/bash
# prepush-check [remote branch]: whether what this worktree is about to push may be public. Run it before every push:
#
#   tools/git/prepush-check.sh my/branch && git push origin HEAD:my/branch
#
# Looks at every commit the branch on GitHub does not have yet (each one, not only the last state: what a later commit
# removes is still public), or, for a new branch, at every commit that is on no branch there. Ends with 1 and says why when one of them
# adds a home folder's path, this computer's user or machine name, a private e-mail address, build output or a file over 1 MB.
# Somebody else's commit that is in a pull request of theirs, as it is, may keep its author's address: that is public, and
# another address would make another commit, which GitHub does not count as the pull request being merged. All it changes is
# looked at like ours. Where GitHub does not answer, the address counts as private.
# It only looks; it pushes nothing.
set -u
cd "$(git rev-parse --show-toplevel)" || exit 2
if [ "${1:-}" = --sha ]; then # (from the pre-push hook: this commit, against all that GitHub has)
  branch=$3; commits=$(git rev-list "$2" --not --remotes=origin)
else
branch=${1:-$(git branch --show-current)}
git fetch -q origin || { echo "prepush-check: no connection, not checked"; exit 2; }
if git rev-parse -q --verify "refs/remotes/origin/$branch" >/dev/null; then not=("^origin/$branch"); else not=(--not --remotes=origin); fi
commits=$(git rev-list HEAD "${not[@]}")
fi
[ -n "$commits" ] || { echo "prepush-check: nothing new for $branch"; exit 0; }
me=$(id -un); host=$(scutil --get LocalHostName 2>/dev/null || hostname | cut -d. -f1)
# (An empty name would match everything.)
mine=; for w in "$me" "$host"; do [ ${#w} -lt 4 ] || mine="$mine|$w"; done
words="/Users/[a-z0-9._-]+/|C:\\\\+Users\\\\+[a-z0-9._-]+$mine|[a-z0-9._%+-]+@(gmail|qq|163|126|icloud|outlook|hotmail|foxmail)\.com"
# (Made-up people of our tests and examples, and folders everybody has.)
fine="(/Users/(me|test|you|somebody|someone|user|name|shared|Shared|runner)/|Users.+(RUNNER|Public|<user>))"
# Whether commit $1 is, as it is, in a pull request of somebody who is not the owner of this repository, and not made with
# this clone's own address. (GitHub is asked for the pull requests that name the commit, then whose each is and whether it
# has the commit. No answer is a no.)
external() {
  [ "$(git log -1 --format=%ae "$1")" != "$(git config user.email)" ] || return 1
  local n numbers whose
  numbers=$(gh api "search/issues?q=repo:{owner}/{repo}+is:pr+$1" --jq '.items[].number' 2>/dev/null) || return 1
  for n in $numbers; do
    whose=$(gh api "repos/{owner}/{repo}/pulls/$n" --jq 'select(.user.login!=.base.repo.owner.login)|.user.login' 2>/dev/null) || return 1
    [ -n "$whose" ] || continue
    gh api --paginate "repos/{owner}/{repo}/pulls/$n/commits" --jq '.[].sha' 2>/dev/null | grep -qx "$1" && return 0
  done
  return 1
}
bad=0
for c in $commits; do
  short=$(git log -1 --format='%h %s' "$c")
  # Added lines and the message, binary files as text. Merges: what they bring from dev is public already.
  who=$(git log -1 --format='%an %ae%n%cn %ce' "$c")
  if printf '%s\n' "$who" | LC_ALL=C grep -aqiE "$words" && external "$c"; then who=$(git log -1 --format='%an%n%cn' "$c"); fi
  hits=$( { git log -1 --format=%B "$c"; printf '%s\n' "$who"; git show --format= --text -U0 "$c" | grep -a '^+'; } | LC_ALL=C grep -aoiE ".{0,30}($words).{0,20}" | LC_ALL=C grep -avE "$fine" | sort -u | head -5)
  [ -z "$hits" ] || { bad=1; echo "in $short:"; printf '%s\n' "$hits" | sed 's/^/    /'; }
  while IFS= read -r f; do
    case $f in target/*|*/target/*|node_modules/*|*/node_modules/*) bad=1; echo "in $short: build output: $f"; break ;; esac
    n=$(git cat-file -s "$c:$f" 2>/dev/null || echo 0)
    [ "$n" -le 1000000 ] || { bad=1; echo "in $short: $n bytes: $f"; }
  done < <(git diff-tree --no-commit-id --name-only -r --diff-filter=AM --root "$c")
done
[ "$bad" = 0 ] && echo "prepush-check: $(echo "$commits" | wc -l | tr -d ' ') commits, nothing private" || echo "prepush-check: do NOT push this"
exit $bad
