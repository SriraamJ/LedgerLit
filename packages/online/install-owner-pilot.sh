#!/usr/bin/env bash
set -euo pipefail

if [[ $(id -u) != 0 ]]; then
  printf '%s\n' 'Run this from the Webuzo root terminal.' >&2
  exit 1
fi

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.."
compose=(docker compose -f packages/online/owner-pilot.compose.yaml)
config=/var/webuzo-data/apache2/custom/domains/ledgerlit.shihaabtech.in.conf
apachectl=/usr/local/apps/apache2/bin/apachectl
public=https://ledgerlit.shihaabtech.in/owner-pilot/health
if [[ ! -f $config || -L $config || ! -x $apachectl ]]; then
  printf '%s\n' 'The expected Webuzo Apache configuration was not found.' >&2
  exit 1
fi

pending=$(mktemp "${config}.owner-pilot.XXXXXX")
trap 'rm -f -- "$pending"' EXIT
if grep -Fq '# LedgerLit private owner pilot' "$config"; then
  grep -Fxq 'ProxyPass /owner-pilot/ http://127.0.0.1:1424/' "$config"
  grep -Fxq 'ProxyPassReverse /owner-pilot/ http://127.0.0.1:1424/' "$config"
  cp -p -- "$config" "$pending"
else
  if grep -Fq '/owner-pilot' "$config"; then
    printf '%s\n' 'A private pilot rule already exists. Review the Apache file before retrying.' >&2
    exit 1
  fi
  cp -p -- "$config" "$pending"
  awk '
    !inserted && /^[[:space:]]*ProxyPass[[:space:]]+\/[[:space:]]+http:\/\/127\.0\.0\.1:1421\/([[:space:]]|$)/ {
      print "# LedgerLit private owner pilot"
      print "<Location \"/owner-pilot/\">"
      print "  Require expr \"%{HTTPS} == \047on\047\""
      print "</Location>"
      print "ProxyPass /owner-pilot/ http://127.0.0.1:1424/"
      print "ProxyPassReverse /owner-pilot/ http://127.0.0.1:1424/"
      inserted = 1
    }
    {print}
    END { if (!inserted) exit 1 }
  ' "$config" > "$pending" || {
    printf '%s\n' 'The existing LedgerLit demo proxy did not match the expected rule.' >&2
    exit 1
  }
fi

"${compose[@]}" up -d --build --wait --wait-timeout 120
"${compose[@]}" exec -T owner-pilot node packages/online/owner-pilot-check.mjs --all

if ! cmp -s -- "$config" "$pending"; then
  saved=$(mktemp "${config}.before-owner-pilot.XXXXXX")
  cp -p -- "$config" "$saved"
  mv -f -- "$pending" "$config"
  if ! "$apachectl" configtest || ! "$apachectl" graceful; then
    cp -p -- "$saved" "$config"
    "$apachectl" configtest && "$apachectl" graceful
    printf '%s\n' 'Restored the original Apache configuration after the private pilot reload failed.' >&2
    exit 1
  fi
fi

for attempt in {1..10}; do
  if response=$(curl -fsS --max-time 5 "$public") && [[ $response == *'"workspace":"owner-pilot"'* ]]; then
    printf '%s\n' "$response"
    exit 0
  fi
  sleep 1
done
printf '%s\n' 'The pilot passed locally but the public HTTPS path did not verify.' >&2
exit 1
