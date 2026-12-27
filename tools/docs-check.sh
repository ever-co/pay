#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Local mirror of .github/workflows/docs-check.yml.
set -euo pipefail
cd "$(dirname "$0")/.."
fail=0
while IFS= read -r -d '' f; do
  dir=$(dirname "$f")
  while read -r link; do
    [ -z "$link" ] && continue
    case "$link" in http*|mailto*) continue;; esac
    if [ ! -e "$dir/$link" ]; then echo "broken link in $f: $link"; fail=1; fi
  done < <(grep -oE '\]\(([^)#:]+)(#[^)]*)?\)' "$f" | sed -E 's/^\]\((.*)\)$/\1/' | sed -E 's/#.*$//')
done < <(find docs specs -name '*.md' -print0)
if grep -rlI $'\r' docs specs README.md AGENTS.md COMPLIANCE.md; then echo "CRLF found"; fail=1; fi
# Banned vocabulary on the public-facing docs — the FULL list of docs/01 §5, with word boundaries and
# plural forms: blockchain, chain, wallet, token, gas, on-chain, off-chain, mint, burn, smart contract,
# address, crypto. The same list the workflow runs, so a local pass means a CI pass. A line that must
# name a banned word on purpose (the rule statement itself; a postal address) carries the inline allow
# marker `<!-- vocab-ok -->` (anything after `vocab-ok` is a free-text reason) and is skipped. The
# naming and compliance docs discuss these words deliberately and are not checked.
public="docs/02-concepts.md docs/08-api.md docs/09-sdks-cli-widgets.md docs/10-platform-and-ui.md"
banned='\b(blockchains?|chains?|wallets?|tokens?|gas|on-chain|off-chain|mints?|burns?|smart contracts?|address(es)?|crypto)\b'
if grep -niE "$banned" $public | grep -v 'vocab-ok'; then
  echo "banned vocabulary in a public-facing doc (docs/01 §5); add '<!-- vocab-ok -->' only where the word is named on purpose"; fail=1; fi
exit $fail
