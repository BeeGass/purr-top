#!/usr/bin/env bash
set -euo pipefail

# Keep these excluded path components aligned with the purr promotion policy.
readonly DEVELOPMENT_PATH='(^|/)(AGENTS\.md|CLAUDE\.md|\.agents|\.agent|\.codex|\.grok|\.muse|\.claude)(/|$)'

resolve_commit() {
    git rev-parse --verify --end-of-options "$1^{commit}"
}

check_paths() {
    local path failed=0
    while IFS= read -r -d '' path; do
        case "$1" in
            public)
                if [[ ! $path =~ $DEVELOPMENT_PATH ]]; then
                    continue
                fi
                printf 'Excluded path in the public tree %q\n' "$path" >&2
                ;;
            removed)
                if [[ $path =~ $DEVELOPMENT_PATH ]]; then
                    continue
                fi
                printf 'Promotion removed a product path %q\n' "$path" >&2
                ;;
        esac
        failed=1
    done
    return "$failed"
}

check_clean_tree() {
    local commit
    commit=$(resolve_commit "$1") || return 1
    git ls-tree --full-tree -r -z --name-only "$commit" | check_paths public
}

check_product_tree() {
    # A promotion may delete development-only files, and may change nothing else.
    git diff --quiet --no-ext-diff --no-relative --no-renames --ignore-submodules=none --diff-filter=d \
        "$1" "$2" -- || return 1
    git diff --name-only -z --no-relative --no-renames --ignore-submodules=none --diff-filter=D \
        "$1" "$2" -- | check_paths removed
}

check_dev_promotion() {
    local head dev message history candidates reference candidate
    head=$(resolve_commit "$1") || return 1
    dev=$(resolve_commit "$2") || return 1
    check_clean_tree "$head" || return 1
    if git merge-base --is-ancestor "$head" "$dev"; then
        return 0
    fi

    # The trailer can point to an older reviewed tree outside the fallback history.
    message=$(git log -1 --format=%B "$head") || return 1
    history=$(git rev-list --max-count=50 "$dev") || return 1
    candidates=$(sed -nE 's/^Promoted-Dev-Commit: *([[:xdigit:]]{7,40})[[:blank:]]*$/\1/p' <<< "$message")
    while IFS= read -r reference; do
        [[ -n $reference ]] || continue
        candidate=$(resolve_commit "$reference" 2>/dev/null) || continue
        if git merge-base --is-ancestor "$candidate" "$dev" &&
            check_product_tree "$candidate" "$head" 2>/dev/null; then
            return 0
        fi
    done <<< "$candidates"$'\n'"$history"
    printf 'Promotion does not match a checked dev tree. Verify the tree and Promoted-Dev-Commit trailer.\n' >&2
    return 1
}

expect_failure() {
    if "$@" >/dev/null 2>&1; then
        printf 'Promotion self-test accepted an invalid tree or reference.\n' >&2
        return 1
    fi
}

promotion_self_test() (
    local scratch checked path
    unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE GIT_OBJECT_DIRECTORY
    unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_CONFIG GIT_CONFIG_COUNT GIT_CONFIG_PARAMETERS
    scratch=$(mktemp -d)
    trap 'rm -rf -- "$scratch"' EXIT
    cd "$scratch"
    git init --quiet --initial-branch=main
    git config user.name 'Promotion test'
    git config user.email 'promotion-test@example.invalid'
    git config commit.gpgsign false
    git config core.hooksPath /dev/null
    printf '%s\n' original > queue.txt
    git add queue.txt
    git commit --quiet -m 'Initial main'
    check_clean_tree main
    expect_failure check_clean_tree nonexistent
    git switch --quiet -c dev
    printf '%s\n' tested > queue.txt
    for path in AGENTS.md CLAUDE.md .agents .agent .codex .grok .muse .claude; do
        expect_failure check_paths public < <(printf '%s\0' "nested/$path/"$'newline\nname')
        mkdir -p "nested/$path"
        printf '%s\n' private > "nested/$path/"$'newline\nname'
        git add -f "nested/$path"
    done
    git add queue.txt
    git commit --quiet -m 'Tested development tree'
    checked=$(git rev-parse HEAD)
    check_dev_promotion main dev
    expect_failure check_dev_promotion dev dev

    git switch --quiet -c candidate main
    git checkout dev -- queue.txt
    git commit --quiet -m 'Promote checked changes' -m "Promoted-Dev-Commit: $checked"
    check_dev_promotion candidate dev

    # A clean candidate can merge into a base with unrelated product files.
    git switch --quiet -c changed-base main
    printf '%s\n' unexpected > extra.txt
    git add extra.txt
    git commit --quiet -m 'Unrelated base change'
    git merge --quiet --no-ff candidate -m 'Proposed merge'
    check_clean_tree HEAD
    expect_failure check_dev_promotion HEAD dev
    git switch --quiet candidate

    git rm --quiet queue.txt
    git commit --quiet -m 'Drop a product path' -m "Promoted-Dev-Commit: $checked"
    expect_failure check_dev_promotion candidate dev
    printf '%s\n' unreviewed > queue.txt
    git add queue.txt
    git commit --quiet -m 'Change a product path' -m "Promoted-Dev-Commit: $checked"
    expect_failure check_dev_promotion candidate dev
    printf 'Promotion self-test passed.\n'
)

case "$#" in
    1)
        if [[ $1 == --self-test ]]; then
            promotion_self_test
            exit
        fi
        ;;
    2)
        if [[ $1 == --clean ]]; then
            check_clean_tree "$2"
            exit
        fi
        ;;
    3)
        if [[ $1 == --promote ]]; then
            check_dev_promotion "$2" "$3"
            exit
        fi
        ;;
esac
printf 'Usage: bash scripts/check_promotion.sh --self-test | --clean REF | --promote HEAD DEV\n' >&2
exit 2
