#!/bin/bash
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
pipit=${1:-"$root/target/release/pipit"}
packages=${2:-"$root/dist/plugin-packages"}

case "$pipit" in
    /*) ;;
    *) pipit="$PWD/$pipit" ;;
esac
case "$packages" in
    /*) ;;
    *) packages="$PWD/$packages" ;;
esac

# com.pipit.translate is Windows-only (Optional bundled per ADR-0050), so the macOS validation list stays at five packages.
plugin_ids=(
    com.pipit.agent-sessions
    com.pipit.developer-tools
    com.pipit.ide-projects
    com.pipit.system-tools
    com.pipit.web-search
)

smoke() {
    local plugin_id=$1
    local scope=$2
    local query=${3:-}
    local limit=${4:-10}
    local args=("plugin" "smoke" "$plugin_id" "$scope" "--limit" "$limit")
    if [[ -n "$query" ]]; then
        args+=("--query" "$query")
    fi
    "$pipit" "${args[@]}"
}

assert_contains() {
    local output=$1
    local expected=$2
    if [[ "$output" != *"$expected"* ]]; then
        printf 'Smoke assertion failed: missing `%s` in:\n%s\n' "$expected" "$output" >&2
        exit 1
    fi
}

temporary=$(mktemp -d "${TMPDIR:-/tmp}/pipit-plugin-validation.XXXXXX")
cleanup() {
    rm -rf "$temporary"
}
trap cleanup EXIT

export HOME="$temporary/home"
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
mkdir -p "$HOME"

codex_directory="$HOME/.codex/sessions/2026/12/20"
claude_directory="$HOME/.claude/projects/demo"
opencode_directory="$HOME/.local/share/opencode/storage/session/demo"
vscode_directory="$HOME/Library/Application Support/Code/User/globalStorage"
idea_directory="$HOME/Library/Application Support/JetBrains/IntelliJIdea2025.3/options"
vscode_project="$HOME/projects/vscode-project"
idea_project="$HOME/IdeaProjects/fixture-idea"
mkdir -p \
    "$codex_directory" \
    "$claude_directory" \
    "$opencode_directory" \
    "$vscode_directory" \
    "$idea_directory" \
    "$vscode_project" \
    "$idea_project"

cat >"$codex_directory/fixture.jsonl" <<'EOF'
{"type":"session_meta","payload":{"id":"fixture-codex","cwd":"/Users/fixture/codex"}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Refactor scope registry"}]}}
EOF
cat >"$HOME/.codex/session_index.jsonl" <<'EOF'
{"id":"fixture-codex","thread_name":"Refactor scope registry","updated_at":"2026-12-20T10:00:00Z"}
EOF
cat >"$claude_directory/fixture.jsonl" <<'EOF'
{"sessionId":"fixture-claude","cwd":"/Users/fixture/claude","summary":"Inspect native workers"}
{"message":{"role":"user","content":"Fallback title"}}
EOF
cat >"$opencode_directory/fixture.json" <<'EOF'
{"id":"fixture-opencode","title":"Large session remains searchable","directory":"/Users/fixture/opencode","time":{"updated":1797780000000}}
EOF
cat >"$vscode_directory/storage.json" <<EOF
{"windowsState":{"lastActiveWindow":{"folder":"file://$vscode_project"},"openedWindows":[]},"profileAssociations":{"workspaces":{"file://$vscode_project":{}}}}
EOF
cat >"$idea_directory/recentProjects.xml" <<'EOF'
<application><component name="RecentProjectsManager"><option name="recentPaths"><list><option value="$USER_HOME$/IdeaProjects/fixture-idea" /></list></option></component></application>
EOF

for plugin_id in "${plugin_ids[@]}"; do
    package="$packages/$plugin_id.pipitpkg"
    "$pipit" plugin validate "$package"
    "$pipit" plugin install "$package"
done

bare_list=$("$pipit" plugin list)
for plugin_id in "${plugin_ids[@]}"; do
    printf '%s\n' "$bare_list" | awk -F '\t' -v id="$plugin_id" '$1==id && $3=="enabled" && $7=="bundled=none" && $8=="source=user"{ok=1} END{exit !ok}'
done
if printf '%s\n' "$bare_list" | grep -q "source=bundled"; then
    echo "bare validation executable must not report bundled plugins" >&2
    exit 1
fi

ide_projects=$(smoke com.pipit.ide-projects ide-projects "vscode-project")
assert_contains "$ide_projects" "vscode-project"
idea_projects=$(smoke com.pipit.ide-projects idea "fixture-idea")
assert_contains "$idea_projects" "fixture-idea"

agent_sessions=$(smoke com.pipit.agent-sessions agent-sessions)
assert_contains "$agent_sessions" "Refactor scope registry"
assert_contains "$agent_sessions" "Inspect native workers"
assert_contains "$agent_sessions" "Large session remains searchable"

developer_tools=$(smoke com.pipit.developer-tools encode "base64 hello")
assert_contains "$developer_tools" "GVsbG8="
layout_tools=$(smoke com.pipit.system-tools layouts "left")
assert_contains "$layout_tools" "layout:left"
web_search=$(smoke com.pipit.web-search google "rust")
assert_contains "$web_search" "用 Google 搜索：rust"

for plugin_id in "${plugin_ids[@]}"; do
    "$pipit" plugin uninstall "$plugin_id"
done

printf 'VALIDATED: %s first-party packages packed, installed, queried, and uninstalled in isolation.\n' \
    "${#plugin_ids[@]}"
